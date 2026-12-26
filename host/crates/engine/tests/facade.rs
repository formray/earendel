//! The Ollama-compatible facade end to end: an HTTP client speaking Ollama's API to the facade,
//! the facade speaking to a fake llama-server router. What callers see must stay Ollama's.

mod common;

use common::{scratch, FakeOllama};
use earendel_engine::catalog::{Catalog, Entry, Role};
use earendel_engine::facade::{Facade, FacadeConfig};
use earendel_engine::store::Store;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Seen = Arc<Mutex<Vec<(String, String, Value)>>>;
/// Where the fake router writes saved slots (llama-server's `--slot-save-path`), once known.
type SlotDir = Arc<Mutex<Option<std::path::PathBuf>>>;

/// A llama-server router stand-in: `/models` (loaded ones change with `/models/load|unload`),
/// `/v1/chat/completions` (SSE, chunked, like cpp-httplib) and `/v1/embeddings`.
fn fake_router(loaded: Vec<&'static str>) -> (u16, Seen, SlotDir) {
    fake_router_on(TcpListener::bind("127.0.0.1:0").unwrap(), loaded)
}

fn fake_router_on(listener: TcpListener, loaded: Vec<&'static str>) -> (u16, Seen, SlotDir) {
    fake_router_with_gate(listener, loaded, None)
}

/// When set, the first upstream chat waits until its test releases it.
type FirstChatGate = Arc<Mutex<Option<std::sync::mpsc::Receiver<()>>>>;

fn fake_router_with_gate(listener: TcpListener, loaded: Vec<&'static str>, gate: Option<FirstChatGate>) -> (u16, Seen, SlotDir) {
    let slot_dir: SlotDir = Arc::new(Mutex::new(None));
    let slots = slot_dir.clone();
    let loaded: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(loaded.into_iter().map(String::from).collect()));
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::new(Mutex::new(vec![]));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let log = log.clone();
            let loaded = loaded.clone();
            let slots = slots.clone();
            let gate = gate.clone();
            std::thread::spawn(move || serve_one(stream, &log, &loaded, &slots, gate.as_ref()));
        }
    });
    (port, seen, slot_dir)
}

/// The decoded count GET /slots reports, and whether it grows at each look ("chiamata silenziosa": a
/// model writing a long tool call that llama-server sends whole at the end) or stays ("motore fermo").
static SLOT_DECODED: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
static SLOT_GROWS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// How GET /slots answers: 0 as llama-server 0.9.0 documents it, 1 a 404 (an engine without the
/// endpoint through its router), 2 slots without `is_processing` or `n_decoded` (another shape).
static SLOT_SHAPE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// The tests that set how GET /slots answers run one at a time.
static SLOTS_SET: Mutex<()> = Mutex::new(());
/// Whether GET /slots says the slot is processing (shape 0); false: nothing processing, nothing queued.
static SLOT_PROCESSING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
/// Whether GET /health answers; false: it accepts the connection and never answers in time (a dead server).
static HEALTH_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// "senza fine": llama-server reasons forever; set once a write fails because the engine closed the
/// connection (its caller went away), with how many pieces it had sent by then.
static ENDLESS_CUT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The embedding server refuses one connection while busy ("server occupato"), once per test run.
static BUSY_ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn serve_one(mut stream: TcpStream, log: &Seen, loaded: &Mutex<Vec<String>>, slots: &SlotDir, gate: Option<&FirstChatGate>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let mut length = 0;
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).unwrap();
        if h.trim().is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    log.lock().unwrap().push((method.clone(), path.clone(), body.clone()));
    if path == "/v1/chat/completions" {
        if let Some(release) = gate.and_then(|g| g.lock().unwrap().take()) {
            release.recv_timeout(Duration::from_secs(20)).expect("first upstream chat was not released");
        }
    }
    let json_reply = |stream: &mut TcpStream, status: &str, v: Value| {
        let b = v.to_string();
        write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}", b.len()).unwrap();
    };
    // The facade streams every answer from llama-server (a whole one is gathered there): the replies
    // below that are one message reach it as llama-server streams them, one piece with the whole
    // message, its finish and counts; as one JSON body only to a caller that did not stream.
    let whole_reply = |stream: &mut TcpStream, v: Value| {
        if body["stream"] != true {
            return json_reply(stream, "200 OK", v);
        }
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
        let mut piece = json!({});
        if let Some(c) = v["choices"].as_array().and_then(|c| c.first()) {
            piece["choices"] = json!([{"index": 0, "delta": c["message"].clone(), "finish_reason": c["finish_reason"].clone()}]);
        } else {
            piece["choices"] = json!([]);
        }
        for key in ["usage", "timings"] {
            if !v[key].is_null() {
                piece[key] = v[key].clone();
            }
        }
        for e in [format!("data: {piece}\n\n"), "data: [DONE]\n\n".to_string()] {
            write!(stream, "{:x}\r\n{e}\r\n", e.len()).unwrap();
        }
        write!(stream, "0\r\n\r\n").unwrap();
    };
    match (method.as_str(), path.split('?').next().unwrap()) {
        ("GET", "/models") => {
            // "slow-list": every look at the router takes 1.5 s (the router busy mapping a model).
            if loaded.lock().unwrap().iter().any(|x| x == "slow-list") {
                std::thread::sleep(std::time::Duration::from_millis(1500));
            }
            // After "die-load:" and "stale-load:" below: a child that exited while loading is listed
            // as llama-server's router lists it, `unloaded` with `failed` and `exit_code`.
            let mut l = loaded.lock().unwrap();
            let data: Vec<Value> = ["qwen3.6-35b-coding", "qwen3.5-9b", "qwen3.8-27b"]
                .iter()
                .map(|m| {
                    let failed = json!({"id": m, "status": {"value": "unloaded", "failed": true, "exit_code": 1}});
                    let slowing = format!("slowing:{m}:");
                    let stopping = format!("stopping:{m}:");
                    if let Some(i) = l.iter().position(|x| x.starts_with(&stopping)) {
                        // Unload accepted, its server still exiting: llama-server lists it `loaded` until the child
                        // is gone (server-models.cpp `unload`: «status change will be handled by the monitor»).
                        let left: u32 = l[i][stopping.len()..].parse().unwrap();
                        if left <= 1 { l.remove(i); } else { l[i] = format!("{stopping}{}", left - 1); }
                        json!({"id": m, "status": {"value": "loaded"}})
                    } else if let Some(i) = l.iter().position(|x| x.starts_with(&slowing)) {
                        // Loading for as many more looks as the marker says, then loaded.
                        let left: u32 = l[i][slowing.len()..].parse().unwrap();
                        l[i] = if left <= 1 { m.to_string() } else { format!("{slowing}{}", left - 1) };
                        json!({"id": m, "status": {"value": "loading"}})
                    } else if l.iter().any(|x| *x == format!("autoloading:{m}")) {
                        // The router loading it on its own (a `/v1/` request), never asked by the engine.
                        json!({"id": m, "status": {"value": "loading"}})
                    } else if l.iter().any(|x| *x == format!("queued:{m}")) {
                        // Accepted, never started: listed `unloaded` with nothing loading.
                        json!({"id": m, "status": {"value": "unloaded"}})
                    } else if let Some(i) = l.iter().position(|x| *x == format!("dying:{m}")) {
                        l[i] = format!("failed:{m}");
                        json!({"id": m, "status": {"value": "loading"}})
                    } else if let Some(i) = l.iter().position(|x| *x == format!("stale:{m}")) {
                        // Queued: still listed with the earlier failure, loaded at the next look.
                        l[i] = m.to_string();
                        failed
                    } else if l.iter().any(|x| x == m) {
                        json!({"id": m, "status": {"value": "loaded"}})
                    } else if l.iter().any(|x| *x == format!("failed:{m}")) {
                        failed
                    } else {
                        json!({"id": m, "status": {"value": "unloaded"}})
                    }
                })
                .collect();
            drop(l);
            json_reply(&mut stream, "200 OK", json!({"data": data}));
        }
        // "die-load:<id>": the load is accepted, then the model's own server exits while loading.
        // "stale-load:<id>": the load is accepted and queued while an earlier failure is still listed.
        ("POST", "/models/load") if loaded.lock().unwrap().iter().any(|m| ["die-load", "stale-load"].iter().any(|k| *m == format!("{k}:{}", body["model"].as_str().unwrap_or("")))) => {
            let id = body["model"].as_str().unwrap_or("").to_string();
            let mut l = loaded.lock().unwrap();
            let dies = l.iter().any(|m| *m == format!("die-load:{id}"));
            l.retain(|m| *m != format!("die-load:{id}") && *m != format!("stale-load:{id}") && *m != format!("failed:{id}"));
            l.push(if dies { format!("dying:{id}") } else { format!("stale:{id}") });
            drop(l);
            json_reply(&mut stream, "200 OK", json!({"success": true}))
        }
        // "slow-load:<id>": the load is accepted and the router lists it `loading` for 20 looks
        // (seconds of the engine's looks), then loaded. "never-load:<id>": accepted, never started.
        ("POST", "/models/load") if loaded.lock().unwrap().iter().any(|m| ["slow-load", "never-load"].iter().any(|k| *m == format!("{k}:{}", body["model"].as_str().unwrap_or("")))) => {
            let id = body["model"].as_str().unwrap_or("").to_string();
            let mut l = loaded.lock().unwrap();
            let slow = l.iter().any(|m| *m == format!("slow-load:{id}"));
            l.retain(|m| *m != format!("slow-load:{id}") && *m != format!("never-load:{id}"));
            // With "slow-list" each look takes 1.5 s already: three looks are enough.
            let looks = if l.iter().any(|m| m == "slow-list") { 3 } else { 20 };
            l.push(if slow { format!("slowing:{id}:{looks}") } else { format!("queued:{id}") });
            drop(l);
            json_reply(&mut stream, "200 OK", json!({"success": true}))
        }
        ("GET", "/health") if !HEALTH_UP.load(std::sync::atomic::Ordering::SeqCst) => {
            json_reply(&mut stream, "503 Service Unavailable", json!({"error": {"code": 503, "message": "Loading model"}}))
        }
        ("GET", "/health") => json_reply(&mut stream, "200 OK", json!({"status": "ok"})),
        // 3: a busy /slots (the server restoring a slot or deep in a long batch answers it late).
        ("GET", "/slots") if SLOT_SHAPE.load(std::sync::atomic::Ordering::SeqCst) == 3 => {
            json_reply(&mut stream, "503 Service Unavailable", json!({"error": {"code": 503, "message": "slots busy"}}))
        }
        // 4: the model's own server is gone (the router cannot reach it).
        ("GET", "/slots") if SLOT_SHAPE.load(std::sync::atomic::Ordering::SeqCst) == 4 => {
            json_reply(&mut stream, "500 Internal Server Error", json!({"error": {"code": 500, "message": "could not establish connection to the model's server"}}))
        }
        ("GET", "/slots") if !SLOT_PROCESSING.load(std::sync::atomic::Ordering::SeqCst) => {
            json_reply(&mut stream, "200 OK", json!([{"id": 0, "is_processing": false, "next_token": {"has_next_token": false, "n_decoded": 0}}]))
        }
        ("GET", "/slots") if SLOT_SHAPE.load(std::sync::atomic::Ordering::SeqCst) == 1 => {
            json_reply(&mut stream, "404 Not Found", json!({"error": {"code": 404, "message": "File Not Found"}}))
        }
        ("GET", "/slots") if SLOT_SHAPE.load(std::sync::atomic::Ordering::SeqCst) == 2 => {
            json_reply(&mut stream, "200 OK", json!([{"id": 0, "state": 1}]))
        }
        ("GET", "/slots") => {
            let step = if SLOT_GROWS.load(std::sync::atomic::Ordering::SeqCst) { 7 } else { 0 };
            let n = SLOT_DECODED.fetch_add(step, std::sync::atomic::Ordering::SeqCst) + step;
            json_reply(&mut stream, "200 OK", json!([{"id": 0, "is_processing": true, "next_token": {"has_next_token": true, "n_decoded": n}}]))
        }
        // The fixture server has no vocabulary. The preflight (custom templates, the vision adapter,
        // requests near the window) counts a token per four UTF-8 bytes of message text, as ordinary
        // text tokenizes; one token per character made the pages of one chat answer at Light's 32K
        // (a_chat_answer_reads_its_pages_by_the_served_context_and_says_what_it_cut) look three times
        // their size and refused them (integrate/codex-4).
        ("POST", "/v1/chat/completions/input_tokens") if loaded.lock().unwrap().iter().any(|id| id == "tokenizer-unavailable") => {
            json_reply(&mut stream, "200 OK", json!({}))
        }
        ("POST", "/v1/chat/completions/input_tokens") => {
            let n = body["messages"].as_array().into_iter().flatten().filter_map(|m| m["content"].as_str()).map(|s| s.len().div_ceil(4)).sum::<usize>();
            json_reply(&mut stream, "200 OK", json!({"input_tokens": n}))
        }
        ("POST", "/v1/chat/completions") if loaded.lock().unwrap().iter().any(|id| id == "template-error") => {
            json_reply(&mut stream, "500 Internal Server Error", json!({"error":{"message":"Unsupported reasoning_effort: none"}}))
        }
        ("POST", "/v1/chat/completions") if body["messages"].to_string().contains("advancing prewarm") => {
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
            for processed in 1..=8 {
                let chunk = format!("data: {}\n\n", json!({"prompt_progress":{"total":8,"processed":processed,"cache":0}}));
                write!(stream, "{:x}\r\n{chunk}\r\n", chunk.len()).unwrap();
                stream.flush().unwrap();
                std::thread::sleep(Duration::from_millis(100));
            }
            write!(stream, "e\r\ndata: [DONE]\n\n\r\n0\r\n\r\n").unwrap();
        }
        ("POST", "/v1/chat/completions") if body["messages"].to_string().contains("stalled prewarm") => {
            let chunk = "data: {\"prompt_progress\":{\"total\":1024,\"processed\":512}}\n\n";
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{chunk}\r\n", chunk.len()).unwrap();
            stream.flush().unwrap();
            if body["messages"].to_string().contains("repeated count") {
                for _ in 0..20 {
                    std::thread::sleep(Duration::from_millis(100));
                    if write!(stream, "{:x}\r\n{chunk}\r\n", chunk.len()).is_err() { break; }
                }
                return;
            }
            // Keep the connection open without advancing, until the watcher disconnects.
            let limit = if body["messages"].to_string().contains("job queue") { 30 } else { 3 };
            stream.set_read_timeout(Some(Duration::from_secs(limit))).unwrap();
            let _ = stream.read(&mut [0]);
        }
        // "senza fine": reasoning that never ends (a model that loops), one piece every 50 ms until the
        // engine closes the connection; ENDLESS_CUT records it.
        ("POST", "/v1/chat/completions") if body["messages"].to_string().contains("senza fine") => {
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
            let piece = format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": {"reasoning_content": "ancora "}}]}));
            for n in 1..=1200u64 {
                if write!(stream, "{:x}\r\n{piece}\r\n", piece.len()).and_then(|_| stream.flush()).is_err() {
                    ENDLESS_CUT.store(n, std::sync::atomic::Ordering::SeqCst);
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        // "pensiero lungo": one piece of reasoning, then nothing streams for 1.5 s (reasoning or a long
        // prompt batch llama-server does not stream), then the answer.
        ("POST", "/v1/chat/completions") if body["messages"].to_string().contains("pensiero lungo") => {
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
            let first = format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": {"reasoning_content": "Hm"}}]}));
            write!(stream, "{:x}\r\n{first}\r\n", first.len()).unwrap();
            stream.flush().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1500));
            for e in [
                json!({"choices": [{"index": 0, "delta": {"content": "Fatto"}}]}),
                json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
            ] {
                let chunk = format!("data: {e}\n\n");
                if write!(stream, "{:x}\r\n{chunk}\r\n", chunk.len()).is_err() {
                    return;
                }
            }
            let done = "data: [DONE]\n\n";
            let _ = write!(stream, "{:x}\r\n{done}\r\n0\r\n\r\n", done.len());
        }
        // "chiamata silenziosa" / "motore fermo": nothing streams for 1.5 s, then the whole tool call.
        ("POST", "/v1/chat/completions") if ["chiamata silenziosa", "motore fermo"].iter().any(|k| body["messages"].to_string().contains(k)) => {
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
            stream.flush().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1500));
            for e in [
                json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": "c0", "type": "function", "function": {"name": "write_file", "arguments": "{\"path\": \"a.py\", \"content\": \"x = 1\"}"}}]}}]}),
                json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
            ] {
                let chunk = format!("data: {e}\n\n");
                write!(stream, "{:x}\r\n{chunk}\r\n", chunk.len()).unwrap();
            }
            let done = "data: [DONE]\n\n";
            write!(stream, "{:x}\r\n{done}\r\n0\r\n\r\n", done.len()).unwrap();
        }
        // A router started with "fail-load:<id>" among the loaded models fails that model's next load.
        ("POST", "/models/load") if loaded.lock().unwrap().iter().any(|m| *m == format!("fail-load:{}", body["model"].as_str().unwrap_or(""))) => {
            let marker = format!("fail-load:{}", body["model"].as_str().unwrap_or(""));
            loaded.lock().unwrap().retain(|m| *m != marker);
            json_reply(&mut stream, "500 Internal Server Error", json!({"error": {"code": 500, "message": "mlock failed"}}))
        }
        // While a model's server is still exiting, llama-server refuses an explicit load (server-models.cpp
        // `load`: «model limit reached, try again later»); the refusal is written to the log as a reply.
        ("POST", "/models/load") if loaded.lock().unwrap().iter().any(|m| m.starts_with("stopping:")) => {
            log.lock().unwrap().push(("REPLY".into(), "/models/load refused".into(), body.clone()));
            json_reply(&mut stream, "500 Internal Server Error", json!({"error": {"code": 500, "message": "model limit reached, try again later", "type": "server_error"}}))
        }
        ("POST", "/models/load") => {
            loaded.lock().unwrap().push(body["model"].as_str().unwrap().to_string());
            json_reply(&mut stream, "200 OK", json!({"success": true}))
        }
        // "refuse-unload:<id>" among the loaded models: every unload of that model is refused;
        // "refuse-unload-once:<id>": only the next one. The model stays loaded.
        ("POST", "/models/unload") if loaded.lock().unwrap().iter().any(|m| ["refuse-unload", "refuse-unload-once"].iter().any(|k| *m == format!("{k}:{}", body["model"].as_str().unwrap_or("")))) => {
            let once = format!("refuse-unload-once:{}", body["model"].as_str().unwrap_or(""));
            loaded.lock().unwrap().retain(|m| *m != once);
            json_reply(&mut stream, "500 Internal Server Error", json!({"error": {"code": 500, "message": "failed to stop the model's server"}}))
        }
        // "slow-unload:<id>": the unload is accepted at once and the model's server takes three looks to exit.
        ("POST", "/models/unload") if loaded.lock().unwrap().iter().any(|m| *m == format!("slow-unload:{}", body["model"].as_str().unwrap_or(""))) => {
            let id = body["model"].as_str().unwrap().to_string();
            let mut l = loaded.lock().unwrap();
            l.retain(|m| *m != id && *m != format!("slow-unload:{id}"));
            l.push(format!("stopping:{id}:3"));
            drop(l);
            json_reply(&mut stream, "200 OK", json!({"success": true}))
        }
        ("POST", "/models/unload") => {
            loaded.lock().unwrap().retain(|m| m != body["model"].as_str().unwrap());
            json_reply(&mut stream, "200 OK", json!({"success": true}))
        }
        ("POST", "/slots/0") => {
            let file = body["filename"].as_str().unwrap().to_string();
            let dir = slots.lock().unwrap().clone().unwrap();
            if path.contains("action=save") {
                let contents = std::fs::read(dir.join("running-prompt")).unwrap_or_else(|_| b"slot".to_vec());
                std::fs::write(dir.join(&file), contents).unwrap();
                json_reply(&mut stream, "200 OK", json!({"id_slot": 0, "filename": file, "n_saved": 11}))
            } else if dir.join(&file).is_file() {
                if dir.join("running-prompt").is_file() {
                    std::fs::copy(dir.join(&file), dir.join("running-prompt")).unwrap();
                }
                json_reply(&mut stream, "200 OK", json!({"id_slot": 0, "filename": file, "n_restored": 11}))
            } else {
                json_reply(&mut stream, "400 Bad Request", json!({"error": {"code": 400, "message": "failed to restore slot"}}))
            }
        }
        ("POST", "/v1/embeddings") if body["input"].to_string().contains("server occupato") && !BUSY_ONCE.swap(true, std::sync::atomic::Ordering::SeqCst) => {
            json_reply(&mut stream, "500 Internal Server Error", json!({"error": {"code": 500, "message": "Could not establish connection: connection refused"}}))
        }
        ("POST", "/v1/embeddings") if body["input"].to_string().contains("server rotto") => {
            json_reply(&mut stream, "500 Internal Server Error", json!({"error": {"code": 500, "message": "Could not establish connection: connection refused"}}))
        }
        ("POST", "/v1/embeddings") => {
            // A long document on the CPU: slower than a command.
            if body["input"].to_string().contains("documento lungo") {
                std::thread::sleep(std::time::Duration::from_millis(700));
            }
            // Live final27z: indexing a 118.5 KB text on the CPU took 15-20 minutes.
            if body["input"].to_string().contains("indicizzazione lenta") {
                std::thread::sleep(std::time::Duration::from_secs(4));
            }
            json_reply(&mut stream, "200 OK", json!({"data": [{"index": 0, "embedding": [0.5, 0.25]}], "usage": {"prompt_tokens": 2}}))
        }
        ("POST", "/v1/chat/completions") if body["messages"][0]["content"].as_str().is_some_and(|s| s.starts_with("KV fixture")) => {
            let file = slots.lock().unwrap().as_ref().unwrap().join("running-prompt");
            let previous = std::fs::read_to_string(&file).unwrap_or_default();
            let prompt = body["messages"].to_string();
            let cached = prompt.bytes().zip(previous.bytes()).take_while(|(a,b)| a == b).count();
            std::fs::write(file, &prompt).unwrap();
            whole_reply(&mut stream, json!({
                "choices":[{"index":0,"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}],
                "timings":{"prompt_n":prompt.len()-cached,"cache_n":cached},
                "usage":{"prompt_tokens":prompt.len(),"prompt_tokens_details":{"cached_tokens":cached}}
            }));
        }
        ("POST", "/v1/chat/completions") if body["model"] == "missing-upstream" => {
            json_reply(&mut stream, "400 Bad Request", json!({"error": {"code": 400, "message": "model not found", "type": "invalid_request_error"}}))
        }
        ("POST", "/v1/chat/completions") if body["messages"].to_string().contains("risposta lenta") => {
            // A developer job's long turn.
            std::thread::sleep(std::time::Duration::from_millis(1500));
            whole_reply(&mut stream, json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": "ok"}, "finish_reason": "stop"}]}))
        }
        // "senza scelte": a 200 with no answer in it.
        ("POST", "/v1/chat/completions") if body["messages"].to_string().contains("senza scelte") => {
            whole_reply(&mut stream, json!({"usage": {"prompt_tokens": 5}}))
        }
        ("POST", "/v1/chat/completions") if body["messages"].to_string().contains("job owner fixture") => whole_reply(
            &mut stream,
            json!({"choices":[{"index":0,"message":{"role":"assistant","content":body["model"]},"finish_reason":"stop"}]}),
        ),
        ("POST", "/v1/chat/completions") if body["stream"] == false || body["messages"].to_string().contains("2+2") => whole_reply(
            &mut stream,
            json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": "4", "reasoning_content": "add"}, "finish_reason": "stop"}],
                   "usage": {"prompt_tokens": 5, "completion_tokens": 1}, "timings": {"prompt_n": 5, "prompt_ms": 10.0, "predicted_n": 1, "predicted_ms": 5.0}}),
        ),
        // "fine anticipata" / "chiamata tagliata": the model's server goes away mid-answer. The stream
        // closes cleanly (the 0-chunk) with no finish_reason and no [DONE], after two deltas, or
        // after a tool call whose arguments were cut.
        ("POST", "/v1/chat/completions") if ["fine anticipata", "chiamata tagliata"].iter().any(|k| body["messages"].to_string().contains(k)) => {
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
            let events = if body["messages"].to_string().contains("chiamata tagliata") {
                vec![
                    json!({"choices": [{"index": 0, "delta": {"content": "Scrivo"}}]}),
                    json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": "c0", "type": "function", "function": {"name": "write_file", "arguments": "{\"path\": \"main.rs\", \"content\": \"fn ma"}}]}}]}),
                ]
            } else {
                vec![json!({"choices": [{"index": 0, "delta": {"content": "Mezza "}}]}), json!({"choices": [{"index": 0, "delta": {"content": "frase"}}]})]
            };
            for e in events {
                let chunk = format!("data: {e}\n\n");
                write!(stream, "{:x}\r\n{chunk}\r\n", chunk.len()).unwrap();
            }
            write!(stream, "0\r\n\r\n").unwrap();
        }
        ("POST", "/v1/chat/completions") => {
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
            let events = [
                // llama-server's progress while it reads the prompt (`return_progress`): no frame of its own.
                json!({"choices": [], "prompt_progress": {"total": 11, "cache": 0, "processed": 8, "time_ms": 3}}),
                json!({"choices": [{"index": 0, "delta": {"role": "assistant", "reasoning_content": "think"}}]}),
                json!({"choices": [{"index": 0, "delta": {"content": "Hel"}}]}),
                json!({"choices": [{"index": 0, "delta": {"content": "lo"}}]}),
                json!({"choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": "c0", "type": "function", "function": {"name": "finish", "arguments": "{\"ok\": true}"}}]}}]}),
                json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}], "timings": {"prompt_n": 11, "prompt_ms": 20.0, "predicted_n": 4, "predicted_ms": 40.0}}),
            ];
            for e in events {
                let chunk = format!("data: {e}\n\n");
                // Split one event over two chunks: the facade must not assume chunk = event.
                let (a, b) = chunk.split_at(chunk.len() / 2);
                for piece in [a, b] {
                    write!(stream, "{:x}\r\n{piece}\r\n", piece.len()).unwrap();
                }
                stream.flush().unwrap();
            }
            let done = "data: [DONE]\n\n";
            write!(stream, "{:x}\r\n{done}\r\n0\r\n\r\n", done.len()).unwrap();
        }
        _ => json_reply(&mut stream, "404 Not Found", json!({"error": "nope"})),
    }
}

fn request(port: u16, method: &str, path: &str, body: Option<Value>) -> (u16, Vec<u8>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let b = body.map(|b| b.to_string()).unwrap_or_default();
    write!(s, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len()).unwrap();
    let mut raw = vec![];
    s.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let status: u16 = text.split_whitespace().nth(1).unwrap().parse().unwrap();
    let split = text.find("\r\n\r\n").unwrap();
    let head = text[..split].to_ascii_lowercase();
    let mut rest = raw[split + 4..].to_vec();
    if head.contains("transfer-encoding: chunked") {
        let mut out = vec![];
        let mut i = 0;
        loop {
            let end = rest[i..].windows(2).position(|w| w == b"\r\n").unwrap() + i;
            let size = usize::from_str_radix(std::str::from_utf8(&rest[i..end]).unwrap().trim(), 16).unwrap();
            if size == 0 {
                break;
            }
            out.extend_from_slice(&rest[end + 2..end + 2 + size]);
            i = end + 2 + size + 2;
        }
        rest = out;
    }
    (status, rest)
}

/// The admin token of the test engines' gate: what Earendel's host sends for the engine's controls.
const ADMIN: &str = "admin-0123456789abcdef";

/// The cloud gate every engine Earendel starts has (off, no keys): it holds the host's admin token.
fn host_gate(dir: &std::path::Path) -> Option<Arc<earendel_engine::cloud::Cloud>> {
    Some(Arc::new(earendel_engine::cloud::Cloud::new(&dir.join("cloud"), Box::new(earendel_engine::cloud::keys::MemoryKeys::default()), ADMIN.into())))
}

/// A request as Earendel's host sends it, with its admin token.
fn host_request(port: u16, method: &str, path: &str, body: Option<Value>) -> (u16, Vec<u8>) {
    request_with(port, method, path, body, &[("X-Earendel-Admin", ADMIN)])
}

fn lines(body: &[u8]) -> Vec<Value> {
    String::from_utf8_lossy(body).lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).unwrap()).collect()
}

struct World {
    port: u16,
    seen: Seen,
    _facade: Facade,
}

/// The Q4_K_M levels these tests were written with (Light 11.09, Medium 26.56, Heavy 25.35 + 3.61 a
/// slot): their numbers test the memory policy, not the catalog's Q8_0 models of 2026-11-25.
fn q4_figures(c: &mut Catalog) {
    for e in &mut c.entries {
        e.memory_gb = match e.role {
            Role::Light => Some((11.09, 0.0)),
            Role::Medium => Some((26.56, 0.0)),
            Role::Heavy => Some((25.35, 3.61)),
            _ => e.memory_gb,
        };
    }
}

fn world(loaded: Vec<&'static str>) -> World {
    world_with(loaded, |_| {})
}

fn world_with(loaded: Vec<&'static str>, tweak: impl FnOnce(&mut FacadeConfig)) -> World {
    world_with_gate(loaded, tweak, None)
}

fn world_with_gate(loaded: Vec<&'static str>, tweak: impl FnOnce(&mut FacadeConfig), gate: Option<FirstChatGate>) -> World {
    world_with_heavy_file(b"H", loaded, tweak, gate)
}

/// [`world_with_gate`] whose Heavy model's file holds `heavy_file` (a GGUF header names its family).
fn world_with_heavy_file(heavy_file: &[u8], loaded: Vec<&'static str>, tweak: impl FnOnce(&mut FacadeConfig), gate: Option<FirstChatGate>) -> World {
    let dir = scratch("facade");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let heavy = ollama.model_v2("qwen3.6", "35b-coding", heavy_file, Some(b"HP"), json!({"temperature": 0.6, "top_k": 20, "draft_num_predict": 2}));
    let light = ollama.model_v2("qwen3.5", "9b", b"L", Some(b"LP"), json!({"temperature": 1, "presence_penalty": 1.5}));
    let emb = ollama.model_v2("qwen3-embedding", "4b", b"E", None, json!({}));
    let catalog = Catalog::new(vec![
        Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b-coding-mtp-q4_K_M", &heavy.manifest),
        Entry::new("qwen3.5:9b", Role::Light, "qwen3.5", "9b-q4_K_M", &light.manifest),
        Entry::new("qwen3-embedding:4b", Role::Embedding, "qwen3-embedding", "4b", &emb.manifest),
    ]);
    let (router, seen, slot_dir) = fake_router_with_gate(TcpListener::bind("127.0.0.1:0").unwrap(), loaded, gate);
    let mut catalog = catalog;
    q4_figures(&mut catalog);
    let mut cfg = FacadeConfig::new(catalog, Store::new(dir.join("own"), Some(dir.join("ollama"))), router);
    cfg.listen_port = 0;
    cfg.reaper_interval = Duration::from_millis(100);
    // Downloads off: a pinned model not on disk is unknown (world_pending covers downloads on).
    cfg.registry = String::new();
    cfg.cloud = host_gate(&dir);
    tweak(&mut cfg);
    *slot_dir.lock().unwrap() = cfg.slots.as_ref().map(|c| c.dir().to_path_buf());
    let facade = Facade::start(cfg).unwrap();
    World { port: facade.port(), seen, _facade: facade }
}

#[test]
fn version_and_tags() {
    let w = world(vec![]);
    let (status, body) = request(w.port, "GET", "/api/version", None);
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert!(v["version"].as_str().is_some());
    assert_eq!(v["engine"], format!("llama.cpp {}", earendel_engine::LLAMA_CPP_RELEASE));
    let (_, body) = request(w.port, "GET", "/api/tags", None);
    let tags: Value = serde_json::from_slice(&body).unwrap();
    let names: Vec<&str> = tags["models"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["qwen3.6:35b-coding", "qwen3.5:9b", "qwen3-embedding:4b"]);
    assert_eq!(tags["models"][0]["earendel_prompt_preflight"], true);
    assert_ne!(tags["models"][2]["earendel_prompt_preflight"], true, "embedding cannot preflight a chat");
    assert_eq!(tags["models"][0]["details"]["format"], "gguf");
    assert_eq!(tags["models"][0]["digest"].as_str().unwrap().len(), 64);
}

/// Audit 2026-11-29: `/api/tags` called every local model Q4_K_M (a constant), though the shipped
/// levels are Q8_0: the chat's model menu showed the wrong quantization. It is the one in the
/// model's tag or file, and empty when the tag names none.
#[test]
fn tags_report_each_models_own_quantization() {
    let w = world(vec![]);
    let (_, body) = request(w.port, "GET", "/api/tags", None);
    let tags: Value = serde_json::from_slice(&body).unwrap();
    let quant = |name: &str| tags["models"].as_array().unwrap().iter().find(|m| m["name"] == name).unwrap()["details"]["quantization_level"].clone();
    assert_eq!(quant("qwen3.6:35b-coding"), "Q4_K_M");
    assert_eq!(quant("qwen3-embedding:4b"), "", "the embedding's tag names no quantization");
}

/// Audit 2026-11-29: a streamed answer let go of its in-flight mark between sending the request and
/// streaming it (and took a new one inside the stream): with `keep_alive: 0` the model answering
/// was unloaded in that gap, before its first token, then once more at the end. The mark is held
/// across, so the model is unloaded once, when the answer has ended.
#[test]
fn a_streamed_answer_keeps_its_model_until_it_ends() {
    let w = world(vec!["qwen3.6-35b-coding"]);
    let before = w.seen.lock().unwrap().len();
    let (status, body) = request(
        w.port,
        "POST",
        "/api/chat",
        Some(json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": "hi"}], "keep_alive": 0})),
    );
    assert_eq!(status, 200);
    let text: String = lines(&body).iter().filter_map(|f| f["message"]["content"].as_str()).collect();
    assert_eq!(text, "Hello");
    let paths: Vec<String> = w.seen.lock().unwrap()[before..].iter().map(|(_, p, _)| p.clone()).collect();
    assert_eq!(paths.iter().filter(|p| *p == "/models/unload").count(), 1, "{paths:?}");
}

#[test]
fn streamed_chat_reaches_the_router_and_returns_ollama_frames() {
    let w = world(vec![]);
    let (status, body) = request(
        w.port,
        "POST",
        "/api/chat",
        Some(json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": "hi"}], "tools": [], "think": true,
                    "options": {"num_ctx": 65536, "num_predict": 100}, "keep_alive": -1})),
    );
    assert_eq!(status, 200);
    let frames = lines(&body);
    assert_eq!(frames[0]["message"]["thinking"], "think");
    let text: String = frames.iter().filter_map(|f| f["message"]["content"].as_str()).collect();
    assert_eq!(text, "Hello");
    let call = frames.iter().find(|f| f["message"].get("tool_calls").is_some()).unwrap();
    assert_eq!(call["message"]["tool_calls"][0]["function"]["arguments"], json!({"ok": true}));
    let done = frames.last().unwrap();
    assert_eq!(done["done"], true);
    assert_eq!(done["eval_count"].as_i64(), Some(4));
    let seen = w.seen.lock().unwrap();
    let (_, _, sent) = seen.iter().find(|(_, p, _)| p == "/v1/chat/completions").unwrap();
    assert_eq!(sent["model"], "qwen3.6-35b-coding", "the router id");
    assert_eq!(sent["max_tokens"].as_f64(), Some(100.0));
    assert_eq!(sent["top_k"].as_f64(), Some(20.0), "model params are the defaults");
    assert_eq!(sent["temperature"].as_f64(), Some(0.6));
}

/// Audit 2026-11-29: a stream that ends with no finish_reason and no [DONE] (the model's server died
/// or was unloaded mid-answer) was closed with `done: true, done_reason: "stop"`, so the chat showed
/// half a sentence as a finished answer and a job took a cut turn, or a write_file with cut
/// arguments, as the model's own. It ends with an error frame, and no half tool call is sent.
#[test]
fn a_stream_that_ends_early_is_an_error_not_a_finished_answer() {
    let w = world(vec![]);
    for (ask, partial) in [("fine anticipata", "Mezza frase"), ("chiamata tagliata", "Scrivo")] {
        let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": ask}], "tools": [{"type": "function", "function": {"name": "write_file"}}]})));
        assert_eq!(status, 200);
        let frames = lines(&body);
        let text: String = frames.iter().filter_map(|f| f["message"]["content"].as_str()).collect();
        assert_eq!(text, partial, "what arrived is still shown");
        assert!(frames.iter().all(|f| f["done"] != true), "{ask}: no closing frame: {frames:?}");
        assert!(frames.iter().all(|f| f["message"].get("tool_calls").is_none()), "{ask}: no half tool call: {frames:?}");
        let last = frames.last().unwrap();
        assert!(last["error"].as_str().is_some_and(|e| e.contains("ended the answer early")), "{ask}: {last}");
    }
}

/// Audit 2026-11-29 (the job's dead-engine detection): while llama-server writes a tool call it may
/// send nothing until the call is whole. The relay then sends an empty frame now and then, but only
/// while llama-server's slot says it is decoding; a slot that stopped decoding gets none, so a caller
/// that hears nothing for long knows the engine stopped working.
#[test]
fn a_silent_but_working_engine_sends_heartbeats_and_a_stopped_one_does_not() {
    let _one = SLOTS_SET.lock().unwrap_or_else(|e| e.into_inner());
    let w = world_with(vec![], |c| c.heartbeat = Duration::from_millis(300));
    let ask = |text: &str| {
        let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": text}], "tools": [{"type": "function", "function": {"name": "write_file"}}]})));
        assert_eq!(status, 200);
        lines(&body)
    };
    SLOT_GROWS.store(true, std::sync::atomic::Ordering::SeqCst);
    let working = ask("chiamata silenziosa");
    let beats = working.iter().filter(|f| f["done"] == false && f["message"]["content"] == "" && f["message"].get("tool_calls").is_none() && f.get("earendel_call").is_none()).count();
    assert!(beats >= 2, "heartbeats while the slot decodes: {working:?}");
    assert!(working.iter().any(|f| f["message"]["tool_calls"][0]["function"]["name"] == "write_file"), "{working:?}");
    SLOT_GROWS.store(false, std::sync::atomic::Ordering::SeqCst);
    let stopped = ask("motore fermo");
    let beats = stopped.iter().filter(|f| f["done"] == false && f["message"]["content"] == "" && f["message"].get("tool_calls").is_none() && f.get("earendel_call").is_none()).count();
    assert!(beats <= 1, "no heartbeat once the slot stops decoding (the first look only records it): {stopped:?}");
    SLOT_GROWS.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Review 2026-11-29: nobody has yet seen llama-server's router answer GET /slots?model= on a running
/// model. If it answers in another shape (no endpoint through the router, or slots without the fields
/// the relay reads), the relay cannot tell whether the engine works: its caller still gets the empty
/// frames, so the caller does not take the engine for stopped; the server's own silence keeps counting
/// (`a_stuck_server_whose_slots_cannot_be_read_is_stopped_at_its_silence_limit`).
#[test]
fn an_engine_whose_slots_cannot_be_read_still_sends_heartbeats_to_its_caller() {
    let _one = SLOTS_SET.lock().unwrap_or_else(|e| e.into_inner());
    let w = world_with(vec![], |c| c.heartbeat = Duration::from_millis(300));
    let ask = |text: &str| {
        let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": text}], "tools": [{"type": "function", "function": {"name": "write_file"}}]})));
        assert_eq!(status, 200);
        lines(&body)
    };
    let beats = |frames: &[Value]| frames.iter().filter(|f| f["done"] == false && f["message"]["content"] == "" && f["message"].get("tool_calls").is_none() && f.get("earendel_call").is_none()).count();
    for shape in [1u8, 2] {
        SLOT_SHAPE.store(shape, std::sync::atomic::Ordering::SeqCst);
        let frames = ask("chiamata silenziosa");
        SLOT_SHAPE.store(0, std::sync::atomic::Ordering::SeqCst);
        assert!(beats(&frames) >= 2, "shape {shape}: heartbeats while the slots cannot be read: {frames:?}");
        assert!(frames.iter().any(|f| f["message"]["tool_calls"][0]["function"]["name"] == "write_file"), "{frames:?}");
    }
}

/// Review 2026-11-29: the heartbeats of a server whose /slots could not be read (an HTTP error, another
/// shape) also started its silence again, so a stuck server that answers nothing and reports nothing was
/// never stopped. Only a decoded count that moves is work in progress: with unreadable slots the request
/// ends at its silence limit with the stall notice and no tool call; with slots that decode, the same
/// silent stretch, longer than the limit, still ends with the whole tool call. A stopped server is
/// unloaded, so the next request loads it again and is answered.
/// Live test 2026-11-30, item 9: a server whose /slots cannot be read but whose /health answers is alive
/// (`a_server_that_works_without_streaming_is_never_stopped_for_silence`); the stuck server here is one
/// whose /health does not answer either.
#[test]
fn a_stuck_server_whose_slots_cannot_be_read_is_stopped_at_its_silence_limit() {
    let _one = SLOTS_SET.lock().unwrap_or_else(|e| e.into_inner());
    let w = world_with(vec![], |c| {
        c.heartbeat = Duration::from_millis(200);
        c.silence_between = Duration::from_millis(400);
        c.load_timeout = Duration::from_millis(100);
    });
    let ask = |text: &str| {
        let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": text}], "tools": [{"type": "function", "function": {"name": "write_file"}}]})));
        assert_eq!(status, 200);
        lines(&body)
    };
    let called = |frames: &[Value]| frames.iter().any(|f| f["message"]["tool_calls"][0]["function"]["name"] == "write_file");
    for shape in [1u8, 2] {
        SLOT_SHAPE.store(shape, std::sync::atomic::Ordering::SeqCst);
        HEALTH_UP.store(false, std::sync::atomic::Ordering::SeqCst);
        let frames = ask("chiamata silenziosa");
        SLOT_SHAPE.store(0, std::sync::atomic::Ordering::SeqCst);
        HEALTH_UP.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(!called(&frames), "shape {shape}: stopped before the call arrived: {frames:?}");
        let text: String = frames.iter().filter_map(|f| f["message"]["content"].as_str()).collect();
        assert!(text.contains("server"), "shape {shape}: the stall notice: {frames:?}");
        // The stuck server is unloaded, so the next request loads it again and is answered.
        let unloads = w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.6-35b-coding").count();
        assert!(unloads >= 1, "shape {shape}: the stuck server was unloaded");
        let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": "hi"}]})));
        assert_eq!(status, 200);
        assert_eq!(lines(&body).iter().filter_map(|f| f["message"]["content"].as_str()).collect::<String>(), "Hello", "shape {shape}: the next request works");
    }
    SLOT_GROWS.store(true, std::sync::atomic::Ordering::SeqCst);
    let working = ask("chiamata silenziosa");
    assert!(called(&working), "a slot that decodes keeps the server alive past the limit: {working:?}");
}

/// Live test 2026-11-30, item 9: Inkling 2 Mini was writing (llama-server log: task 53178, 3,863 tokens
/// at 23 tokens/s) for a whole answer (`stream: false`, the chat command's answer) while nothing streamed;
/// the engine took it for silence, stopped it and unloaded the model («its llama-server sent nothing and
/// showed no work for its silence limit»). A server is stopped for silence only when it is dead: its
/// process gone, or /slots unreadable and /health not answering, or /slots showing nothing processing for
/// the whole limit. Reasoning or a long prompt batch with no counter moving, a slot restore or a busy
/// /slots are work, for streamed and whole answers alike.
/// 2026-12-09 (rc.14 walk): an Inkling answer reasoned past 4,980 tokens and nothing stopped it but an
/// engine restart. A caller that hangs up mid-answer (the chat's Stop drops its connection) must cut
/// llama-server's request at once, while the model is still producing pieces, so its slot is freed.
#[test]
fn a_caller_that_hangs_up_mid_answer_cuts_an_endless_generation() {
    let w = world(vec![]);
    let mut s = TcpStream::connect(("127.0.0.1", w.port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let b = json!({"model": "qwen3.6:35b-coding", "stream": true, "messages": [{"role": "user", "content": "senza fine"}]}).to_string();
    write!(s, "POST /api/chat HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}", b.len()).unwrap();
    // The answer streams: a few frames of reasoning arrive.
    let mut seen = Vec::new();
    let mut chunk = [0u8; 4096];
    while String::from_utf8_lossy(&seen).matches("ancora").count() < 3 {
        let n = s.read(&mut chunk).unwrap();
        assert!(n > 0, "the stream ended early: {}", String::from_utf8_lossy(&seen));
        seen.extend_from_slice(&chunk[..n]);
    }
    assert_eq!(ENDLESS_CUT.load(std::sync::atomic::Ordering::SeqCst), 0);
    drop(s);
    let hung_up = std::time::Instant::now();
    while ENDLESS_CUT.load(std::sync::atomic::Ordering::SeqCst) == 0 && hung_up.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(ENDLESS_CUT.load(std::sync::atomic::Ordering::SeqCst) > 0, "llama-server still generating {:?} after its caller hung up", hung_up.elapsed());
}

#[test]
fn a_server_that_works_without_streaming_is_never_stopped_for_silence() {
    let _one = SLOTS_SET.lock().unwrap_or_else(|e| e.into_inner());
    let w = world_with(vec![], |c| {
        c.heartbeat = Duration::from_millis(100);
        c.silence_between = Duration::from_millis(400);
        c.load_timeout = Duration::from_millis(100);
    });
    let ask = |stream: bool| {
        let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": stream, "messages": [{"role": "user", "content": "pensiero lungo"}]})));
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        lines(&body).iter().filter_map(|f| f["message"]["content"].as_str()).collect::<String>()
    };
    let unloads = || w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/models/unload").count();
    let set = |shape: u8, processing: bool, health: bool| {
        SLOT_SHAPE.store(shape, std::sync::atomic::Ordering::SeqCst);
        SLOT_PROCESSING.store(processing, std::sync::atomic::Ordering::SeqCst);
        HEALTH_UP.store(health, std::sync::atomic::Ordering::SeqCst);
    };
    SLOT_GROWS.store(false, std::sync::atomic::Ordering::SeqCst);
    // Alive: a processing slot whose counters do not move (reasoning, one long prompt batch), a busy or
    // unreadable /slots while /health answers (a slot restore, another shape, no endpoint).
    for (what, shape) in [("processing, counters still", 0u8), ("busy /slots", 3), ("no /slots endpoint", 1), ("unknown /slots shape", 2)] {
        set(shape, true, true);
        for stream in [false, true] {
            let before = unloads();
            let text = ask(stream);
            assert_eq!(text, "Fatto", "{what}, stream {stream}: answered whole");
            assert_eq!(unloads(), before, "{what}, stream {stream}: not unloaded");
        }
    }
    // Dead: the process gone, /slots unreadable and /health silent, or nothing processing all along.
    for (what, shape, processing, health) in [("process gone", 4u8, true, true), ("no /slots, no /health", 1, true, false), ("nothing processing", 0, false, true)] {
        set(shape, processing, health);
        for stream in [false, true] {
            let before = unloads();
            let text = ask(stream);
            assert!(text.contains("server") && !text.contains("Fatto"), "{what}, stream {stream}: stopped with the notice: {text}");
            assert!(unloads() > before, "{what}, stream {stream}: the dead server is unloaded");
        }
    }
    set(0, true, true);
    SLOT_GROWS.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// A whole (non-streamed) answer whose 200 carries no `choices` is an error, not an empty answer.
#[test]
fn a_whole_answer_with_no_choices_is_an_error() {
    let w = world(vec![]);
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "senza scelte"}]})));
    assert_eq!(status, 500, "{}", String::from_utf8_lossy(&body));
    assert!(String::from_utf8_lossy(&body).contains("no choices"));
}

/// The prewarm (`prewarm`): Open WebUI's request with the mark for the question reads the prompt
/// into the slot and writes nothing back; a question streams with llama-server's progress, which the
/// engine shows at `/earendel/reading` while it reads.
#[test]
fn a_prewarm_reads_the_prompt_and_answers_nothing() {
    let w = world(vec![]);
    let system = json!({"role": "system", "content": "Sei Arc.\n<context>cronaca del faro</context>"});
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": true, "think": false,
        "messages": [system, {"role": "user", "content": earendel_engine::prewarm::MARK}], "tools": [{"type": "function", "function": {"name": "search_web"}}]})));
    assert_eq!(status, 200);
    let text: String = lines(&body).iter().filter_map(|f| f["message"]["content"].as_str()).collect();
    assert_eq!(text, "", "nothing reaches the chat");
    assert_eq!(lines(&body).last().unwrap()["done"], true);
    let sent = w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b.clone()).collect::<Vec<_>>();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["n_predict"], 0);
    assert_eq!(sent[0]["cache_prompt"], true);
    assert_eq!(sent[0]["messages"][0]["content"], system["content"]);

    let (_, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "think": false,
        "messages": [system, {"role": "user", "content": "Chi accese il faro?"}]})));
    assert_eq!(lines(&body).iter().filter_map(|f| f["message"]["content"].as_str()).collect::<String>(), "Hello");
    let question = w.seen.lock().unwrap().iter().rev().find(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b.clone()).unwrap();
    assert_eq!(question["return_progress"], true);
    let (_, reading) = request(w.port, "GET", "/earendel/reading", None);
    assert_eq!(serde_json::from_slice::<Value>(&reading).unwrap(), json!({}), "nothing is being read any more");
    let (status, cancelled) = host_request(w.port, "POST", "/earendel/prewarm/cancel", Some(json!({})));
    assert_eq!((status, serde_json::from_slice::<Value>(&cancelled).unwrap()), (200, json!({"cancelled": false})));
}

#[test]
fn a_stalled_prewarm_releases_the_document_and_explains_the_silence() {
    let w = world_with(vec![], |c| c.silence_between = Duration::from_millis(250));
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({
        "model": "qwen3.6:35b-coding", "messages": [
            {"role": "system", "content": "stalled prewarm"},
            {"role": "user", "content": earendel_engine::prewarm::MARK}
        ]})));
    assert_eq!(status, 504, "{}", String::from_utf8_lossy(&body));
    let error = serde_json::from_slice::<Value>(&body).unwrap();
    assert!(error["error"].as_str().unwrap().contains("il server del modello non mandava più niente"), "{error}");
    let (repeated, _) = request(w.port, "POST", "/api/chat", Some(json!({
        "model": "qwen3.6:35b-coding", "messages": [
            {"role": "system", "content": "stalled prewarm, repeated count"},
            {"role": "user", "content": earendel_engine::prewarm::MARK}
        ]})));
    assert_eq!(repeated, 504, "repeating the same processed count is not progress");
    let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({
        "model": "qwen3.6:35b-coding", "messages": [
            {"role": "system", "content": "advancing prewarm"},
            {"role": "user", "content": earendel_engine::prewarm::MARK}
        ]})));
    assert_eq!(status, 200, "prompt processing lasted longer than the silence threshold but kept advancing");
    let (_, reading) = request(w.port, "GET", "/earendel/reading", None);
    assert_eq!(serde_json::from_slice::<Value>(&reading).unwrap(), json!({}));
}

/// Live final27z (04:48): attached, waited 75 s, asked. The prewarm waited «for the engine» the whole
/// time because the documents model was indexing the same file on the CPU, and the question then read
/// 28,819 tokens cold. Indexing is not work the prewarm must yield to: it reads at once, and the
/// question, sharing its start, finds the slot filled.
#[test]
fn a_prewarm_does_not_wait_for_the_documents_model_indexing() {
    let w = world(vec![]);
    let port = w.port;
    let indexing = std::thread::spawn(move || request(port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": "indicizzazione lenta"}))));
    std::thread::sleep(std::time::Duration::from_millis(300));
    let system = json!({"role": "system", "content": "Sei Arc.\n<context>cronaca del faro</context>"});
    let tools = json!([{"type": "function", "function": {"name": "search_web"}}]);
    let started = std::time::Instant::now();
    let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": true, "think": false,
        "messages": [system, {"role": "user", "content": earendel_engine::prewarm::MARK}], "tools": tools})));
    assert_eq!(status, 200);
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "the prewarm waited {:?} for the indexing", started.elapsed());
    let warm = w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/v1/chat/completions" && b["n_predict"] == 0).count();
    assert_eq!(warm, 1, "the prompt was read ahead");
    assert!(!indexing.is_finished(), "while the file was still being indexed");
    let (_, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "think": false, "tools": tools,
        "messages": [system, {"role": "user", "content": "Chi accese il faro?"}]})));
    assert_eq!(lines(&body).iter().filter_map(|f| f["message"]["content"].as_str()).collect::<String>(), "Hello");
    assert_eq!(indexing.join().unwrap().0, 200);
}

/// Review of 2026-11-29: Ollama shows a tool call only once it is whole, so the classifier could not tell
/// a long command being written from a model writing one in a loop. For the host's internal calls
/// (`options.earendel_internal`) the engine sends each piece of the call as it arrives (`earendel_call`,
/// in a frame with no text); the person's chat (Open WebUI) never gets them.
#[test]
fn an_internal_call_sees_its_tool_call_being_written() {
    let w = world(vec!["qwen3.6-35b-coding"]);
    let ask = |internal: bool| {
        let mut b = json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": "hi"}]});
        if internal {
            b["options"] = json!({"earendel_internal": true});
        }
        let (status, body) = request(w.port, "POST", "/api/chat", Some(b));
        assert_eq!(status, 200);
        lines(&body)
    };
    let frames = ask(true);
    let pieces: String = frames.iter().filter_map(|f| f["earendel_call"].as_str()).collect();
    assert_eq!(pieces, "finish{\"ok\": true}", "{frames:?}");
    let piece = frames.iter().find(|f| f.get("earendel_call").is_some()).unwrap();
    assert_eq!((&piece["message"]["content"], &piece["done"]), (&json!(""), &json!(false)));
    let call = frames.iter().find(|f| f["message"]["tool_calls"].is_array()).unwrap();
    assert_eq!(call["message"]["tool_calls"][0]["function"]["name"], "finish", "the whole call still comes once whole");
    assert!(ask(false).iter().all(|f| f.get("earendel_call").is_none()), "not for the person's chat");
}

#[test]
fn whole_chat_answer_and_alias_and_source_names() {
    let w = world(vec![]);
    let (status, _) = request(w.port, "POST", "/api/copy", Some(json!({"source": "qwen3.5:9b", "destination": "arc:light"})));
    assert_eq!(status, 200);
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "arc:light", "stream": false, "messages": [{"role": "user", "content": "2+2"}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["model"], "arc:light", "Ollama answers with the name asked for");
    assert_eq!(v["message"]["content"], "4");
    assert_eq!(v["message"]["thinking"], "add");
    assert_eq!(v["done"], true);
    let seen = w.seen.lock().unwrap();
    let (_, _, sent) = seen.iter().rev().find(|(_, p, _)| p == "/v1/chat/completions").unwrap();
    assert_eq!(sent["model"], "qwen3.5-9b");
    assert_eq!(sent["presence_penalty"].as_f64(), Some(1.5));
}

#[test]
fn unknown_model_is_ollamas_404() {
    // Pinned but absent: never listed (an images model until 2026-12-11; the rule is any pinned model's).
    let w = world_with(vec![], |cfg| cfg.catalog.entries.push(Entry::new("qwen3.8:27b", Role::Medium, "qwen3.8", "27b", &"cd".repeat(32))));
    let (_, body) = request(w.port, "GET", "/api/tags", None);
    assert!(!String::from_utf8_lossy(&body).contains("qwen3.8:27b"));
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "nope:1b", "messages": []})));
    assert_eq!(status, 404);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert!(v["error"].as_str().unwrap().contains("not found"));
    // Pinned but not on disk is not found either.
    let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.8:27b", "messages": []})));
    assert_eq!(status, 404);
}

#[test]
fn preload_unload_and_keep_alive() {
    let w = world(vec!["qwen3.5-9b"]);
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["done"], true);
    assert_eq!(v["done_reason"], "load");
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": 0})));
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["done_reason"], "unload");
    // A chat with keep_alive "1s" is unloaded by the reaper once it expires.
    request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "x"}], "keep_alive": "1s"})));
    std::thread::sleep(Duration::from_millis(2500));
    let seen = w.seen.lock().unwrap();
    let loads: Vec<&Value> = seen.iter().filter(|(_, p, _)| p == "/models/load").map(|(_, _, b)| b).collect();
    let unloads: Vec<&Value> = seen.iter().filter(|(_, p, _)| p == "/models/unload").map(|(_, _, b)| b).collect();
    assert_eq!(loads[0]["model"], "qwen3.6-35b-coding");
    assert!(unloads.len() >= 2, "{unloads:?}");
    assert!(unloads.iter().all(|u| u["model"] == "qwen3.5-9b"), "Heavy has keep_alive -1: {unloads:?}");
}

#[test]
fn ps_lists_loaded_models_and_show_declares_capabilities() {
    let w = world(vec!["qwen3.6-35b-coding"]);
    let (_, body) = request(w.port, "GET", "/api/ps", None);
    let ps: Value = serde_json::from_slice(&body).unwrap();
    let models = ps["models"].as_array().unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0]["name"], "qwen3.6:35b-coding");
    assert_eq!(models[0]["context_length"].as_i64(), Some(262144));
    assert!(models[0]["size_vram"].as_i64().is_some());
    // Audit 2026-11-29: the classifier reasons first only on a model measured to gain from it.
    assert_eq!(models[0]["router_thinks"], json!(false));
    let (_, body) = request(w.port, "POST", "/api/show", Some(json!({"model": "qwen3.6:35b-coding"})));
    let show: Value = serde_json::from_slice(&body).unwrap();
    let caps: Vec<&str> = show["capabilities"].as_array().unwrap().iter().map(|c| c.as_str().unwrap()).collect();
    for c in ["completion", "tools", "thinking", "vision"] {
        assert!(caps.contains(&c), "{caps:?}");
    }
    let (_, body) = request(w.port, "POST", "/api/show", Some(json!({"model": "qwen3-embedding:4b"})));
    let show: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(show["capabilities"], json!(["embedding"]));
}

/// A job sizes its view and its helpers from the window `/api/show` gives (earendel-job
/// `ollama::served_context`): it is the window the model is served at, the catalog entry's `ctx` as
/// `for_budget` fitted it (here 64K, a Mac with less memory), not the GGUF's trained 256K.
#[test]
fn show_gives_the_window_the_model_is_served_at() {
    let w = world_with(vec!["qwen3.6-35b-coding"], |cfg| {
        cfg.catalog.entries.iter_mut().find(|e| e.name == "qwen3.6:35b-coding").unwrap().ctx = 65_536;
    });
    let (_, body) = request(w.port, "POST", "/api/show", Some(json!({"model": "qwen3.6:35b-coding"})));
    let show: Value = serde_json::from_slice(&body).unwrap();
    let windows: Vec<i64> = show["model_info"].as_object().unwrap().iter().filter(|(k, _)| k.ends_with(".context_length")).filter_map(|(_, v)| v.as_i64()).collect();
    assert_eq!(windows, vec![65_536], "{show}");
    let (_, body) = request(w.port, "GET", "/api/ps", None);
    let ps: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(ps["models"][0]["context_length"].as_i64(), Some(65_536), "ps and show agree");
}

#[test]
fn embeddings_and_upstream_errors_and_pull_of_a_present_model() {
    let w = world(vec![]);
    let (status, body) = request(w.port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": "x"})));
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["embeddings"], json!([[0.5, 0.25]]));
    let (status, body) = request(w.port, "POST", "/api/pull", Some(json!({"model": "qwen3.5:9b-q4_K_M"})));
    assert_eq!(status, 200);
    let frames = lines(&body);
    assert_eq!(frames.last().unwrap()["status"], "success");
}

#[test]
fn openai_paths_pass_through_with_the_canonical_name() {
    let w = world(vec![]);
    let (status, _) = request(w.port, "POST", "/v1/chat/completions", Some(json!({"model": "qwen3.5:9b-q4_K_M", "stream": false, "messages": [{"role": "user", "content": "x"}]})));
    assert_eq!(status, 200);
    let seen = w.seen.lock().unwrap();
    let (_, _, sent) = seen.iter().rev().find(|(_, p, _)| p == "/v1/chat/completions").unwrap();
    assert_eq!(sent["model"], "qwen3.5-9b");
}

fn raw(port: u16, head: &str) -> u16 {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(head.as_bytes()).unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0)
}

#[test]
fn foreign_hosts_and_origins_are_refused_like_ollama() {
    let w = world(vec![]);
    // DNS rebinding: a page on evil.example resolved to 127.0.0.1.
    assert_eq!(raw(w.port, "GET /api/tags HTTP/1.1\r\nHost: evil.example:11434\r\nConnection: close\r\n\r\n"), 403);
    // A web page's request carries its Origin.
    assert_eq!(raw(w.port, "POST /api/copy HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}"), 403);
    // Earendel's own callers: loopback, Open WebUI in Docker, the app's pages on 47321.
    for host in ["127.0.0.1:11434", "localhost", "host.docker.internal:11434", "[::1]:11434"] {
        assert_eq!(raw(w.port, &format!("GET /api/version HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n")), 200, "{host}");
    }
    assert_eq!(raw(w.port, "GET /api/version HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1:47321\r\nConnection: close\r\n\r\n"), 200);
}

#[test]
fn absurd_keep_alive_and_huge_heads_do_not_break_the_service() {
    let w = world(vec![]);
    for ka in [json!(1e300), json!("99999999999999999h"), json!(f64::MAX)] {
        let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "x"}], "keep_alive": ka})));
        assert_eq!(status, 200);
    }
    // A head line with no end is cut off, not buffered forever.
    let mut s = TcpStream::connect(("127.0.0.1", w.port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let junk = vec![b'a'; 200 * 1024];
    let _ = s.write_all(b"GET /");
    let _ = s.write_all(&junk);
    let mut out = vec![];
    let _ = s.read_to_end(&mut out);
    // Still serving afterwards.
    let (status, _) = request(w.port, "GET", "/api/version", None);
    assert_eq!(status, 200);
}

#[test]
fn default_keep_alive_can_be_forever() {
    // model-engine.json "keep_alive": "-1" keeps every model a request leaves unset, as
    // OLLAMA_KEEP_ALIVE=-1 does; a short default still unloads.
    let chat = json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "x"}]});
    let unloads = |w: &World| w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/models/unload").count();
    let forever = world_with(vec!["qwen3.5-9b"], |c| c.keep_alive_default = None);
    request(forever.port, "POST", "/api/chat", Some(chat.clone()));
    let short = world_with(vec!["qwen3.5-9b"], |c| c.keep_alive_default = Some(Duration::from_millis(200)));
    request(short.port, "POST", "/api/chat", Some(chat));
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(unloads(&forever), 0);
    assert!(unloads(&short) >= 1);
}

#[test]
fn a_model_that_does_not_fit_beside_the_residents_is_refused_and_they_stay() {
    // Light (11.09 GB) and Heavy (25.35 GB, one slot) are the plan's residents in 39 GB; documents on
    // the GPU (3.77 GB) do not fit beside them. Before the memory plan Light made room and came back
    // later; now neither resident goes: the documents model waits and says why (503, in Italian).
    let w = world_with(vec![], |c| {
        c.memory_budget_gb = Some(39.0);
        on_gpu(c);
    });
    let count = |path: &str, model: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == path && b["model"] == model).count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "x"}]})));
    assert_eq!(count("/models/unload", "qwen3.5-9b"), 0, "both fit: 36.4 GB of 39");
    let (status, body) = request(w.port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": "x", "keep_alive": "1s"})));
    assert_eq!(status, 503);
    assert!(String::from_utf8_lossy(&body).contains("Il modello Documenti non entra adesso in memoria"), "{}", String::from_utf8_lossy(&body));
    assert_eq!(count("/models/unload", "qwen3.5-9b"), 0, "Light stays");
    assert_eq!(count("/models/unload", "qwen3.6-35b-coding"), 0, "Heavy stays");
    assert!(!w.seen.lock().unwrap().iter().any(|(_, p, _)| p == "/v1/embeddings"), "the documents model is not loaded");
}

#[test]
fn without_a_budget_nothing_is_unloaded_to_make_room() {
    let w = world(vec![]);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    request(w.port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": "x"})));
    assert_eq!(w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/models/unload").count(), 0);
}

#[test]
fn requests_wait_for_a_router_that_is_still_starting() {
    // The facade answers /api/version before llama-server listens; setup's first preload must
    // wait for the router, not fail with "Connection refused" (kind-pike, 2026-10-29 23:17).
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let late = probe.local_addr().unwrap().port();
    drop(probe);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        let (_, _seen, _) = fake_router_on(TcpListener::bind(("127.0.0.1", late)).unwrap(), vec!["qwen3.5-9b"]);
        std::thread::sleep(Duration::from_secs(30));
    });
    let w = world_with(vec![], |c| {
        c.router_port = late;
        c.router_wait = Duration::from_secs(10);
    });
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    // Nothing listening for longer than router_wait is still an error, not a hang.
    let gone = world_with(vec![], |c| {
        c.router_port = closed_port();
        c.router_wait = Duration::from_millis(300);
    });
    let (status, _) = request(gone.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    assert_ne!(status, 200);
}

fn closed_port() -> u16 {
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    probe.local_addr().unwrap().port()
}

/// Since 2026-12-11 (founder) the chat model reads the picture itself with its own projector (mmproj), loaded
/// with it: the image goes to llama-server as an OpenAI image_url part of the user message, to that model.
/// (Until then this was the images model qwen3-vl:8b, the only one that loaded a projector.)
#[test]
fn an_attached_image_reaches_the_chat_model_with_its_own_projector() {
    let dir = scratch("facade-vision");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let heavy = ollama.model_v2("qwen3.6", "35b-coding", b"H", Some(b"HP"), json!({}));
    let catalog = Catalog::new(vec![Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-coding", &heavy.manifest)]);
    let store = Store::new(dir.join("own"), Some(dir.join("ollama")));
    let resolved = store.resolve(&catalog.entries[0]).unwrap();
    assert_eq!(resolved.projector.as_deref(), heavy.projector_path.as_deref(), "the preset gets mmproj");
    let (router, seen, _) = fake_router(vec!["qwen3.6-35b-coding"]);
    let mut cfg = FacadeConfig::new(catalog, store, router);
    cfg.listen_port = 0;
    let facade = Facade::start(cfg).unwrap();
    let png = "iVBORw0KGgo=";
    let (status, body) = request(facade.port(), "POST", "/api/chat",
        Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "cosa vedi?", "images": [png]}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let seen = seen.lock().unwrap();
    let chat = seen.iter().find(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b.clone()).unwrap();
    assert_eq!(chat["model"], "qwen3.6-35b-coding");
    let parts = chat["messages"][0]["content"].as_array().unwrap();
    assert!(parts.iter().any(|p| p["image_url"]["url"] == format!("data:image/png;base64,{png}")), "{parts:?}");
    assert!(!seen.iter().any(|(_, p, b)| p == "/models/load" && b["model"] != "qwen3.6-35b-coding"), "no other model loads for the picture");
    drop(seen);
    // /api/tags says which models read pictures, for the host (a job's view_image, a chat's photo).
    let tags: Value = serde_json::from_slice(&request(facade.port(), "GET", "/api/tags", None).1).unwrap();
    assert_eq!(tags["models"][0]["earendel_vision"], true, "{tags}");
}

/// An install from before 2026-12-11: Light loaded without its projector (not yet downloaded). Once the projector
/// is on disk, the next picture finds the loaded instance blind: it is loaded again (with the projector the preset
/// now names) before the picture reaches it, never sent to an instance that would answer HTTP 500.
#[test]
fn a_model_loaded_before_its_projector_arrived_is_loaded_again_for_a_picture() {
    use earendel_engine::catalog::HfFile;
    let dir = scratch("facade-blind");
    let own = dir.join("own");
    let mut light = Catalog::pinned().find("qwen3.5:9b").unwrap().clone();
    let small = |f: &HfFile, hex: &str| HfFile::new(&f.repo, &f.revision, &f.file, 4, &hex.repeat(32));
    let (model, head, projector) = (small(light.hf.as_ref().unwrap(), "aa"), small(light.draft.as_ref().unwrap(), "bb"), small(light.mmproj.as_ref().unwrap(), "cc"));
    let put = |f: &HfFile| {
        let at = f.path(&own);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, b"GGUF").unwrap();
        std::fs::write(at.with_extension("gguf.sha256"), &f.sha256).unwrap();
    };
    put(&model);
    put(&head);
    (light.hf, light.draft, light.mmproj) = (Some(model), Some(head), Some(projector.clone()));
    let id = light.router_id();
    let (router, seen, _) = fake_router(vec!["qwen3.5-9b"]);
    let mut cfg = FacadeConfig::new(Catalog::new(vec![light]), Store::new(own.clone(), None), router);
    cfg.listen_port = 0;
    cfg.registry = String::new();
    let facade = Facade::start(cfg).unwrap();
    let ask = |content: Value| request(facade.port(), "POST", "/api/chat", Some(json!({"model": "qwen3.5:9b", "stream": false, "messages": [content]})));
    assert_eq!(ask(json!({"role": "user", "content": "ciao"})).0, 200);
    put(&projector);
    let before = seen.lock().unwrap().len();
    let (status, body) = ask(json!({"role": "user", "content": "cosa vedi?", "images": ["iVBORw0KGgo="]}));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let after: Vec<String> = seen.lock().unwrap()[before..].iter().filter(|(_, _, b)| b["model"] == id.as_str()).map(|(_, p, _)| p.clone()).collect();
    let at = |p: &str| after.iter().position(|x| x == p).unwrap_or_else(|| panic!("no {p}: {after:?}"));
    assert!(at("/models/unload") < at("/v1/chat/completions"), "{after:?}");
    // Loaded with its projector now: the next picture goes straight to it.
    let before = seen.lock().unwrap().len();
    assert_eq!(ask(json!({"role": "user", "content": "e questa?", "images": ["iVBORw0KGgo="]})).0, 200);
    assert!(!seen.lock().unwrap()[before..].iter().any(|(_, p, _)| p == "/models/unload"));
}

/// An install from before 2026-12-11 (rc.18): a level's weights on disk, its picture projector not yet. The level
/// stays usable and listed as a model (never «pending»), and the bar shows the projector's own download, not
/// «downloaded 100 %» while it arrives.
#[test]
fn a_level_whose_projector_downloads_stays_usable_and_shows_that_download() {
    use earendel_engine::catalog::HfFile;
    let dir = scratch("facade-upgrade");
    let own = dir.join("own");
    let mut light = Catalog::pinned().find("qwen3.5:9b").unwrap().clone();
    let small = |f: &HfFile, hex: &str, size: u64| HfFile::new(&f.repo, &f.revision, &f.file, size, &hex.repeat(32));
    let (model, head, projector) = (small(light.hf.as_ref().unwrap(), "aa", 4), small(light.draft.as_ref().unwrap(), "bb", 4), small(light.mmproj.as_ref().unwrap(), "cc", 1000));
    for f in [&model, &head] {
        let at = f.path(&own);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, b"GGUF").unwrap();
        std::fs::write(at.with_extension("gguf.sha256"), &f.sha256).unwrap();
    }
    (light.hf, light.draft, light.mmproj) = (Some(model), Some(head), Some(projector));
    let (router, _seen, _) = fake_router(vec![]);
    let mut cfg = FacadeConfig::new(Catalog::new(vec![light]), Store::new(own, None), router);
    cfg.listen_port = 0;
    cfg.registry = "http://127.0.0.1:1".into();
    let downloads = cfg.downloads.clone();
    downloads.set_state("qwen3.5:9b", earendel_engine::downloads::State::Downloading);
    downloads.on_event_at("qwen3.5:9b", &json!({"digest": "sha256:cc", "total": 1000, "completed": 250}), std::time::Instant::now());
    let facade = Facade::start(cfg).unwrap();
    let tags: Value = serde_json::from_slice(&request(facade.port(), "GET", "/api/tags", None).1).unwrap();
    assert_eq!(tags["models"][0]["details"]["format"], "gguf", "{tags}");
    assert!(tags["models"][0]["earendel_vision"].is_null(), "no picture yet: {tags}");
    let v: Value = serde_json::from_slice(&request(facade.port(), "GET", "/earendel/downloads", None).1).unwrap();
    let row = &v["models"][0];
    assert_eq!(row["usable"], true, "{row}");
    assert_eq!((row["state"].as_str(), row["done_bytes"].as_u64(), row["total_bytes"].as_u64()), (Some("downloading"), Some(250), Some(1000)), "{row}");
}

/// A picture sent to a model with no projector is answered by the engine in one sentence, never with
/// llama-server's 500 («image input is not supported»), and no model loads for it.
#[test]
fn a_picture_for_a_model_without_a_projector_gets_a_sentence_not_an_error() {
    let dir = scratch("facade-no-projector");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let heavy = ollama.model_v2("qwen3.6", "35b-coding", b"H", None, json!({}));
    let catalog = Catalog::new(vec![Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-coding", &heavy.manifest)]);
    let (router, seen, _) = fake_router(vec![]);
    let mut cfg = FacadeConfig::new(catalog, Store::new(dir.join("own"), Some(dir.join("ollama"))), router);
    cfg.listen_port = 0;
    cfg.registry = String::new();
    let facade = Facade::start(cfg).unwrap();
    let (status, body) = request(facade.port(), "POST", "/api/chat",
        Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "cosa vedi?", "images": ["iVBORw0KGgo="]}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let v: Value = serde_json::from_slice(&body).unwrap();
    let text = v["message"]["content"].as_str().unwrap();
    assert!(text.contains("non legge le immagini"), "{text}");
    let tags: Value = serde_json::from_slice(&request(facade.port(), "GET", "/api/tags", None).1).unwrap();
    assert!(tags["models"][0]["earendel_vision"].is_null(), "{tags}");
    let seen = seen.lock().unwrap();
    assert!(!seen.iter().any(|(_, p, _)| p == "/v1/chat/completions" || p == "/models/load"), "{seen:?}");
    // Words alone still reach the model.
    drop(seen);
    let (status, _) = request(facade.port(), "POST", "/api/chat",
        Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert_eq!(status, 200);
}

/// A chat with a long document: its slot is saved only when needed (2026-11-01: after every answer
/// it wrote 2.9 GB of Heavy each time): before another chat takes the slot, before an unload and
/// after an idle while; restored when the model served another chat in between, and after a restart.
#[test]
fn a_chats_slot_is_saved_only_when_another_chat_takes_it_an_unload_or_an_idle_while() {
    use earendel_engine::slots::{prefix_key, SlotCache};
    let dir = scratch("slots");
    let with_slots = |cfg: &mut FacadeConfig| cfg.slots = Some(Arc::new(SlotCache::new(dir.clone(), 1 << 30, 0)));
    let chat = |w: &World, doc: &str, turns: &[&str]| {
        let mut messages = vec![json!({"role": "system", "content": format!("Arc.\n<context>{doc}</context>")})];
        for (i, q) in turns.iter().enumerate() {
            messages.push(json!({"role": "user", "content": q}));
            if i + 1 < turns.len() {
                messages.push(json!({"role": "assistant", "content": "risposta", "thinking": "ragionamento"}));
            }
        }
        let before = w.seen.lock().unwrap().len();
        let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "messages": messages, "think": true})));
        assert_eq!(status, 200);
        // The template probe (`/apply-template`, once per load) reads nothing into a slot.
        w.seen.lock().unwrap()[before..].iter().filter(|(_, p, _)| p != "/apply-template").map(|(_, p, b)| (p.clone(), b["filename"].as_str().unwrap_or("").to_string())).collect::<Vec<_>>()
    };
    let file_of = |doc: &str, first: &str| {
        let request = json!({"messages": [{"role": "system", "content": format!("Arc.\n<context>{doc}</context>")}, {"role": "user", "content": first}]});
        SlotCache::file_name("qwen3.6-35b-coding", &prefix_key("qwen3.6-35b-coding", &request).unwrap())
    };
    let (a, b) = (file_of("registro", "Chi amministra?"), file_of("contratto", "Quanto dura?"));
    assert_ne!(a, b);
    let save = |f: &str| ("/slots/0?action=save&model=qwen3.6-35b-coding".to_string(), f.to_string());
    let restore = |f: &str| ("/slots/0?action=restore&model=qwen3.6-35b-coding".to_string(), f.to_string());
    let completion = ("/v1/chat/completions".to_string(), String::new());

    let w = world_with(vec!["qwen3.6-35b-coding"], with_slots);
    // First question and the same chat again: nothing restored, nothing written.
    assert_eq!(chat(&w, "registro", &["Chi amministra?"]), vec![completion.clone()]);
    assert_eq!(chat(&w, "registro", &["Chi amministra?", "E il tetto?"]), vec![completion.clone()]);
    assert!(!dir.join(&a).exists());
    // Another chat takes the slot: the first is saved just before; back to it: the second is saved
    // and the first restored before its question.
    assert_eq!(chat(&w, "contratto", &["Quanto dura?"]), vec![save(&a), completion.clone()]);
    assert_eq!(chat(&w, "registro", &["Chi amministra?", "E il tetto?", "Quanto costava?"]), vec![save(&b), restore(&a), completion.clone()]);
    // An unload saves the chat the slot holds, unless its file on disk already has nearly all of it:
    // just restored, a few tokens more are cheaper to reread than the slot to write again.
    let before = w.seen.lock().unwrap().len();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": 0})));
    // The looks at `/models` after the unload wait for the model's server to exit (bug060 A3): no slot moves.
    let paths: Vec<String> = w.seen.lock().unwrap()[before..].iter().map(|(_, p, _)| p.clone()).filter(|p| p != "/models").collect();
    assert_eq!(paths, vec!["/models/unload".to_string()]);
    drop(w);

    // A new engine (restart): the saved slot is restored before the chat's next question.
    let w = world_with(vec!["qwen3.6-35b-coding"], with_slots);
    assert_eq!(chat(&w, "registro", &["Chi amministra?", "E il tetto?"]), vec![restore(&a), completion]);
}

/// rc.3 (6a, 2026-12-05): with Qwen4-35B-A3B loaded, llama-server.log showed «Unexpected reasoning effort
/// none»: the slot cache's template probe tried «none» for «off» whatever the model, and Qwen4's template
/// takes only off, low, high, xhigh. The engine tells the cache what the file's family reads for «off»
/// (Qwen4: `enable_thinking` false), so no probe of a Qwen4 file carries «none».
#[test]
fn the_template_probe_of_a_qwen4_file_never_sends_none() {
    use earendel_engine::slots::SlotCache;
    let dir = scratch("slots-qwen4");
    let qwen4 = gguf_with(&[("general.architecture", "qwen4exp"), ("general.name", "Qwen4-35B-A3B")]);
    let w = world_with_heavy_file(&qwen4, vec!["qwen3.6-35b-coding"], |cfg| cfg.slots = Some(Arc::new(SlotCache::new(dir.clone(), 1 << 30, 0))), None);
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "think": "high",
        "messages": [{"role": "system", "content": "Arc."}, {"role": "user", "content": "Chi amministra?"}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let probes: Vec<Value> = w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/apply-template").map(|(_, _, b)| b["chat_template_kwargs"].clone()).collect();
    assert!(probes.iter().any(|k| k["enable_thinking"] == json!(false)), "the template was probed with reasoning off: {probes:?}");
    assert!(probes.iter().all(|k| k["reasoning_effort"] != json!("none")), "no probe sends «none» to Qwen4: {probes:?}");
}

/// A chat left idle is saved once by the reaper, so an engine restart finds it.
#[test]
fn an_idle_chat_is_saved_once() {
    use earendel_engine::slots::SlotCache;
    let dir = scratch("slots-idle");
    let w = world_with(vec!["qwen3.6-35b-coding"], |cfg| {
        cfg.slots = Some(Arc::new(SlotCache::new(dir.clone(), 1 << 30, 0).with_idle(Duration::from_millis(300))));
    });
    let messages = json!([{"role": "system", "content": "Arc.\n<context>registro</context>"}, {"role": "user", "content": "Chi amministra?"}]);
    request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "messages": messages, "stream": false})));
    let saves = || w.seen.lock().unwrap().iter().filter(|(_, p, _)| p.contains("action=save")).count();
    assert_eq!(saves(), 0, "not right after the answer");
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(saves(), 1, "saved once after the idle time");
}

/// Light on disk; Heavy and the embedding model still to download (downloads on, the
/// background thread off so nothing reaches the network).
fn world_pending() -> (u16, Seen, Facade, std::sync::Arc<earendel_engine::downloads::Downloads>) {
    let dir = scratch("facade-pending");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let light = ollama.model_v2("qwen3.5", "9b", b"L", Some(b"LP"), json!({}));
    let catalog = Catalog::new(vec![
        Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b-coding-mtp-q4_K_M", &"ab".repeat(32)),
        Entry::new("qwen3.5:9b", Role::Light, "qwen3.5", "9b-q4_K_M", &light.manifest),
        Entry::new("qwen3-embedding:4b", Role::Embedding, "qwen3-embedding", "4b", &"ef".repeat(32)),
    ]);
    let (router, seen, _) = fake_router(vec!["qwen3.5-9b"]);
    let mut cfg = FacadeConfig::new(catalog, Store::new(dir.join("own"), Some(dir.join("ollama"))), router);
    cfg.listen_port = 0;
    cfg.registry = "http://127.0.0.1:1".into();
    let downloads = cfg.downloads.clone();
    downloads.set_state("qwen3.6:35b-coding", earendel_engine::downloads::State::Downloading);
    downloads.on_event_at("qwen3.6:35b-coding", &json!({"digest": "sha256:a", "total": 1000, "completed": 450}), std::time::Instant::now());
    let facade = Facade::start(cfg).unwrap();
    (facade.port(), seen, facade, downloads)
}

#[test]
fn models_still_downloading_are_listed_as_pending() {
    let (port, _seen, _f, _d) = world_pending();
    let (_, body) = request(port, "GET", "/api/tags", None);
    let tags: Value = serde_json::from_slice(&body).unwrap();
    let by_name = |n: &str| tags["models"].as_array().unwrap().iter().find(|m| m["name"] == n).cloned();
    assert_eq!(by_name("qwen3.5:9b").unwrap()["details"]["format"], "gguf");
    // Listed so the chat accepts Heavy now; "pending" so setup still downloads it.
    assert_eq!(by_name("qwen3.6:35b-coding").unwrap()["details"]["format"], "pending");
    assert_eq!(by_name("qwen3-embedding:4b").unwrap()["details"]["format"], "pending");
}

#[test]
fn a_chat_for_heavy_while_it_downloads_is_answered_by_light_with_a_note() {
    let (port, seen, _f, _d) = world_pending();
    let (status, body) = request(port, "POST", "/api/chat",
        Some(json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": "ciao"}], "keep_alive": -1})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let frames = lines(&body);
    // The answer names the model that gives it (the trottola, 2026-11-24): Light here.
    assert_eq!(frames[0]["model"], "qwen3.5:9b");
    let first = frames[0]["message"]["content"].as_str().unwrap();
    assert!(first.contains("Arc Heavy si sta ancora scaricando (45 %") && first.contains("rispondo con Arc Light"), "{first}");
    let text: String = frames.iter().filter_map(|f| f["message"]["content"].as_str()).collect();
    assert!(text.ends_with("Hello"), "{text}");
    let routed: Vec<Value> = seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b["model"].clone()).collect();
    assert_eq!(routed, vec![json!("qwen3.5-9b")]);
    // Not streamed: the note opens the content. With a JSON format: no note, the answer must parse.
    let (_, body) = request(port, "POST", "/api/chat",
        Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert!(v["message"]["content"].as_str().unwrap().starts_with("_Arc Heavy si sta ancora scaricando"), "{v}");
    let (_, body) = request(port, "POST", "/api/chat",
        Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "format": "json", "messages": [{"role": "user", "content": "ciao"}]})));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert!(!v["message"]["content"].as_str().unwrap().contains("scaricando"), "{v}");
}

#[test]
fn preloading_heavy_while_it_downloads_keeps_light_ready() {
    let (port, seen, _f, _d) = world_pending();
    let (status, _) = request(port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(status, 200);
    let loads: Vec<Value> = seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/models/load").map(|(_, _, b)| b["model"].clone()).collect();
    assert!(loads.iter().all(|m| m == "qwen3.5-9b"), "{loads:?}");
}

#[test]
fn a_picture_for_a_downloading_model_is_read_by_the_one_that_answers_and_documents_say_they_wait() {
    // Since 2026-12-11 no model is only for pictures: the model answering in Heavy's place reads it itself.
    let (port, seen, _f, _d) = world_pending();
    let (status, body) = request(port, "POST", "/api/chat",
        Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "cosa vedi?", "images": ["iVBORw0KGgo="]}]})));
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert!(v["message"]["content"].as_str().unwrap().starts_with("_Arc Heavy si sta ancora scaricando"), "{v}");
    let seen_now = seen.lock().unwrap().clone();
    let chat = seen_now.iter().find(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b.clone()).unwrap();
    assert_eq!(chat["model"], "qwen3.5-9b");
    assert!(chat["messages"][0]["content"].as_array().unwrap().iter().any(|p| p["image_url"]["url"].as_str().is_some_and(|u| u.starts_with("data:image/png"))), "{chat}");
    let (status, body) = request(port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": ["x"]})));
    assert_eq!(status, 503);
    assert!(String::from_utf8_lossy(&body).contains("Documenti"), "{}", String::from_utf8_lossy(&body));
}

#[test]
fn download_status_lists_every_model_for_the_bar() {
    let (port, _seen, _f, _d) = world_pending();
    let (status, body) = request(port, "GET", "/earendel/downloads", None);
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    let m = |n: &str| v["models"].as_array().unwrap().iter().find(|x| x["name"] == n).cloned().unwrap();
    assert_eq!(v["downloads_on"], true);
    assert_eq!(v["active"], "qwen3.6:35b-coding");
    assert_eq!(m("qwen3.6:35b-coding")["state"], "downloading");
    assert_eq!(m("qwen3.6:35b-coding")["usable"], false);
    assert_eq!(m("qwen3.6:35b-coding")["done_bytes"], 450);
    assert_eq!(m("qwen3.5:9b")["state"], "loaded");
    assert_eq!(m("qwen3.5:9b")["usable"], true);
    assert_eq!(m("qwen3-embedding:4b")["state"], "queued");
    assert_eq!(m("qwen3-embedding:4b")["label"], "Documenti");
    assert_eq!(m("qwen3.6:35b-coding")["title"], "Qwen3.6 35B-A3B coding", "Impostazioni › Arc's card names the model");
    // Impostazioni › Modelli di Arc: the model itself beside its download.
    let light = m("qwen3.5:9b");
    assert_eq!((light["quant"].clone(), light["ctx"].clone(), light["slots"].clone()), (json!("Q4_K_M"), json!(262_144), json!(1)), "{light}");
    assert!(light["path"].as_str().is_some_and(|p| !p.is_empty()) && light["size_bytes"].as_u64().is_some(), "{light}");
    assert_eq!(light["model"], json!("qwen3.5:9b"), "Arc's own model keeps its name: {light}");
    let heavy = m("qwen3.6:35b-coding");
    assert_eq!((heavy["path"].clone(), heavy["size_bytes"].clone(), heavy["quant"].clone()), (Value::Null, Value::Null, json!("Q4_K_M")), "not on disk yet");
    assert_eq!(earendel_engine::facade::quantization("9b"), "");
    // A Hugging Face level's tag is its file name.
    assert_eq!(earendel_engine::facade::quantization("Qwen3.5-4B-Q8_0.gguf"), "Q8_0");
    assert_eq!(earendel_engine::facade::quantization("gemma-4-26B-A4B-it-Q8_0.gguf"), "Q8_0");
    // 2026-12-03: an i-quant file (Inkling 2 Mini's Q4 test option) read as no quantisation at all.
    assert_eq!(earendel_engine::facade::quantization("Inkling-2-Mini-IQ4_NL.gguf"), "IQ4_NL");
    assert_eq!(earendel_engine::facade::quantization("Qwen3.8-27B-UD-IQ4_XS.gguf"), "IQ4_XS");
    assert_eq!(earendel_engine::facade::quantization("Qwen3.8-27B-UD-Q4_K_M.gguf"), "Q4_K_M");
    assert_eq!(earendel_engine::facade::quantization("model-Inkling"), "");
    // A split GGUF's parts name the quantisation before `-00001-of-00003` (Qwen4 35B-A3B, 2026-12-05: «» in Settings).
    assert_eq!(earendel_engine::facade::quantization("Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf"), "Q8_0");
    assert_eq!(earendel_engine::facade::quantization("Qwen4-35B-A3B-Q8_0-00001-of-00003"), "Q8_0");
}

/// A model larger than this Mac's budget is not in the background's order (a 32 GB Mac: Heavy and
/// Medium): its row says «skipped», not «queued», which would keep the downloads bar up for good.
#[test]
fn a_model_too_large_for_this_mac_is_skipped_not_queued() {
    let dir = scratch("facade-skipped");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let light = ollama.model_v2("qwen3.5", "9b", b"L", Some(b"LP"), json!({}));
    let catalog = Catalog::new(vec![
        Entry::new("qwen3.5:9b", Role::Light, "qwen3.5", "9b-q4_K_M", &light.manifest),
        Entry::new("qwen3.8:27b", Role::Medium, "qwen3.8", "27b", &"cd".repeat(32)),
    ]);
    let (router, _seen, _) = fake_router(vec!["qwen3.5-9b"]);
    let mut cfg = FacadeConfig::new(catalog, Store::new(dir.join("own"), Some(dir.join("ollama"))), router);
    cfg.listen_port = 0;
    cfg.registry = "http://127.0.0.1:1".into();
    cfg.background = vec!["qwen3.5:9b".into()];
    let facade = Facade::start(cfg).unwrap();
    let (_, body) = request(facade.port(), "GET", "/earendel/downloads", None);
    let v: Value = serde_json::from_slice(&body).unwrap();
    let medium = v["models"].as_array().unwrap().iter().find(|x| x["name"] == "qwen3.8:27b").cloned().unwrap();
    assert_eq!((medium["state"].clone(), medium["usable"].clone()), (json!("skipped"), json!(false)), "{medium}");
}

/// A registry on loopback that records the paths asked and answers 404: proof that a download
/// started, without any byte of a model.
fn recording_registry() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let asked: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            let _ = reader.read_line(&mut first);
            if let Some(path) = first.split_whitespace().nth(1) {
                log.lock().unwrap().push(path.to_string());
            }
            let mut stream = stream;
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    });
    (url, asked)
}

/// A 64 GB Mac (budget 45.0 GB): the engine works on Medium, Heavy (42.1 GB) fits the budget alone
/// but is not the working level, so it is not in the background's order (plan::download_order). Light
/// on disk; nothing else.
fn world_heavy_on_request() -> (Facade, Seen, Arc<Mutex<Vec<String>>>) {
    world_heavy_on_request_retrying(Duration::from_secs(60))
}

fn world_heavy_on_request_retrying(retry_after: Duration) -> (Facade, Seen, Arc<Mutex<Vec<String>>>) {
    let dir = scratch("facade-on-request");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let light = ollama.model_v2("qwen3.5", "9b", b"L", Some(b"LP"), json!({}));
    let catalog = Catalog::new(vec![
        Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b-mtp-q8_0", &"ab".repeat(32)),
        Entry::new("qwen3.5:9b", Role::Light, "qwen3.5", "9b-q4_K_M", &light.manifest),
    ]);
    let (router, seen, _) = fake_router(vec!["qwen3.5-9b"]);
    let (registry, asked) = recording_registry();
    let mut cfg = FacadeConfig::new(catalog, Store::new(dir.join("own"), Some(dir.join("ollama"))), router);
    cfg.listen_port = 0;
    cfg.registry = registry;
    cfg.memory_budget_gb = Some(45.0);
    cfg.background = vec!["qwen3.5:9b".into()];
    cfg.retry_after = retry_after;
    cfg.cloud = Some(Arc::new(earendel_engine::cloud::Cloud::new(&dir.join("cloud"), Box::new(earendel_engine::cloud::keys::MemoryKeys::default()), "admin-0123456789abcdef".into())));
    (Facade::start(cfg).unwrap(), seen, asked)
}

fn heavy_row(port: u16) -> Value {
    let (_, body) = request(port, "GET", "/earendel/downloads", None);
    let v: Value = serde_json::from_slice(&body).unwrap();
    v["models"].as_array().unwrap().iter().find(|x| x["name"] == "qwen3.6:35b-coding").cloned().unwrap()
}

fn heavy_asked(asked: &Arc<Mutex<Vec<String>>>) -> bool {
    heavy_asked_times(asked, 1)
}

fn heavy_asked_times(asked: &Arc<Mutex<Vec<String>>>, times: usize) -> bool {
    let t = std::time::Instant::now();
    while t.elapsed() < Duration::from_secs(5) {
        if asked.lock().unwrap().iter().filter(|p| p.contains("/qwen3.6/manifests/")).count() >= times {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// 2026-11-28: a 64 GB Mac's first start downloaded Heavy's 42 GB. Now it waits for the person: its
/// row says «on_request» (not «skipped», which means «too large for this Mac, never»), and nothing is
/// fetched until it is chosen.
#[test]
fn heavy_that_is_not_the_working_level_waits_for_the_person() {
    let (f, _seen, asked) = world_heavy_on_request();
    let heavy = heavy_row(f.port());
    assert_eq!((heavy["state"].clone(), heavy["usable"].clone()), (json!("on_request"), json!(false)), "{heavy}");
    std::thread::sleep(Duration::from_millis(500));
    assert!(asked.lock().unwrap().is_empty(), "nothing downloaded at start: {:?}", asked.lock().unwrap());
    // Still listed, so the chat's model selector offers it.
    let (_, body) = request(f.port(), "GET", "/api/tags", None);
    assert!(String::from_utf8_lossy(&body).contains("qwen3.6:35b-coding"));
}

/// Choosing Heavy in the chat: the stand-in answers with the note, and Heavy's download starts.
#[test]
fn a_chat_for_heavy_on_request_starts_its_download() {
    let (f, _seen, asked) = world_heavy_on_request();
    let (status, body) = request(f.port(), "POST", "/api/chat",
        Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert!(v["message"]["content"].as_str().unwrap().contains("rispondo con Arc Light"), "{v}");
    assert!(heavy_asked(&asked), "Heavy's download did not start: {:?}", asked.lock().unwrap());
    // The row is no longer «on_request»: the download ran (here it fails: the registry answers 404).
    assert_ne!(heavy_row(f.port())["state"], "on_request");
}

/// A chosen Heavy whose download failed is tried again after `retry_after`, as the background's
/// models are (the bar says «riprovo tra un minuto»).
#[test]
fn a_failed_download_of_heavy_on_request_is_tried_again() {
    let (f, _seen, asked) = world_heavy_on_request_retrying(Duration::from_millis(300));
    request(f.port(), "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert!(heavy_asked_times(&asked, 2), "not tried again: {:?}", asked.lock().unwrap());
}

/// The bar's pause, then resume: a chosen Heavy goes on (resume used to clear only the flag, and the
/// background's order has no Heavy on this Mac).
#[test]
fn pause_then_resume_goes_on_with_heavy_on_request() {
    let (f, _seen, asked) = world_heavy_on_request();
    request(f.port(), "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert!(heavy_asked_times(&asked, 1));
    request(f.port(), "POST", "/earendel/downloads/pause", Some(json!({})));
    std::thread::sleep(Duration::from_millis(600));
    request(f.port(), "POST", "/earendel/downloads/resume", Some(json!({})));
    assert!(heavy_asked_times(&asked, 2), "not resumed: {:?}", asked.lock().unwrap());
}

/// Impostazioni › Modelli, «Scarica e configura» on Arc Heavy's card (`/earendel/models/download`
/// with the level, Earendel's settings only): the download starts.
#[test]
fn settings_download_of_heavy_on_request_starts_it() {
    let (f, _seen, asked) = world_heavy_on_request();
    let body = json!({"role": "heavy"});
    assert_eq!(request_with(f.port(), "POST", "/earendel/models/download", Some(body.clone()), &[]).0, 403, "admin only");
    assert!(asked.lock().unwrap().is_empty());
    let (status, reply) = request_with(f.port(), "POST", "/earendel/models/download", Some(body), &[("X-Earendel-Admin", "admin-0123456789abcdef")]);
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&reply));
    assert!(heavy_asked(&asked), "Heavy's download did not start: {:?}", asked.lock().unwrap());
}

/// Selecting the menu's caller ID starts a transfer before any turn. Keep it at 12.5%
/// until the first chat finishes, then check the next one uses the verified file.
#[test]
fn choosing_medium_downloads_it_before_a_turn_and_heavy_answers_until_it_is_ready() {
    let medium = "qwen3.8:27b";
    let heavy = "qwen3.6:35b-coding";
    let bytes = vec![37u8; 8 << 20];
    let mut entry = Entry::new(medium, Role::Medium, "qwen3.8", "27b-q8_0", &"ab".repeat(32));
    entry.hf = Some(earendel_engine::catalog::HfFile::new("org/medium", &"1".repeat(40), "medium.gguf", bytes.len() as u64, &common::digest(&bytes)));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (release, gate) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 0 && !line.trim().is_empty() {
            line.clear();
        }
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).unwrap();
        stream.write_all(&bytes[..1 << 20]).unwrap();
        if gate.recv_timeout(Duration::from_secs(30)).is_ok() {
            stream.write_all(&bytes[1 << 20..]).unwrap();
        }
    });
    let w = world_with(vec!["qwen3.6-35b-coding"], |cfg| {
        cfg.catalog.entries.push(entry);
        // A second background transfer sorts before the chosen model in the engine's map.
        cfg.downloads.set_state("qwen3-embedding:4b", earendel_engine::downloads::State::Downloading);
        cfg.memory_budget_gb = Some(60.0);
        cfg.available_memory = Some(Arc::new(|| Some(64.0)));
        cfg.disk_free_gb = Some(Arc::new(|| Some(100.0)));
        cfg.one_model = true;
        cfg.background = vec![heavy.into()];
        cfg.registry = "http://127.0.0.1:1".into();
        cfg.offers_base = base;
    });
    let row = || {
        let v: Value = serde_json::from_slice(&request(w.port, "GET", "/earendel/downloads", None).1).unwrap();
        assert_eq!(v["working"], heavy);
        let row = v["models"].as_array().unwrap().iter().find(|r| r["name"] == medium).unwrap();
        if row["state"] == "downloading" {
            assert_eq!(v["active"], medium, "the bar follows the chosen download");
        }
        row.clone()
    };
    assert_eq!(row()["state"], "on_request");
    let (code, response) = host_request(w.port, "POST", "/earendel/models/download", Some(json!({"model": medium})));
    assert_eq!(code, 200, "{}", String::from_utf8_lossy(&response));
    let wait = |check: fn(&Value) -> bool| {
        let start = std::time::Instant::now();
        loop {
            let item = row();
            if check(&item) { break; }
            assert!(start.elapsed() < Duration::from_secs(10), "{item}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    wait(|r| r["percent"] == 12.5 && r["state"] == "downloading");
    let ask = || {
        let (code, reply) = request(w.port, "POST", "/api/chat", Some(json!({"model": medium, "stream": false, "messages": [{"role":"user", "content":"hello"}]})));
        assert_eq!(code, 200, "{}", String::from_utf8_lossy(&reply));
        serde_json::from_slice::<Value>(&reply).unwrap()
    };
    let first = ask();
    assert_eq!(first["model"], heavy);
    let note = first["message"]["content"].as_str().unwrap();
    assert!(note.contains("Arc Medium") && note.contains("12") && note.contains("Arc Heavy"), "{note}");
    release.send(()).unwrap();
    wait(|r| r["usable"] == true);
    let next = ask();
    assert_eq!(next["model"], medium);
    assert_eq!(next["message"]["content"], "Hello");
}

#[test]
fn background_downloads_can_be_paused_and_resumed() {
    let (port, _seen, _f, d) = world_pending();
    let (status, body) = request(port, "POST", "/earendel/downloads/pause", Some(json!({})));
    assert_eq!(status, 200);
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["paused"], true);
    assert!(d.paused());
    let (_, body) = request(port, "GET", "/earendel/downloads", None);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["paused"], true);
    assert!(v["updated_at"].as_f64().unwrap() > 1.7e9);
    let heavy = v["models"].as_array().unwrap().iter().find(|m| m["name"] == "qwen3.6:35b-coding").cloned().unwrap();
    assert_eq!(heavy["state"], "paused", "the model that was downloading shows paused");
    let (_, body) = request(port, "POST", "/earendel/downloads/resume", Some(json!({})));
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["paused"], false);
    assert!(!d.paused());
}

#[test]
fn stopping_the_engine_pauses_the_running_download_so_its_partial_file_stays() {
    let (_port, _seen, facade, d) = world_pending();
    assert!(!d.paused());
    facade.stop();
    assert!(d.paused(), "the background download stops at its next chunk, keeping its bytes");
}

/// The host asks how many slots each model has, to let that many builder parts work at once.
#[test]
fn the_engine_says_how_many_slots_each_model_has() {
    let w = world_with(vec![], |cfg| {
        for e in cfg.catalog.entries.iter_mut() {
            if e.name == "qwen3.6:35b-coding" {
                e.slots = 2;
            }
        }
    });
    let (status, body) = request(w.port, "GET", "/earendel/slots", None);
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["models"]["qwen3.6:35b-coding"], json!(2));
    assert_eq!(v["models"]["qwen3.5:9b"], json!(1));
}

/// A world whose Heavy may take two slots, with the memory macOS has available set to `available`;
/// the slots the engine set before a load are recorded.
fn world_with_memory(available: f64) -> (World, Arc<Mutex<Vec<(String, u32)>>>) {
    let set: Arc<Mutex<Vec<(String, u32)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let w = world_with(vec![], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        c.available_memory = Some(Arc::new(move || Some(available)));
        c.on_slots = Some(Arc::new(move |id: &str, n: u32| record.lock().unwrap().push((id.to_string(), n))));
    });
    (w, set)
}

/// Review 2026-11-29: `GET /earendel/slots` asked the router (a look that can wait 10 s while it maps
/// a model), and the host's engine_slots gives up after 1 s and runs jobs and helpers on one slot.
/// It answers from the engine's memory at once, and still names the model it is loading.
#[test]
fn the_slots_answer_comes_at_once_while_the_router_is_busy_loading() {
    let w = world_with(vec!["slow-list", "slow-load:qwen3.5-9b"], |c| c.load_timeout = Duration::from_secs(60));
    let port = w.port;
    let load = std::thread::spawn(move || request(port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1}))).0);
    let mut seen_loading = false;
    while !load.is_finished() {
        let asked = std::time::Instant::now();
        let v = slots_reply(port);
        assert!(asked.elapsed() < Duration::from_millis(500), "answered in {:?}", asked.elapsed());
        assert_eq!(v["models"]["qwen3.5:9b"], json!(1), "{v}");
        seen_loading |= v["loading"] == json!(["qwen3.5:9b"]);
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(load.join().unwrap(), 200);
    assert!(seen_loading, "the model being loaded is named while it loads");
    assert_eq!(slots_reply(port)["loading"], json!([]), "nothing loading once it is loaded");
}

/// A model the router loads on its own (a `/v1/` request for a model not loaded goes straight to
/// it) is named as loading too, from the reaper's last look, still without a look in the answer.
#[test]
fn a_load_the_router_started_on_its_own_is_named_from_the_reapers_look() {
    let w = world_with(vec!["autoloading:qwen3.5-9b"], |_| {});
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while slots_reply(w.port)["loading"] != json!(["qwen3.5:9b"]) {
        assert!(std::time::Instant::now() < deadline, "{}", slots_reply(w.port));
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn slots_reply(port: u16) -> Value {
    serde_json::from_slice(&request(port, "GET", "/earendel/slots", None).1).unwrap()
}

#[test]
fn heavy_loads_with_one_slot_when_the_mac_has_little_memory_and_says_so() {
    let (w, set) = world_with_memory(10.0);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(*set.lock().unwrap(), vec![("qwen3.6-35b-coding".to_string(), 1)]);
    let v = slots_reply(w.port);
    assert_eq!(v["models"]["qwen3.6:35b-coding"], 1);
    assert_eq!(v["memory_limited"], json!(["qwen3.6:35b-coding"]));
    // /api/ps shows what Heavy takes with one slot (25.35 GB), not a static estimate.
    let ps: Value = serde_json::from_slice(&request(w.port, "GET", "/api/ps", None).1).unwrap();
    let size = ps["models"][0]["size"].as_f64().unwrap();
    assert!((size / 1e9 - 25.35).abs() < 0.01, "{size}");
}

#[test]
fn heavy_keeps_two_slots_when_the_mac_has_room() {
    let (w, set) = world_with_memory(50.0);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert!(set.lock().unwrap().is_empty(), "already two: {:?}", set.lock().unwrap());
    let v = slots_reply(w.port);
    assert_eq!(v["models"]["qwen3.6:35b-coding"], 2);
    assert_eq!(v["memory_limited"], json!([]));
    let ps: Value = serde_json::from_slice(&request(w.port, "GET", "/api/ps", None).1).unwrap();
    assert!((ps["models"][0]["size"].as_f64().unwrap() / 1e9 - 28.96).abs() < 0.01);
}

/// collaudo-app build 8 (2026-11-24): macOS's reading counted inactive app memory (it must be
/// swapped out to be had) and Docker's wired VM was not ours: Heavy loaded with more slots than
/// fit, and the Mac swapped in 33.7k pages every 8 s while it answered. Slots are sized against what
/// can be taken back without swap too (free, file-backed and purgeable pages).
#[test]
fn heavy_takes_only_the_slots_that_fit_in_what_macos_can_free_without_swap() {
    let set: Arc<Mutex<Vec<(String, u32)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let w = world_with(vec![], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        // 50 GB «available», 30 GB without swap: two slots (28.96 GB) and the 5 GB margin do not fit.
        c.available_memory = Some(Arc::new(|| Some(50.0)));
        c.reclaimable_memory = Some(Arc::new(|| Some(30.0)));
        c.on_slots = Some(Arc::new(move |id: &str, n: u32| record.lock().unwrap().push((id.to_string(), n))));
    });
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(*set.lock().unwrap(), vec![("qwen3.6-35b-coding".to_string(), 1)]);
}

#[test]
fn heavy_goes_back_to_two_slots_at_its_next_load_once_memory_is_free() {
    let free = Arc::new(Mutex::new(10.0));
    let read = free.clone();
    let set: Arc<Mutex<Vec<(String, u32)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let w = world_with(vec![], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        c.available_memory = Some(Arc::new(move || Some(*read.lock().unwrap())));
        c.on_slots = Some(Arc::new(move |id: &str, n: u32| record.lock().unwrap().push((id.to_string(), n))));
    });
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    // Loaded: a change of memory does not touch it until it loads again (Docker closed).
    *free.lock().unwrap() = 50.0;
    request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "x"}]})));
    assert_eq!(set.lock().unwrap().len(), 1);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": 0})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(*set.lock().unwrap(), vec![("qwen3.6-35b-coding".to_string(), 1), ("qwen3.6-35b-coding".to_string(), 2)]);
    assert_eq!(slots_reply(w.port)["memory_limited"], json!([]));
}

#[test]
fn documents_resident_in_the_plan_load_beside_light_and_heavy_whatever_macos_reads() {
    // A 45 GB budget holds Light 11.09 + Heavy 25.35 + documents 3.77 (40.21): all three are the
    // plan's residents. Nothing unloads for it (before the plan, with 6 GB read, Light made room).
    // With 20 GB read it loads; with 6 GB its 3.77 + the margin would go to swap, so it is refused
    // and says why (memory simulator, invariant 1: the budget alone let residents into swap).
    for (available, status) in [(20.0, 200), (6.0, 503)] {
        let w = world_with(vec![], move |c| {
            c.memory_budget_gb = Some(45.0);
            c.available_memory = Some(Arc::new(move || Some(available)));
            on_gpu(c);
        });
        request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
        request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
        let (got, _) = request(w.port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": "x"})));
        assert_eq!(got, status, "{available} GB available");
        let seen = w.seen.lock().unwrap();
        assert!(!seen.iter().any(|(_, p, _)| p == "/models/unload"), "{available} GB available: Light and Heavy stay");
    }
}

#[test]
fn heavy_counts_light_still_to_load_even_before_anyone_kept_it() {
    // 2026-11-01: Heavy loaded first with the room Light needed, then Light unloaded it. Light is
    // always kept beside Heavy, so its 11.09 GB count before Heavy's slots: 45 GB is not enough
    // for two slots (28.96 + 11.09 + 5), 46 GB is.
    for (available, slots) in [(45.0, 1), (46.0, 2)] {
        let (w, _) = world_with_memory(available);
        request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
        assert_eq!(slots_reply(w.port)["models"]["qwen3.6:35b-coding"], slots, "{available} GB");
    }
}

/// final15 live test: with a document attached, documents + Light + Heavy at 2 slots stayed loaded
/// (52.7 GB wired, 9 GB swapped in 30 s) because macOS's reading said there was room. The fixed
/// budget is always a ceiling too: beyond it the idlest model makes room whatever the reading says.
#[test]
fn the_fixed_budget_is_a_ceiling_even_when_the_reading_says_there_is_room() {
    let w = world_with(vec![], |c| {
        c.memory_budget_gb = Some(39.0);
        c.available_memory = Some(Arc::new(|| Some(60.0)));
        on_gpu(c);
    });
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    let (status, _) = request(w.port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": "x"})));
    assert_eq!(status, 503, "36.4 + 3.8 GB is past the 39 GB budget");
    assert!(!w.seen.lock().unwrap().iter().any(|(_, p, _)| p == "/models/unload"), "the residents stay");
}

/// Heavy's slots count the fixed budget too: two slots beside Light only when both fit in it.
#[test]
fn heavy_slots_never_pass_the_fixed_budget() {
    let set: Arc<Mutex<Vec<(String, u32)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let w = world_with(vec![], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        c.memory_budget_gb = Some(39.0);
        c.available_memory = Some(Arc::new(|| Some(80.0)));
        c.on_slots = Some(Arc::new(move |id: &str, n: u32| record.lock().unwrap().push((id.to_string(), n))));
    });
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(*set.lock().unwrap(), vec![("qwen3.6-35b-coding".to_string(), 1)], "28.96 + Light 11.09 > 39");
}

/// Night of 23-24 Nov 2026, memory_mode «one», Inkling 2 Mini Q8_0 «Usa per» Heavy (38.8 GB at one
/// slot, ~4.7 per more slot): at the start engine.log said «qwen3.6-35b-coding preload deferred: Arc
/// Heavy is waiting for the Mac to free memory (it needs 48.5 GB including the margin, macOS has 46.2
/// free)». Heavy's slots were chosen with Arc's own Heavy's size (2 slots fit), then judged with the
/// file's (43.5 GB at 2 slots, past the 41.2 GB budget): a wait that no reading could ever end. The
/// slots are chosen with the file's own size, so the preload loads at once with one slot.
#[test]
fn a_heavy_file_loads_at_the_start_with_the_slots_its_own_size_allows() {
    let set: Arc<Mutex<Vec<(String, u32)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let w = world_with(vec![], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
                e.memory_gb = Some((38.82, 4.7));
            }
        }
        c.one_model = true;
        c.memory_budget_gb = Some(41.23);
        // A reading with room (the Mac had 46+ GB free beside nothing loaded).
        c.available_memory = Some(Arc::new(|| Some(60.0)));
        c.on_slots = Some(Arc::new(move |id: &str, n: u32| record.lock().unwrap().push((id.to_string(), n))));
    });
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!((status, v["done_reason"].as_str()), (200, Some("load")), "{v}");
    assert_eq!(*set.lock().unwrap(), vec![("qwen3.6-35b-coding".to_string(), 1)], "43.5 GB at two slots is past 41.23");
}

/// The same start with the Mac really short of memory (30 GB free for 38.8 + 2.0): the preload answers at
/// once («deferred», it loads by itself), and the setup's short question is refused at once with the
/// reason and what happens next, which the window shows; nothing waits silently.
#[test]
fn a_heavy_file_short_of_memory_answers_at_once_with_the_reason() {
    let w = world_with(vec![], |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
                e.memory_gb = Some((38.82, 4.7));
            }
        }
        c.one_model = true;
        // A budget that plans this Heavy (38.8 + the 5 GB margin in 45.0; founder 2026-11-26: a level is
        // planned only when it can load beside the apps), and a Mac short of memory now.
        c.memory_budget_gb = Some(45.0);
        c.available_memory = Some(Arc::new(|| Some(30.0)));
    });
    let started = std::time::Instant::now();
    let (_, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["done_reason"], "deferred", "{v}");
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "prompt": "Capitale della Francia?", "stream": false, "keep_alive": -1})));
    let text = String::from_utf8_lossy(&body).to_string();
    assert_eq!(status, 503, "{text}");
    // One slot's 38.82 and the load figure (2.0). Until 2026-11-29 the 5 GB planning margin was asked at
    // load time too («43,8»): that was the bug that kept Arc Heavy waiting.
    assert!(text.contains("40,8") && text.contains("si carica da solo"), "one slot's 38.8 + 2.0 GB, and what happens next: {text}");
    assert!(text.contains("Qwen3.6 35B-A3B coding") && text.contains("Chiudi un'app"), "the model's name and what the person can do: {text}");
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}

/// rc.4 on Giuseppe's Mac (2026-12-06): at launch another engine held Qwen4 (41 GB), so Heavy's preload
/// was deferred («it loads by itself once it fits») and the setup's questions were refused. That engine
/// unloaded at about 01:24 and macOS had 81 % free, yet nothing had loaded when the app was restarted
/// two minutes later: the room counted only once it had held for the whole window (120 s). While the
/// person's level waits with no chat level loaded, a few steady readings are enough.
fn deferred_heavy_world(free: Arc<Mutex<f64>>) -> World {
    let w = world_with(vec![], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.memory_gb = Some((38.82, 4.7));
            }
        }
        c.one_model = true;
        c.memory_budget_gb = Some(45.0);
        c.available_memory = Some(Arc::new(move || Some(*free.lock().unwrap())));
        // The production window; the wait for a level nothing stands in for is short in the test.
        c.room_window = earendel_engine::policy::ROOM_WINDOW;
        c.waiting_window = Duration::from_millis(400);
        c.engine_settle = Duration::from_millis(50);
    });
    let (_, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["done_reason"], "deferred");
    let (_, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["done_reason"], "deferred");
    for model in ["qwen3.6:35b-coding", "qwen3.5:9b"] {
        let (status, _) = request(w.port, "POST", "/api/generate", Some(json!({"model": model, "prompt": "Capitale della Francia?", "stream": false, "keep_alive": -1})));
        assert_eq!(status, 503, "{model}: refused while the Mac is short");
    }
    w
}

fn heavy_loads(w: &World) -> usize {
    w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/load" && b["model"] == "qwen3.6-35b-coding").count()
}

#[test]
fn a_deferred_heavy_loads_by_itself_once_memory_frees() {
    // engine.log on his Mac: «it needs 41.2 GB free and 7.6 are left».
    let free = Arc::new(Mutex::new(7.6));
    let w = deferred_heavy_world(free.clone());
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(heavy_loads(&w), 0, "nothing loads while the Mac is short");
    // The other engine unloads: the Mac has room.
    *free.lock().unwrap() = 52.0;
    let started = std::time::Instant::now();
    while heavy_loads(&w) == 0 && started.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(heavy_loads(&w), 1, "Heavy loads by itself once the room holds a few readings");
    assert!(started.elapsed() < Duration::from_secs(5), "not after the whole window: {:?}", started.elapsed());
}

/// The counter-case: room free for a moment (an app restarting) is not a reason to load 41 GB.
#[test]
fn a_deferred_heavy_does_not_load_on_memory_free_for_a_moment() {
    let free = Arc::new(Mutex::new(7.6));
    let w = deferred_heavy_world(free.clone());
    std::thread::sleep(Duration::from_millis(600));
    *free.lock().unwrap() = 52.0;
    std::thread::sleep(Duration::from_millis(150));
    *free.lock().unwrap() = 7.6;
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(heavy_loads(&w), 0, "room free for less than the wait does not count");
}

/// The documents model is unloaded after an idle time, whatever keep_alive the chat sent; a follow-up
/// question within ten minutes finds it loaded (final22: two minutes reloaded it cold).
#[test]
fn the_documents_model_is_unloaded_soon_after_its_last_use() {
    let defaults = FacadeConfig::new(Catalog::new(vec![]), Store::new(scratch("idle").join("own"), None), 1);
    assert_eq!(defaults.embedding_idle, Duration::from_secs(600));
    let w = world_with(vec![], |c| c.embedding_idle = Duration::from_millis(200));
    request(w.port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": "x", "keep_alive": -1})));
    std::thread::sleep(Duration::from_millis(1000));
    let unloads = w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3-embedding-4b").count();
    assert_eq!(unloads, 1);
}

/// Audit 2026-11-29 (#12): the router's answer to an unload was ignored and the model counted out of
/// memory for 30 s, so the policy could load another model beside it. A refused unload is reported
/// (engine.log, and to the caller that asked for it) and the model still counts as loaded.
#[test]
fn a_refused_unload_is_reported_and_the_model_still_counts_as_loaded() {
    let w = world(vec!["qwen3.5-9b", "qwen3.6-35b-coding", "refuse-unload:qwen3.5-9b"]);
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": 0})));
    let text = String::from_utf8_lossy(&body).to_string();
    assert_eq!(status, 502, "{text}");
    assert!(text.contains("qwen3.5:9b") && text.contains("HTTP 500"), "what happened: {text}");
    let ps: Value = serde_json::from_slice(&request(w.port, "GET", "/api/ps", None).1).unwrap();
    assert!(ps["models"].as_array().unwrap().iter().any(|m| m["name"] == "qwen3.5:9b"), "{ps}");
    // «Libera memoria» lists what left and what did not, and counts only what left.
    let freed: Value = serde_json::from_slice(&request(w.port, "POST", "/earendel/models/unload-idle", None).1).unwrap();
    assert_eq!(freed["unloaded"].as_array().unwrap().len(), 1, "{freed}");
    assert_eq!(freed["not_unloaded"].as_array().unwrap().len(), 1, "{freed}");
    let heavy_only: Value = serde_json::from_slice(&request(w.port, "POST", "/earendel/models/unload-idle", None).1).unwrap();
    assert_eq!(heavy_only["freed_gb"], json!(0.0), "Light did not leave: nothing counted freed: {heavy_only}");
}

/// The keep-alive reaper removed a model's keep before its unload: one the router refused stayed in
/// memory with no deadline, never tried again. It is tried again a little later.
#[test]
fn a_timed_out_model_whose_unload_was_refused_is_unloaded_on_a_later_try() {
    let w = world(vec!["refuse-unload-once:qwen3.5-9b"]);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": 0.2})));
    let unloads = |w: &World| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.5-9b").count();
    let t = std::time::Instant::now();
    while unloads(&w) < 2 && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(unloads(&w), 2, "refused once, then unloaded");
    let ps: Value = serde_json::from_slice(&request(w.port, "GET", "/api/ps", None).1).unwrap();
    assert!(ps["models"].as_array().unwrap().is_empty(), "{ps}");
}

/// Audit 2026-11-29 (#12), the paths that make room without asking the policy first (no plan: only
/// what macOS reads): an explicit preload and a `/v1` request whose room a refused unload did not
/// free are answered 503 with what happened and what to do, and never load beside the model that
/// stayed. Before, make_room ignored the refusal and the router loaded Heavy beside Light.
#[test]
fn a_preload_or_passthrough_whose_room_a_refused_unload_did_not_free_is_refused() {
    let w = world_with(vec!["qwen3.5-9b", "refuse-unload:qwen3.5-9b"], |c| {
        // Heavy's 25.35 GB and the margin do not fit in 20 GB beside Light: Light is sent away.
        c.available_memory = Some(Arc::new(|| Some(20.0)));
    });
    let calls = |path: &str, model: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == path && b["model"] == model).count();
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let text = String::from_utf8_lossy(&body).to_string();
    assert_eq!(calls("/models/unload", "qwen3.5-9b"), 1, "Light was asked to leave");
    assert_eq!(status, 503, "{text}");
    assert!(text.contains("HTTP 500") && text.contains("Riprova"), "what happened and what to do: {text}");
    assert_eq!(calls("/models/load", "qwen3.6-35b-coding"), 0, "Heavy never loads beside the Light that stayed");
    let (status, body) = request(w.port, "POST", "/v1/chat/completions", Some(json!({"model": "qwen3.6:35b-coding", "messages": [{"role": "user", "content": "x"}]})));
    let text = String::from_utf8_lossy(&body).to_string();
    assert_eq!(status, 503, "{text}");
    assert!(text.contains("Riprova"), "{text}");
    assert!(!w.seen.lock().unwrap().iter().any(|(_, p, b)| p == "/v1/chat/completions" && b["model"] == "qwen3.6-35b-coding"), "nor answers through the router");
    // A prewarm skips its reading (an empty answer, engine.log says why) and loads nothing.
    let prewarm = json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": earendel_engine::prewarm::MARK}]});
    let (status, body) = request(w.port, "POST", "/api/chat", Some(prewarm));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!((status, v["message"]["content"].as_str()), (200, Some("")), "{v}");
    assert!(!w.seen.lock().unwrap().iter().any(|(_, p, b)| p == "/v1/chat/completions" && b["model"] == "qwen3.6-35b-coding"), "the prewarm read nothing");
    assert_eq!(calls("/models/load", "qwen3.6-35b-coding"), 0, "and loaded nothing");
}

/// A chat turn's request after `rounds` (calls, result) pairs, after an earlier turn that does not count.
fn chat_turn(question: &str, rounds: &[(Vec<Value>, &str)], tools: &Value) -> Value {
    let mut m = vec![json!({"role": "user", "content": "una domanda di prima"}), json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "search_web", "arguments": {"query": "x"}}}]}),
                     json!({"role": "tool", "content": "vecchio"}), json!({"role": "assistant", "content": "risposta"}), json!({"role": "user", "content": question})];
    for (calls, result) in rounds {
        m.push(json!({"role": "assistant", "content": "", "tool_calls": calls}));
        for _ in calls {
            m.push(json!({"role": "tool", "content": result}));
        }
    }
    json!({"model": "qwen3.5:9b", "stream": false, "messages": m, "tools": tools})
}

fn tool_call(name: &str, args: Value) -> Value {
    json!({"function": {"name": name, "arguments": args}})
}

fn sent_chat(w: &World) -> Value {
    w.seen.lock().unwrap().iter().rev().find(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b.clone()).unwrap()
}

fn tool_names(b: &Value) -> Vec<String> {
    b["tools"].as_array().map(|t| t.iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect()).unwrap_or_default()
}

/// Live 2026-11-29 (chat 37c30017): five rounds of research, then the fixed stop at four rounds took the
/// tools away and the PDF asked for never came. A model that keeps finding new things keeps its tools
/// (founder: no small fixed cap); one going round in circles is stopped: the same call again ends the
/// tool use with an answer from what it found (live test final15, collaudo-finale g4/h1: before, Open
/// WebUI's «Tool-call limit reached» with no text). Earlier turns do not count.
#[test]
fn a_turn_finding_new_things_keeps_its_tools_and_the_same_call_again_ends_with_an_answer() {
    let w = world(vec!["qwen3.5-9b"]);
    let tools = json!([{"type": "function", "function": {"name": "search_web", "parameters": {"type": "object", "properties": {}}}},
                       {"type": "function", "function": {"name": "search_document", "parameters": {"type": "object", "properties": {}}}}]);
    let results: Vec<String> = (0..8).map(|i| format!("risultato nuovo {i}")).collect();
    let distinct: Vec<(Vec<Value>, &str)> = (0..8)
        .map(|i| (vec![tool_call(if i % 2 == 0 { "search_web" } else { "search_document" }, json!({"query": format!("q{i}")}))], results[i].as_str()))
        .collect();
    request(w.port, "POST", "/api/chat", Some(chat_turn("chi ha vinto?", &distinct, &tools)));
    assert_eq!(tool_names(&sent_chat(&w)), ["search_web", "search_document"], "eight useful rounds: tools still offered");

    let same = vec![(vec![tool_call("search_web", json!({"query": "x"}))], "risultati"); 3];
    request(w.port, "POST", "/api/chat", Some(chat_turn("chi ha vinto?", &same, &tools)));
    let b = sent_chat(&w);
    assert!(b.get("tools").is_none(), "the same call three times: {b}");
    let last = b["messages"].as_array().unwrap().last().unwrap().clone();
    assert!(last["content"].as_str().unwrap().contains("answer now from the results above"), "{last}");
    // Arguments sent as text count as the same call too.
    let texts = vec![(vec![tool_call("search_document", json!("{\"query\": \"a\"}"))], "uno"), (vec![tool_call("search_document", json!({"query": "a"}))], "due")];
    request(w.port, "POST", "/api/chat", Some(chat_turn("cosa dice il contratto?", &texts, &tools)));
    assert!(sent_chat(&w).get("tools").is_none());
}

/// S4 row 43: a chat looped on search_memories with ever new queries that found nothing new. Rounds that
/// bring no result not already seen, two in a row, end the tool use too; a runaway stops at the backstop.
#[test]
fn rounds_that_bring_nothing_new_or_a_runaway_end_the_tool_use() {
    let w = world(vec!["qwen3.5-9b"]);
    let tools = json!([{"type": "function", "function": {"name": "search_memories", "parameters": {"type": "object", "properties": {}}}}]);
    let stale = |n: usize| (0..n).map(|i| (vec![tool_call("search_memories", json!({"query": format!("q{i}")}))], "nessun ricordo")).collect::<Vec<_>>();
    request(w.port, "POST", "/api/chat", Some(chat_turn("ti ricordi?", &stale(2), &tools)));
    assert!(sent_chat(&w).get("tools").is_some(), "one round with nothing new is not yet a circle");
    request(w.port, "POST", "/api/chat", Some(chat_turn("ti ricordi?", &stale(3), &tools)));
    assert!(sent_chat(&w).get("tools").is_none(), "two rounds in a row with nothing new");
    let results: Vec<String> = (0..earendel_engine::facade::MAX_TOOL_ROUNDS).map(|i| format!("r{i}")).collect();
    let runaway: Vec<(Vec<Value>, &str)> = results.iter().enumerate().map(|(i, r)| (vec![tool_call("search_memories", json!({"query": i}))], r.as_str())).collect();
    request(w.port, "POST", "/api/chat", Some(chat_turn("ti ricordi?", &runaway[..runaway.len() - 1], &tools)));
    assert!(sent_chat(&w).get("tools").is_some(), "below the backstop");
    request(w.port, "POST", "/api/chat", Some(chat_turn("ti ricordi?", &runaway, &tools)));
    assert!(sent_chat(&w).get("tools").is_none(), "at the backstop");
}

/// When the person asked for a file and the turn's tool use ends before it was written, write_file stays
/// offered alone and the model is asked to write it now; once written, the turn answers without tools.
/// (Searches here: fetch_url has its own limit of pages per answer, limit_pages.)
#[test]
fn a_file_asked_for_can_still_be_written_when_the_tool_use_ends() {
    let w = world(vec!["qwen3.5-9b"]);
    let tools = json!([{"type": "function", "function": {"name": "search_web", "parameters": {"type": "object", "properties": {}}}},
                       {"type": "function", "function": {"name": "write_file", "parameters": {"type": "object", "properties": {}}}}]);
    let ask = "earendel.io dovresti consultare e scrivermi ora il pdf";
    let results: Vec<String> = (0..8).map(|i| format!("pagina {i}")).collect();
    let mut rounds: Vec<(Vec<Value>, &str)> =
        (0..8).map(|i| (vec![tool_call("search_web", json!({"query": format!("earendel {i}")}))], results[i].as_str())).collect();
    request(w.port, "POST", "/api/chat", Some(chat_turn(ask, &rounds, &tools)));
    assert_eq!(tool_names(&sent_chat(&w)), ["search_web", "write_file"], "eight useful rounds, then write_file is still there");
    rounds.push((vec![tool_call("search_web", json!({"query": "earendel 0"}))], "pagina 0"));
    request(w.port, "POST", "/api/chat", Some(chat_turn(ask, &rounds, &tools)));
    let b = sent_chat(&w);
    assert_eq!(tool_names(&b), ["write_file"], "circling with the file still owed: {b}");
    assert!(b["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().contains("call write_file now"));
    let receipt = "{\"ok\": true, \"operation\": \"write_file\", \"file\": {\"id\": \"f\"}}";
    rounds.push((vec![tool_call("write_file", json!({"path": "Earendel.pdf"}))], receipt));
    request(w.port, "POST", "/api/chat", Some(chat_turn(ask, &rounds, &tools)));
    assert_eq!(tool_names(&sent_chat(&w)), ["search_web", "write_file"], "a new round (the file) is not a circle");
    rounds.push((vec![tool_call("write_file", json!({"path": "Earendel.pdf"}))], receipt));
    request(w.port, "POST", "/api/chat", Some(chat_turn(ask, &rounds, &tools)));
    assert!(sent_chat(&w).get("tools").is_none(), "written, then the same call again: the turn answers");
    // A question that asks for no file ends without tools, write_file included.
    let same = vec![(vec![tool_call("search_web", json!({"query": "a"}))], "x"); 2];
    request(w.port, "POST", "/api/chat", Some(chat_turn("chi è il fondatore?", &same, &tools)));
    assert!(sent_chat(&w).get("tools").is_none());
}

/// Live test final26 (docs/measurements/2026-11-final26-web-timing.md): one fetched page added about
/// 2.5k tokens and 10 s of prompt, and nothing limited the pages of one answer. Audit 2026-11-29: the
/// fix kept two pages of 4,000 characters for every model and cut the rest with nothing said (that
/// old expectation was the defect). Now the pages of one answer take a quarter of the served context
/// (Light at 32K: about 5,000 characters each; a level at 256K: Open WebUI's 40,000), at most five;
/// a sixth is replaced by a note and fetch_url is no longer offered; earlier turns do not count; and
/// the answer opens by saying which pages of the latest round were cut or not read.
#[test]
fn a_chat_answer_reads_its_pages_by_the_served_context_and_says_what_it_cut() {
    use earendel_host::chat_server::{chat_page_chars, CHAT_PAGE_CHARS};
    let w = world_with(vec!["qwen3.5-9b", "qwen3.6-35b-coding"], |c| {
        for e in c.catalog.entries.iter_mut().filter(|e| e.name == "qwen3.5:9b") {
            e.ctx = earendel_engine::catalog::LIGHT_CTX;
        }
    });
    // The shipped Light is served at LIGHT_CTX (32K).
    let pinned = earendel_engine::catalog::Catalog::pinned();
    assert_eq!(pinned.entries.iter().find(|e| e.name == "qwen3.5:9b").map(|e| e.ctx), Some(earendel_engine::catalog::LIGHT_CTX));
    let light = chat_page_chars(earendel_engine::catalog::LIGHT_CTX);
    assert!((4_000..6_000).contains(&light) && chat_page_chars(262_144) == CHAT_PAGE_CHARS, "{light}");
    let tools = json!([
        {"type": "function", "function": {"name": "search_web", "parameters": {"type": "object", "properties": {}}}},
        {"type": "function", "function": {"name": "fetch_url", "parameters": {"type": "object", "properties": {}}}}
    ]);
    let page = |c: char, n: usize| c.to_string().repeat(n);
    let fetch = |id: &str| json!({"id": id, "function": {"name": "fetch_url", "arguments": {"url": "https://example.org"}}});
    let earlier = vec![
        json!({"role": "user", "content": "domanda di prima"}),
        json!({"role": "assistant", "content": "", "tool_calls": [fetch("old1"), fetch("old2")]}),
        json!({"role": "tool", "tool_call_id": "old1", "content": page('o', 10_000)}),
        json!({"role": "tool", "tool_call_id": "old2", "content": page('o', 10_000)}),
        json!({"role": "assistant", "content": "risposta di prima"}),
        json!({"role": "user", "content": "e adesso?"}),
    ];
    let sent = |w: &World| w.seen.lock().unwrap().iter().rev().find(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b.clone()).unwrap();
    let names = |b: &Value| b["tools"].as_array().map(|t| t.iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect::<Vec<_>>()).unwrap_or_default();
    let tool_texts = |b: &Value| b["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool").map(|m| m["content"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let ask = |model: &str, messages: &Vec<Value>| {
        let (_, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": model, "stream": false, "messages": messages, "tools": tools})));
        serde_json::from_slice::<Value>(&body).unwrap()["message"]["content"].as_str().unwrap_or("").to_string()
    };

    // Light, one page: cut to Light's page size, fetch_url still offered, and the answer says so.
    let mut one = earlier.clone();
    one.push(json!({"role": "assistant", "content": "", "tool_calls": [fetch("a")]}));
    one.push(json!({"role": "tool", "tool_call_id": "a", "content": page('a', 10_000)}));
    let answer = ask("qwen3.5:9b", &one);
    let b = sent(&w);
    assert_eq!(names(&b), ["search_web", "fetch_url"], "{b}");
    let texts = tool_texts(&b);
    assert_eq!(texts[0].chars().count(), 10_000, "an earlier turn's page is left as it was");
    assert!(texts[2].starts_with(&page('a', light)) && !texts[2].contains(&page('a', light + 1)), "{}", texts[2].len());
    assert!(answer.starts_with("_Di 1 pagina web ho letto solo l'inizio") && answer.contains("chiedi della parte"), "{answer}");

    // Six pages in one round: five kept (cut), the sixth replaced, fetch_url no longer offered.
    let mut six = earlier.clone();
    let ids = ["a", "b", "c", "d", "e", "f"];
    six.push(json!({"role": "assistant", "content": "", "tool_calls": ids.iter().map(|i| fetch(i)).collect::<Vec<_>>()}));
    for id in ids {
        six.push(json!({"role": "tool", "tool_call_id": id, "content": page(id.chars().next().unwrap(), 10_000)}));
    }
    let answer = ask("qwen3.5:9b", &six);
    let b = sent(&w);
    assert_eq!(names(&b), ["search_web"], "{b}");
    let texts = tool_texts(&b);
    for t in &texts[2..7] {
        assert!(t.chars().count() < light + 40, "{}", t.len());
    }
    assert!(!texts[7].contains("fff") && texts[7].contains("5 pages"), "{}", texts[7]);
    assert!(answer.contains("Di 5 pagine web") && answer.contains("1 pagina web non è stata letta: una risposta ne legge al massimo 5."), "{answer}");

    // Heavy at 256K: a 30,000-character page is read whole, with no note; a page Open WebUI already
    // cut at its own size is kept as it is and named.
    let mut whole = earlier.clone();
    whole.push(json!({"role": "assistant", "content": "", "tool_calls": [fetch("a"), fetch("b")]}));
    whole.push(json!({"role": "tool", "tool_call_id": "a", "content": page('a', 30_000)}));
    whole.push(json!({"role": "tool", "tool_call_id": "b", "content": format!("{}\n\n[Content truncated...]", page('b', CHAT_PAGE_CHARS))}));
    let answer = ask("qwen3.6:35b-coding", &whole);
    let texts = tool_texts(&sent(&w));
    assert_eq!(texts[2].chars().count(), 30_000);
    assert!(texts[3].ends_with("[Content truncated...]") && texts[3].starts_with(&page('b', CHAT_PAGE_CHARS)));
    assert!(answer.starts_with("_Di 1 pagina web ho letto solo l'inizio"), "{answer}");

    // A later round of the same answer: the earlier round's cut page was noted then, not again.
    let mut later = one.clone();
    later.push(json!({"role": "assistant", "content": "", "tool_calls": [fetch("z")]}));
    later.push(json!({"role": "tool", "tool_call_id": "z", "content": "breve"}));
    let answer = ask("qwen3.5:9b", &later);
    assert!(!answer.contains("pagina web"), "{answer}");
}

/// Live test final20: a developer job is one long turn of tool calls; the cap took its tools away
/// after four rounds, seventeen times. A job's requests carry the job crate's mark
/// (`earendel_job::ollama::JOB_MARK`) and keep their tools; the mark never reaches llama-server.
#[test]
fn a_developer_job_s_tool_rounds_never_take_its_tools_away() {
    let w = world(vec!["qwen3.5-9b"]);
    let tools = json!([{"type": "function", "function": {"name": "write_file", "parameters": {"type": "object", "properties": {}}}}]);
    let mut m = vec![json!({"role": "user", "content": "scrivi il programma"})];
    for _ in 0..12 {
        m.push(json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "write_file", "arguments": {"path": "a.py"}}}]}));
        m.push(json!({"role": "tool", "content": "ok"}));
    }
    request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.5:9b", "stream": false, "messages": m, "tools": tools, earendel_job::ollama::JOB_MARK: true})));
    let sent = w.seen.lock().unwrap().iter().rev().find(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b.clone()).unwrap();
    assert!(sent.get("tools").is_some(), "the job keeps its tools after twelve rounds");
    assert!(sent.get(earendel_job::ollama::JOB_MARK).is_none(), "the mark stays in the engine: {sent}");
}

/// Audit 2026-11-29: a chat with web search switched off offers no web tool, so its rounds of
/// document or connector tools were not recognised as the chat's and the turn still ended with
/// Open WebUI's «Tool-call limit reached» and no answer. Every request that is not a job's counts
/// every round.
#[test]
fn a_chat_with_web_search_off_ends_a_repeated_call_too() {
    let w = world(vec!["qwen3.5-9b"]);
    let tools = json!([
        {"type": "function", "function": {"name": "search_document", "parameters": {"type": "object", "properties": {}}}},
        {"type": "function", "function": {"name": "list_files", "parameters": {"type": "object", "properties": {}}}}
    ]);
    let turn = |rounds: usize| {
        let mut m = vec![json!({"role": "user", "content": "cosa dice il contratto?"})];
        for _ in 0..rounds {
            m.push(json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "search_document", "arguments": {}}}]}));
            m.push(json!({"role": "tool", "content": "ancora in elaborazione"}));
        }
        json!({"model": "qwen3.5:9b", "stream": false, "messages": m, "tools": tools, "options": {"earendel_turn": "msg-7"}})
    };
    let sent = |w: &World| w.seen.lock().unwrap().iter().rev().find(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b.clone()).unwrap();
    request(w.port, "POST", "/api/chat", Some(turn(1)));
    assert!(sent(&w).get("tools").is_some(), "one round: tools still offered");
    request(w.port, "POST", "/api/chat", Some(turn(2)));
    let b = sent(&w);
    assert!(b.get("tools").is_none(), "the same call again with no web tool offered: {b}");
    assert!(b["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().contains("answer now from the results above"), "{b}");
}

/// The documents model on the GPU (as before 2026-11-01), for tests about making room.
fn on_gpu(c: &mut FacadeConfig) {
    for e in &mut c.catalog.entries {
        if e.role == Role::Embedding {
            e.on_cpu = false;
        }
    }
}

/// The documents model runs on the CPU: outside the GPU budget, it never makes a model unload.
#[test]
fn documents_on_the_cpu_never_make_a_model_unload() {
    let w = world_with(vec![], |c| {
        c.memory_budget_gb = Some(37.0);
        c.available_memory = Some(Arc::new(|| Some(6.0)));
    });
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    request(w.port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": "x"})));
    assert_eq!(w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/models/unload").count(), 0);
}

/// The documents model on the CPU in a world whose swap the test sets, with a short growth window.
fn world_cpu_documents(strict: f64, swap: Arc<Mutex<f64>>) -> World {
    world_with(vec![], move |c| {
        c.memory_budget_gb = Some(37.0);
        c.available_memory = Some(Arc::new(move || Some(strict)));
        c.swap = Some(Arc::new(move || Some((*swap.lock().unwrap(), 20.0))));
        c.swap_window = Duration::from_millis(800);
    })
}

/// final28b, 07:01: swap had grown 1.3 GB and a long document's pieces each asked for the documents
/// model at once; each was refused on the spot and engine.log had dozens of identical lines within
/// seconds. The pieces wait, one at a time with growing pauses, until swap holds still: none refused.
#[test]
fn a_document_s_pieces_wait_for_swap_to_settle_instead_of_being_refused_in_a_loop() {
    let swap = Arc::new(Mutex::new(10.0));
    let w = world_cpu_documents(6.0, swap.clone());
    // The reaper records the reading before the growth.
    std::thread::sleep(Duration::from_millis(300));
    *swap.lock().unwrap() = 11.3;
    let port = w.port;
    let threads: Vec<_> = (0..8).map(|i| std::thread::spawn(move || request(port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": format!("parte {i}")}))))).collect();
    for t in threads {
        let (status, body) = t.join().unwrap();
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    }
    let sent = w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/v1/embeddings").count();
    assert_eq!(sent, 8, "every piece indexed once");
}

/// final28b: «servono 0,0 GB, ne restano 0,0» — on the CPU the documents model counted 0 GB, so while
/// swap grew it was refused whatever the room, and the note had no numbers. Its size is in memory on
/// the CPU too: with the strict figure holding it and the margin it loads at once; without, the
/// refusal says what it needs.
#[test]
fn while_swap_grows_the_documents_model_on_the_cpu_is_judged_by_its_size() {
    let growing = |strict: f64| {
        let swap = Arc::new(Mutex::new(10.0));
        let w = world_cpu_documents(strict, swap.clone());
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (bump, done) = (swap.clone(), stop.clone());
        let grower = std::thread::spawn(move || {
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                *bump.lock().unwrap() += 0.4;
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        std::thread::sleep(Duration::from_millis(400));
        let started = std::time::Instant::now();
        let (status, body) = request(w.port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": "x"})));
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        grower.join().unwrap();
        (status, String::from_utf8_lossy(&body).to_string(), started.elapsed())
    };
    // 3.77 + 5 = 8.77 GB fit in 30 by the strict figure: no wait (while swap grows a load keeps the 5 GB).
    let (status, body, took) = growing(30.0);
    assert_eq!(status, 200, "{body}");
    assert!(took < Duration::from_millis(400), "loaded without waiting, took {took:?}");
    // In 6 GB it does not, and swap keeps growing past the wait: refused with its own size.
    let (status, body, _) = growing(6.0);
    assert_eq!(status, 503, "{body}");
    assert!(body.contains("servono 3,8 GB") && !body.contains("0,0 GB"), "{body}");
}

/// Many embedding requests at once (a document's pieces) that do not fit beside the residents: each
/// one decides alone and none sends a resident away (before the memory plan: one unload, not eight).
#[test]
fn requests_arriving_together_never_unload_a_resident() {
    let w = world_with(vec![], |c| {
        c.memory_budget_gb = Some(39.0);
        on_gpu(c);
    });
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    let port = w.port;
    let threads: Vec<_> = (0..8).map(|_| std::thread::spawn(move || request(port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": "x"}))))).collect();
    for t in threads {
        assert_eq!(t.join().unwrap().0, 503);
    }
    assert_eq!(w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/models/unload").count(), 0);
}

/// final20 live test: Light and Heavy at two slots fit when Heavy loaded; then the helpers filled
/// Heavy's cache, Docker and the apps grew, swap reached 39.9 GB and Heavy fell to 20-26 tok/s, and
/// nothing looked again until a reload. macOS's memory pressure held at "warn" makes an idle Heavy
/// with two slots unload; it comes back with one, and stays at one for the session.
#[test]
fn held_memory_pressure_brings_an_idle_heavy_down_to_one_slot() {
    let pressure = Arc::new(Mutex::new(1u32));
    let read = pressure.clone();
    let set: Arc<Mutex<Vec<(String, u32)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let w = world_with(vec![], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        c.available_memory = Some(Arc::new(|| Some(80.0)));
        c.pressure = Some(Arc::new(move || Some(*read.lock().unwrap())));
        c.pressure_hold = Duration::from_millis(300);
        c.pressure_settle = Duration::from_millis(200);
        c.on_slots = Some(Arc::new(move |id: &str, n: u32| record.lock().unwrap().push((id.to_string(), n))));
    });
    let unloads = |w: &World| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.6-35b-coding").count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(unloads(&w), 0, "normal pressure: nothing changes");
    *pressure.lock().unwrap() = 2;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while set.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(unloads(&w), 1, "held pressure unloads the idle Heavy once");
    assert_eq!(*set.lock().unwrap(), vec![("qwen3.6-35b-coding".to_string(), 1)], "it comes back with one slot");
    *pressure.lock().unwrap() = 1;
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": 0})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(slots_reply(w.port)["models"]["qwen3.6:35b-coding"], 1, "one slot for the rest of the session");
    assert_eq!(slots_reply(w.port)["memory_limited"], json!(["qwen3.6:35b-coding"]));
}

/// final27v: a job kept Heavy busy at two slots under held pressure for 11 minutes («memory pressure
/// held 695 s»): the step-down waited for a moment with no request running. Now the running request
/// ends undisturbed, the next one waits for it, and Heavy loads again with one slot before it answers.
#[test]
fn held_pressure_steps_a_busy_heavy_down_as_soon_as_its_running_request_ends() {
    let pressure = Arc::new(Mutex::new(1u32));
    let read = pressure.clone();
    let set: Arc<Mutex<Vec<(String, u32)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let w = world_with(vec![], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        c.available_memory = Some(Arc::new(|| Some(80.0)));
        c.pressure = Some(Arc::new(move || Some(*read.lock().unwrap())));
        c.pressure_hold = Duration::from_millis(300);
        c.pressure_settle = Duration::from_millis(100);
        c.on_slots = Some(Arc::new(move |id: &str, n: u32| record.lock().unwrap().push((id.to_string(), n))));
    });
    let unloads = |w: &World| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.6-35b-coding").count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    std::thread::sleep(Duration::from_millis(300));
    let port = w.port;
    let turn = std::thread::spawn(move || {
        let (status, _) = request(port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "risposta lenta"}]})));
        (status, std::time::Instant::now())
    });
    std::thread::sleep(Duration::from_millis(100));
    *pressure.lock().unwrap() = 2;
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(unloads(&w), 0, "invariant 2: the running turn is not cut");
    let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "x"}]})));
    let answered = std::time::Instant::now();
    let (first, first_ended) = turn.join().unwrap();
    assert_eq!((first, status), (200, 200));
    assert!(answered >= first_ended, "the next request waited for the running one");
    assert_eq!(unloads(&w), 1, "Heavy unloaded once, between the two");
    assert_eq!(*set.lock().unwrap(), vec![("qwen3.6-35b-coding".to_string(), 1)], "the next request found Heavy at one slot");
}

/// Audit 2026-11-29 (#12): a step-down the router refused was dropped, and Heavy kept its two slots
/// under held pressure for good. The request waiting for it goes on with the slots Heavy has, and
/// the step-down is tried again a little later until Heavy leaves.
#[test]
fn a_step_down_whose_unload_is_refused_is_tried_again_and_the_waiting_request_goes_on() {
    let pressure = Arc::new(Mutex::new(1u32));
    let read = pressure.clone();
    let w = world_with(vec!["refuse-unload-once:qwen3.6-35b-coding"], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        c.available_memory = Some(Arc::new(|| Some(80.0)));
        c.pressure = Some(Arc::new(move || Some(*read.lock().unwrap())));
        c.pressure_hold = Duration::from_millis(300);
        c.pressure_settle = Duration::from_millis(100);
    });
    let unloads = |w: &World| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.6-35b-coding").count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    std::thread::sleep(Duration::from_millis(300));
    let port = w.port;
    let turn = std::thread::spawn(move || request(port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "risposta lenta"}]}))).0);
    std::thread::sleep(Duration::from_millis(100));
    *pressure.lock().unwrap() = 2;
    std::thread::sleep(Duration::from_millis(800));
    let started = std::time::Instant::now();
    let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "x"}]})));
    assert_eq!((turn.join().unwrap(), status), (200, 200));
    assert!(started.elapsed() < Duration::from_secs(10), "the waiting request went on: {:?}", started.elapsed());
    // The reaper may already have tried again by now.
    assert!(unloads(&w) >= 1, "the step-down was asked, and refused");
    let t = std::time::Instant::now();
    while unloads(&w) < 2 && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(unloads(&w), 2, "tried again a little later, and Heavy left");
}

/// Audit 2026-11-29 (#12): a job's unload of Light the router refused was ignored, and Light stayed
/// loaded for the whole job beside the Heavy it was sent away for. It is tried again a little later.
#[test]
fn a_job_s_refused_unload_of_light_is_tried_again() {
    let w = world_with(vec!["refuse-unload-once:qwen3.5-9b"], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        c.memory_budget_gb = Some(38.0);
        c.available_memory = Some(Arc::new(|| Some(80.0)));
    });
    let unloads = |w: &World| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.5-9b").count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let opened: Value = serde_json::from_slice(&host_request(w.port, "POST", "/earendel/job/open", None).1).unwrap();
    assert_eq!(opened["light_held"], json!(true), "{opened}");
    assert_eq!(unloads(&w), 1, "Light was asked to leave, and refused");
    let t = std::time::Instant::now();
    while unloads(&w) < 2 && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(unloads(&w), 2, "tried again a little later");
    let ps: Value = serde_json::from_slice(&request(w.port, "GET", "/api/ps", None).1).unwrap();
    assert!(!ps["models"].as_array().unwrap().iter().any(|m| m["name"] == "qwen3.5:9b"), "Light left: {ps}");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(unloads(&w), 2, "once it left, nothing more is tried");
}

/// A job that opens while Light answers a chat said «unloaded once idle», but nothing unloaded it:
/// Light stayed loaded for the whole job. It now leaves once its request ends.
#[test]
fn a_job_opened_while_light_is_busy_unloads_it_once_idle() {
    let w = world_with(vec![], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        c.memory_budget_gb = Some(38.0);
        c.available_memory = Some(Arc::new(|| Some(80.0)));
    });
    let unloads = |w: &World| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.5-9b").count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let port = w.port;
    let chat = std::thread::spawn(move || request(port, "POST", "/api/chat", Some(json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "risposta lenta"}]}))).0);
    std::thread::sleep(Duration::from_millis(300));
    let opened: Value = serde_json::from_slice(&host_request(w.port, "POST", "/earendel/job/open", None).1).unwrap();
    assert_eq!(opened["light_held"], json!(true), "{opened}");
    assert_eq!(unloads(&w), 0, "the running chat is not cut");
    assert_eq!(chat.join().unwrap(), 200);
    let t = std::time::Instant::now();
    while unloads(&w) < 1 && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(unloads(&w), 1, "Light left once its chat ended");
}

/// final22 gym: during a developer job Light (11 GB) stayed loaded, serving nothing, while Heavy had
/// one slot and four helpers waited in turn. When the job opens with Heavy at one slot, Light is
/// unloaded and kept out, Heavy loads again with two, a chat message still loads Light on request,
/// and once the job closes Light may come back.
#[test]
fn a_developer_job_keeps_light_out_so_heavy_gets_its_second_slot() {
    // A 38 GB budget: Heavy gets one slot beside Light (38 - 11.09 < 28.96), two without it.
    let set: Arc<Mutex<Vec<(String, u32)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let w = world_with(vec![], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        c.memory_budget_gb = Some(38.0);
        c.available_memory = Some(Arc::new(|| Some(80.0)));
        c.on_slots = Some(Arc::new(move |id: &str, n: u32| record.lock().unwrap().push((id.to_string(), n))));
    });
    let count = |w: &World, path: &str, model: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == path && b["model"] == model).count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(*set.lock().unwrap(), vec![("qwen3.6-35b-coding".to_string(), 1)], "one slot beside Light");
    let opened: Value = serde_json::from_slice(&host_request(w.port, "POST", "/earendel/job/open", None).1).unwrap();
    assert_eq!(opened["light_held"], json!(true), "{opened}");
    assert_eq!(opened["jobs"], json!(1));
    // Since the final build (2026-11-25) a loaded Heavy keeps its slots for the job: the reply says one.
    assert_eq!(opened["models"]["qwen3.6:35b-coding"], json!(1), "{opened}");
    assert_eq!(count(&w, "/models/unload", "qwen3.5-9b"), 1, "Light unloaded for the job");
    // A loaded Heavy runs the job as it is (final build, «two»): no reload for the second slot.
    assert_eq!(count(&w, "/models/unload", "qwen3.6-35b-coding"), 0, "the loaded Heavy is not reloaded for room");
    let light_loads = count(&w, "/models/load", "qwen3.5-9b");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(count(&w, "/models/load", "qwen3.5-9b"), light_loads, "kept out: no rewarm while the job runs");
    let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert_eq!(status, 200, "a chat message during the job is answered by Light");
    let closed: Value = serde_json::from_slice(&host_request(w.port, "POST", "/earendel/job/close", None).1).unwrap();
    assert_eq!(closed["light_held"], json!(false), "{closed}");
    assert_eq!(closed["jobs"], json!(0));
}

/// When the job closes and Light no longer fits beside Heavy at two slots, the idle Heavy is unloaded
/// so both load again side by side, Light first, as before the job.
#[test]
fn closing_the_job_makes_room_for_light_again() {
    let w = world_with(vec![], |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        c.memory_budget_gb = Some(38.0);
        c.available_memory = Some(Arc::new(|| Some(80.0)));
        c.pressure = Some(Arc::new(|| Some(2)));
        c.pressure_hold = Duration::from_secs(3600);
    });
    let heavy_unloads = |w: &World| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.6-35b-coding").count();
    host_request(w.port, "POST", "/earendel/job/open", None);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(slots_reply(w.port)["models"]["qwen3.6:35b-coding"], 2);
    let before = heavy_unloads(&w);
    host_request(w.port, "POST", "/earendel/job/close", None);
    assert_eq!(heavy_unloads(&w), before + 1, "Heavy makes room so Light fits again");
}

/// A job that opens with Heavy at its full slots and normal pressure leaves Light where it is.
#[test]
fn a_job_with_room_to_spare_leaves_light_loaded() {
    let (w, _) = world_with_memory(80.0);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let opened: Value = serde_json::from_slice(&host_request(w.port, "POST", "/earendel/job/open", None).1).unwrap();
    assert_eq!(opened["light_held"], json!(false));
    assert_eq!(w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/models/unload").count(), 0);
    host_request(w.port, "POST", "/earendel/job/close", None);
}

/// Live final27d: the job's requests ask Heavy for `keep_alive` 30m; that ended Heavy's keep forever,
/// so after the job the first chat's classifier call on Light unloaded the idle Heavy (11.5 GB
/// available) and the answer loaded Heavy again in Light's place: first text 14.1 s instead of 7.
/// While a job is open, a timed keep never shortens a model kept forever.
#[test]
fn a_job_s_timed_keep_does_not_end_heavy_s_keep_forever() {
    let w = world_with(vec![], |c| c.available_memory = Some(Arc::new(|| Some(11.5))));
    let count = |path: &str, model: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == path && b["model"] == model).count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    host_request(w.port, "POST", "/earendel/job/open", None);
    let job_turn = json!({"model": "qwen3.6:35b-coding", "stream": false, "keep_alive": "30m", "messages": [{"role": "user", "content": "x"}]});
    assert_eq!(request(w.port, "POST", "/api/chat", Some(job_turn)).0, 200);
    host_request(w.port, "POST", "/earendel/job/close", None);
    let ps: Value = serde_json::from_slice(&request(w.port, "GET", "/api/ps", None).1).unwrap();
    assert_eq!(ps["models"][0]["expires_at"], json!("2318-01-01T00:00:00.000000000Z"), "still kept forever: {ps}");
    let route = json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "ciao"}]});
    assert_eq!(request(w.port, "POST", "/api/chat", Some(route)).0, 200);
    assert_eq!(count("/models/unload", "qwen3.6-35b-coding"), 0, "the kept Heavy never goes for Light");
    // Outside a job a timed keep still applies as asked (the window closed: back to five minutes).
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": "5m"})));
    let ps: Value = serde_json::from_slice(&request(w.port, "GET", "/api/ps", None).1).unwrap();
    let heavy = ps["models"].as_array().unwrap().iter().find(|m| m["name"] == "qwen3.6:35b-coding").unwrap().clone();
    assert_ne!(heavy["expires_at"], json!("2318-01-01T00:00:00.000000000Z"), "{heavy}");
}

/// final22: an attached document's embedding went past the 30 s the engine gives llama-server for a
/// command ("os error 35") and the file was never indexed. Embeddings have the answer's time limit.
#[test]
fn a_slow_embedding_is_not_cut_at_the_command_time_limit() {
    let w = world_with(vec![], |c| {
        c.command_timeout = Duration::from_millis(300);
    });
    let (status, body) = request(w.port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": ["documento lungo, parte 1"]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
}

/// final22, at start: loading Heavy raised the pressure to "warn" itself; the watch unloaded the
/// Heavy it had just loaded with two slots, twice. Pressure right after a load does not count.
#[test]
fn the_pressure_a_load_raises_does_not_unload_the_model_it_loaded() {
    let w = world_with(vec![], |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        c.available_memory = Some(Arc::new(|| Some(80.0)));
        c.pressure = Some(Arc::new(|| Some(2)));
        c.pressure_hold = Duration::from_millis(200);
        c.pressure_settle = Duration::from_secs(60);
    });
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/models/unload").count(), 0);
    assert_eq!(slots_reply(w.port)["models"]["qwen3.6:35b-coding"], 2);
}

/// Impostazioni › Fornitori › Arc, «Questo Mac»: memory, the models' budget, what is free, the
/// loaded models and what each role takes at its slots.
#[test]
fn the_engine_describes_this_mac_for_the_models_page() {
    let w = world_with(vec![], |cfg| {
        cfg.memory_bytes = Some(64 * 1024 * 1024 * 1024);
        cfg.memory_budget_gb = Some(earendel_engine::catalog::models_budget_gb(64 * 1024 * 1024 * 1024));
        cfg.available_memory = Some(Arc::new(|| Some(30.0)));
    });
    let (status, body) = request(w.port, "GET", "/earendel/machine", None);
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert!((v["memory_gb"].as_f64().unwrap() - 68.72).abs() < 0.01, "{v}");
    #[cfg(target_os = "macos")]
    {
        let expected = std::process::Command::new("/usr/sbin/sysctl").args(["-n", "machdep.cpu.brand_string"])
            .output().ok().filter(|o| o.status.success()).and_then(|o| String::from_utf8(o.stdout).ok());
        let brand = expected.as_deref().map(str::trim).filter(|s| !s.is_empty());
        assert_eq!(v.get("chip"), brand.map(Value::from).as_ref());
        let again: Value = serde_json::from_slice(&request(w.port, "GET", "/earendel/machine", None).1).unwrap();
        assert_eq!(again.get("chip"), v.get("chip"));
    }
    #[cfg(not(target_os = "macos"))]
    assert!(v.get("chip").is_none());
    // What macOS gives the GPU on the 64 GiB M2 Max (55.66 GB) less the router's 2 GiB (2026-12-11).
    assert!((v["budget_gb"].as_f64().unwrap() - 53.52).abs() < 0.01, "{v}");
    assert_eq!(v["available_gb"], json!(30.0));
    let roles: Vec<&str> = v["roles"].as_array().unwrap().iter().map(|r| r["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["light", "medium", "heavy"]);
    assert_eq!(v["roles"][0]["gb"], json!(11.09));
    assert!(v["loaded"].is_array() && v["used_gb"].as_f64().is_some(), "{v}");
    assert_eq!(v["runtime"], json!(format!("llama.cpp {}", earendel_engine::LLAMA_CPP_RELEASE)), "the bundled engine's version, for «Motore locale»");
}

/// final26: «Libera adesso 48,8 GB» and «In uso dai modelli 36,4 GB» together on a 68.7 GB Mac
/// (macOS had paged the models out), and swap almost full with no word about it. Free and used
/// together never exceed the Mac; the page learns when swap is almost full.
#[test]
fn this_macs_free_and_used_memory_add_up_and_a_full_swap_is_said() {
    let w = world_with(vec!["qwen3.6-35b-coding"], |cfg| {
        cfg.memory_bytes = Some(64 * 1024 * 1024 * 1024);
        cfg.available_memory = Some(Arc::new(|| Some(60.0)));
        cfg.swap = Some(Arc::new(|| Some((37.74, 38.65))));
    });
    let v: Value = serde_json::from_slice(&request(w.port, "GET", "/earendel/machine", None).1).unwrap();
    let (memory, free, used) = (v["memory_gb"].as_f64().unwrap(), v["available_gb"].as_f64().unwrap(), v["used_gb"].as_f64().unwrap());
    assert!(used > 10.0, "Heavy is loaded: {v}");
    assert!(free + used <= memory + 1e-9, "free {free} + used {used} > the Mac's {memory}: {v}");
    assert!((free - (memory - used)).abs() < 1e-9, "{v}");
    assert_eq!((v["swap_used_gb"].clone(), v["swap_total_gb"].clone(), v["swap_almost_full"].clone()), (json!(37.74), json!(38.65), json!(true)), "{v}");
    let calm = world_with(vec![], |cfg| {
        cfg.memory_bytes = Some(64 * 1024 * 1024 * 1024);
        cfg.available_memory = Some(Arc::new(|| Some(30.0)));
        cfg.swap = Some(Arc::new(|| Some((1.0, 4.0))));
    });
    let v: Value = serde_json::from_slice(&request(calm.port, "GET", "/earendel/machine", None).1).unwrap();
    assert_eq!((v["available_gb"].clone(), v["swap_almost_full"].clone()), (json!(30.0), json!(false)), "{v}");
}

/// final27m: Verifica refused for a full swap that was old and not growing. «Questo Mac» says how
/// much swap grew in the last minute (the stop signal the engine itself uses), null while steady.
#[test]
fn this_mac_says_when_swap_is_growing_and_null_while_it_is_steady() {
    let used = Arc::new(Mutex::new(15.5));
    let read = used.clone();
    let w = world_with(vec![], move |cfg| {
        cfg.memory_bytes = Some(64 * 1024 * 1024 * 1024);
        cfg.available_memory = Some(Arc::new(|| Some(0.0)));
        cfg.swap = Some(Arc::new(move || Some((*read.lock().unwrap(), 16.4))));
    });
    let v: Value = serde_json::from_slice(&request(w.port, "GET", "/earendel/machine", None).1).unwrap();
    assert_eq!(v["swap_growth_gb"], Value::Null, "full but steady: {v}");
    *used.lock().unwrap() = 16.7;
    let v: Value = serde_json::from_slice(&request(w.port, "GET", "/earendel/machine", None).1).unwrap();
    assert!((v["swap_growth_gb"].as_f64().unwrap_or(0.0) - 1.2).abs() < 1e-9, "{v}");
}

/// final26: Verifica Earendel refused for lack of memory and offered nothing to do about it. «Libera
/// memoria» unloads the models no request is using.
#[test]
fn idle_models_leave_memory_on_request() {
    let w = world_with(vec!["qwen3.5-9b"], |_| {});
    let (status, body) = request(w.port, "POST", "/earendel/models/unload-idle", None);
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["unloaded"], json!(["Arc Light"]), "{v}");
    assert!(v["freed_gb"].as_f64().is_some_and(|g| g > 0.0), "{v}");
    assert_eq!(w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.5-9b").count(), 1);
}

#[test]
fn memory_release_blocks_read_ahead_until_a_turn_even_with_plenty_of_room() {
    let w = world_one(Arc::new(Mutex::new(54.0)), Arc::new(Mutex::new(54.0)));
    let status = || serde_json::from_slice::<Value>(&request(w.port, "GET", "/earendel/downloads?startup=1", None).1).unwrap();
    let chat = |msg: &str| request(w.port, "POST", "/api/chat", Some(json!({
        "model":"qwen3.6:35b-coding", "stream":true, "messages":[{"role":"user","content":msg}]
    })));
    assert_eq!(request(w.port, "POST", "/earendel/models/unload-idle", None).0, 200);
    assert_eq!(chat(earendel_engine::prewarm::MARK).0, 200);
    assert!(!w.seen.lock().unwrap().iter().any(|(_, path, _)| path == "/v1/chat/completions"));
    assert_eq!(status()["defer_startup_load"], true);
    assert_eq!(chat("una richiesta reale").0, 200);
    assert_eq!(status()["defer_startup_load"], false);
}

#[test]
fn memory_release_startup_uses_reclaimable_room_instead_of_possible_swap() {
    let ram = Arc::new(Mutex::new(9.0));
    let reading = ram.clone();
    let w = world_plan_loaded(Arc::new(Mutex::new(56.0)), vec![], move |c| {
        c.macos_available = Some(Arc::new(|| Some(56.0)));
        c.reclaimable_memory = Some(Arc::new(move || Some(*reading.lock().unwrap())));
    });
    let status = || serde_json::from_slice::<Value>(&request(w.port, "GET", "/earendel/downloads?startup=1", None).1).unwrap();
    assert!(status()["working"].is_string());
    assert_eq!(status()["defer_startup_load"], true);
    *ram.lock().unwrap() = 56.0;
    assert_eq!(status()["defer_startup_load"], false);
}

/// On the preview Mac, freeing a fallback's memory immediately gave the
/// waiting primary enough room to load. No one had asked for another turn.
#[test]
fn idle_release_holds_the_waiting_primary_until_an_explicit_request() {
    let available = Arc::new(Mutex::new(1.0));
    let w = world_plan_loaded(available.clone(), vec!["qwen3.5-9b"], |_| {});
    let primary = || request(w.port, "POST", "/api/generate", Some(json!({"model":"qwen3.6:35b-coding", "keep_alive":-1})));
    let loads = || w.seen.lock().unwrap().iter().filter(|(_, path, body)|
        path == "/models/load" && body["model"] == "qwen3.6-35b-coding").count();
    let (_, reply) = primary();
    assert_eq!(serde_json::from_slice::<Value>(&reply).unwrap()["done_reason"], "deferred");
    let (status, reply) = request(w.port, "POST", "/earendel/models/unload-idle", None);
    assert_eq!(status, 200);
    assert_eq!(serde_json::from_slice::<Value>(&reply).unwrap()["unloaded"], json!(["Arc Light"]));
    *available.lock().unwrap() = 55.0;
    std::thread::sleep(Duration::from_millis(850));
    assert_eq!(loads(), 0, "A waiting model must not immediately take the memory just released");
    assert_eq!(primary().0, 200);
    assert_eq!(loads(), 1, "The person's next request can load immediately");
}

/// final25, 59:25: Open WebUI's dozens of embedding requests at once were refused by the CPU server,
/// the engine took it for dead and reloaded it three times (the router killed it). A refused
/// connection is asked again before any reload, and requests that fail together reload it once.
#[test]
fn a_busy_embedding_server_is_not_reloaded_and_a_dead_one_is_reloaded_once() {
    let unloads = |w: &World| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3-embedding-4b").count();
    let w = world_with(vec![], |c| {
        c.gone_retry = Duration::from_millis(50);
        c.load_timeout = Duration::from_millis(300);
    });
    let (status, _) = request(w.port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": ["server occupato"]})));
    assert_eq!(status, 200, "the second try answers");
    assert_eq!(unloads(&w), 0, "a busy server is never reloaded");

    let port = w.port;
    let threads: Vec<_> = (0..3).map(|_| std::thread::spawn(move || request(port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": ["server rotto"]}))).0)).collect();
    let statuses: Vec<u16> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    assert!(statuses.iter().all(|s| *s == 500), "{statuses:?}");
    assert_eq!(unloads(&w), 1, "three requests that failed together reload it once");
}

/// A world whose Heavy may take two slots, with plenty of memory, a pressure the test sets, and the
/// slots set before each load recorded; held pressure has already brought Heavy to one slot.
fn capped_world(recover: Duration) -> (World, Arc<Mutex<u32>>, Arc<Mutex<Vec<(String, u32)>>>) {
    let pressure = Arc::new(Mutex::new(1u32));
    let read = pressure.clone();
    let set: Arc<Mutex<Vec<(String, u32)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let w = world_with(vec![], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        c.available_memory = Some(Arc::new(|| Some(80.0)));
        c.pressure = Some(Arc::new(move || Some(*read.lock().unwrap())));
        c.pressure_hold = Duration::from_millis(300);
        c.pressure_settle = Duration::from_millis(100);
        c.pressure_recover = recover;
        c.on_slots = Some(Arc::new(move |id: &str, n: u32| record.lock().unwrap().push((id.to_string(), n))));
    });
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    *pressure.lock().unwrap() = 2;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while slots_reply(w.port)["models"]["qwen3.6:35b-coding"] != 1 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(slots_reply(w.port)["models"]["qwen3.6:35b-coding"], 1, "held pressure brought Heavy to one slot");
    (w, pressure, set)
}

fn wait_for(what: impl Fn() -> bool) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !what() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    what()
}

/// final25: after "memory pressure held 30 s" Heavy stayed at one slot for the whole session. Once
/// the pressure has been normal long enough, an idle Heavy loads again with its two slots.
#[test]
fn heavy_takes_its_second_slot_again_once_the_pressure_has_been_normal() {
    let (w, pressure, set) = capped_world(Duration::from_millis(600));
    *pressure.lock().unwrap() = 1;
    assert!(wait_for(|| set.lock().unwrap().last() == Some(&("qwen3.6-35b-coding".to_string(), 2))), "back to two slots: {:?}", set.lock().unwrap());
    assert_eq!(slots_reply(w.port)["memory_limited"], json!([]));
}

/// final25: the job unloaded Light, and Heavy, capped at one slot, did not take the room. Opening a
/// job lifts the cap for Heavy's next load; since the final build (2026-11-25, «two»: a reload per job
/// for the slot it had) a loaded Heavy is not unloaded for it.
#[test]
fn opening_a_job_lifts_the_one_slot_cap() {
    let (w, pressure, _) = capped_world(Duration::from_secs(3600));
    *pressure.lock().unwrap() = 1;
    let heavy_unloads = |w: &World| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.6-35b-coding").count();
    let before = heavy_unloads(&w);
    let opened: Value = serde_json::from_slice(&host_request(w.port, "POST", "/earendel/job/open", None).1).unwrap();
    assert_eq!(heavy_unloads(&w), before, "the loaded Heavy runs the job as it is: {opened}");
    host_request(w.port, "POST", "/earendel/job/close", None);
}

/// Fornitori › Arc's catalog: every verified offer with badges for this Mac's budget.
#[test]
fn the_catalog_of_equivalent_models_has_badges_for_this_mac() {
    let w = world_with(vec![], |cfg| {
        cfg.memory_budget_gb = Some(earendel_engine::catalog::models_budget_gb(64 * 1024 * 1024 * 1024));
    });
    let (status, body) = request(w.port, "GET", "/earendel/models/catalog", None);
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["verified_on"], "2026-11-01");
    let offers = v["offers"].as_array().unwrap();
    assert_eq!(offers.len(), earendel_engine::offers::OFFERS.len());
    let heavy = offers.iter().find(|o| o["name"] == "Qwen3.6 35B-A3B").unwrap();
    // The fake world's Heavy file is a few bytes, so the margin is the whole measure (40.3 GB): beside Light with
    // its picture projector and head (6.87) it fits the 53.5 GB budget of 64 GiB (2026-12-11; not the 46.4 of before).
    assert_eq!((heavy["role"].clone(), heavy["fits"].clone()), (json!("heavy"), json!(true)), "{heavy}");
    assert!(heavy["need_gb"].as_f64().unwrap() > 21.0 && heavy["badges"][0] == "Ci sta sul tuo Mac");
    assert!(heavy["source"].as_str().unwrap().starts_with("https://huggingface.co/ggml-org/Qwen3.6-35B-A3B-GGUF/blob/"));
    let medium = offers.iter().find(|o| o["name"] == "Qwen3.8 27B").unwrap();
    assert_eq!((medium["arc_level"].clone(), medium["in_use"].clone()), (Value::Null, json!(false)), "Arc Medium is not on this Mac: {medium}");
}

/// bug060 A1 (founder, 2026-12-09): Settings › Models said Qwen4 35B-A3B «Not downloaded» whenever it was not in
/// memory, its three parts and MTP head on the SSD: a catalog model without an offer was never «on disk». Each
/// choice says whether all its files are there, and on which disk.
#[test]
fn every_catalog_choice_says_whether_its_files_are_on_disk() {
    let w = world_with(vec![], |cfg| {
        cfg.memory_budget_gb = Some(earendel_engine::catalog::models_budget_gb(64 << 30));
        let pinned = Catalog::pinned();
        let qwen4 = pinned.entries.iter().find(|e| e.title() == "Qwen4 35B-A3B").unwrap();
        for f in qwen4.hf_files() {
            let path = f.path(&cfg.store.own);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            // Sparse: the size the catalog pins, no bytes written.
            std::fs::File::create(&path).unwrap().set_len(f.size).unwrap();
            std::fs::write(path.with_extension("gguf.sha256"), &f.sha256).unwrap();
        }
    });
    let v: Value = serde_json::from_slice(&request(w.port, "GET", "/earendel/models/catalog", None).1).unwrap();
    let choice = |title: &str| v["choices"].as_array().unwrap().iter().find(|c| c["title"] == title).cloned().unwrap();
    let qwen4 = choice("Qwen4 35B-A3B");
    assert_eq!((qwen4["on_disk"].clone(), qwen4["disk"].clone()), (json!(true), json!("mac")), "{qwen4}");
    assert!(qwen4["path"].as_str().unwrap().ends_with("Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf"), "{qwen4}");
    let inkling = choice("Inkling 2 Mini");
    assert_eq!(inkling["on_disk"], json!(false), "{inkling}");
}

/// final27 (2026-11-02): «Qwen3.8 27B · Il modello di Arc Medium» offered «Scarica · 19,6 GB» while
/// Arc Medium was on the Mac, «scaricato, pronto all'uso». Arc's own file is another GGUF of the same
/// model (Ollama's, 16,8 GB), so the catalog's folder never has it: the offer says the level has it.
#[test]
fn the_catalog_does_not_offer_the_model_an_arc_level_already_has() {
    let w = world_with(vec![], |cfg| {
        let ollama = FakeOllama::new(cfg.store.ollama.as_ref().unwrap());
        let medium = ollama.model_v2("qwen3.8", "27b", b"M", Some(b"MP"), json!({}));
        cfg.catalog.entries.push(Entry::new("qwen3.8:27b", Role::Medium, "qwen3.8", "27b-q4_K_M", &medium.manifest));
    });
    let v: Value = serde_json::from_slice(&request(w.port, "GET", "/earendel/models/catalog", None).1).unwrap();
    let offer = |name: &str| v["offers"].as_array().unwrap().iter().find(|o| o["name"] == name).cloned().unwrap();
    // Arc Medium's own model (Qwen3.8 27B since 2026-11-29) stands for the level that has it.
    let medium = offer("Qwen3.8 27B");
    assert_eq!((medium["arc_level"].clone(), medium["in_use"].clone(), medium["installed"].clone()), (json!("medium"), json!(true), json!(false)), "{medium}");
    // The Medium it replaced is a choice again, downloadable.
    let before = offer("Gemma 4 26B-A4B");
    assert_eq!((before["arc_level"].clone(), before["in_use"].clone()), (Value::Null, json!(false)), "{before}");
    // Arc Heavy's model is the registry's Q8_0 build: the Q4_K_M file is a different one, still offered.
    let heavy = offer("Qwen3.6 35B-A3B");
    assert_eq!((heavy["arc_level"].clone(), heavy["in_use"].clone()), (Value::Null, json!(false)), "{heavy}");
    // Settings › Models lists every catalog model, most capable first (catalog.rs `choices`).
    let choices: Vec<&str> = v["choices"].as_array().unwrap().iter().map(|c| c["title"].as_str().unwrap()).collect();
    assert_eq!(choices.first().copied(), Some("Qwen4 35B-A3B"));
    assert_eq!(choices.len(), 7);
}

/// «Usa per» through the engine: admin only, the file checked and its fit said before anything is
/// saved, the choice in model-engine.json, «reset» back to Arc's own model. A free level changes at
/// once: its model leaves memory and the preset follows the new catalog; during a job the change
/// waits and is applied as soon as the job ends.
#[test]
fn a_level_takes_a_gguf_only_from_earendels_settings_and_only_when_it_fits() {
    let dir = std::env::temp_dir().join(format!("use-for-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let settings = dir.join("model-engine.json");
    let file = dir.join("m.gguf");
    // A tiny GGUF: llama, 4096 tokens of context, a small attention.
    let mut b = b"GGUF".to_vec();
    b.extend(3u32.to_le_bytes());
    b.extend(0u64.to_le_bytes());
    let meta: [(&str, Option<&str>, u32); 6] = [("general.name", Some("Example Model"), 0), ("general.architecture", Some("llama"), 0), ("llama.context_length", None, 4096), ("llama.block_count", None, 4),
                                                ("llama.attention.head_count_kv", None, 2), ("llama.attention.key_length", None, 64)];
    b.extend((meta.len() as u64).to_le_bytes());
    for (k, s, n) in meta {
        b.extend((k.len() as u64).to_le_bytes());
        b.extend(k.as_bytes());
        match s {
            Some(s) => { b.extend(8u32.to_le_bytes()); b.extend((s.len() as u64).to_le_bytes()); b.extend(s.as_bytes()); }
            None => { b.extend(4u32.to_le_bytes()); b.extend(n.to_le_bytes()); }
        }
    }
    std::fs::write(&file, b).unwrap();
    let (s2, d2) = (settings.clone(), dir.clone());
    let presets: Arc<Mutex<Vec<Option<std::path::PathBuf>>>> = Arc::new(Mutex::new(vec![]));
    let record = presets.clone();
    let w = world_with(vec![], move |cfg| {
        cfg.on_catalog = Some(Arc::new(move |c: &Catalog| {
            record.lock().unwrap().push(c.entries.iter().find(|e| e.role == Role::Heavy).and_then(|e| e.file.as_ref()).map(|f| f.gguf.clone()));
        }));
        cfg.settings_file = Some(s2.clone());
        cfg.memory_bytes = Some(64 << 30);
        cfg.cloud = Some(Arc::new(earendel_engine::cloud::Cloud::new(&d2, Box::new(earendel_engine::cloud::keys::MemoryKeys::default()), "admin-0123456789abcdef".into())));
    });
    let admin = [("X-Earendel-Admin", "admin-0123456789abcdef")];
    let body = json!({"role": "heavy", "gguf": file});
    assert_eq!(request_with(w.port, "POST", "/earendel/models/use", Some(body.clone()), &[]).0, 403, "admin only");
    let (status, reply) = request_with(w.port, "POST", "/earendel/models/use", Some(body), &admin);
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&reply));
    let v: Value = serde_json::from_slice(&reply).unwrap();
    assert_eq!((v["architecture"].clone(), v["ctx"].clone(), v["applied"].clone()), (json!("llama"), json!(4096), json!(true)));
    let saved: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    assert_eq!(saved["roles"]["heavy"]["gguf"], json!(file));
    assert_eq!(presets.lock().unwrap().as_slice(), [Some(file.clone())], "the preset follows at once");
    let heavy_unloads = |w: &World| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.6-35b-coding").count();
    assert_eq!(heavy_unloads(&w), 1, "the level's old model leaves memory");
    let machine: Value = serde_json::from_slice(&request(w.port, "GET", "/earendel/machine", None).1).unwrap();
    assert_eq!(machine["roles"][2]["file"], json!(file), "the engine counts the new file's memory: {machine}");
    // final26: the Arc Heavy card (Modelli di Arc, from /earendel/downloads) still named the old
    // model and its file after «Usa per»: it follows the level's model now, keeping its catalog name.
    let downloads: Value = serde_json::from_slice(&request(w.port, "GET", "/earendel/downloads", None).1).unwrap();
    let heavy = downloads["models"].as_array().unwrap().iter().find(|m| m["role"] == "heavy").cloned().unwrap();
    assert_eq!((heavy["name"].clone(), heavy["model"].clone(), heavy["path"].clone(), heavy["ctx"].clone()),
               (json!("qwen3.6:35b-coding"), json!("m"), json!(file), json!(4096)), "{heavy}");
    assert_eq!(heavy["usable"], json!(true), "{heavy}");
    let (_, effort) = request(w.port, "GET", "/earendel/reasoning", None);
    let effort: Value = serde_json::from_slice(&effort).unwrap();
    let (status, answer) = request(w.port, "POST", "/api/chat", Some(json!({
        "model": heavy["name"], "stream": false, "options": {"earendel_turn": "custom-file"},
        "messages": [{"role": "user", "content": "hello"}]
    })));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&answer));
    let (_, record) = request(w.port, "GET", "/earendel/reasoning/applied?turn=custom-file", None);
    let record: Value = serde_json::from_slice(&record).unwrap();
    assert_eq!(record["turns"]["custom-file"]["model"], "Example Model");
    assert_eq!(effort["models"]["qwen3.6:35b-coding"]["title"], record["turns"]["custom-file"]["model"]);
    assert_eq!(heavy["title"], record["turns"]["custom-file"]["model"]);
    std::fs::write(dir.join("bad.gguf"), b"nope").unwrap();
    let (status, reply) = request_with(w.port, "POST", "/earendel/models/use", Some(json!({"role": "heavy", "gguf": dir.join("bad.gguf")})), &admin);
    assert!(status == 400 && String::from_utf8_lossy(&reply).contains("GGUF"), "{}", String::from_utf8_lossy(&reply));
    host_request(w.port, "POST", "/earendel/job/open", None);
    let (status, reply) = request_with(w.port, "POST", "/earendel/models/use", Some(json!({"role": "heavy", "reset": true})), &admin);
    assert_eq!(status, 200);
    assert_eq!(serde_json::from_slice::<Value>(&reply).unwrap()["applied"], json!(false), "a job is running: the change waits");
    let saved: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    assert!(saved["roles"].get("heavy").is_none(), "back to Arc's own model: {saved}");
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(presets.lock().unwrap().len(), 1, "nothing changes under the job");
    host_request(w.port, "POST", "/earendel/job/close", None);
    let t = std::time::Instant::now();
    while presets.lock().unwrap().len() < 2 && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(presets.lock().unwrap().last(), Some(&None), "applied when the job ends: Arc's own model");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn uncertain_prompt_with_unavailable_tokenizer_never_starts_generation() {
    let w = world(vec!["tokenizer-unavailable"]);
    let messages: Vec<_> = (0..20).map(|i| json!({"role":"user", "content":format!("Observation {i}")})).collect();
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({
        "model":"qwen3.5:9b", "stream":false, "messages":messages
    })));
    assert_eq!(status, 502, "{}", String::from_utf8_lossy(&body));
    let seen = w.seen.lock().unwrap();
    assert_eq!(seen.iter().filter(|(_,path,_)| path == "/v1/chat/completions/input_tokens").count(), 1);
    assert!(!seen.iter().any(|(_,path,_)| path == "/v1/chat/completions"));
}

/// The fixture tokenizer counts one token per four bytes. Exercise both sides of each
/// boundary, including the normal 32K window, through the same HTTP route as a real chat.
#[test]
fn the_automatic_answer_reserve_scales_to_the_served_window() {
    for (ctx, input_tokens) in [(4096, 3072), (8192, 6144), (16384, 12288), (32768, 28672)] {
        let w = world_with(vec![], |cfg| {
            cfg.catalog.entries.iter_mut().find(|e| e.role == Role::Heavy).unwrap().ctx = ctx;
        });
        let ask = |text: &str, options: Value| request(w.port, "POST", "/api/chat", Some(json!({
            "model": "qwen3.6:35b-coding", "stream": false, "options": options,
            "messages": [{"role": "user", "content": text}]
        })));
        let (status, answer) = ask(&"x".repeat(4 * input_tokens), json!({}));
        assert_eq!(status, 200, "window {ctx}: {}", String::from_utf8_lossy(&answer));
        let seen = w.seen.lock().unwrap();
        let upstream = &seen.iter().rev().find(|(_, path, _)| path == "/v1/chat/completions").unwrap().2;
        assert_eq!(upstream["max_tokens"], ctx, "the default ceiling still uses the served window");
        drop(seen);
        let completions = || w.seen.lock().unwrap().iter().filter(|(_, path, _)| path == "/v1/chat/completions").count();
        let before_refusals = completions();
        assert_eq!(ask(&"x".repeat(4 * input_tokens + 1), json!({})).0, 413);
        assert_eq!(completions(), before_refusals, "refused prompts never start generation");
        if ctx == 4096 {
            assert_eq!(ask("hello", json!({"num_predict": 4096})).0, 413, "an explicit reservation still applies");
            assert_eq!(ask("hello", json!({"num_predict": 32})).0, 200);
            assert_eq!(request(w.port, "POST", "/api/generate", Some(json!({
                "model": "qwen3.6:35b-coding", "prompt": "hello", "stream": false
            }))).0, 200);
        }
    }
}

/// A tiny llama GGUF (4096 tokens of context, a small attention), enough for «Usa per».
/// 2026-11-24: the founder set this Mac's models' budget to 45 GB (`memory_reserve_gb` 23.719 on 64 GiB). The
/// plan and /earendel/machine honoured it, but «Usa per» and the inspection of a file measured the room with
/// the default reserve (41.2 GB): a 42.1 GB Heavy file was refused although the budget holds it. Every
/// path uses the configured budget: the file is taken, and loads with one slot.
#[test]
fn a_configured_budget_lets_use_for_take_a_heavy_file_that_fits_it() {
    let dir = std::env::temp_dir().join(format!("use-for-budget-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("big.gguf");
    tiny_gguf(&file);
    let settings = dir.join("model-engine.json");
    let budget = earendel_engine::plan::budget_gb(64 << 30, Some(23.719));
    assert!((budget - 45.0).abs() < 0.01, "{budget}");
    let set: Arc<Mutex<Vec<(String, u32)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let (s2, d2) = (settings.clone(), dir.clone());
    let w = world_with(vec![], move |cfg| {
        for e in &mut cfg.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        cfg.settings_file = Some(s2.clone());
        cfg.memory_bytes = Some(64 << 30);
        cfg.memory_budget_gb = Some(budget);
        cfg.one_model = true;
        cfg.available_memory = Some(Arc::new(|| Some(60.0)));
        cfg.measure = Some(Arc::new(|_: &earendel_engine::role_files::RoleFile, _: &str, tried: &[(u32, u32)]| {
            Ok(tried.iter().map(|&(ctx, ubatch)| earendel_engine::role_files::Measured { ctx, ubatch, gb: 42.1, context_gb: 4.7 }).collect())
        }));
        cfg.on_slots = Some(Arc::new(move |id: &str, n: u32| record.lock().unwrap().push((id.to_string(), n))));
        cfg.cloud = Some(Arc::new(earendel_engine::cloud::Cloud::new(&d2, Box::new(earendel_engine::cloud::keys::MemoryKeys::default()), "admin-0123456789abcdef".into())));
    });
    let admin = [("X-Earendel-Admin", "admin-0123456789abcdef")];
    let (status, reply) = request_with(w.port, "POST", "/earendel/models/inspect", Some(json!({"gguf": file})), &admin);
    let v: Value = serde_json::from_slice(&reply).unwrap_or(Value::Null);
    assert_eq!((status, v["fits"]["heavy"].clone()), (200, json!(true)), "{}", String::from_utf8_lossy(&reply));
    let (status, reply) = request_with(w.port, "POST", "/earendel/models/use", Some(json!({"role": "heavy", "gguf": file})), &admin);
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&reply));
    let (_, effort) = request(w.port, "GET", "/earendel/reasoning", None);
    let effort: Value = serde_json::from_slice(&effort).unwrap();
    assert_eq!(effort["models"]["qwen3.6:35b-coding"]["title"], "big", "GGUF without a declared name uses the filename");
    let machine: Value = serde_json::from_slice(&request(w.port, "GET", "/earendel/machine", None).1).unwrap();
    assert!((machine["budget_gb"].as_f64().unwrap() - 45.0).abs() < 0.01, "{machine}");
    let (_, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["done_reason"], "load", "{v}");
    assert_eq!(set.lock().unwrap().last().cloned(), Some(("qwen3.6-35b-coding".to_string(), 1)), "42.1 + 4.7 at two slots is past 45");
    let _ = std::fs::remove_dir_all(&dir);
}

fn tiny_gguf(path: &std::path::Path) {
    let mut b = b"GGUF".to_vec();
    b.extend(3u32.to_le_bytes());
    b.extend(0u64.to_le_bytes());
    let meta: [(&str, Option<&str>, u32); 5] = [("general.architecture", Some("llama"), 0), ("llama.context_length", None, 4096), ("llama.block_count", None, 4),
                                                ("llama.attention.head_count_kv", None, 2), ("llama.attention.key_length", None, 64)];
    b.extend((meta.len() as u64).to_le_bytes());
    for (k, s, n) in meta {
        b.extend((k.len() as u64).to_le_bytes());
        b.extend(k.as_bytes());
        match s {
            Some(s) => { b.extend(8u32.to_le_bytes()); b.extend((s.len() as u64).to_le_bytes()); b.extend(s.as_bytes()); }
            None => { b.extend(4u32.to_le_bytes()); b.extend(n.to_le_bytes()); }
        }
    }
    b.extend(vec![0u8; 2048]);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b).unwrap();
}

#[test]
fn removal_protects_base_weights_and_companions_even_under_offers() {
    use earendel_engine::catalog::HfFile;
    let settings = scratch("base-model-removal").join("settings.json");
    let own = Arc::new(Mutex::new(std::path::PathBuf::new()));
    let (own2, settings2) = (own.clone(), settings.clone());
    let w = world_with(vec![], move |cfg| {
        *own2.lock().unwrap() = cfg.store.own.clone();
        let mut base = cfg.catalog.clone();
        let entry = base.entries.iter_mut().find(|e| e.role == Role::Heavy).unwrap();
        entry.hf = Some(HfFile::new("org/base", "fixture", "base.gguf", 12, "invalid-fixture"));
        entry.draft = Some(HfFile::new("org/shared", "fixture", "next.gguf", 12, "invalid-fixture"));
        cfg.catalog_base = Some(base);
        let light = cfg.catalog.entries.iter_mut().find(|e| e.role == Role::Light).unwrap();
        light.file = Some(earendel_engine::role_files::RoleFile {
            gguf: cfg.store.own.join("elsewhere.gguf"), mmproj: Some(cfg.store.own.join("offers/org--other/mmproj-shared.gguf")), draft: None, mtp: false
        });
        cfg.cloud = Some(Arc::new(earendel_engine::cloud::Cloud::new(settings2.parent().unwrap(),
            Box::new(earendel_engine::cloud::keys::MemoryKeys::default()), "admin-0123456789abcdef".into())));
        cfg.settings_file = Some(settings2);
    });
    let offers = own.lock().unwrap().join("offers");
    let remove = |path: &std::path::Path| request_with(w.port, "POST", "/earendel/models/remove",
        Some(json!({"gguf":path})), &[("X-Earendel-Admin", "admin-0123456789abcdef")]).0;
    for name in ["org--base/base.gguf", "org--shared/next.gguf"] {
        let path = offers.join(name);
        tiny_gguf(&path);
        assert_eq!(remove(&path), 400, "even an incomplete base model or draft is owned by the role");
        assert!(path.exists());
    }
    let folder = offers.join("org--other");
    let optional = folder.join("alternative.gguf");
    let shared = folder.join("mmproj-shared.gguf");
    tiny_gguf(&optional);
    tiny_gguf(&shared);
    std::fs::write(shared.with_extension("gguf.sha256"), "receipt").unwrap();
    let extra = folder.join("unrelated.txt");
    std::fs::write(&extra, "unrelated").unwrap();
    assert_eq!(remove(&optional), 200);
    assert!(!optional.exists());
    assert!(shared.exists() && shared.with_extension("gguf.sha256").exists() && extra.exists());
    assert!(!settings.exists(), "refusals never change the role assignment");
}

#[test]
fn preview_manual_hugging_face_downloads_are_private_after_restart_and_only_private_files_can_leave() {
    use std::{fs, path::PathBuf};
    let root = scratch("preview-hf");
    let support = root.join("support");
    fs::create_dir(&support).unwrap();
    let shared = root.join("shared");
    let shared_file = shared.join("offers/org--Tiny/Tiny.gguf");
    tiny_gguf(&shared_file);
    let bytes = fs::read(&shared_file).unwrap();
    let digest = common::digest(&bytes);
    fs::write(shared_file.with_extension("gguf.sha256"), &digest).unwrap();
    let snapshot = common::tree_snapshot(&shared);
    let (hf, _) = fake_hugging_face(bytes.clone(), "ok");
    let launch = || world_with(vec![], |cfg| {
        cfg.settings_file = Some(support.join("model-engine.json"));
        cfg.store.own = shared.clone();
        cfg.read_only_models = true;
        cfg.memory_bytes = Some(64 << 30);
        cfg.offers_base = hf.clone();
    });
    let download = "/earendel/models/download";
    let remove = "/earendel/models/remove";
    let found = |w: &World| -> Value {
        serde_json::from_slice(&request(w.port, "GET", "/earendel/models/found", None).1).unwrap()
    };
    let spec = |file: &str| json!({"file":file, "size_bytes":bytes.len(), "sha256":digest});
    let mut single = spec("Tiny.gguf");
    single["repo"] = json!("org/Tiny");
    single["revision"] = json!("a".repeat(40));
    let mut split = single.clone();
    split["file"] = json!("Q8/Tiny-00001-of-00002.gguf");
    split["parts"] = json!([spec("Q8/Tiny-00001-of-00002.gguf"), spec("Q8/Tiny-00002-of-00002.gguf")]);
    let w = launch();
    assert_eq!(request(w.port, "POST", download, Some(single.clone())).0, 403);
    let mut external = single.clone();
    external["external"] = json!(true);
    for (url, body) in [
        (download, external), (download, json!({"role":"heavy"})), (download, json!({"model":"qwen3.5:9b"})),
        (download, json!({"file":"Tiny.gguf"})), (remove, json!({"gguf":shared_file})),
        ("/earendel/models/external", json!({})), ("/api/copy", json!({})), ("/api/pull", json!({})),
    ] {
        assert_eq!(host_request(w.port, "POST", url, Some(body)).0, 403, "{url}");
    }
    assert_eq!(host_request(w.port, "DELETE", "/api/delete", Some(json!({}))).0, 403);
    for body in [single, split] {
        let (status, reply) = host_request(w.port, "POST", download, Some(body));
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&reply));
    }
    for _ in 0..200 {
        if found(&w)["found"].as_array().unwrap().len() == 3 { break; }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(found(&w)["found"].as_array().unwrap().len(), 3);
    drop(w);
    let w = launch();
    let rows = found(&w);
    let files: Vec<_> = rows["found"].as_array().unwrap().iter().map(|r| PathBuf::from(r["path"].as_str().unwrap())).collect();
    assert_eq!(files.len(), 3, "{rows}");
    assert!(files.contains(&shared_file));
    for path in files.iter().filter(|p| **p != shared_file) {
        assert!(path.canonicalize().unwrap().starts_with(support.canonicalize().unwrap().join("preview-downloads")));
        let body = json!({"gguf":path, "role":"heavy"});
        for url in ["/earendel/models/inspect", "/earendel/models/use"] {
            let (status, reply) = host_request(w.port, "POST", url, Some(body.clone()));
            assert_eq!(status, 200, "{url}: {}", String::from_utf8_lossy(&reply));
        }
        let split = earendel_engine::offer_downloads::split_parts(path).is_some();
        if split { host_request(w.port, "POST", "/earendel/job/open", None); }
        let (status, reply) = host_request(w.port, "POST", remove, Some(body));
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&reply));
        if split {
            assert_eq!(serde_json::from_slice::<Value>(&reply).unwrap()["waiting"], true);
            assert!(path.exists());
            host_request(w.port, "POST", "/earendel/job/close", None);
            for _ in 0..100 {
                if !path.parent().unwrap().exists() { break; }
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(!path.parent().unwrap().exists(), "all private shards removed after the job ends");
        }
        assert!(!path.exists());
    }
    assert_eq!(found(&w)["found"].as_array().unwrap().len(), 1);
    assert_eq!(common::tree_snapshot(&shared), snapshot);
    assert_eq!(fs::read(shared_file).unwrap(), bytes);
}

#[cfg(unix)]
#[test]
fn preview_manual_hugging_face_downloads_refuse_links_to_shared_weights_and_unowned_files() {
    use std::{fs, os::unix::fs::symlink};
    let root = scratch("preview-hf-links");
    let support = root.join("support");
    fs::create_dir(&support).unwrap();
    let shared = root.join("shared");
    let shared_file = shared.join("offers/org--Tiny/Tiny.gguf");
    tiny_gguf(&shared_file);
    let bytes = fs::read(&shared_file).unwrap();
    let w = world_with(vec![], |cfg| {
        cfg.settings_file = Some(support.join("model-engine.json"));
        cfg.store.own = shared.clone();
        cfg.read_only_models = true;
        cfg.offers_base = "http://127.0.0.1:1".into();
    });
    let body = json!({"file":"Tiny.gguf","repo":"org/Tiny","revision":"a".repeat(40),
                      "size_bytes":bytes.len(),"sha256":common::digest(&bytes)});
    let reject = || {
        let (status, reply) = host_request(w.port, "POST", "/earendel/models/download", Some(body.clone()));
        assert!(matches!(status, 400 | 403), "{status} {}", String::from_utf8_lossy(&reply));
    };
    let private = support.join("preview-downloads");
    let folder = private.join("offers/org--Tiny");
    for (link, target) in [(&private, &shared), (&private.join("offers"), &shared.join("offers")), (&folder, &shared.join("offers/org--Tiny"))] {
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(target, link).unwrap();
        reject();
        fs::remove_file(link).unwrap();
    }
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Tiny.gguf");
    for ext in ["gguf", "gguf.sha256", "gguf.selection.tmp", "gguf.part"] {
        let link = file.with_extension(ext);
        symlink(&shared_file, &link).unwrap();
        reject();
        fs::remove_file(&link).unwrap();
        fs::hard_link(&shared_file, &link).unwrap();
        reject();
        fs::remove_file(link).unwrap();
    }
    tiny_gguf(&file);
    assert_eq!(host_request(w.port, "POST", "/earendel/models/remove", Some(json!({"gguf":file}))).0, 403);
    assert!(file.exists());
    assert_eq!(fs::read(shared_file).unwrap(), bytes);
}

#[test]
fn preview_manual_catalog_is_separate_and_reports_only_shared_files_as_borrowed() {
    use earendel_engine::{offer_downloads::folder, offers::OFFERS};
    use std::{fs, path::Path};
    let root = scratch("preview-catalog");
    let support = root.join("support");
    fs::create_dir(&support).unwrap();
    let shared = root.join("shared");
    let private = support.join("preview-catalog");
    let offer = OFFERS.iter().find(|o| o.file == "Nanbeige4.3-3B-Q8_0.gguf").unwrap();
    let borrowed = OFFERS.iter().find(|o| o.file == "K2-Horizon-4B-Q8_0.gguf").unwrap();
    // Simulate previously verified receipts with sparse files. No real weights.
    let install = |root: &Path, o: &earendel_engine::offers::Offer| {
        let dir = folder(root, o);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(o.file);
        fs::File::create(&path).unwrap().set_len(o.size_bytes).unwrap();
        fs::write(path.with_extension("gguf.sha256"), o.sha256).unwrap();
        path
    };
    let shared_file = install(&shared, borrowed);
    let snapshot = common::tree_snapshot(&shared);
    let (hf, _) = fake_hugging_face(vec![], "missing");
    let w = world_with(vec![], |cfg| {
        cfg.settings_file = Some(support.join("model-engine.json"));
        cfg.store.own = shared.clone();
        cfg.read_only_models = true;
        cfg.offers_base = hf;
    });
    let get = |url: &str| serde_json::from_slice::<Value>(&request(w.port, "GET", url, None).1).unwrap();
    let catalog = || get("/earendel/models/catalog");
    let row = |file: &str| catalog()["offers"].as_array().unwrap().iter().find(|o| o["file"] == file).unwrap().clone();
    assert_eq!(catalog()["preview_private"], true);
    assert!(get("/earendel/machine")["hf_disk_free_gb"].is_number());
    assert_eq!(row(borrowed.file)["borrowed"], true);
    assert_eq!(row(offer.file)["installed"], false);
    let download = "/earendel/models/download";
    let remove = "/earendel/models/remove";
    assert_eq!(host_request(w.port, "POST", remove, Some(json!({"gguf":shared_file}))).0, 403);
    assert_eq!(request(w.port, "POST", download, Some(json!({"file":offer.file}))).0, 403);
    for extra in [json!({"external":true}), json!({"role":"light"}), json!({"model":"light"})] {
        let mut bad = extra;
        bad["file"] = json!(offer.file);
        assert_eq!(host_request(w.port, "POST", download, Some(bad)).0, 403);
    }
    let (status, reply) = host_request(w.port, "POST", download, Some(json!({"file":offer.file})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&reply));
    for _ in 0..100 {
        if row(offer.file)["download"]["state"] == "failed" { break; }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(row(offer.file)["download"]["state"], "failed");
    assert!(folder(&private, offer).is_dir(), "the local 404 was attempted in the private store");
    assert_eq!(row(offer.file)["installed"], false);
    let local = install(&private, offer);
    assert_eq!(row(offer.file)["installed"], true);
    assert_ne!(row(offer.file)["borrowed"], true);
    assert_eq!(row(offer.file)["path"], json!(local.canonicalize().unwrap()));
    assert_eq!(row(offer.file)["disk"], "mac");
    assert_eq!(get("/earendel/models/found")["found"], json!([]));
    let path = local.canonicalize().unwrap();
    assert_eq!(host_request(w.port, "POST", remove, Some(json!({"gguf":path}))).0, 200);
    assert!(!local.exists());
    assert_eq!(row(offer.file)["installed"], false);
    assert_eq!(common::tree_snapshot(&shared), snapshot);
    fs::remove_dir_all(&root).unwrap();
}

/// «Rimuovi» (Fornitori › Arc): a downloaded model is deleted with its SHA-256 and its folder; one in
/// use sends its level back to Arc's own model first, at once when free and after the job otherwise;
/// a file Earendel did not download (added from the Mac, Arc's own blobs) is never deleted.
#[test]
fn a_downloaded_model_is_removed_and_a_level_using_it_goes_back_first() {
    let dir = std::env::temp_dir().join(format!("remove-model-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let settings = dir.join("model-engine.json");
    let own: Arc<Mutex<std::path::PathBuf>> = Arc::new(Mutex::new(Default::default()));
    let (s2, d2, o2) = (settings.clone(), dir.clone(), own.clone());
    let w = world_with(vec![], move |cfg| {
        *o2.lock().unwrap() = cfg.store.own.clone();
        cfg.settings_file = Some(s2.clone());
        cfg.memory_bytes = Some(64 << 30);
        cfg.cloud = Some(Arc::new(earendel_engine::cloud::Cloud::new(&d2, Box::new(earendel_engine::cloud::keys::MemoryKeys::default()), "admin-0123456789abcdef".into())));
    });
    let admin = [("X-Earendel-Admin", "admin-0123456789abcdef")];
    let models = own.lock().unwrap().clone();
    let folder = models.join("offers").join("org--Some-GGUF");
    let (a, b) = (folder.join("a-Q4_K_M.gguf"), folder.join("b-Q4_K_M.gguf"));
    for f in [&a, &b] {
        tiny_gguf(f);
        std::fs::write(f.with_extension("gguf.sha256"), "0".repeat(64)).unwrap();
    }
    std::fs::write(folder.join("mmproj-x.gguf"), b"p").unwrap();
    let remove = |gguf: &std::path::Path| {
        let (status, reply) = request_with(w.port, "POST", "/earendel/models/remove", Some(json!({"gguf": gguf})), &admin);
        (status, serde_json::from_slice::<Value>(&reply).unwrap_or(Value::Null))
    };
    assert_eq!(request_with(w.port, "POST", "/earendel/models/remove", Some(json!({"gguf": a})), &[]).0, 403, "admin only");
    // Not in use: gone with its SHA-256; the projector stays for the model left beside it.
    let (status, v) = remove(&a);
    assert_eq!(status, 200, "{v}");
    assert!(v["removed"] == json!(true) && v["freed_bytes"].as_u64().unwrap() > 0, "{v}");
    assert!(!a.exists() && !a.with_extension("gguf.sha256").exists() && folder.join("mmproj-x.gguf").exists() && b.exists());
    // In use by Heavy while a job runs: Heavy goes back after the job, then the file goes.
    assert_eq!(request_with(w.port, "POST", "/earendel/models/use", Some(json!({"role": "heavy", "gguf": b})), &admin).0, 200);
    host_request(w.port, "POST", "/earendel/job/open", None);
    let (status, v) = remove(&b);
    assert!(status == 200 && v["waiting"] == json!(true) && v["role"] == json!("heavy"), "{v}");
    assert!(b.exists(), "kept while the job runs");
    let saved: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    assert!(saved["roles"].get("heavy").is_none(), "the choice is gone at once: {saved}");
    host_request(w.port, "POST", "/earendel/job/close", None);
    let t = std::time::Instant::now();
    while folder.exists() && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!folder.exists(), "the last model gone: the projector and the folder too");
    let machine: Value = serde_json::from_slice(&request(w.port, "GET", "/earendel/machine", None).1).unwrap();
    assert!(machine["roles"][2]["file"].is_null() && machine["disk_free_gb"].as_f64().is_some(), "Heavy is Arc's own again; the disk's free space: {machine}");
    // Not Earendel's: refused, the file stays.
    let mine = dir.join("Desktop").join("mine.gguf");
    tiny_gguf(&mine);
    let (status, v) = remove(&mine);
    assert!(status == 400 && v["error"].as_str().unwrap_or("").contains("solo i modelli che ha scaricato"), "{v}");
    assert!(mine.exists(), "a file added from the Mac is never deleted");
    let _ = std::fs::remove_dir_all(&dir);
}

/// [`request`] with extra headers.
fn request_with(port: u16, method: &str, path: &str, body: Option<Value>, headers: &[(&str, &str)]) -> (u16, Vec<u8>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let b = body.map(|b| b.to_string()).unwrap_or_default();
    let extra: String = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
    write!(s, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len()).unwrap();
    let mut raw = vec![];
    s.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let status = text.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let body = raw.windows(4).position(|w| w == b"\r\n\r\n").map(|i| raw[i + 4..].to_vec()).unwrap_or_default();
    (status, body)
}

/// final25: on the CPU an attached document of 17 thousand tokens took 3 minutes to index, and the
/// answer went out with the whole document meanwhile. The documents model goes on the GPU when its
/// room fits beside the loaded models without unloading any; otherwise it stays on the CPU.
#[test]
fn the_documents_model_goes_on_the_gpu_only_when_it_fits_without_unloading_anything() {
    let placed = |budget: f64| -> (Vec<(String, bool)>, usize) {
        let calls: Arc<Mutex<Vec<(String, bool)>>> = Arc::new(Mutex::new(vec![]));
        let record = calls.clone();
        let w = world_with(vec![], move |c| {
            c.memory_budget_gb = Some(budget);
            c.available_memory = Some(Arc::new(|| Some(80.0)));
            c.on_placement = Some(Arc::new(move |id: &str, cpu: bool| record.lock().unwrap().push((id.to_string(), cpu))));
        });
        request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
        request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
        let (status, _) = request(w.port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": ["documento"]})));
        assert_eq!(status, 200);
        let unloads = w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/models/unload").count();
        let got = calls.lock().unwrap().clone();
        (got, unloads)
    };
    let (roomy, unloads) = placed(60.0);
    assert_eq!(roomy, vec![("qwen3-embedding-4b".to_string(), false)], "room beside Heavy and Light: on the GPU");
    assert_eq!(unloads, 0);
    let (tight, unloads) = placed(38.0);
    assert!(tight.is_empty(), "no room without unloading: it stays on the CPU, {tight:?}");
    assert_eq!(unloads, 0, "nothing is unloaded for it");
}

/// 0.5.0 beside Qwen4 (engine.log 2026-12-05: «qwen3-embedding-4b loads for a request (3.8 GB on the
/// CPU; 0.0 GB read, 58.4 by macOS)», a 199 KB document indexed in about 7 minutes): the budget held
/// it, macOS had room, but the strict figure was 0.0 and the placement read that figure alone, while
/// every load is judged by the room the memory rule takes (macOS's own figure counts while swap is
/// steady). The placement takes that same rule: on the GPU, nothing unloaded. With no room by either
/// figure, or while swap grows and the strict figure has none, it stays on the CPU.
#[test]
fn the_documents_model_is_placed_by_the_same_room_as_every_load() {
    let placed = |strict: f64, macos: f64, growing: bool| -> (Vec<(String, bool)>, usize, u16) {
        let calls: Arc<Mutex<Vec<(String, bool)>>> = Arc::new(Mutex::new(vec![]));
        let record = calls.clone();
        let swap = Arc::new(Mutex::new(5.0));
        let read_swap = swap.clone();
        let w = world_with(vec![], move |c| {
            c.memory_budget_gb = Some(60.0);
            c.available_memory = Some(Arc::new(move || Some(strict)));
            c.macos_available = Some(Arc::new(move || Some(macos)));
            c.swap = Some(Arc::new(move || Some((*read_swap.lock().unwrap(), 20.0))));
            c.swap_window = Duration::from_millis(800);
            // This story's swap grows after the load settled; the test world compresses that grace (like swap_window).
            c.pressure_settle = Duration::ZERO;
            c.on_placement = Some(Arc::new(move |id: &str, cpu: bool| record.lock().unwrap().push((id.to_string(), cpu))));
        });
        // Heavy loaded beside it, as in the live case, when macOS's figure holds Heavy.
        if macos > 30.0 {
            request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
        }
        if growing {
            std::thread::sleep(Duration::from_millis(300));
            *swap.lock().unwrap() = 7.0;
        }
        let (status, _) = request(w.port, "POST", "/api/embed", Some(json!({"model": "qwen3-embedding:4b", "input": ["documento"]})));
        let unloads = w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/models/unload").count();
        let got = calls.lock().unwrap().clone();
        (got, unloads, status)
    };
    let (live, unloads, status) = placed(0.0, 50.0, false);
    assert_eq!(status, 200);
    assert_eq!(live, vec![("qwen3-embedding-4b".to_string(), false)], "budget and macOS's room hold it: on the GPU");
    assert_eq!(unloads, 0, "nothing is unloaded for it");
    let (none, unloads, _) = placed(0.0, 2.0, false);
    assert!(none.is_empty(), "no room by either figure: on the CPU, {none:?}");
    assert_eq!(unloads, 0);
    let (grows, unloads, _) = placed(0.0, 50.0, true);
    assert!(grows.is_empty(), "swap grows and the strict figure has no room: on the CPU, {grows:?}");
    assert_eq!(unloads, 0);
}

/// The memory plan's world (docs/design/memory-plan.md): Light, Medium and Heavy (cap two slots) on
/// disk, the 64 GiB budget (41.23 GB), and macOS reading `available` GB free.
fn world_plan(available: f64) -> World {
    world_plan_reading(Arc::new(Mutex::new(available)))
}

/// [`world_plan`] with a reading the test changes.
fn world_plan_reading(available: Arc<Mutex<f64>>) -> World {
    world_plan_with(available, |_| {})
}

fn world_plan_with(available: Arc<Mutex<f64>>, tweak: impl FnOnce(&mut FacadeConfig)) -> World {
    world_plan_loaded(available, vec![], tweak)
}

/// [`world_plan_with`] with the test router started with `loaded` (models and its markers).
fn world_plan_loaded(available: Arc<Mutex<f64>>, loaded: Vec<&'static str>, tweak: impl FnOnce(&mut FacadeConfig)) -> World {
    let dir = scratch("facade-plan");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let heavy = ollama.model_v2("qwen3.6", "35b-coding", b"H", Some(b"HP"), json!({"draft_num_predict": 2}));
    let light = ollama.model_v2("qwen3.5", "9b", b"L", Some(b"LP"), json!({}));
    let medium = ollama.model_v2("qwen3.8", "27b", b"M", Some(b"MP"), json!({}));
    let mut catalog = Catalog::new(vec![
        Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b-coding-mtp-q4_K_M", &heavy.manifest),
        Entry::new("qwen3.5:9b", Role::Light, "qwen3.5", "9b-q4_K_M", &light.manifest),
        Entry::new("qwen3.8:27b", Role::Medium, "qwen3.8", "27b-q4_K_M", &medium.manifest),
    ]);
    catalog.entries[0].slots = 2;
    q4_figures(&mut catalog);
    let (router, seen, _) = fake_router(loaded);
    let mut cfg = FacadeConfig::new(catalog, Store::new(dir.join("own"), Some(dir.join("ollama"))), router);
    cfg.listen_port = 0;
    cfg.reaper_interval = Duration::from_millis(100);
    cfg.registry = String::new();
    // A 64 GiB Mac with the 40 % reserve these tests were written for (41.23 GB; the default is 45.01
    // since 2026-11-25).
    cfg.memory_budget_gb = Some(earendel_engine::plan::budget_gb(64 * 1024 * 1024 * 1024, Some(27.49)));
    cfg.available_memory = Some(Arc::new(move || Some(*available.lock().unwrap())));
    // These tests change the reading and expect the next decision to see it; the window of settled
    // room has its own test (`room_free_for_a_moment_during_a_restart_loads_nothing`).
    cfg.room_window = Duration::ZERO;
    cfg.cloud = host_gate(&dir);
    tweak(&mut cfg);
    let facade = Facade::start(cfg).unwrap();
    World { port: facade.port(), seen, _facade: facade }
}

fn unloads_of(w: &World, model: &str) -> usize {
    w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == model).count()
}

#[test]
fn light_and_heavy_never_unload_each_other_even_when_macos_reads_little_memory() {
    // final27d engine.log: «qwen3.6-35b-coding unloaded to make room for qwen3.5-9b (11.1 GB; 8.4 GB
    // available, 25.4 GB loaded)», then the reverse. Both are resident: the plan reserved their room.
    let w = world_plan(8.4);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(unloads_of(&w, "qwen3.5-9b"), 0, "Heavy never sends Light away");
    // A job's 30m keep on Heavy, then a chat on Light: Heavy stays.
    request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "keep_alive": "30m", "messages": [{"role": "user", "content": "x"}]})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": 0})));
    request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "x"}]})));
    assert_eq!(unloads_of(&w, "qwen3.6-35b-coding"), 0, "Light never sends Heavy away");
}

/// final27o, Verifica's «medium» case: a chat that names Arc Medium was answered by Heavy with a note
/// (deterministic_mismatch). Naming Medium is the person's choice, like a preload: the idle Heavy is
/// unloaded explicitly, Medium loads and answers, Light stays.
#[test]
fn a_chat_that_names_medium_unloads_the_idle_heavy_explicitly_and_medium_answers() {
    let w = world_plan(40.0);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.8:27b", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let v: Value = serde_json::from_slice(&body).unwrap();
    let text = v["message"]["content"].as_str().unwrap();
    assert!(!text.contains("non entra"), "no stand-in note: {text}");
    assert_eq!(unloads_of(&w, "qwen3.6-35b-coding"), 1);
    assert_eq!(unloads_of(&w, "qwen3.5-9b"), 0);
    let seen = w.seen.lock().unwrap();
    let routed: Vec<Value> = seen.iter().filter(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b["model"].clone()).collect();
    assert_eq!(routed, vec![json!("qwen3.8-27b")]);
}

/// When Medium cannot fit even once the idle models, Light last, left (here 16 GB free beside Light, 27.1 with
/// Light gone: Medium 26.6 and the load figure need 28.6), the answer comes from a resident and says so plainly;
/// nothing is unloaded.
#[test]
fn medium_that_cannot_fit_even_alone_is_answered_by_a_resident_that_says_so() {
    let w = world_plan(16.0);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.8:27b", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let v: Value = serde_json::from_slice(&body).unwrap();
    let text = v["message"]["content"].as_str().unwrap();
    assert!(text.starts_with("_Arc Medium non carica Qwen3.8 27B: mancano ") && text.contains("Chiudi un'app") && text.contains("Rispondo con Arc Light"), "{text}");
    let seen = w.seen.lock().unwrap();
    assert!(!seen.iter().any(|(_, p, _)| p == "/models/unload"), "nothing unloaded");
    assert!(!seen.iter().any(|(_, p, b)| p == "/models/load" && b["model"] == "qwen3.8-27b"));
}

/// final27p, 22:18: Heavy resident (it loaded with one slot, 25.4 GB: «1 slots for this load (31.3
/// GB read)»), Light yielding, budget 41.2, macOS about 65 % free, swap full and steady. «Arc Medium»
/// chosen in the chat: «qwen3.8-27b does not fit beside the resident models (26.6 GB, 41.2 GB left of
/// 41.2): qwen3.6-35b-coding answers». The strict reading (file pages less Heavy's weights, ≈6 GB)
/// plus Heavy's 25.4 fell a few tenths short of Medium's 26.6 and the 5 GB margin. An explicit entry
/// counts what macOS itself says is available too, and stops only while swap grows.
#[test]
fn medium_chosen_while_heavy_alone_is_resident_replaces_it_when_macos_has_room() {
    let available = Arc::new(Mutex::new(23.0));
    let swap = Arc::new(Mutex::new(15.5));
    let read_swap = swap.clone();
    // macOS too reads 23 GB while the final27p state is set up (every load counts its figure now).
    let macos = Arc::new(Mutex::new(23.0));
    let read_macos = macos.clone();
    let w = world_plan_with(available.clone(), move |c| {
        c.macos_available = Some(Arc::new(move || Some(*read_macos.lock().unwrap())));
        c.swap_window = Duration::from_millis(800);
        // This story's swap grows after the load settled; the test world compresses that grace (like swap_window).
        c.pressure_settle = Duration::ZERO;
        c.swap = Some(Arc::new(move || Some((*read_swap.lock().unwrap(), 16.4))));
    });
    let count = |path: &str, m: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == path && b["model"] == m).count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(slots_reply(w.port)["light_yields"], json!(true), "the final27p state");
    *available.lock().unwrap() = 6.0;
    *macos.lock().unwrap() = 44.6;
    let medium = json!({"model": "qwen3.8:27b", "stream": false, "messages": [{"role": "user", "content": "Qual è la capitale del Canada?"}]});
    // Swap growing now: the explicit entry is not loaded, and the note says why with the GB missing.
    *swap.lock().unwrap() = 16.3;
    let (_, body) = request(w.port, "POST", "/api/chat", Some(medium.clone()));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert!(v["message"]["content"].as_str().unwrap().starts_with("_Arc Medium non carica Qwen3.8 27B: lo swap sta crescendo"), "{v}");
    assert_eq!(count("/models/unload", "qwen3.6-35b-coding"), 0, "nothing unloads while swap grows");
    // Steady again once the window has passed: Medium replaces the idle Heavy, which unloads once.
    std::thread::sleep(Duration::from_millis(1200));
    w.seen.lock().unwrap().clear();
    let (status, body) = request(w.port, "POST", "/api/chat", Some(medium));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert!(!v["message"]["content"].as_str().unwrap().contains("non entra"), "{v}");
    assert_eq!(count("/models/unload", "qwen3.6-35b-coding"), 1, "Heavy unloads explicitly");
    let routed: Vec<Value> = w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b["model"].clone()).collect();
    assert_eq!(routed, vec![json!("qwen3.8-27b")]);
}

/// The note gives the numbers that decided: with Light alone loaded macOS has 17 free, and Light, the first to
/// leave for the person's choice (founder, 2026-12-11), would free its 11.09: «ne restano 28,1», short of the
/// 28,6 Medium needs, so Light stays and answers. (With 10 GB Light itself no longer loads: 11.09 + the load
/// figure would go to swap.) Until 2026-11-29 the 5 GB planning margin was kept at load time too: that was the bug.
#[test]
fn the_note_for_medium_gives_the_numbers_that_refused_it() {
    let w = world_plan(17.0);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.8:27b", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let v: Value = serde_json::from_slice(&body).unwrap();
    let text = v["message"]["content"].as_str().unwrap();
    // Since 2026-11-29 the sentence of every level the person uses, with the load figure in both numbers (26.56 +
    // 2.0 needed, 17.0 + 11.09 left once Light would leave); since 2026-12-11 a refusal with the GB missing.
    assert!(text.starts_with("_Arc Medium non carica Qwen3.8 27B: mancano 0,5 GB (ne servono 28,6 liberi, ne restano 28,1). Chiudi un'app o scegli un modello più leggero. Rispondo con Arc Light._"), "{text}");
}

#[test]
fn a_preload_of_medium_unloads_the_idle_heavy_explicitly_and_light_stays() {
    let w = world_plan(40.0);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let (status, _) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.8:27b", "keep_alive": "5m"})));
    assert_eq!(status, 200);
    assert_eq!(unloads_of(&w, "qwen3.6-35b-coding"), 1);
    assert_eq!(unloads_of(&w, "qwen3.5-9b"), 0);
    let seen = w.seen.lock().unwrap();
    assert!(seen.iter().any(|(_, p, b)| p == "/models/load" && b["model"] == "qwen3.8-27b"));
}

#[test]
fn light_loads_without_its_memory_lock_when_the_locked_load_fails_and_only_once() {
    let dropped: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(vec![]));
    let record = dropped.clone();
    let w = world_with(vec!["fail-load:qwen3.5-9b", "fail-load:qwen3.6-35b-coding"], move |c| {
        for e in &mut c.catalog.entries {
            e.mlock = e.role == Role::Light;
        }
        c.on_mlock_failed = Some(Arc::new(move |id: &str| record.lock().unwrap().push(id.to_string())));
    });
    let loads = |m: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/load" && b["model"] == m).count();
    let (status, _) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    assert_eq!(status, 200, "loaded again without the lock");
    assert_eq!(*dropped.lock().unwrap(), vec!["qwen3.5-9b".to_string()]);
    assert_eq!(loads("qwen3.5-9b"), 2);
    // A model without the lock fails as before: no second try.
    let (status, _) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(status, 500);
    assert_eq!(loads("qwen3.6-35b-coding"), 1);
    assert_eq!(dropped.lock().unwrap().len(), 1);
}

/// Audit 2026-11-29: a model whose own server exits while loading (not enough Metal memory, a bad
/// file) is listed by the router as `unloaded` with `failed: true`, never as "failed", so the engine
/// polled for the whole `load_timeout` (15 minutes) holding the memory lock. The load now ends as
/// soon as the router says so, and the error says what to do.
#[test]
fn a_load_whose_server_exits_is_reported_at_once_not_after_the_load_timeout() {
    let w = world_with(vec!["die-load:qwen3.6-35b-coding"], |c| c.load_timeout = Duration::from_secs(15));
    let started = std::time::Instant::now();
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let text = String::from_utf8_lossy(&body).to_string();
    assert_eq!(status, 500, "{text}");
    assert!(started.elapsed() < Duration::from_secs(5), "noticed in {:?}", started.elapsed());
    assert!(text.contains("exit code 1") && text.contains("qwen3.6-35b-coding"), "{text}");
    // Another model loads right after: nothing is left held.
    let (status, _) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    assert_eq!(status, 200);
}

/// A failure the router still lists from an earlier try is not this load's: the model, queued for a
/// moment, loads.
#[test]
fn a_failure_listed_from_an_earlier_load_does_not_fail_the_next_one() {
    let w = world_with(vec!["failed:qwen3.6-35b-coding", "stale-load:qwen3.6-35b-coding"], |c| c.load_timeout = Duration::from_secs(15));
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
}

/// Review 2026-11-29: the load ended with "not loaded after 900s" while the router still listed the
/// model `loading` and its server was alive, and for Light that ended the first start. A model the
/// router is loading is waited for however long it takes (founder: a slow model is never cut, only
/// a dead process); here it loads well past `load_timeout`.
#[test]
fn a_model_still_loading_past_the_load_timeout_is_waited_for() {
    let w = world_with(vec!["slow-load:qwen3.5-9b"], |c| c.load_timeout = Duration::from_millis(300));
    let started = std::time::Instant::now();
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    assert!(started.elapsed() > Duration::from_millis(1000), "it was really loading past the limit: {:?}", started.elapsed());
}

/// What `load_timeout` still ends: a load the router accepted and never started, with nothing
/// loading at all for that long (no slow model, no live server working on it). The error says what
/// happened and what to do.
#[test]
fn a_load_the_router_never_starts_ends_when_nothing_has_been_loading_for_the_load_timeout() {
    let w = world_with(vec!["never-load:qwen3.5-9b"], |c| c.load_timeout = Duration::from_millis(600));
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    let text = String::from_utf8_lossy(&body).to_string();
    assert_eq!(status, 500, "{text}");
    assert!(text.contains("qwen3.5-9b") && text.contains("never started") && text.contains("try again"), "{text}");
}

#[test]
fn heavy_waits_while_light_and_heavy_do_not_fit_in_the_memory_macos_has_and_loads_once_they_do() {
    // final27f start: «qwen3.6-35b-coding loads beside the resident models by the plan (25.4 GB; 25.9 GB
    // available)», then Light «(11.1 GB; 7.6 GB available, 25.4 GB loaded)»: swap 12.4 -> 18.4 GB in 34 s.
    // The fixed budget (41.2) let both through; what macOS had free did not. Heavy at one slot needs
    // 25.35 + Light 11.09 + the 5 GB margin = 41.4 GB, so with 25.9 GB it waits, Light answers for it
    // and says so, and Heavy loads by itself once the memory is there.
    let available = Arc::new(Mutex::new(25.9));
    let w = world_plan_reading(available.clone());
    let loads = |m: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/load" && b["model"] == m).count();
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    assert_eq!(loads("qwen3.6-35b-coding"), 0, "Heavy does not take Light's room at start");
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    assert_eq!(loads("qwen3.5-9b"), 1, "Light, the floor of the plan, loads");
    // Light took its room: 15 GB left beside it. Heavy does not fit even without Light (15 + 11.09
    // < 30.35), so the roles are not swapped and Heavy waits.
    *available.lock().unwrap() = 15.0;
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    let text = v["message"]["content"].as_str().unwrap();
    assert!(text.starts_with("_Arc Heavy non carica ") && text.contains("mancano ") && text.contains("Rispondo con Arc Light"), "{text}");
    let routed: Vec<Value> = w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b["model"].clone()).collect();
    assert_eq!(routed, vec![json!("qwen3.5-9b")]);
    assert_eq!(loads("qwen3.6-35b-coding"), 0);
    // Light is loaded now: Heavy needs 25.35 + 5 beside it.
    *available.lock().unwrap() = 31.0;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while loads("qwen3.6-35b-coding") == 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(loads("qwen3.6-35b-coding"), 1, "Heavy loads by itself once it fits");
    assert!(!w.seen.lock().unwrap().iter().any(|(_, p, _)| p == "/models/unload"), "nothing unloaded");
}

#[test]
fn a_waiting_heavy_does_not_load_while_swap_is_growing_and_loads_once_it_holds() {
    // The no-swap guarantee with reclaimable memory counted: while swap grows only the strict figure
    // counts. Light is loaded, macOS's figure has room for Heavy (25.35 + 5 <= 45) and the strict one
    // does not (28), and swap grew by 2 GB in the window: Heavy waits. Once swap holds still for the
    // window, Heavy loads by itself on macOS's figure. (final27v: a growth the strict figure holds
    // stops nothing, `swap_grown_earlier_does_not_hold_heavy_and_it_loads_with_one_slot`.)
    let swap = Arc::new(Mutex::new(10.0));
    let read = swap.clone();
    let w = world_plan_with(Arc::new(Mutex::new(28.0)), move |c| {
        c.swap = Some(Arc::new(move || Some((*read.lock().unwrap(), 20.0))));
        c.swap_window = Duration::from_millis(800);
        // This story's swap grows after the load settled; the test world compresses that grace (like swap_window).
        c.pressure_settle = Duration::ZERO;
        c.macos_available = Some(Arc::new(|| Some(45.0)));
    });
    let loads = |m: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/load" && b["model"] == m).count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    std::thread::sleep(Duration::from_millis(300));
    *swap.lock().unwrap() = 12.0;
    std::thread::sleep(Duration::from_millis(300));
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["done_reason"], "deferred", "{v}");
    assert_eq!(loads("qwen3.6-35b-coding"), 0, "swap growing: Heavy waits");
    let (_, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    let v: Value = serde_json::from_slice(&body).unwrap();
    let text = v["message"]["content"].as_str().unwrap();
    // Refused at once with the cause and the GB missing, no wait promised (coordinator, 2026-12-11).
    assert!(text.starts_with("_Arc Heavy non carica") && text.contains("lo swap sta crescendo (+2,0 GB") && text.contains("mancano 2,4 GB") && !text.contains("aspetta"), "{text}");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while loads("qwen3.6-35b-coding") == 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(loads("qwen3.6-35b-coding"), 1, "swap still: Heavy loads by itself");
}

/// final27h: with the founder's apps open (anonymous 17.7 GB, wired 20.2) Light and Heavy do not both fit
/// (≈23 GB left beside Light for Heavy's 25.4 + margin). Heavy, the default chat model, has priority:
/// Light is unloaded once, logged, and its requests (the classifier, no thinking) go to Heavy.
#[test]
fn when_light_and_heavy_do_not_both_fit_heavy_stays_and_light_s_requests_go_to_it() {
    let available = Arc::new(Mutex::new(23.0));
    let w = world_plan_reading(available.clone());
    let count = |path: &str, m: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == path && b["model"] == m).count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    assert_eq!(count("/models/load", "qwen3.5-9b"), 1);
    // Heavy alone needs 25.35 + 5 = 30.35; beside Light 23 GB are free, without it 34.1.
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    *available.lock().unwrap() = 10.0;
    assert_eq!(count("/models/unload", "qwen3.5-9b"), 1, "Light yields its room once");
    assert_eq!(count("/models/load", "qwen3.6-35b-coding"), 1, "Heavy is resident");
    // The setup and the host read it: Heavy resident with Light yielding is ready.
    assert_eq!(slots_reply(w.port)["light_yields"], json!(true));
    // The classifier's call (Light, no thinking, tools) is answered by Heavy, with no note in it.
    let classifier = json!({"model": "qwen3.5:9b", "stream": false, "think": false, "messages": [{"role": "user", "content": "ciao"}],
        "tools": [{"type": "function", "function": {"name": "answer", "parameters": {"type": "object", "properties": {}}}}]});
    let (status, body) = request(w.port, "POST", "/api/chat", Some(classifier));
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    // The model's own words and nothing else (the router's streamed reply, gathered whole by the engine).
    assert_eq!(v["message"]["content"], "Hello", "no note in a classifier's answer: {v}");
    assert_eq!(v["model"], "qwen3.5:9b", "Ollama answers with the name asked for");
    let routed: Vec<Value> = w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b["model"].clone()).collect();
    assert_eq!(routed, vec![json!("qwen3.6-35b-coding")]);
    // A preload of Light while it yields does not load it; nothing swaps back and forth.
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(count("/models/load", "qwen3.5-9b"), 1, "Light not loaded again while there is no room");
    assert_eq!(count("/models/unload", "qwen3.6-35b-coding"), 0, "Heavy never unloaded");
}

/// Light comes back by itself once it fits beside Heavy, after it has yielded for a while; one swap of
/// roles per change of memory, never back and forth.
#[test]
fn light_comes_back_beside_heavy_once_there_is_room_and_only_once() {
    let available = Arc::new(Mutex::new(23.0));
    let w = world_plan_with(available.clone(), |c| c.light_return_after = Duration::from_millis(400));
    let count = |path: &str, m: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == path && b["model"] == m).count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    *available.lock().unwrap() = 10.0;
    assert_eq!(count("/models/unload", "qwen3.5-9b"), 1);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(count("/models/load", "qwen3.5-9b"), 1, "10 GB beside Heavy: Light (11.09 + 5) still waits");
    // Docker closed: Light fits beside Heavy again.
    *available.lock().unwrap() = 20.0;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while count("/models/load", "qwen3.5-9b") < 2 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(count("/models/load", "qwen3.5-9b"), 2, "Light back beside Heavy");
    // Memory gets tight again: nothing unloads; the next swap needs Heavy to load again.
    *available.lock().unwrap() = 3.0;
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(count("/models/unload", "qwen3.5-9b"), 1);
    assert_eq!(count("/models/unload", "qwen3.6-35b-coding"), 0);
    // And a Light request goes to Light again.
    request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "x"}]})));
    let last = w.seen.lock().unwrap().iter().rev().find(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b["model"].clone());
    assert_eq!(last, Some(json!("qwen3.5-9b")));
}

/// final27f: Light «(11.1 GB; 7.6 GB available, 25.4 GB loaded)», swap +6 GB. Light, the plan's floor,
/// loaded whatever the reading said. With Heavy loaded and the apps grown, Light does not load: it
/// yields and its requests go to Heavy (memory simulator, invariant 1).
#[test]
fn light_never_loads_into_swap_beside_heavy_its_requests_go_to_heavy() {
    let available = Arc::new(Mutex::new(45.0));
    let w = world_plan_reading(available.clone());
    let count = |path: &str, m: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == path && b["model"] == m).count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(count("/models/load", "qwen3.6-35b-coding"), 1);
    // A job's hold sent Light away; the apps grew meanwhile.
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": 0})));
    *available.lock().unwrap() = 7.6;
    let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "x"}]})));
    assert_eq!(status, 200);
    assert_eq!(count("/models/load", "qwen3.5-9b"), 1, "Light not loaded again with 7.6 GB available");
    let last = w.seen.lock().unwrap().iter().rev().find(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b["model"].clone());
    assert_eq!(last, Some(json!("qwen3.6-35b-coding")));
}

/// A preload of Medium that does not fit, even with Light gone, is refused with the reason; it never loads
/// into swap (memory simulator, invariant 1: the preload path skipped the check).
#[test]
fn a_preload_of_medium_that_does_not_fit_is_refused_and_nothing_loads() {
    let w = world_plan(15.0);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.8:27b", "keep_alive": "5m"})));
    assert_eq!(status, 503, "{}", String::from_utf8_lossy(&body));
    // Medium's 26.56 and the load figure (2.0) against the 15 GB free and Light's 11.09: the refusal every level the
    // person uses gets, with the model's name, the GB missing and what to do, no wait promised (2026-12-11).
    let text = String::from_utf8_lossy(&body).to_string();
    assert!(text.contains("Arc Medium non carica Qwen3.8 27B: mancano 2,5 GB (ne servono 28,6 liberi, ne restano 26,1)") && text.contains("Chiudi un'app"), "{text}");
    assert!(!text.contains("aspetto") && !text.contains("Riprova tra"), "never a wait: {text}");
    let seen = w.seen.lock().unwrap();
    assert!(!seen.iter().any(|(_, p, b)| p == "/models/load" && b["model"] == "qwen3.8-27b"));
    assert!(!seen.iter().any(|(_, p, _)| p == "/models/unload"), "Light stays when Medium would not fit anyway");
}

/// Settings › Models (founder, 2026-12-11: «il sistema deve essere in grado di dire all'utente a quanto può lavorare
/// massimo sul Mac su cui è»): each row says the most it gets on this Mac (`window`) and what it would get if chosen
/// now (`window_now`), by the policy's own decision on a copy; nothing loads. 35.2 GB free beside Light (11.09 here):
/// Qwen4 35B-A3B (with projector and head) needs 47.1 at 256K with the load headroom, 46.3 are there once Light left,
/// so 192K (46.0); Inkling 2 Mini (42.6 at 256K) fits once Light left.
#[test]
fn the_models_page_says_the_most_on_this_mac_and_the_window_now() {
    let w = world_plan_with(Arc::new(Mutex::new(35.2)), |c| {
        c.memory_budget_gb = Some(earendel_engine::plan::budget_gb(64 * 1024 * 1024 * 1024, None));
    });
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    let before = w.seen.lock().unwrap().len();
    let v: Value = serde_json::from_slice(&request(w.port, "GET", "/earendel/models/catalog", None).1).unwrap();
    let row = |title: &str| v["choices"].as_array().unwrap().iter().find(|r| r["title"] == title).cloned().unwrap();
    let q4 = row("Qwen4 35B-A3B");
    assert_eq!((q4["window"].clone(), q4["window_now"].clone(), q4["now_known"].clone()), (json!(262_144), json!(196_608), json!(true)), "{q4}");
    let ink = row("Inkling 2 Mini");
    assert_eq!((ink["window"].clone(), ink["window_now"].clone()), (json!(262_144), json!(262_144)), "{ink}");
    let seen = w.seen.lock().unwrap();
    assert!(!seen[before..].iter().any(|(m, p, _)| m == "POST" && p.starts_with("/models/")), "nothing loads or leaves: {:?}", &seen[before..]);
}

/// rc.20 gate (2026-12-11): with Qwen4 35B-A3B loaded, Settings › Models said «adesso non entra» of Qwen3.6 35B-A3B MTP,
/// a smaller Heavy choice. Both are named `qwen3.6:35b-coding`, so the trial took Qwen4's place in the view and marked it
/// not loaded: the memory Qwen4 leaves when the other is chosen was never counted. 12 GB free beside Qwen4 (45.13):
/// Qwen3.6 MTP needs 45.3 with the load figure, about 57 once Qwen4 left, so 256K now.
#[test]
fn the_models_page_counts_the_loaded_level_as_leaving_for_a_choice_of_the_same_level() {
    let w = world_plan_loaded(Arc::new(Mutex::new(20.0)), vec!["qwen3.6-35b-coding"], |c| {
        c.memory_budget_gb = Some(earendel_engine::plan::budget_gb(64 * 1024 * 1024 * 1024, None));
    });
    let v: Value = serde_json::from_slice(&request(w.port, "GET", "/earendel/models/catalog", None).1).unwrap();
    let row = |title: &str| v["choices"].as_array().unwrap().iter().find(|r| r["title"] == title).cloned().unwrap();
    let mtp = row("Qwen3.6 35B-A3B MTP");
    assert_eq!((mtp["fits"].clone(), mtp["window_now"].clone()), (json!(true), json!(262_144)), "{mtp}");
    let ink = row("Inkling 2 Mini");
    assert_eq!(ink["window_now"], json!(262_144), "{ink}");
}

/// Founder, 2026-12-11: the level the person chooses loads, and Light is the first to leave its room to it.
/// 20 GB free beside Light: Medium's 26.6 and the load figure need 28.6, which fit once Light (11.1) left.
/// Light yields: its requests go to Medium until both fit.
#[test]
fn a_chosen_medium_that_fits_once_light_left_loads_and_light_yields() {
    let w = world_plan(20.0);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.8:27b", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let seen = w.seen.lock().unwrap().clone();
    assert!(seen.iter().any(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.5-9b"), "Light left");
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["model"], "qwen3.8:27b", "{v}");
    assert!(!v["message"]["content"].as_str().unwrap_or("").contains("rispondo con"), "Medium answers itself: {v}");
    assert_eq!(slots_reply(w.port)["light_yields"], json!(true));
}

/// Founder, 2026-12-11: «rimane in memoria sempre il modello scelto dall'utente». The level the person chats with
/// stays loaded until they choose another (or quit), whatever keep its chat asks (the chat sends 30m); then the
/// one before goes back to the keep it had.
#[test]
fn the_chosen_level_stays_until_the_person_chooses_another() {
    let w = world_plan_loaded(Arc::new(Mutex::new(60.0)), vec!["qwen3.5-9b", "qwen3.8-27b", "qwen3.6-35b-coding"], |_| {});
    let expires = |name: &str| {
        let ps: Value = serde_json::from_slice(&request(w.port, "GET", "/api/ps", None).1).unwrap();
        ps["models"].as_array().unwrap().iter().find(|m| m["name"] == name).map(|m| m["expires_at"].clone()).unwrap_or(Value::Null)
    };
    let forever = json!("2318-01-01T00:00:00.000000000Z");
    let chat = |model: &str| json!({"model": model, "stream": false, "keep_alive": "30m", "messages": [{"role": "user", "content": "ciao"}]});
    assert_eq!(request(w.port, "POST", "/api/chat", Some(chat("qwen3.8:27b"))).0, 200);
    assert_eq!(expires("qwen3.8:27b"), forever, "the chosen Medium stays");
    // A job's turn on another level is not the person's choice, with its engine job's id or without one (a plan
    // job, a job's planning call, the bench's).
    for id in [Some("job-1"), None] {
        let mut job = chat("qwen3.5:9b");
        job[earendel_job::ollama::JOB_MARK] = json!(true);
        if let Some(id) = id {
            job["earendel_job_id"] = json!(id);
        }
        assert_eq!(request(w.port, "POST", "/api/chat", Some(job)).0, 200);
        assert_eq!(expires("qwen3.8:27b"), forever, "a job's turn changes nothing ({id:?})");
    }
    assert_eq!(request(w.port, "POST", "/api/chat", Some(chat("qwen3.6:35b-coding"))).0, 200);
    assert_ne!(expires("qwen3.8:27b"), forever, "Heavy chosen: Medium has its 30 minutes again");
    assert_eq!(expires("qwen3.6:35b-coding"), forever);
    // The 0.6 web chat's turn carries the job mark too (`ChatTurn` sends it on every turn) and its own mark: it is
    // the person's message, so it chooses (live, 2026-12-11: Inkling chosen from the chat kept its 30 minutes).
    let mut web = chat("qwen3.8:27b");
    web[earendel_job::ollama::JOB_MARK] = json!(true);
    web["options"] = json!({earendel_job::ollama::PERSON_MARK: true});
    assert_eq!(request(w.port, "POST", "/api/chat", Some(web)).0, 200);
    assert_eq!(expires("qwen3.8:27b"), forever, "the web chat's choice stays");
    // Heavy, chosen before, is a resident of this plan: the plan keeps it anyway.
    assert_eq!(expires("qwen3.6:35b-coding"), forever, "the plan's resident stays");
}

/// The note said «servono 26,6 GB, ne restano 30,4» when swap growing was what refused Medium: it
/// says the growth now (memory simulator, invariant 4). macOS's figure (45 GB) would hold Medium, the
/// strict one (28) does not, and swap grows: only the strict one counts.
#[test]
fn when_swap_growth_refuses_medium_the_note_says_so() {
    let swap = Arc::new(Mutex::new(10.0));
    let read = swap.clone();
    let w = world_plan_with(Arc::new(Mutex::new(28.0)), move |c| {
        c.swap = Some(Arc::new(move || Some((*read.lock().unwrap(), 20.0))));
        c.swap_window = Duration::from_secs(30);
        // This story's swap grows after the load settled; the test world compresses that grace (like swap_window).
        c.pressure_settle = Duration::ZERO;
        c.macos_available = Some(Arc::new(|| Some(45.0)));
    });
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    *swap.lock().unwrap() = 12.0;
    let (_, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.8:27b", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    let v: Value = serde_json::from_slice(&body).unwrap();
    let text = v["message"]["content"].as_str().unwrap();
    assert!(text.starts_with("_Arc Medium non carica Qwen3.8 27B: lo swap sta crescendo (+2,0 GB nell'ultimo minuto) e mancano 3,6 GB"), "{text}");
}

/// final27r: only Light loaded, the strict reading 3.8 GB, macOS 53 % free (36.4 GB), swap steady:
/// Heavy waited («macOS ne ha liberi 3,8») with half the Mac free. It loads on macOS's figure; swap
/// growing still stops it.
#[test]
fn heavy_loads_on_macos_own_figure_while_swap_is_steady() {
    let swap = Arc::new(Mutex::new(16.78));
    let read = swap.clone();
    let w = world_plan_with(Arc::new(Mutex::new(3.8)), move |c| {
        c.macos_available = Some(Arc::new(|| Some(36.4)));
        c.swap = Some(Arc::new(move || Some((*read.lock().unwrap(), 20.0))));
        c.swap_window = Duration::from_millis(800);
        // This story's swap grows after the load settled; the test world compresses that grace (like swap_window).
        c.pressure_settle = Duration::ZERO;
    });
    let loads = |m: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/load" && b["model"] == m).count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    // Swap growing: Heavy waits whatever macOS says.
    *swap.lock().unwrap() = 18.0;
    let (_, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["done_reason"], "deferred", "{v}");
    // Steady again (16.77 after 16.78 in the final27r log): Heavy loads by itself beside Light.
    std::thread::sleep(Duration::from_millis(1000));
    *swap.lock().unwrap() = 17.99;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while loads("qwen3.6-35b-coding") == 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(loads("qwen3.6-35b-coding"), 1, "Heavy loads on macOS's 36.4 GB");
    assert_eq!(unloads_of(&w, "qwen3.5-9b"), 0, "beside Light, nothing unloaded");
}


/// final27s, «Riavvia ora» twice in 43 s: with Heavy alone resident and Light yielding, the old app,
/// host and Open WebUI quit and the reaper saw room for a moment: «qwen3.5-9b back beside Heavy (16.1
/// GB with the margin fit in 20.9 left)»; the new copies took their memory back, swap +5.9 GB. Room
/// counts only once it has held for the window.
#[test]
fn room_free_for_a_moment_during_a_restart_loads_nothing() {
    let available = Arc::new(Mutex::new(23.0));
    let w = world_plan_with(available.clone(), |c| {
        c.light_return_after = Duration::from_millis(200);
        c.room_window = Duration::from_millis(1500);
        c.engine_settle = Duration::from_millis(200);
    });
    let loads = |m: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/load" && b["model"] == m).count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(unloads_of(&w, "qwen3.5-9b"), 1, "Light yields to Heavy");
    *available.lock().unwrap() = 10.0;
    std::thread::sleep(Duration::from_millis(1700));
    // The restart's gap: 20 GB free for half a second, then the new copies take it back.
    *available.lock().unwrap() = 20.0;
    std::thread::sleep(Duration::from_millis(500));
    *available.lock().unwrap() = 10.0;
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(loads("qwen3.5-9b"), 1, "Light not loaded into a moment's room");
    // Room that holds: Light comes back once the window has passed.
    *available.lock().unwrap() = 20.0;
    let deadline = std::time::Instant::now() + Duration::from_secs(6);
    while loads("qwen3.5-9b") < 2 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(loads("qwen3.5-9b"), 2, "Light back once the room held");
}

/// final27u, 02:01: a job opened with Heavy at one slot; the engine unloaded Light and Heavy so Heavy
/// loads again with two, then refused Heavy for 2 min 15 s («servono 34,0 GB compreso il margine,
/// macOS ne ha liberi 7,6 … 10,3») on readings taken while both were still loaded. What the engine
/// itself frees counts at once; the window holds only for room outside it.
#[test]
fn the_engine_s_own_unloads_count_at_once_and_heavy_loads_for_the_job() {
    let available = Arc::new(Mutex::new(34.6));
    let macos = Arc::new(Mutex::new(55.0));
    let by_macos = macos.clone();
    let w = world_plan_with(available.clone(), |c| {
        c.room_window = Duration::from_millis(1500);
        c.engine_settle = Duration::from_millis(200);
        c.macos_available = Some(Arc::new(move || Some(*by_macos.lock().unwrap())));
    });
    let read = |strict: f64, by_macos: f64| {
        *available.lock().unwrap() = strict;
        *macos.lock().unwrap() = by_macos;
    };
    let loads = |m: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/load" && b["model"] == m).count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    read(9.3, 21.3);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    assert_eq!((loads("qwen3.6-35b-coding"), loads("qwen3.5-9b")), (1, 1), "both loaded, Heavy at one slot");
    // Both loaded: macOS reads 7.6 GB free, long enough to be recorded.
    read(0.0, 7.6);
    std::thread::sleep(Duration::from_millis(600));
    let opened: Value = serde_json::from_slice(&host_request(w.port, "POST", "/earendel/job/open", None).1).unwrap();
    assert_eq!(opened["light_held"], json!(true), "{opened}");
    assert_eq!((unloads_of(&w, "qwen3.5-9b"), unloads_of(&w, "qwen3.6-35b-coding")), (1, 0), "Light kept out; the loaded Heavy runs the job as it is");
    read(34.6, 44.0);
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "x"}]})));
    assert_eq!(status, 200, "Heavy loads for the job at once: {}", String::from_utf8_lossy(&body));
}

/// final27v, 02:40: swap had grown 0.9 GB in the last minute, from nothing the job loaded, and Heavy
/// waited with 36.4 GB free («lo swap è cresciuto di 0,9 GB di recente (servono 34,0 GB …, macOS ne ha
/// liberi 36,4)»), then loaded with two slots. Growth stops only what the strict figure cannot hold,
/// and a load while swap grows takes one slot.
#[test]
fn swap_grown_earlier_does_not_hold_heavy_and_it_loads_with_one_slot() {
    let available = Arc::new(Mutex::new(36.4));
    let swap = Arc::new(Mutex::new(15.0));
    let read_swap = swap.clone();
    let set: Arc<Mutex<Vec<(String, u32)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let w = world_plan_with(available, move |c| {
        c.swap = Some(Arc::new(move || Some((*read_swap.lock().unwrap(), 25.6))));
        c.macos_available = Some(Arc::new(|| Some(48.4)));
        c.on_slots = Some(Arc::new(move |id: &str, n: u32| record.lock().unwrap().push((id.to_string(), n))));
    });
    // Heavy at one slot beside Light, then the job unloads both so Heavy loads again with two.
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    assert_eq!(*set.lock().unwrap(), vec![("qwen3.6-35b-coding".to_string(), 1)], "one slot beside Light");
    std::thread::sleep(Duration::from_millis(300));
    *swap.lock().unwrap() = 15.9;
    std::thread::sleep(Duration::from_millis(300));
    let opened: Value = serde_json::from_slice(&host_request(w.port, "POST", "/earendel/job/open", None).1).unwrap();
    assert_eq!(opened["light_held"], json!(true), "{opened}");
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "x"}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    assert!(!String::from_utf8_lossy(&body).contains("swap"), "Heavy answers itself: {}", String::from_utf8_lossy(&body));
    assert_eq!(*set.lock().unwrap(), vec![("qwen3.6-35b-coding".to_string(), 1)], "still one slot: swap grows");
}

/// [`world_plan_with`] in «one» with the trottola's sizes (2026-11-24): budget 45 GB, Heavy 25.4 GB
/// at one slot and 3.6 a slot more, up to 3 (32.6 GB), Medium a 38.0 GB file.
fn world_one(strict: Arc<Mutex<f64>>, macos: Arc<Mutex<f64>>) -> World {
    world_one_loaded(strict, macos, vec![])
}

/// [`world_one`] with the test router started with `loaded`.
fn world_one_loaded(strict: Arc<Mutex<f64>>, macos: Arc<Mutex<f64>>, loaded: Vec<&'static str>) -> World {
    world_plan_loaded(strict, loaded, move |c| {
        c.one_model = true;
        c.memory_budget_gb = Some(45.0);
        c.macos_available = Some(Arc::new(move || Some(*macos.lock().unwrap())));
        for e in &mut c.catalog.entries {
            match e.role {
                Role::Heavy => {
                    e.slots = 3;
                    e.memory_gb = Some((25.4, 3.6));
                }
                Role::Medium => e.memory_gb = Some((38.0, 0.0)),
                _ => {}
            }
        }
    })
}

/// The trottola: the job named Qwen3.8 27B, Qwen3.6 35B answered turns 1-8, and the journal recorded
/// the 27B, because every answer carried the name asked. A stand-in's answer names the model that
/// answered, with the note and without it (a JSON answer has none), streamed or not.
#[test]
fn an_answer_from_a_stand_in_names_the_model_that_answered() {
    let strict = Arc::new(Mutex::new(50.0));
    let macos = Arc::new(Mutex::new(50.0));
    let w = world_one(strict.clone(), macos.clone());
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    // Beside the loaded Heavy macOS has 7.0 GB: 7.0 + 32.6 = 39.6 once it leaves, short of 38 + 2.0.
    *strict.lock().unwrap() = 2.0;
    *macos.lock().unwrap() = 7.0;
    let ask = |extra: Value| {
        let mut b = json!({"model": "qwen3.8:27b", "stream": false, "messages": [{"role": "user", "content": "ciao"}]});
        b.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let (status, body) = request(w.port, "POST", "/api/chat", Some(b));
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        body
    };
    let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({
        "model":"qwen3.8:27b","messages":[{"role":"user","content":"Choose an action"}],
        "options":{"earendel_internal":true,"earendel_selected_router":true},
    })));
    assert_eq!(status, 503, "a routing decision cannot be attributed to an available stand-in");
    let v: Value = serde_json::from_slice(&ask(json!({}))).unwrap();
    assert!(v["message"]["content"].as_str().unwrap().contains("Rispondo con Arc Heavy"), "{v}");
    assert_eq!(v["model"], "qwen3.6:35b-coding", "{v}");
    let v: Value = serde_json::from_slice(&ask(json!({"format": "json"}))).unwrap();
    assert_eq!(v["model"], "qwen3.6:35b-coding", "{v}");
    let streamed = ask(json!({"stream": true, "options": {"earendel_turn": "stand-in-answer"}}));
    let (_, record) = request(w.port, "GET", "/earendel/reasoning/applied?turn=stand-in-answer", None);
    let record: Value = serde_json::from_slice(&record).unwrap();
    assert_eq!(record["turns"]["stand-in-answer"]["slot"], "Arc Heavy");
    let frames: Vec<Value> = String::from_utf8_lossy(&streamed).lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    assert!(!frames.is_empty() && frames.iter().all(|f| f["model"] == "qwen3.6:35b-coding"), "{frames:?}");
}

/// In «one» a level standing in for another is not the level in use: once its requests end it leaves
/// and comes back with one slot, so it never keeps 3 slots (32.6 GB) beside a level it keeps out.
#[test]
fn with_one_model_a_stand_in_level_does_not_keep_its_slots() {
    let strict = Arc::new(Mutex::new(50.0));
    let macos = Arc::new(Mutex::new(50.0));
    let w = world_one(strict.clone(), macos.clone());
    let unloads = || w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.6-35b-coding").count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(slots_reply(w.port)["models"]["qwen3.6:35b-coding"], json!(3), "{}", slots_reply(w.port));
    // 7.0 + 32.6 once Heavy leaves: short of Medium's 38 + the load figure.
    *strict.lock().unwrap() = 2.0;
    *macos.lock().unwrap() = 7.0;
    let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.8:27b", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert_eq!(status, 200);
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(unloads(), 1, "Heavy leaves once idle");
    // macOS gets Heavy's 32.6 GB back.
    *strict.lock().unwrap() = 34.6;
    *macos.lock().unwrap() = 42.9;
    let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert_eq!(status, 200);
    assert_eq!(slots_reply(w.port)["models"]["qwen3.6:35b-coding"], json!(1), "{}", slots_reply(w.port));
}

/// collaudo-app build 8 (2026-11-24): in «one» every job opened unloaded Heavy (40 GB, Q8 + MTP) «to
/// load again with the room Light left», although no Light was there to leave room: one full
/// reload per job. In «one» a job opening leaves Heavy as it is.
#[test]
fn with_one_model_a_job_opening_does_not_reload_heavy() {
    let strict = Arc::new(Mutex::new(34.6));
    let macos = Arc::new(Mutex::new(42.9));
    let w = world_one(strict.clone(), macos.clone());
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    // Fewer slots than Heavy may take: before, the job's opening reloaded it for more.
    assert_eq!(slots_reply(w.port)["models"]["qwen3.6:35b-coding"], json!(2), "{}", slots_reply(w.port));
    let unloads = || w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.6-35b-coding").count();
    host_request(w.port, "POST", "/earendel/job/open", None);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(unloads(), 0);
    host_request(w.port, "POST", "/earendel/job/close", None);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(unloads(), 0);
}

/// 2026-11-25, founder: in «one» the person's level choice unloads the loaded level and loads the
/// chosen one at once; the classifier's call on Light (`options.earendel_internal`) goes to the level
/// loaded and moves nothing.
#[test]
fn with_one_model_choosing_light_unloads_heavy_then_loads_light_and_the_classifier_moves_nothing() {
    let strict = Arc::new(Mutex::new(50.0));
    let macos = Arc::new(Mutex::new(50.0));
    let w = world_one(strict, macos);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let calls = |path: &str, model: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == path && b["model"] == model).count();
    let classifier = json!({"model": "qwen3.5:9b", "stream": false, "options": {"earendel_internal": true, "num_predict": 1},
                            "messages": [{"role": "user", "content": "."}]});
    let (status, _) = request(w.port, "POST", "/api/chat", Some(classifier));
    assert_eq!(status, 200);
    assert_eq!((calls("/models/unload", "qwen3.6-35b-coding"), calls("/models/load", "qwen3.5-9b")), (0, 0), "the classifier moved a level");
    let person = json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "ciao"}]});
    let (status, body) = request(w.port, "POST", "/api/chat", Some(person));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    assert_eq!(calls("/models/unload", "qwen3.6-35b-coding"), 1, "Heavy unloads for the chosen Light");
    let order: Vec<String> = w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/models/unload" || p == "/models/load")
        .map(|(_, p, b)| format!("{p} {}", b["model"].as_str().unwrap_or(""))).collect();
    let unload_at = order.iter().position(|l| l == "/models/unload qwen3.6-35b-coding").unwrap();
    let load_at = order.iter().rposition(|l| l == "/models/load qwen3.5-9b").expect("Light loaded by the switch itself");
    assert!(unload_at < load_at, "unload, then load: {order:?}");
}

/// bug060 A3 (founder, 2026-12-09): switching Qwen4 → Inkling in the composer failed its first load with «model
/// limit reached, try again later»: llama-server answers an unload at once and keeps the model's server until it
/// exits, and refuses a load meanwhile. The switch waits until the router no longer lists the level that left.
#[test]
fn a_level_switch_waits_for_the_level_that_left_before_loading() {
    let w = world_one_loaded(Arc::new(Mutex::new(50.0)), Arc::new(Mutex::new(50.0)), vec!["slow-unload:qwen3.6-35b-coding"]);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let person = json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "ciao"}]});
    let (status, body) = request(w.port, "POST", "/api/chat", Some(person));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let seen = w.seen.lock().unwrap();
    let refused: Vec<&Value> = seen.iter().filter(|(m, p, _)| m == "REPLY" && p == "/models/load refused").map(|(_, _, b)| b).collect();
    assert!(refused.is_empty(), "a load was sent while the level that left was still exiting: {refused:?}");
    assert_eq!(seen.iter().filter(|(_, p, b)| p == "/models/load" && b["model"] == "qwen3.5-9b").count(), 1, "one load, the switch's");
}

/// Audit 2026-11-29 (#12): when the model a decision sends away does not leave (the router refused
/// its unload), the request that needed its room no longer loads beside it: it is refused with what
/// happened and what to do.
#[test]
fn a_level_switch_whose_unload_is_refused_does_not_load_beside_the_model_that_stayed() {
    let w = world_one_loaded(Arc::new(Mutex::new(50.0)), Arc::new(Mutex::new(50.0)), vec!["refuse-unload:qwen3.6-35b-coding"]);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let calls = |path: &str, model: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == path && b["model"] == model).count();
    let person = json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "ciao"}]});
    let (status, body) = request(w.port, "POST", "/api/chat", Some(person));
    let text = String::from_utf8_lossy(&body).to_string();
    assert_eq!(calls("/models/unload", "qwen3.6-35b-coding"), 1, "Heavy was asked to leave");
    assert_eq!(status, 503, "{text}");
    assert!(text.contains("HTTP 500") && text.contains("Riprova"), "what happened and what to do: {text}");
    assert_eq!(calls("/models/load", "qwen3.5-9b"), 0, "Light never loads beside the Heavy that stayed");
    assert!(!w.seen.lock().unwrap().iter().any(|(_, p, b)| p == "/v1/chat/completions" && b["model"] == "qwen3.5-9b"), "nor answers through the router");
}

#[test]
fn setup_probe_template_error_identifies_the_actual_model_after_light_yields() {
    let w = world_plan_loaded(Arc::new(Mutex::new(50.0)), vec!["qwen3.6-35b-coding", "template-error"], |cfg| {
        cfg.one_model = true;
        cfg.catalog.entries[0].display = Some("Muse Glimmer 1.5 30B".into());
    });
    for internal in [true, false] {
        let body = json!({"model":"qwen3.5:9b", "prompt":earendel_host::resident_model::TOUCH_PROMPT,
            "stream":false, "options":{"earendel_internal":internal}});
        let (status, bytes) = request(w.port, "POST", "/api/generate", Some(body));
        let result = serde_json::from_slice::<Value>(&bytes).unwrap();
        assert_eq!(status, 500, "{result}");
        assert_eq!(result["error"], "Unsupported reasoning_effort: none");
        assert_eq!(result.get("probe_model").and_then(Value::as_str), internal.then_some("Arc Heavy (Muse Glimmer 1.5 30B)"));
    }
}

#[test]
fn setup_probe_refusal_identifies_the_actual_actor_after_light_yields() {
    let w = world_one(Arc::new(Mutex::new(1.0)), Arc::new(Mutex::new(2.0)));
    let generate = |body| request(w.port, "POST", "/api/generate", Some(body));
    for model in ["qwen3.6:35b-coding", "qwen3.5:9b"] {
        assert_eq!(generate(json!({"model":model, "keep_alive":-1})).0, 200);
    }
    let (status, bytes) = generate(json!({"model":"qwen3.5:9b", "prompt":"1 + 1", "stream":false,
        "options":{"earendel_internal":true}}));
    assert_eq!(status, 503, "{}", String::from_utf8_lossy(&bytes));
    let refusal = serde_json::from_slice::<Value>(&bytes).unwrap();
    assert!(refusal["error"].as_str().unwrap().starts_with("Arc Heavy"), "{refusal}");
    assert_eq!(refusal["memory_refusal"]["actor"], "heavy", "{refusal}");
}

#[test]
fn native_auto_uses_the_admitted_resident_only_while_memory_is_tight() {
    let heavy = "qwen3.6:35b-coding";
    let light = "qwen3.5:9b";
    let strict = Arc::new(Mutex::new(1.0));
    let macos = Arc::new(Mutex::new(5.0));
    let w = world_one_loaded(strict.clone(), macos.clone(), vec!["qwen3.5-9b"]);
    let snapshot = || {
        let (status, bytes) = request(w.port, "GET", "/earendel/downloads", None);
        assert_eq!(status, 200);
        serde_json::from_slice::<Value>(&bytes).unwrap()
    };
    let ask = |model: &str, auto: bool| request(w.port, "POST", "/api/chat", Some(json!({
        "model":model, "earendel_job":true, "stream":false, "messages":[{"role":"user","content":"Hello"}],
        "options":{"earendel_person":true, "earendel_auto_stand_in":auto}
    })));
    let rows = snapshot();
    assert_eq!(rows["working"], heavy);
    assert_eq!(rows["auto_stand_in"]["asked"], heavy, "{rows}");
    assert_eq!(rows["auto_stand_in"]["model"], light);
    let (status, bytes) = ask(heavy, false);
    assert_eq!(status, 503);
    let refusal = serde_json::from_slice::<Value>(&bytes).unwrap();
    assert!(refusal["error"].as_str().unwrap().starts_with("earendel_memory_refusal: "), "{refusal}");
    let (status, bytes) = ask(light, true);
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&bytes));
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap()["model"], light);
    assert!(!w.seen.lock().unwrap().iter().any(|(_, path, _)| path == "/models/unload" || path == "/models/load"));
    *strict.lock().unwrap() = 50.0;
    *macos.lock().unwrap() = 50.0;
    let rows = snapshot();
    assert_eq!(rows["working"], heavy);
    assert!(rows.get("auto_stand_in").is_none(), "{rows}");
    assert_eq!(ask(heavy, false).0, 200);
    assert_eq!(ask(light, true).0, 503, "an old Auto snapshot must not evict Heavy");
    assert_eq!(ask(light, false).0, 200, "an explicit choice can still switch models");
}

#[test]
fn a_project_adopts_the_memory_stand_in_before_opening_its_stream() {
    use earendel_core::ollama_stream::{ChatStream, NoSink};
    let heavy = "qwen3.6:35b-coding";
    let light = "qwen3.5:9b";
    let strict = Arc::new(Mutex::new(1.0));
    let macos = Arc::new(Mutex::new(5.0));
    let w = world_one_loaded(strict.clone(), macos.clone(), vec!["qwen3.5-9b"]);
    let snapshot = || {
        let (status, bytes) = request(w.port, "GET", "/earendel/downloads?job_model=qwen3.6%3A35b-coding", None);
        assert_eq!(status, 200);
        serde_json::from_slice::<Value>(&bytes).unwrap()
    };
    let (actor, note, receipt) = earendel_host::developer_runtime::job_stand_in(heavy, &snapshot())
        .expect("an installed Heavy unable to fit gets the actor admitted by the engine");
    assert_eq!(actor, light);
    for text in [note, receipt] {
        assert!(text.contains("Arc Light") && text.contains("Arc Heavy"), "{text}");
    }
    host_request(w.port, "POST", "/earendel/job/open", Some(json!({"id":"pressure-job","owner":"47321"})));
    let ask = |model: &str| request(w.port, "POST", "/api/chat", Some(json!({
        "model": model, "earendel_job": true, "earendel_job_id": "pressure-job",
        "stream": true, "messages": [{"role":"user","content":"job owner fixture"}]
    })));
    let (status, bytes) = ask(&actor);
    assert_eq!(status, 200);
    let mut stream = ChatStream::new(&actor, None, 1 << 20);
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        stream.feed(line, 0.0, &mut NoSink).unwrap();
    }
    stream.finish(0.0, &mut NoSink).unwrap();
    assert_eq!(stream.content, "qwen3.5-9b");
    assert!(w.seen.lock().unwrap().iter().any(|(_, p, b)| p == "/v1/chat/completions" && b["model"] == "qwen3.5-9b"));
    // A snapshot taken before memory tightened cannot hand foreign frames to a strict job reader.
    assert_eq!(ask(heavy).0, 503);
    host_request(w.port, "POST", "/earendel/job/close", Some(json!({"id":"pressure-job","owner":"47321"})));
    *strict.lock().unwrap() = 50.0;
    *macos.lock().unwrap() = 50.0;
    assert!(earendel_host::developer_runtime::job_stand_in(heavy, &snapshot()).is_none());
}

#[test]
fn the_registered_job_chooses_light_while_other_chats_keep_their_hold() {
    let w = world_one(Arc::new(Mutex::new(50.0)), Arc::new(Mutex::new(50.0)));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    host_request(w.port, "POST", "/earendel/job/open", Some(json!({"id":"native-job","owner":"47321"})));
    host_request(w.port, "POST", "/earendel/job/open", Some(json!({"id":"later-job","owner":"47322"})));
    let ask = |marker: Value, router: &str, slot: &str| {
        let mut b = json!({"model":"qwen3.5:9b","stream":false, "options":{"earendel_turn":"owner-test"},"messages":[{"role":"user","content":"job owner fixture"}]});
        b.as_object_mut().unwrap().extend(marker.as_object().unwrap().clone());
        let (status, data) = request(w.port, "POST", "/api/chat", Some(b));
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&data));
        let reply: Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(reply["model"], "qwen3.5:9b");
        let (_, receipt) = request(w.port, "GET", "/earendel/reasoning/applied?turn=owner-test", None);
        let receipt: Value = serde_json::from_slice(&receipt).unwrap();
        assert_eq!(receipt["turns"]["owner-test"]["slot"], slot);
        let upstream = w.seen.lock().unwrap();
        let body = &upstream.iter().rev().find(|(_,p,_)| p == "/v1/chat/completions").unwrap().2;
        assert_eq!(body["model"], router);
        assert!(reply["message"]["content"].as_str().unwrap().contains(router));
    };
    ask(json!({}), "qwen3.6-35b-coding", "Arc Heavy");
    let turn = |model: &str, lease: Option<&str>| {
        let mut b = json!({"model":model, "stream":false,"messages":[{"role":"user","content":"job owner fixture"}]});
        if let Some(id) = lease {
            b["earendel_job"] = json!(true);
            b["earendel_job_id"] = json!(id);
        }
        request(w.port, "POST", "/api/chat", Some(b)).0
    };
    assert_eq!(turn("qwen3.5:9b", Some("other-job")), 503, "an unknown job cannot select the slot");
    assert_eq!(turn("qwen3.5:9b", Some("later-job")), 503, "another job cannot silently answer with Heavy");
    ask(json!({"earendel_job":true,"earendel_job_id":"native-job"}), "qwen3.5-9b", "Arc Light");
    assert_eq!(turn("qwen3.6:35b-coding", None), 503, "a concurrent chat cannot take the job's model away");
    host_request(w.port, "POST", "/earendel/job/close", Some(json!({"id":"native-job","owner":"47321"})));
    assert_eq!(turn("qwen3.6:35b-coding", Some("native-job")), 503, "a closed job cannot reuse its lease");
    assert_eq!(turn("qwen3.6:35b-coding", Some("later-job")), 200, "the next job can now switch levels");
}

/// In «one» an open job holds Light out: a chat on Light during the job goes to the loaded Heavy and
/// never sends it away mid-job; once the job closes, the person's Light switches the level again.
#[test]
fn with_one_model_a_chat_on_light_during_a_job_does_not_unload_heavy() {
    let w = world_one(Arc::new(Mutex::new(50.0)), Arc::new(Mutex::new(50.0)));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let unloads = || w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.6-35b-coding").count();
    host_request(w.port, "POST", "/earendel/job/open", None);
    let person = json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "ciao"}]});
    let (status, _) = request(w.port, "POST", "/api/chat", Some(person.clone()));
    assert_eq!(status, 200);
    assert_eq!(unloads(), 0, "Heavy unloaded mid-job");
    host_request(w.port, "POST", "/earendel/job/close", None);
    let (status, _) = request(w.port, "POST", "/api/chat", Some(person));
    assert_eq!(status, 200);
    assert_eq!(unloads(), 1, "after the job the person's Light takes Heavy's place");
}

/// Final build (collaudo-app, 05:47, default setup «two», engine.log): at every job «qwen3.5-9b unloaded
/// for the job (pressure 1, qwen3.6-35b-coding has 1 slots)» then «qwen3.6-35b-coding unloaded to load
/// again with the room Light left (1 slots now)» and «qwen3.6-35b-coding loads for a request (25,4 GB …)».
/// A loaded Heavy runs the job as it is: it is never unloaded only for slots or room.
#[test]
fn a_job_never_unloads_a_loaded_heavy_for_slots_or_room() {
    let available = Arc::new(Mutex::new(60.0));
    let w = world_plan_with(available.clone(), |_| {});
    let unloads = |m: &str| w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == m).count();
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.8:27b", "keep_alive": -1})));
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    *available.lock().unwrap() = 12.0;
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
    assert_eq!(slots_reply(w.port)["models"]["qwen3.6:35b-coding"], json!(1), "{}", slots_reply(w.port));
    // Plenty of room once Light leaves: still no reload for a second slot.
    *available.lock().unwrap() = 60.0;
    let heavy_unloads = unloads("qwen3.6-35b-coding");
    host_request(w.port, "POST", "/earendel/job/open", None);
    assert_eq!(unloads("qwen3.6-35b-coding"), heavy_unloads, "a loaded Heavy is not reloaded for room");
    let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "x"}]})));
    assert_eq!((status, unloads("qwen3.6-35b-coding")), (200, heavy_unloads), "the job's request runs on it");
}

/// The setup asks the engine which level it keeps for work (`working` in `/earendel/downloads`) and
/// warms that one, not Heavy by name (founder 2026-11-26: on 64 GB it is Medium; the setup warmed Heavy
/// and showed «Arc Heavy pronto» on a Mac whose plan keeps another level).
#[test]
fn the_downloads_say_which_level_the_engine_keeps_for_work() {
    let w = world_with(vec![], |c| {
        c.one_model = true;
        c.memory_budget_gb = Some(45.0);
    });
    let (_, body) = request(w.port, "GET", "/earendel/downloads", None);
    let v: Value = serde_json::from_slice(&body).unwrap();
    // This world's Heavy takes 25.35 GB (q4_figures): 30.35 with the margin fits 45.0.
    assert_eq!(v["working"], "qwen3.6:35b-coding", "{v}");
    let (_, body) = request(world_with(vec![], |_| {}).port, "GET", "/earendel/downloads", None);
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["working"], Value::Null, "no budget, no plan");
}

/// The level a chat turn ran at: in the done frame, and kept by the turn id the chat filter puts in
/// the options so the page can show it beside the answer's model (2026-11-29).
#[test]
fn the_level_a_turn_ran_at_is_reported_and_kept_by_turn() {
    let w = world(vec![]);
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.5:9b", "stream": false, "think": true,
        "options": {"thinking_budget_tokens": 768, "earendel_turn": "msg-1"}, "messages": [{"role": "user", "content": "2+2"}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["earendel_reasoning"]["level"], "acceso");
    assert_eq!(v["earendel_reasoning"]["tokens"], 768, "a caller's own cap is said");
    let (status, body) = request(w.port, "GET", "/earendel/reasoning/applied?turn=msg-1,msg-2", None);
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["turns"]["msg-1"]["level"], "acceso");
    assert!(v["turns"].get("msg-2").is_none());
    let seen = w.seen.lock().unwrap();
    let (_, _, sent) = seen.iter().rev().find(|(_, p, _)| p == "/v1/chat/completions").unwrap();
    assert!(sent.get("earendel_turn").is_none() && sent["options"].is_null(), "the turn id stays in the engine: {sent}");
    drop(seen);
    let (status, body) = request(w.port, "GET", "/earendel/reasoning", None);
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert!(v["models"]["qwen3.5:9b"]["levels"].as_array().is_some_and(|l| l.iter().any(|x| x["id"] == "acceso")), "{v}");
}

/// A GGUF header with string metadata only, for /api/show.
fn gguf_with(meta: &[(&str, &str)]) -> Vec<u8> {
    let mut b = b"GGUF".to_vec();
    b.extend(3u32.to_le_bytes());
    b.extend(0u64.to_le_bytes());
    b.extend((meta.len() as u64).to_le_bytes());
    for (k, v) in meta {
        b.extend((k.len() as u64).to_le_bytes());
        b.extend(k.as_bytes());
        b.extend(8u32.to_le_bytes());
        b.extend((v.len() as u64).to_le_bytes());
        b.extend(v.as_bytes());
    }
    b.extend(vec![0u8; 256]);
    b
}

/// misura-ragionamento, 2026-11-29: Gemma 4's template marks reasoning with `<|think|>`, not `<think>`,
/// so /api/show did not declare «thinking» and every job turn on Medium sent think: false. Thinking
/// support now comes from what the template reads.
#[test]
fn show_declares_thinking_for_a_template_that_reads_enable_thinking_without_think_tags() {
    let dir = scratch("facade-gemma");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let template = "{%- set enable_thinking = enable_thinking | default(false) -%}{%- if enable_thinking -%}<|think|>{%- endif -%}";
    let gemma = ollama.model_v2("gemma4", "26b", &gguf_with(&[("general.architecture", "gemma4"), ("general.name", "gemma-4-26B-A4B-it"), ("tokenizer.chat_template", template)]), None, json!({}));
    let catalog = Catalog::new(vec![Entry::new("qwen3.8:27b", Role::Medium, "gemma4", "26b", &gemma.manifest)]);
    let (router, _seen, _slots) = fake_router(vec![]);
    let mut cfg = FacadeConfig::new(catalog, Store::new(dir.join("own"), Some(dir.join("ollama"))), router);
    cfg.listen_port = 0;
    cfg.registry = String::new();
    let facade = Facade::start(cfg).unwrap();
    let (status, body) = request(facade.port(), "POST", "/api/show", Some(json!({"model": "qwen3.8:27b"})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let show: Value = serde_json::from_slice(&body).unwrap();
    assert!(show["capabilities"].as_array().unwrap().iter().any(|c| c == "thinking"), "{show}");
    let (_, body) = request(facade.port(), "GET", "/earendel/reasoning", None);
    let table: Value = serde_json::from_slice(&body).unwrap();
    let row = &table["models"]["qwen3.8:27b"];
    assert_eq!((row["family"].clone(), row["template_default_on"].clone(), row["server_default_on"].clone()), (json!("gemma4"), json!(false), json!(true)), "{table}");
    assert_eq!(row["named_levels"], json!(false), "only on and off: no levels of ours");
}

/// A Hugging Face stand-in for one file: `mode` "cut-once" answers the first whole-file request with
/// the full length, half the bytes and a clean close, then honours Range; "missing" answers 404;
/// "cut-then-missing" cuts once, then answers 404.
/// Records the Range headers asked.
fn fake_hugging_face(bytes: Vec<u8>, mode: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let ranges: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = ranges.clone();
    std::thread::spawn(move || {
        let mut cut = mode.starts_with("cut");
        let mut cuts = 0;
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut range = None;
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("range:") {
                    range = Some(v.trim().to_string());
                }
            }
            let mut stream = stream;
            if mode == "slow" {
                std::thread::sleep(Duration::from_millis(800));
            }
            if mode == "missing" || (mode == "cut-then-missing" && cuts > 0) {
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                continue;
            }
            match range {
                Some(r) => {
                    seen.lock().unwrap().push(r.clone());
                    let start: usize = r.trim_start_matches("bytes=").trim_end_matches('-').parse().unwrap();
                    let part = &bytes[start..];
                    let _ = write!(stream, "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{}/{}\r\nConnection: close\r\n\r\n", part.len(), bytes.len() - 1, bytes.len());
                    let _ = stream.write_all(part);
                }
                None => {
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len());
                    cuts += cut as usize;
                    let _ = stream.write_all(if std::mem::take(&mut cut) { &bytes[..bytes.len() / 2] } else { &bytes });
                }
            }
        }
    });
    (url, ranges)
}

/// A level from Hugging Face not on disk, behind `hf` (the offers' base); the first wait after a
/// network failure is 50 ms.
fn world_hf_level(hf: String, bytes: &[u8]) -> (Facade, std::path::PathBuf) {
    world_hf_level_with(hf, bytes, |_| {})
}

fn world_hf_level_with(hf: String, bytes: &[u8], tweak: impl FnOnce(&mut FacadeConfig)) -> (Facade, std::path::PathBuf) {
    let dir = scratch("facade-hf-pull");
    let mut light = Entry::new("qwen3.5:9b", Role::Light, "qwen3.5", "9b-q8_0", &"ab".repeat(32));
    light.hf = Some(earendel_engine::catalog::HfFile::new("org/level-GGUF", &"1".repeat(40), "level-Q8_0.gguf", bytes.len() as u64, &common::digest(bytes)));
    let (router, _seen, _) = fake_router(vec![]);
    let mut cfg = FacadeConfig::new(Catalog::new(vec![light]), Store::new(dir.join("own"), None), router);
    cfg.listen_port = 0;
    cfg.registry = "http://127.0.0.1:1".into();
    cfg.offers_base = hf;
    cfg.pull_retry = Duration::from_millis(50);
    tweak(&mut cfg);
    (Facade::start(cfg).unwrap(), dir)
}

/// Audit 2026-11-29: the first start's download was one attempt. A Wi-Fi drop or a CDN reset
/// mid-file sent `{"error"}` to the setup, which stopped with «Preparazione interrotta» while its
/// screen promised the download would resume by itself. A network failure once bytes have arrived
/// is tried again from the partial file, and the stream ends in success with no error line.
#[test]
fn the_setup_s_download_resumes_by_itself_after_the_network_drops() {
    let bytes: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let (hf, ranges) = fake_hugging_face(bytes.clone(), "cut-once");
    let (f, dir) = world_hf_level(hf, &bytes);
    let (status, body) = request(f.port(), "POST", "/api/pull", Some(json!({"model": "qwen3.5:9b"})));
    assert_eq!(status, 200);
    let events = lines(&body);
    assert!(events.iter().all(|e| e.get("error").is_none()), "{events:?}");
    assert_eq!(events.last().unwrap()["status"], "success", "{events:?}");
    assert_eq!(*ranges.lock().unwrap(), vec!["bytes=150000-".to_string()], "resumed from the half that arrived");
    // The setup reads with a 120 s timeout: the numbers reached before the cut are repeated while
    // the pull waits to try again.
    let at_cut = events.iter().filter(|e| e["completed"].as_u64() == Some(150_000)).count();
    assert!(at_cut >= 2, "{events:?}");
    let file = earendel_engine::catalog::HfFile::new("org/level-GGUF", &"1".repeat(40), "level-Q8_0.gguf", bytes.len() as u64, &common::digest(&bytes)).path(&dir.join("own"));
    assert_eq!(std::fs::read(file).unwrap(), bytes);
}

/// What is not the network still fails at once with its reason: a file the server does not have
/// (HTTP 404), and a first start with no network at all (nothing arrived yet), whose message says
/// to check the connection and press Riprova.
#[test]
fn the_setup_s_download_still_fails_at_once_when_retrying_cannot_help() {
    let (hf, _) = fake_hugging_face(vec![1, 2, 3], "missing");
    let (f, _) = world_hf_level(hf, &[1, 2, 3]);
    let started = std::time::Instant::now();
    let (_, body) = request(f.port(), "POST", "/api/pull", Some(json!({"model": "qwen3.5:9b"})));
    let last = lines(&body).last().cloned().unwrap();
    assert!(last["error"].as_str().is_some_and(|e| e.contains("HTTP Error 404")), "{last}");

    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let closed = format!("http://127.0.0.1:{}", probe.local_addr().unwrap().port());
    drop(probe);
    let (f, _) = world_hf_level(closed, &[1, 2, 3]);
    let (_, body) = request(f.port(), "POST", "/api/pull", Some(json!({"model": "qwen3.5:9b"})));
    let last = lines(&body).last().cloned().unwrap();
    assert!(last["error"].as_str().is_some_and(|e| e.contains("connessione a internet")), "{last}");

    // An HTTP error after bytes arrived is not the network: it ends too.
    let bytes = vec![5u8; 10_000];
    let (hf, _) = fake_hugging_face(bytes.clone(), "cut-then-missing");
    let (f, _) = world_hf_level(hf, &bytes);
    let (_, body) = request(f.port(), "POST", "/api/pull", Some(json!({"model": "qwen3.5:9b"})));
    let last = lines(&body).last().cloned().unwrap();
    assert!(last["error"].as_str().is_some_and(|e| e.contains("HTTP Error 404")), "{last}");
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}

/// Audit 2026-11-29 (#8): a model whose file failed its checksum and was removed read as failed
/// and waited for Riprova or the next start. It is downloaded again by itself in the same run,
/// its row saying why while it downloads, and the router's preset follows once it is back.
#[test]
fn a_model_whose_file_failed_its_checksum_is_downloaded_again_in_the_same_run() {
    let bytes: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
    let (hf, _) = fake_hugging_face(bytes.clone(), "slow");
    let changed = Arc::new(Mutex::new(0usize));
    let seen = changed.clone();
    let (f, dir) = world_hf_level_with(hf, &bytes, move |c| c.on_models_changed = Some(Arc::new(move || *seen.lock().unwrap() += 1)));
    let row = |f: &Facade| -> Value {
        let v: Value = serde_json::from_slice(&request(f.port(), "GET", "/earendel/downloads", None).1).unwrap();
        v["models"].as_array().unwrap().iter().find(|m| m["name"] == "qwen3.5:9b").unwrap().clone()
    };
    let repair = f.repairer();
    repair("qwen3.5:9b", "the file did not match its checksum: it is downloaded again");
    let now = row(&f);
    assert_eq!(now["state"], "downloading", "{now}");
    assert_eq!(now["note"], "the file did not match its checksum: it is downloaded again", "the person sees why: {now}");
    let t = std::time::Instant::now();
    while row(&f)["state"] != "downloaded" && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let done = row(&f);
    assert_eq!(done["state"], "downloaded", "{done}");
    assert!(done["note"].is_null(), "{done}");
    let file = earendel_engine::catalog::HfFile::new("org/level-GGUF", &"1".repeat(40), "level-Q8_0.gguf", bytes.len() as u64, &common::digest(&bytes)).path(&dir.join("own"));
    assert_eq!(std::fs::read(file).unwrap(), bytes);
    assert!(*changed.lock().unwrap() >= 1, "the preset is written again with the model back");
}

/// With downloads off (model-engine.json `allow_pull`), a removed model cannot come back by itself:
/// its row says so, and what to do.
#[test]
fn with_downloads_off_a_removed_model_says_how_to_get_it_back() {
    let (f, _) = world_hf_level_with("http://127.0.0.1:1".into(), &[1, 2, 3], |c| c.registry = String::new());
    f.repairer()("qwen3.5:9b", "the file did not match its checksum");
    let v: Value = serde_json::from_slice(&request(f.port(), "GET", "/earendel/downloads", None).1).unwrap();
    let row = v["models"].as_array().unwrap().iter().find(|m| m["name"] == "qwen3.5:9b").unwrap().clone();
    assert_eq!(row["state"], "failed", "{row}");
    let error = row["error"].as_str().unwrap_or("");
    assert!(error.contains("allow_pull") && error.contains("the file did not match its checksum"), "{row}");
}

/// Audit 2026-11-29: the setup checks the first model's size plus 5 GB free, then the engine
/// refused the same download below its size plus 20 GB (the floor meant for the levels downloaded
/// by themselves), so a Mac with 10-25 GB free passed the setup's check and stopped at the first
/// start. A download the setup or the person asks for keeps 5 GB free, as the setup says.
#[test]
fn a_download_asked_for_keeps_the_setup_s_floor_not_the_background_s() {
    let bytes: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
    let (hf, _) = fake_hugging_face(bytes.clone(), "whole");
    let (f, _) = world_hf_level_with(hf.clone(), &bytes, |c| c.disk_free_gb = Some(Arc::new(|| Some(10.0))));
    let (_, body) = request(f.port(), "POST", "/api/pull", Some(json!({"model": "qwen3.5:9b"})));
    let events = lines(&body);
    assert!(events.iter().all(|e| e.get("error").is_none()), "{events:?}");
    assert_eq!(events.last().unwrap()["status"], "success", "{events:?}");

    let (f, _) = world_hf_level_with(hf, &bytes, |c| c.disk_free_gb = Some(Arc::new(|| Some(3.0))));
    let (_, body) = request(f.port(), "POST", "/api/pull", Some(json!({"model": "qwen3.5:9b"})));
    let last = lines(&body).last().cloned().unwrap();
    assert!(last["error"].as_str().is_some_and(|e| e.starts_with("Spazio insufficiente") && e.contains("servono circa 6 GB")), "{last}");
}

/// Audit 2026-11-29: a developer job the host never closed (it crashed, or its close did not reach
/// the engine) was dropped only while Light was held out for it; otherwise (one model in memory,
/// or Light kept beside Heavy) the engine counted it open for good: busy for every prewarm, every
/// level change waiting. A job open longer than the hold counts as gone wherever jobs are counted.
#[test]
fn a_job_never_closed_stops_counting_after_the_hold() {
    let w = world_with(vec![], |c| {
        c.one_model = true;
        c.job_hold_max = Duration::from_millis(300);
    });
    let opened: Value = serde_json::from_slice(&host_request(w.port, "POST", "/earendel/job/open", None).1).unwrap();
    assert_eq!(opened["jobs"], json!(1), "{opened}");
    assert_eq!(opened["light_held"], json!(false), "{opened}");
    std::thread::sleep(Duration::from_millis(500));
    // The next job finds only itself open.
    let again: Value = serde_json::from_slice(&host_request(w.port, "POST", "/earendel/job/open", None).1).unwrap();
    assert_eq!(again["jobs"], json!(1), "{again}");
}

/// Review 2026-11-29 of the hold above: it was measured from the job's opening, so a real job
/// slower than the hold (a slow model is never cut) stopped counting while its requests still came.
/// The hold runs from the job's last request: a job still calling the model stays open.
#[test]
fn a_job_still_calling_the_model_keeps_counting_past_the_hold() {
    let w = world_with(vec![], |c| {
        c.one_model = true;
        c.job_hold_max = Duration::from_millis(600);
    });
    let opened: Value = serde_json::from_slice(&host_request(w.port, "POST", "/earendel/job/open", None).1).unwrap();
    assert_eq!(opened["jobs"], json!(1), "{opened}");
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(250));
        let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
        assert_eq!(status, 200);
    }
    // 1.25 s after the opening, 0.25 s after its last request: still open, so the next job is the second.
    let again: Value = serde_json::from_slice(&host_request(w.port, "POST", "/earendel/job/open", None).1).unwrap();
    assert_eq!(again["jobs"], json!(2), "{again}");
}

/// Audit 2026-11-29 (#7): a job's open and close carry its id and its host (`owner`, the host's
/// port). A job whose host keeps declaring it keeps its hold however long it goes without a model
/// request; its close removes that job and no other; opening the same id twice counts it once; and
/// once its host falls silent (it crashed and nothing restarted it) the job ends.
#[test]
fn a_job_its_host_keeps_declaring_holds_however_long_and_ends_when_the_host_falls_silent() {
    let w = world_with(vec![], |c| {
        c.one_model = true;
        c.job_hold_max = Duration::from_millis(300);
        c.job_declare_max = Duration::from_millis(500);
    });
    let post = |path: &str, body: Value| -> Value { serde_json::from_slice(&host_request(w.port, "POST", path, Some(body)).1).unwrap() };
    assert_eq!(post("/earendel/job/open", json!({"id": "a", "owner": "47321"}))["jobs"], json!(1));
    assert_eq!(post("/earendel/job/open", json!({"id": "a", "owner": "47321"}))["jobs"], json!(1), "the same id counts once");
    assert_eq!(post("/earendel/job/open", json!({"id": "b", "owner": "47321"}))["jobs"], json!(2));
    for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(150));
        post("/earendel/jobs/declare", json!({"owner": "47321", "ids": ["a", "b"]}));
    }
    // 0.9 s, three times the hold of a job without a host, with no model request: still open.
    assert_eq!(post("/earendel/job/open", json!({"id": "c", "owner": "47321"}))["jobs"], json!(3), "a declared job is never timed out");
    let closed = post("/earendel/job/close", json!({"id": "a", "owner": "47321"}));
    assert_eq!(closed["jobs"], json!(2), "{closed}");
    let again = post("/earendel/job/close", json!({"id": "a", "owner": "47321"}));
    assert_eq!(again["jobs"], json!(2), "a second close of the same job closes nothing else: {again}");
    // The host falls silent: its jobs end after job_declare_max.
    std::thread::sleep(Duration::from_millis(800));
    let (_, body) = host_request(w.port, "POST", "/earendel/job/close", Some(json!({"id": "nothing"})));
    let silent: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(silent["jobs"], json!(0), "a silent host's jobs hold nothing: {silent}");
}

/// Audit 2026-11-29 (#7): the host declares the jobs it has open when it starts (and again while it
/// runs), so the jobs a crashed host left open stop holding the engine as soon as it starts again
/// (on the same port, so as the same owner): the declared list replaces that owner's jobs, and with
/// none left Light may load again. Another host (a test host on its own port) never ends them.
#[test]
fn the_host_s_declaration_replaces_the_jobs_a_crashed_host_left_open() {
    let w = world_with(vec![], |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.slots = 2;
            }
        }
        c.memory_budget_gb = Some(38.0);
        c.available_memory = Some(Arc::new(|| Some(80.0)));
        c.pressure = Some(Arc::new(|| Some(2)));
        c.pressure_hold = Duration::from_secs(3600);
    });
    let post = |path: &str, body: Value| -> Value { serde_json::from_slice(&host_request(w.port, "POST", path, Some(body)).1).unwrap() };
    post("/earendel/job/open", json!({"id": "old-1", "owner": "47321"}));
    let opened = post("/earendel/job/open", json!({"id": "old-2", "owner": "47321"}));
    assert_eq!((opened["jobs"].clone(), opened["light_held"].clone()), (json!(2), json!(true)), "{opened}");
    // Another host on its own port declares none: the app host's jobs stay.
    let other = post("/earendel/jobs/declare", json!({"owner": "52011", "ids": []}));
    assert_eq!(other["jobs"], json!(2), "another host never ends them: {other}");
    // The app host again, restarted, with one job of its own.
    let declared = post("/earendel/jobs/declare", json!({"owner": "47321", "ids": ["new-1"]}));
    assert_eq!(declared["jobs"], json!(1), "{declared}");
    assert_eq!(declared["light_held"], json!(true), "its own job still holds: {declared}");
    let closed = post("/earendel/job/close", json!({"id": "old-1", "owner": "47321"}));
    assert_eq!(closed["jobs"], json!(1), "an old job is gone already: {closed}");
    // Restarted with no job: nothing holds the engine any more.
    let empty = post("/earendel/jobs/declare", json!({"owner": "47321", "ids": []}));
    assert_eq!((empty["jobs"].clone(), empty["light_held"].clone()), (json!(0), json!(false)), "{empty}");
    let (status, body) = host_request(w.port, "POST", "/earendel/jobs/declare", Some(json!({"owner": "47321", "ids": "new-1"})));
    assert_eq!(status, 400, "a declaration is a list of ids: {}", String::from_utf8_lossy(&body));
    let (status, body) = host_request(w.port, "POST", "/earendel/jobs/declare", Some(json!({"ids": []})));
    assert_eq!(status, 400, "a declaration names its host: {}", String::from_utf8_lossy(&body));
}

/// Review 2026-11-29: the wait before trying again (and the wait for the background downloader)
/// looped while the model's download lock could not be taken. A lock poisoned by a panicked
/// thread never can be, so the setup got keepalives for good and no other attempt. Only a lock
/// another download holds is waited for; a poisoned one is used, as pull_tracked does.
#[test]
fn the_setup_s_download_resumes_even_with_a_poisoned_download_lock() {
    let bytes: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let (hf, ranges) = fake_hugging_face(bytes.clone(), "cut-once");
    let dir = scratch("facade-hf-poisoned");
    let mut light = Entry::new("qwen3.5:9b", Role::Light, "qwen3.5", "9b-q8_0", &"ab".repeat(32));
    light.hf = Some(earendel_engine::catalog::HfFile::new("org/level-GGUF", &"1".repeat(40), "level-Q8_0.gguf", bytes.len() as u64, &common::digest(&bytes)));
    let (router, _seen, _) = fake_router(vec![]);
    let mut cfg = FacadeConfig::new(Catalog::new(vec![light]), Store::new(dir.join("own"), None), router);
    cfg.listen_port = 0;
    cfg.registry = "http://127.0.0.1:1".into();
    cfg.offers_base = hf;
    cfg.pull_retry = Duration::from_millis(50);
    let lock = cfg.downloads.lock_for("qwen3.5:9b");
    let _ = std::thread::spawn(move || {
        let _held = lock.lock().unwrap();
        panic!("a download thread panics holding the lock");
    })
    .join();
    let f = Facade::start(cfg).unwrap();
    let port = f.port();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(request(port, "POST", "/api/pull", Some(json!({"model": "qwen3.5:9b"}))));
    });
    let (status, body) = rx.recv_timeout(Duration::from_secs(20)).expect("the pull ends instead of waiting for a poisoned lock");
    assert_eq!(status, 200);
    let events = lines(&body);
    assert_eq!(events.last().unwrap()["status"], "success", "{events:?}");
    assert_eq!(*ranges.lock().unwrap(), vec!["bytes=150000-".to_string()]);
}

/// The engine's job flag and a prewarm's cancel are the host's to change: without the host's admin
/// token (a page served on localhost, any other local program) they are refused and nothing changes;
/// with it they work as before.
#[test]
fn job_declarations_and_prewarm_cancel_need_the_hosts_token() {
    let w = world(vec![]);
    let jobs = |w: &World| serde_json::from_slice::<Value>(&host_request(w.port, "POST", "/earendel/jobs/declare", Some(json!({"owner": "47321", "ids": []}))).1).unwrap()["jobs"].clone();
    for (path, body) in [
        ("/earendel/job/open", json!({"id": "1-1", "owner": "47321"})),
        ("/earendel/job/close", json!({"id": "1-1", "owner": "47321"})),
        ("/earendel/jobs/declare", json!({"owner": "47321", "ids": ["1-1"]})),
        ("/earendel/prewarm/cancel", json!({})),
    ] {
        for headers in [vec![], vec![("X-Earendel-Admin", "wrong")], vec![("Origin", "http://localhost:5173")]] {
            let (status, answer) = request_with(w.port, "POST", path, Some(body.clone()), &headers);
            assert_eq!(status, 403, "{path} {headers:?}: {}", String::from_utf8_lossy(&answer));
        }
    }
    assert_eq!(jobs(&w), json!(0), "no job was opened by the refused requests");
    assert_eq!(host_request(w.port, "POST", "/earendel/job/open", Some(json!({"id": "1-1", "owner": "47321"}))).0, 200);
    assert_eq!(serde_json::from_slice::<Value>(&host_request(w.port, "POST", "/earendel/job/close", Some(json!({"id": "1-1", "owner": "47321"}))).1).unwrap()["jobs"], json!(0));
    assert_eq!(host_request(w.port, "POST", "/earendel/prewarm/cancel", Some(json!({}))).0, 200);
}

/// A world in «one» on a 64 GB Mac whose Heavy is Inkling 2 Mini's measure (38.82 GB at 256K, 33.2 at
/// 128K, ubatch 128), with `free` GB read; the windows the engine set before a load are recorded.
fn world_inkling(free: f64) -> (World, Arc<Mutex<Vec<(String, Option<(u32, Option<u32>)>)>>>) {
    let set: Arc<Mutex<Vec<(String, Option<(u32, Option<u32>)>)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let w = world_with(vec![], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.ctx = 262_144;
                e.memory_gb = Some((38.82, 4.7));
                e.ubatch = Some(128);
                e.costs = vec![(262_144, 38.82, Some(128)), (131_072, 33.2, Some(128))];
            }
        }
        c.one_model = true;
        c.memory_budget_gb = Some(45.0);
        c.available_memory = Some(Arc::new(move || Some(free)));
        c.on_window = Some(Arc::new(move |id: &str, w: Option<(u32, Option<u32>)>| record.lock().unwrap().push((id.to_string(), w))));
    });
    (w, set)
}

/// Live use 2026-11-29: 43.78 GB free, Inkling 2 Mini at 256K refused for 43.82 (its cost and the 5 GB
/// planning margin). Just under its cost and the load figure (40.82) it now loads at 128K at once (the
/// host's preload at the start), the preset takes 128K and its ubatch, and the first answer says which
/// window and why; the next does not.
#[test]
fn heavy_short_of_memory_for_its_window_loads_at_the_smaller_one_and_says_so() {
    let (w, set) = world_inkling(40.0);
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!((status, v["done_reason"].as_str()), (200, Some("load")), "loaded, not deferred: {v}");
    let ask = || {
        let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        let v: Value = serde_json::from_slice(&body).unwrap();
        v["message"]["content"].as_str().unwrap().to_string()
    };
    assert_eq!(*set.lock().unwrap(), vec![("qwen3.6-35b-coding".to_string(), Some((131_072, Some(128))))]);
    // /api/ps tells the host the window it is served at, and the size at that window.
    let ps: Value = serde_json::from_slice(&request(w.port, "GET", "/api/ps", None).1).unwrap();
    let heavy = ps["models"].as_array().unwrap().iter().find(|m| m["name"] == "qwen3.6:35b-coding").cloned().unwrap_or_else(|| panic!("{ps}"));
    assert_eq!(heavy["context_length"], json!(131_072), "{heavy}");
    assert!((heavy["size"].as_f64().unwrap() / 1e9 - 33.2).abs() < 0.01, "{heavy}");
    let first = ask();
    assert!(first.starts_with("_Arc Heavy lavora con Qwen3.6 35B-A3B coding a una finestra di 128K invece di 256K, perché macOS ha 40,0 GB liberi e per 256K ne servono 40,8._"), "{first}");
    assert!(!first.contains("rispondo con"), "Heavy answers itself, no stand-in: {first}");
    let routed: Vec<Value> = w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/v1/chat/completions").map(|(_, _, b)| b["model"].clone()).collect();
    assert_eq!(routed, vec![json!("qwen3.6-35b-coding")]);
    let second = ask();
    assert!(!second.contains("finestra"), "told once: {second}");
}

/// Just above its cost and the load figure: the planned window, no note, the preset left as it is.
#[test]
fn heavy_with_room_for_its_window_loads_it() {
    let (w, set) = world_inkling(40.9);
    request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert!(!v["message"]["content"].as_str().unwrap().starts_with('_'), "{v}");
    assert!(set.lock().unwrap().is_empty(), "{:?}", set.lock().unwrap());
    let ps: Value = serde_json::from_slice(&request(w.port, "GET", "/api/ps", None).1).unwrap();
    assert_eq!(ps["models"][0]["context_length"], json!(262_144), "{ps}");
}

/// Short even for 128K (33.2 + 2.0): the load is refused, and the answer names the model, the GB missing and
/// what the person can do; nothing loads into swap.
#[test]
fn heavy_short_of_memory_for_every_window_says_what_it_waits_for_and_what_to_do() {
    let (w, set) = world_inkling(34.0);
    let (status, body) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "prompt": "Capitale della Francia?", "stream": false, "keep_alive": -1})));
    let text = String::from_utf8_lossy(&body).to_string();
    assert_eq!(status, 503, "{text}");
    assert!(text.contains("Arc Heavy non carica Qwen3.6 35B-A3B coding"), "the model: {text}");
    assert!(text.contains("finestra più piccola (128K) mancano 1,3 GB") && text.contains("ne servono 35,2 liberi") && text.contains("ne restano 34,0"), "what is missing: {text}");
    assert!(text.contains("Chiudi un'app o scegli un modello più leggero"), "what the person can do: {text}");
    assert!(set.lock().unwrap().is_empty());
    assert!(!w.seen.lock().unwrap().iter().any(|(_, p, b)| p == "/models/load" && b["model"] == "qwen3.6-35b-coding"));
}

/// A job reads `/api/show` at its start, before its first turn loads the model: the window it reports
/// for a model not loaded is the one its next load would get now, so the job is sized for 128K from its
/// first step (not after llama-server reports the context full).
#[test]
fn show_reports_the_window_the_next_load_gets_before_the_model_is_loaded() {
    let served = |free: f64| {
        let (w, _) = world_inkling(free);
        let (status, body) = request(w.port, "POST", "/api/show", Some(json!({"model": "qwen3.6:35b-coding"})));
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        let v: Value = serde_json::from_slice(&body).unwrap();
        let info = v["model_info"].as_object().unwrap().clone();
        let ctx = info.iter().find(|(k, _)| k.ends_with("context_length")).map(|(_, n)| n.clone());
        assert!(!w.seen.lock().unwrap().iter().any(|(_, p, _)| p == "/models/load"), "asking loads nothing");
        ctx
    };
    assert_eq!(served(40.0), Some(json!(131_072)));
    assert_eq!(served(40.9), Some(json!(262_144)));
}

#[test]
fn a_chat_routing_request_goes_before_the_next_job_step_and_reports_its_wait() {
    for path in ["/api/chat", "/api/generate"] {
        use earendel_engine::slots::SlotCache;
        let cache = Arc::new(SlotCache::new(scratch("turn-order"), 1 << 30, 0));
        let model = "qwen3.5:9b";
        let id = "qwen3.5-9b";
        let (release, held) = std::sync::mpsc::channel();
        let w = world_with_gate(vec![id], |cfg| cfg.slots = Some(cache.clone()), Some(Arc::new(Mutex::new(Some(held)))));
        let registration = json!({"id":"routing-job","owner":"47321"});
        assert_eq!(host_request(w.port, "POST", "/earendel/job/open", Some(registration.clone())).0, 200);
        let send = |path: &'static str, body: Value| {
            let port = w.port;
            std::thread::spawn(move || request(port, "POST", path, Some(body)).0)
        };
        let job = |question: &str| json!({"model":model, "messages":[{"role":"user","content":question}], "earendel_job":true,"earendel_job_chat":"chat-X","earendel_job_id":registration["id"]});
        let first = send("/api/chat", job("first job step"));
        let sent = || w.seen.lock().unwrap().iter().filter(|(_, p, _)| p == "/v1/chat/completions")
            .map(|(_, _, b)| b["messages"][0]["content"].clone()).collect::<Vec<_>>();
        assert!(wait_for(|| sent().len() == 1));
        let next = send("/api/chat", job("next step"));
        assert!(wait_for(|| cache.queued(id) == 1));
        let mut body = json!({"model":model,"options":{"earendel_wait_turn":"turn-Y","earendel_internal":true}});
        if path == "/api/chat" {
            body["messages"] = json!([{"role":"user","content":"classify this question"}]);
        } else {
            body["prompt"] = json!("classify this question");
        }
        let question = send(path, body);
        let reading = || serde_json::from_slice::<Value>(&request(w.port, "GET", "/earendel/reading", None).1).unwrap();
        assert!(wait_for(|| reading()["waiting"].as_array().is_some_and(|rows| rows.iter().any(|r|
            r["turn"] == "turn-Y" && r["reason"] == "job_step" && r["chat"] == "chat-X"))));
        assert_eq!(sent(), vec![json!("first job step")]);
        release.send(()).unwrap();
        for response in [first, question, next] {
            assert_eq!(response.join().unwrap(), 200);
        }
        assert_eq!(sent(), vec![json!("first job step"),json!("classify this question"),json!("next step")]);
        assert!(reading()["waiting"].is_null());
        assert_eq!(host_request(w.port, "POST", "/earendel/job/close", Some(registration)).0, 200);
    }
}

#[test]
fn an_openai_question_and_an_ollama_job_can_return_to_their_saved_prompts() {
    use earendel_engine::slots::SlotCache;
    let dir = scratch("openai-turn-order");
    let model = "qwen3.5:9b";
    let w = world_with(vec!["qwen3.5-9b"], |cfg| cfg.slots = Some(Arc::new(SlotCache::new(dir.clone(), 1 << 30, 1))));
    for (path, who, stream) in [("/api/chat", "job", true), ("/v1/chat/completions", "person", true),
        ("/api/chat", "job", false), ("/v1/chat/completions", "person", false)] {
        let mut messages = vec![json!({"role":"user","content":format!("KV fixture {who}")})];
        if !stream {
            messages.push(json!({"role":"user","content":"continue"}));
        }
        let body = json!({"model":model,"messages":messages,"stream":stream});
        let (status, reply) = request(w.port, "POST", path, Some(body));
        assert_eq!(status, 200);
        if !stream {
            let result: Value = serde_json::from_slice(&reply).unwrap();
            let reused = if path == "/api/chat" { &result["prompt_cached_count"] } else { &result["usage"]["prompt_tokens_details"]["cached_tokens"] };
            assert_eq!(reused.as_u64(), Some(json!([messages[0]]).to_string().len() as u64 - 1), "{result}");
        }
    }
    let actions = w.seen.lock().unwrap().iter().filter(|(_, p, _)| p.starts_with("/slots/0?"))
        .map(|(_, p, b)| (p.contains("action=save"), b["filename"].clone())).collect::<Vec<_>>();
    assert_eq!(actions.len(), 4, "{actions:?}");
    assert_eq!(actions.iter().map(|a| a.0).collect::<Vec<_>>(), [true,true,false,false]);
    assert_ne!(actions[0].1, actions[1].1);
    assert_eq!(actions[0].1, actions[2].1);
    assert_eq!(actions[1].1, actions[3].1);
}

#[test]
fn local_job_calls_share_one_permit_across_cloud_fallback_and_release_it_on_disconnect() {
    fn send(port: u16, body: Value, pass: &str) -> TcpStream {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
        let data = body.to_string();
        write!(s, "POST /api/chat HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nX-Earendel-Cloud: {pass}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",data.len()).unwrap();
        s
    }
    let dir = scratch("queue-cloud-pass");
    let pass = earendel_address::cloud_pass_in(&dir.join("cloud")).unwrap();
    let w = world_with(vec![], |cfg| cfg.cloud = host_gate(&dir));
    assert_eq!(host_request(w.port, "POST", "/earendel/job/open", Some(json!({"id":"local-job","owner":"host-test"}))).0, 200);
    let mut active = send(w.port, json!({"model":"qwen3.6:35b-coding","earendel_job":true,"earendel_job_id":"local-job","stream":true,
        "messages":[{"role":"user","content":"stalled prewarm for job queue"}]}), &pass);
    let mut status = [0;12];
    active.read_exact(&mut status).unwrap();
    assert_eq!(&status, b"HTTP/1.1 200");

    // A second helper of the job reuses its reservation and can take another model slot.
    let helper = json!({"model":"qwen3.6:35b-coding","earendel_job":true,"earendel_job_id":"local-job",
        "messages":[{"role":"user","content":"parallel helper"}],"stream":false});
    assert_eq!(request(w.port,"POST","/api/chat",Some(helper)).0,200);

    // A structured call asked for the cloud; the disabled provider falls back to local Light.
    let mut queued = send(w.port, json!({"model":"cloud/openai/private","earendel_local_job_call":true,
        "messages":[{"role":"user","content":"second job"}],"stream":false}), &pass);
    queued.set_read_timeout(Some(Duration::from_millis(150))).unwrap();
    let err = queued.read(&mut [0]).expect_err("the local fallback waits for the active job stream");
    assert!(matches!(err.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock), "{err}");
    let (status, _) = request(w.port, "POST", "/api/chat", Some(json!({"model":"qwen3.5:9b",
        "messages":[{"role":"user","content":"ordinary chat"}],"stream":false})));
    assert_eq!(status, 200);
    assert!(!w.seen.lock().unwrap().iter().any(|(_,p,b)| p == "/v1/chat/completions" && b["messages"].to_string().contains("second job")));

    // Stop only the active request. The waiter completes through the local router.
    drop(active);
    queued.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
    let mut reply = String::new();
    queued.read_to_string(&mut reply).unwrap();
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    assert!(w.seen.lock().unwrap().iter().any(|(_,p,b)| p == "/v1/chat/completions" && b["messages"].to_string().contains("second job")));
}

// ---- the job's direct wire: /v1/chat/completions (0.5.0, session 4) ----------------------------------

/// One multi-turn job conversation in the tool loop's own shape (Ollama's messages: thinking, tool calls
/// with object arguments, one with an id and one without, results named by tool).
fn job_turn(wire: earendel_job::ollama::Wire) -> earendel_job::ollama::ChatTurn {
    earendel_job::ollama::ChatTurn {
        model: "qwen3.6:35b-coding".into(),
        messages: json!([
            {"role": "system", "content": "You are Arc."},
            {"role": "user", "content": "Fix the failing test."},
            {"role": "assistant", "content": "", "thinking": "Read it first.", "tool_calls": [
                {"id": "c0", "function": {"name": "read_file", "arguments": {"path": "src/lib.rs"}}}]},
            {"role": "tool", "tool_name": "read_file", "content": "fn add() {}", "tool_call_id": "c0"},
            {"role": "assistant", "content": "Now the fix.", "tool_calls": [
                {"function": {"index": 0, "name": "write_file", "arguments": {"path": "src/lib.rs", "content": "fn add() -> i32 { 1 }\n"}}},
                {"function": {"index": 1, "name": "run_check", "arguments": {}}}]},
            {"role": "tool", "tool_name": "write_file", "content": "written"},
            {"role": "tool", "tool_name": "run_check", "content": "ok: 1 passed"},
        ]),
        tools: json!([{"type": "function", "function": {"name": "write_file", "parameters": {"type": "object"}}}]),
        timeout: Some(20.0),
        port: 0,
        format_schema: None,
        think: json!(true),
        num_predict: json!(8192),
        num_ctx: json!(65536),
        model_sampling: false,
        think_budget: None,
        actor_num_ctx: json!(65536),
        keep_alive: json!("30m"),
        stream_limit: 1 << 26,
        max_plan_bytes: 1 << 20,
        silence_s: None,
        options: Default::default(),
        wire,
    }
}

fn sse_data(body: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(body).split("\n\n").filter_map(|e| e.lines().find_map(|l| l.strip_prefix("data: ")).map(str::to_string)).collect()
}

/// The request edge: a job turn on the direct wire reaches llama-server exactly as the same turn on the
/// Ollama wire does (the prefix, the slot's match and the prewarm's match depend on it).
#[test]
fn a_job_turn_on_the_direct_wire_reaches_llama_server_as_on_the_ollama_wire() {
    use earendel_job::ollama::Wire;
    let w = world(vec![]);
    let sent_for = |path: &str, wire: Wire| {
        let before = w.seen.lock().unwrap().len();
        let body: Value = serde_json::from_slice(&job_turn(wire).request()).unwrap();
        let (status, _) = request(w.port, "POST", path, Some(body));
        assert_eq!(status, 200, "{path}");
        let seen = w.seen.lock().unwrap();
        seen[before..].iter().find(|(_, p, _)| p == "/v1/chat/completions").unwrap().2.clone()
    };
    let ollama = sent_for("/api/chat", Wire::Ollama);
    let direct = sent_for("/v1/chat/completions", Wire::Direct);
    assert_eq!(direct, ollama);
    assert_eq!(direct["messages"][2]["reasoning_content"], "Read it first.");
    assert_eq!(direct["chat_template_kwargs"]["preserve_thinking"], true, "the family's controls are the facade's");
}

/// The response edge: llama-server's chunks reach the job as they are (the tool call's arguments as the
/// model wrote them, in pieces), named for the model asked, with no reading progress; the facade closes
/// the answer with its own chunk (why it ended, the level it ran at), then [DONE].
#[test]
fn a_job_turn_on_the_direct_wire_relays_llama_servers_chunks_and_closes_them() {
    let w = world(vec![]);
    let body: Value = serde_json::from_slice(&job_turn(earendel_job::ollama::Wire::Direct).request()).unwrap();
    let (status, raw) = request(w.port, "POST", "/v1/chat/completions", Some(body));
    assert_eq!(status, 200);
    let data = sse_data(&raw);
    assert_eq!(data.last().map(String::as_str), Some("[DONE]"), "{data:?}");
    let chunks: Vec<Value> = data[..data.len() - 1].iter().map(|d| serde_json::from_str(d).unwrap()).collect();
    assert!(chunks.iter().all(|c| c["model"] == "qwen3.6:35b-coding"), "{chunks:?}");
    assert!(chunks.iter().all(|c| c.get("prompt_progress").is_none()), "{chunks:?}");
    let text: String = chunks.iter().filter_map(|c| c["choices"][0]["delta"]["content"].as_str()).collect();
    assert_eq!(text, "Hello");
    assert!(chunks.iter().any(|c| c["choices"][0]["delta"]["reasoning_content"] == "think"));
    let call = chunks.iter().find_map(|c| c["choices"][0]["delta"]["tool_calls"][0]["function"]["arguments"].as_str()).unwrap();
    assert_eq!(call, "{\"ok\": true}", "the arguments as written");
    let closing = &chunks.last().unwrap()["earendel"];
    assert_eq!(closing["done_reason"], "stop", "{chunks:?}");
    assert!(closing["reasoning"].is_object(), "{closing}");
}

/// A stream that ends with no finish_reason and no [DONE] (the model's server gone mid-answer) ends
/// with an error and no closing chunk: the job never takes it, or a half tool call, as an answer.
#[test]
fn a_job_turn_on_the_direct_wire_that_ends_early_is_an_error() {
    let w = world(vec![]);
    for ask in ["fine anticipata", "chiamata tagliata"] {
        let mut body: Value = serde_json::from_slice(&job_turn(earendel_job::ollama::Wire::Direct).request()).unwrap();
        body["messages"] = json!([{"role": "user", "content": ask}]);
        let (status, raw) = request(w.port, "POST", "/v1/chat/completions", Some(body));
        assert_eq!(status, 200);
        let data = sse_data(&raw);
        let chunks: Vec<Value> = data.iter().filter(|d| *d != "[DONE]").map(|d| serde_json::from_str(d).unwrap()).collect();
        assert!(chunks.iter().all(|c| c.get("earendel").is_none()), "{ask}: no closing chunk: {chunks:?}");
        let last = chunks.last().unwrap();
        assert!(last["error"].as_str().is_some_and(|e| e.contains("ended the answer early")), "{ask}: {last}");
    }
}

/// While llama-server writes a long tool call it may send nothing; the relay's heartbeat on the direct
/// wire is an SSE comment, sent only while the slot decodes (the job's dead-engine detection).
#[test]
fn a_silent_but_working_engine_sends_comments_on_the_direct_wire() {
    let _one = SLOTS_SET.lock().unwrap_or_else(|e| e.into_inner());
    let w = world_with(vec![], |c| c.heartbeat = Duration::from_millis(300));
    let mut body: Value = serde_json::from_slice(&job_turn(earendel_job::ollama::Wire::Direct).request()).unwrap();
    body["messages"] = json!([{"role": "user", "content": "chiamata silenziosa"}]);
    SLOT_GROWS.store(true, std::sync::atomic::Ordering::SeqCst);
    let (status, raw) = request(w.port, "POST", "/v1/chat/completions", Some(body));
    assert_eq!(status, 200);
    let text = String::from_utf8_lossy(&raw).to_string();
    let beats = text.lines().filter(|l| l.starts_with(':')).count();
    assert!(beats >= 2, "heartbeats while the slot decodes: {text}");
    assert!(sse_data(&raw).iter().any(|d| d.contains("write_file")), "{text}");
}

/// Callers other than a job's tool loop keep llama-server's plain OpenAI path (passthrough).
#[test]
fn an_openai_request_without_the_job_mark_still_passes_through() {
    let w = world(vec![]);
    let (status, raw) = request(w.port, "POST", "/v1/chat/completions", Some(json!({"model": "qwen3.5:9b", "stream": true, "messages": [{"role": "user", "content": "x"}]})));
    assert_eq!(status, 200);
    let chunks: Vec<Value> = sse_data(&raw).iter().filter(|d| *d != "[DONE]").map(|d| serde_json::from_str(d).unwrap()).collect();
    assert!(chunks.iter().all(|c| c.get("earendel").is_none()), "{chunks:?}");
    let seen = w.seen.lock().unwrap();
    let (_, _, sent) = seen.iter().rev().find(|(_, p, _)| p == "/v1/chat/completions").unwrap();
    assert!(sent.get("chat_template_kwargs").is_none(), "passed through, not translated: {sent}");
}

/// The whole path: the job's own `chat_turn` against the facade, once on each wire, reads the same reply
/// and the same counts (the tool loop cannot tell which wire it used).
#[test]
fn a_job_turn_reads_the_same_reply_on_both_wires_end_to_end() {
    use earendel_job::ollama::{chat_turn, Wire};
    let w = world(vec![]);
    let run = |wire: Wire| {
        let mut t = job_turn(wire);
        t.port = w.port;
        let (reply, mut metrics) = earendel_job::bridge::block_on(async { chat_turn(&t, &mut earendel_core::ollama_stream::NoSink, std::future::pending()).await }).unwrap();
        for k in ["total_duration", "firstcontent_ms", "elapsed_ms", "outputbytes", "prompt_eval_duration", "eval_duration"] {
            metrics.remove(k);
        }
        (reply, metrics)
    };
    let (ollama, om) = run(Wire::Ollama);
    let (direct, dm) = run(Wire::Direct);
    assert_eq!(direct, ollama);
    assert_eq!(dm, om);
    assert_eq!(direct["tool_calls"][0]["function"]["arguments"], json!({"ok": true}));
    assert_eq!(direct["content"], "Hello");
    assert_eq!(dm["eval_count"], 4);
}

/// The external models folder of a world from [`world_hf_level_with`]: beside its internal one.
fn external_of(cfg: &FacadeConfig) -> std::path::PathBuf {
    cfg.store.own.parent().unwrap().join("M2/Earendel-models")
}

fn level_row(port: u16) -> Value {
    let v: Value = serde_json::from_slice(&request(port, "GET", "/earendel/downloads", None).1).unwrap();
    v["models"].as_array().unwrap().iter().find(|m| m["name"] == "qwen3.5:9b").cloned().unwrap()
}

/// 2026-12-09: a level kept on an external disk that is unplugged reads «disconnected» (not «queued» or
/// «missing»), and a pull downloads nothing onto the internal disk: it says the disk is not connected.
/// Plugged in again, it is there, on the external folder, with no restart.
#[test]
fn a_level_kept_on_an_unplugged_disk_is_disconnected_and_never_downloaded_inside() {
    let bytes = b"level-bytes".to_vec();
    let (hf, ranges) = fake_hugging_face(bytes.clone(), "whole");
    let ext = Arc::new(Mutex::new(std::path::PathBuf::new()));
    let e2 = ext.clone();
    let (f, dir) = world_hf_level_with(hf, &bytes, move |cfg| {
        let ext = external_of(cfg);
        *e2.lock().unwrap() = ext.clone();
        cfg.store.set_external(Some(ext), vec!["qwen3.5:9b".into()]);
    });
    let ext = ext.lock().unwrap().clone();
    let row = level_row(f.port());
    assert_eq!((row["state"].clone(), row["usable"].clone()), (json!("disconnected"), json!(false)), "{row}");
    let (_, body) = request(f.port(), "POST", "/api/pull", Some(json!({"model": "qwen3.5:9b"})));
    let last = lines(&body).last().cloned().unwrap();
    assert!(last["error"].as_str().is_some_and(|e| e.contains("disk not connected")), "{last}");
    assert!(ranges.lock().unwrap().is_empty());
    assert!(!dir.join("own/offers").exists(), "nothing downloaded onto the internal disk");
    // A chat to it says why it cannot answer, not «model not found» (live check 2026-12-09).
    let (_, body) = request(f.port(), "POST", "/api/chat", Some(json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "hi"}]})));
    let text = String::from_utf8_lossy(&body);
    assert!((text.contains("disk not connected") || text.contains("disco non collegato")) && !text.contains("not found") && !text.contains("in coda"), "{text}");
    // Plugged in: the folder is back with the file and its marker.
    let file = earendel_engine::catalog::HfFile::new("org/level-GGUF", &"1".repeat(40), "level-Q8_0.gguf", bytes.len() as u64, &common::digest(&bytes));
    let p = file.path(&ext);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, &bytes).unwrap();
    std::fs::write(p.with_extension("gguf.sha256"), &file.sha256).unwrap();
    let row = level_row(f.port());
    assert_eq!((row["state"].clone(), row["path"].clone(), row["location"].clone()), (json!("downloaded"), json!(p), json!("external")), "{row}");
}

/// 2026-12-09: the whole models folder (`models_dir`) on an external disk that is unplugged: the level
/// reads «disconnected», a pull and a file offer download nothing, a chat says why; back with no restart.
#[test]
fn a_models_folder_on_an_unplugged_disk_is_disconnected_and_never_downloaded() {
    let bytes = b"level-bytes".to_vec();
    let (hf, ranges) = fake_hugging_face(bytes.clone(), "whole");
    let (f, dir) = world_hf_level_with(hf, &bytes, |cfg| {
        let root = cfg.store.own.parent().unwrap().to_path_buf();
        cfg.cloud = Some(Arc::new(earendel_engine::cloud::Cloud::new(&root, Box::new(earendel_engine::cloud::keys::MemoryKeys::default()), "admin-0123456789abcdef".into())));
        cfg.store.own = root.join("M2/Earendel-models");
        cfg.store.own_chosen = true;
    });
    let admin = [("X-Earendel-Admin", "admin-0123456789abcdef")];
    let chosen = dir.join("M2/Earendel-models");
    let row = level_row(f.port());
    assert_eq!((row["state"].clone(), row["usable"].clone()), (json!("disconnected"), json!(false)), "{row}");
    let (_, body) = request(f.port(), "POST", "/api/pull", Some(json!({"model": "qwen3.5:9b"})));
    let last = lines(&body).last().cloned().unwrap();
    assert!(last["error"].as_str().is_some_and(|e| e.contains("disk not connected")), "{last}");
    let (status, body) = request_with(f.port(), "POST", "/earendel/models/download", Some(json!({"file": "Inkling-2-Mini-Q8_0.gguf"})), &admin);
    assert_eq!(status, 400, "{}", String::from_utf8_lossy(&body));
    assert!(String::from_utf8_lossy(&body).contains("disk not connected"));
    assert!(ranges.lock().unwrap().is_empty());
    assert!(!dir.join("M2").exists(), "nothing made where the disk should be");
    let (_, body) = request(f.port(), "POST", "/api/chat", Some(json!({"model": "qwen3.5:9b", "stream": false, "messages": [{"role": "user", "content": "hi"}]})));
    let text = String::from_utf8_lossy(&body);
    assert!((text.contains("disk not connected") || text.contains("disco non collegato")) && !text.contains("in coda"), "{text}");
    // Plugged in: the folder is back with the file and its marker.
    let file = earendel_engine::catalog::HfFile::new("org/level-GGUF", &"1".repeat(40), "level-Q8_0.gguf", bytes.len() as u64, &common::digest(&bytes));
    let p = file.path(&chosen);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, &bytes).unwrap();
    std::fs::write(p.with_extension("gguf.sha256"), &file.sha256).unwrap();
    let row = level_row(f.port());
    assert_eq!((row["state"].clone(), row["path"].clone()), (json!("downloaded"), json!(p)), "{row}");
}

/// A level kept on the external folder, its disk plugged in, downloads there, checked against the
/// catalog's size and SHA-256 as inside; the internal folder stays empty.
#[test]
fn a_level_kept_outside_downloads_into_the_external_folder() {
    let bytes: Vec<u8> = (0..50_000u32).map(|i| (i % 251) as u8).collect();
    let (hf, _) = fake_hugging_face(bytes.clone(), "whole");
    let ext = Arc::new(Mutex::new(std::path::PathBuf::new()));
    let e2 = ext.clone();
    let (f, dir) = world_hf_level_with(hf, &bytes, move |cfg| {
        let ext = external_of(cfg);
        std::fs::create_dir_all(&ext).unwrap();
        *e2.lock().unwrap() = ext.clone();
        cfg.store.set_external(Some(ext), vec!["qwen3.5:9b".into()]);
    });
    let ext = ext.lock().unwrap().clone();
    let (_, body) = request(f.port(), "POST", "/api/pull", Some(json!({"model": "qwen3.5:9b"})));
    assert_eq!(lines(&body).last().unwrap()["status"], "success", "{}", String::from_utf8_lossy(&body));
    let file = earendel_engine::catalog::HfFile::new("org/level-GGUF", &"1".repeat(40), "level-Q8_0.gguf", bytes.len() as u64, &common::digest(&bytes));
    assert_eq!(std::fs::read(file.path(&ext)).unwrap(), bytes);
    assert!(file.path(&ext).with_extension("gguf.sha256").exists());
    assert!(!file.path(&dir.join("own")).exists(), "nothing inside");
    assert_eq!(level_row(f.port())["location"], json!("external"));
}

/// Settings › Models › External models folder: Choose… saves the folder (admin only) and the catalog says
/// where it is and whether its disk is there; «Download to external disk» on a level remembers the level as
/// kept there; Remove forgets the folder.
#[test]
fn the_external_folder_is_chosen_and_removed_from_settings() {
    let bytes = b"x".to_vec();
    let settings = Arc::new(Mutex::new(std::path::PathBuf::new()));
    let s2 = settings.clone();
    let (f, dir) = world_hf_level_with("http://127.0.0.1:1".into(), &bytes, move |cfg| {
        let root = cfg.store.own.parent().unwrap().to_path_buf();
        *s2.lock().unwrap() = root.join("model-engine.json");
        cfg.settings_file = Some(root.join("model-engine.json"));
        cfg.cloud = Some(Arc::new(earendel_engine::cloud::Cloud::new(&root, Box::new(earendel_engine::cloud::keys::MemoryKeys::default()), "admin-0123456789abcdef".into())));
    });
    let settings = settings.lock().unwrap().clone();
    let admin = [("X-Earendel-Admin", "admin-0123456789abcdef")];
    let ext = dir.join("M2/Earendel-models");
    std::fs::create_dir_all(&ext).unwrap();
    assert_eq!(request_with(f.port(), "POST", "/earendel/models/external", Some(json!({"path": ext})), &[]).0, 403, "admin only");
    let (status, reply) = request_with(f.port(), "POST", "/earendel/models/external", Some(json!({"path": "relative/dir"})), &admin);
    assert_eq!(status, 400, "{}", String::from_utf8_lossy(&reply));
    let (status, reply) = request_with(f.port(), "POST", "/earendel/models/external", Some(json!({"path": ext})), &admin);
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&reply));
    let saved: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    assert_eq!(saved["external_models_dir"], json!(ext));
    let catalog: Value = serde_json::from_slice(&request(f.port(), "GET", "/earendel/models/catalog", None).1).unwrap();
    assert_eq!(catalog["external"], json!({"path": ext, "connected": true}));
    let (status, reply) = request_with(f.port(), "POST", "/earendel/models/download", Some(json!({"model": "qwen3.5:9b", "external": true})), &admin);
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&reply));
    let saved: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    assert_eq!(saved["external_models"], json!(["qwen3.5:9b"]));
    let (status, _) = request_with(f.port(), "POST", "/earendel/models/external", Some(json!({"path": null})), &admin);
    assert_eq!(status, 200);
    let catalog: Value = serde_json::from_slice(&request(f.port(), "GET", "/earendel/models/catalog", None).1).unwrap();
    assert_eq!(catalog["external"], json!({"path": null, "connected": false}));
    let saved: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    assert!(saved.get("external_models_dir").is_none(), "{saved}");
}

/// Option A (Giuseppe, 2026-12-09, bug 060), the rc.18 gate's path: in «one», a 41.4 GB level is loaded, swap
/// is growing and macOS reads 0.0 GB beside it; the person asks for the other level, Inkling 2 Mini's catalog
/// plan (39.05 GB at 256K, 33.28 at 128K, ubatch 64). Judged before the unload it fits only at 128K (41.4 freed
/// against 39.05 + 5.0). Once the loaded level left, the window is chosen from a fresh reading: `after` GB free.
/// The returned windows are the ones the engine set before the load.
fn gate_switch(after: f64) -> (World, Vec<(String, Option<(u32, Option<u32>)>)>) {
    let set: Arc<Mutex<Vec<(String, Option<(u32, Option<u32>)>)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let w = world_with(vec!["qwen3.5-9b"], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.ctx = 262_144;
                e.memory_gb = Some((39.05, 6.74));
                e.ubatch = Some(64);
                e.costs = vec![(262_144, 39.05, Some(64)), (131_072, 33.28, Some(64))];
            }
            if e.role == Role::Light {
                e.memory_gb = Some((41.4, 0.0));
            }
        }
        c.one_model = true;
        c.memory_budget_gb = Some(46.4);
        c.fresh_reading_wait = Duration::from_millis(300);
        let router = c.router_port;
        let light_loaded = move || {
            let (_, body) = request(router, "GET", "/models", None);
            serde_json::from_slice::<Value>(&body).ok().and_then(|v| v["data"].as_array().cloned()).unwrap_or_default().iter().any(|m| m["id"] == "qwen3.5-9b" && m["status"]["value"] == "loaded")
        };
        c.available_memory = Some(Arc::new(move || Some(if light_loaded() { 0.0 } else { after })));
        let swap = Arc::new(Mutex::new(10.0));
        c.swap = Some(Arc::new(move || {
            let mut s = swap.lock().unwrap();
            *s += 1.0;
            Some((*s, 20.0))
        }));
        c.swap_window = Duration::from_secs(60);
        c.on_window = Some(Arc::new(move |id: &str, w: Option<(u32, Option<u32>)>| record.lock().unwrap().push((id.to_string(), w))));
    });
    // A few reaper ticks: swap is seen growing before the request, as in the gate.
    std::thread::sleep(Duration::from_millis(500));
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let windows = set.lock().unwrap().clone();
    (w, windows)
}

/// The fresh reading after the unload has room for 256K (39.05 + 5.0 ≤ 45.0): it loads at 256K, though the
/// decision before the unload had chosen 128K.
#[test]
fn a_level_switch_chooses_its_window_again_once_the_other_level_left() {
    let (w, windows) = gate_switch(45.0);
    assert_eq!(windows, vec![("qwen3.6-35b-coding".to_string(), Some((131_072, Some(64)))), ("qwen3.6-35b-coding".to_string(), None)], "128K before the unload, then back to 256K");
    let seen = w.seen.lock().unwrap();
    let unload = seen.iter().position(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.5-9b").expect("the other level left");
    let load = seen.iter().position(|(_, p, b)| p == "/models/load" && b["model"] == "qwen3.6-35b-coding").expect("loaded");
    assert!(unload < load);
}

/// Even the fresh reading has no room for 256K but has it for 128K (33.28 + 5.0 ≤ 40.0 < 44.05): 128K.
#[test]
fn a_fresh_reading_short_of_the_planned_window_keeps_the_smaller_one() {
    let (_w, windows) = gate_switch(40.0);
    assert_eq!(windows, vec![("qwen3.6-35b-coding".to_string(), Some((131_072, Some(64))))], "128K, set once");
}

/// rc.18 gate 2 (2026-12-10): swap steady, so the decision before the unload was already 256K; right after
/// Qwen4's 41.4 GB left, macOS still read 24.1 GB, and the wait for a fresh reading stopped at that first one
/// (an unchanged 256K looked like a decision made), logging «no measured window fits now, it loads at 256K».
/// Here macOS shows the freed memory 0.6 s after the unload: the engine reads again until it does.
#[test]
fn the_fresh_reading_waits_for_macos_to_show_the_memory_the_other_level_left() {
    let reads: Arc<Mutex<Vec<f64>>> = Arc::new(Mutex::new(vec![]));
    let record = reads.clone();
    let set: Arc<Mutex<Vec<(String, Option<(u32, Option<u32>)>)>>> = Arc::new(Mutex::new(vec![]));
    let windows = set.clone();
    let w = world_with(vec!["qwen3.5-9b"], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.ctx = 262_144;
                e.memory_gb = Some((39.05, 6.74));
                e.ubatch = Some(64);
                e.costs = vec![(262_144, 39.05, Some(64)), (131_072, 33.28, Some(64))];
            }
            if e.role == Role::Light {
                e.memory_gb = Some((41.4, 0.0));
            }
        }
        c.one_model = true;
        c.memory_budget_gb = Some(46.4);
        c.fresh_reading_wait = Duration::from_secs(3);
        let router = c.router_port;
        let status_of = move |id: &str| {
            let (_, body) = request(router, "GET", "/models", None);
            serde_json::from_slice::<Value>(&body).ok().and_then(|v| v["data"].as_array().cloned()).unwrap_or_default().iter()
                .find(|m| m["id"] == id).map(|m| m["status"]["value"].as_str().unwrap_or("").to_string()).unwrap_or_default()
        };
        let left_at: Arc<Mutex<Option<std::time::Instant>>> = Arc::new(Mutex::new(None));
        c.available_memory = Some(Arc::new(move || {
            if status_of("qwen3.5-9b") == "loaded" {
                return Some(0.0);
            }
            let since = left_at.lock().unwrap().get_or_insert_with(std::time::Instant::now).elapsed();
            let read = if since < Duration::from_millis(600) { 20.0 } else { 45.0 };
            if status_of("qwen3.6-35b-coding") != "loaded" {
                record.lock().unwrap().push(read);
            }
            Some(read)
        }));
        c.on_window = Some(Arc::new(move |id: &str, w: Option<(u32, Option<u32>)>| windows.lock().unwrap().push((id.to_string(), w))));
    });
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    assert!(set.lock().unwrap().is_empty(), "256K throughout: {:?}", set.lock().unwrap());
    let reads = reads.lock().unwrap().clone();
    assert!(reads.contains(&45.0), "read again until macOS showed the room: {reads:?}");
}

/// The chat names the picture module a photo waits for, with its size, even offline (founder, 2026-12-11): each
/// level's row carries its projector's size from the catalog; a level without one carries none.
#[test]
fn each_downloads_row_carries_its_picture_modules_size() {
    let dir = scratch("facade-projector-bytes");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let light = ollama.model_v2("qwen3.5", "9b", b"L", Some(b"LP"), json!({}));
    let module = earendel_engine::catalog::HfFile::new("org/heavy-GGUF", "rev", "mmproj-heavy.gguf", 614_194_208, &"cd".repeat(32));
    let catalog = Catalog::new(vec![
        Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b-coding-mtp-q4_K_M", &"ab".repeat(32)).with_projector(module, 0.9),
        Entry::new("qwen3.5:9b", Role::Light, "qwen3.5", "9b-q4_K_M", &light.manifest),
    ]);
    let (router, _seen, _) = fake_router(vec!["qwen3.5-9b"]);
    let mut cfg = FacadeConfig::new(catalog, Store::new(dir.join("own"), Some(dir.join("ollama"))), router);
    cfg.listen_port = 0;
    cfg.registry = "http://127.0.0.1:1".into();
    let facade = Facade::start(cfg).unwrap();
    let (status, body) = request(facade.port(), "GET", "/earendel/downloads", None);
    assert_eq!(status, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    let m = |n: &str| v["models"].as_array().unwrap().iter().find(|x| x["name"] == n).cloned().unwrap();
    assert_eq!(m("qwen3.6:35b-coding")["projector_bytes"], json!(614_194_208), "not downloaded yet, its size still known");
    assert_eq!(m("qwen3.5:9b")["projector_bytes"], Value::Null, "no projector in its catalog entry");
}

/// rc.20 gate (coordinator's decision, 2026-12-11): a kept Heavy loaded at a smaller window only because swap was growing goes
/// back to its planned window once swap has been steady for the guard's window and it is idle: the reaper unloads
/// it, it loads again at 256K, and its next answer says so (Inkling 2 Mini's measure, 42 GB free: 256K needs
/// 38.82 + 2.0 with swap steady, 38.82 + 5.0 while it grows).
#[test]
fn heavy_made_smaller_by_the_swap_guard_alone_goes_back_to_its_window_once_swap_is_steady() {
    let set: Arc<Mutex<Vec<(String, Option<(u32, Option<u32>)>)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let swap = Arc::new(Mutex::new(10.0));
    let read_swap = swap.clone();
    let w = world_with(vec![], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.ctx = 262_144;
                e.memory_gb = Some((38.82, 4.7));
                e.ubatch = Some(128);
                e.costs = vec![(262_144, 38.82, Some(128)), (131_072, 33.2, Some(128))];
            }
        }
        c.one_model = true;
        c.memory_budget_gb = Some(45.0);
        c.available_memory = Some(Arc::new(move || Some(42.0)));
        c.swap_window = Duration::from_millis(800);
        c.pressure_settle = Duration::from_millis(300);
        c.swap = Some(Arc::new(move || Some((*read_swap.lock().unwrap(), 30.0))));
        c.on_window = Some(Arc::new(move |id: &str, w: Option<(u32, Option<u32>)>| record.lock().unwrap().push((id.to_string(), w))));
    });
    // Swap grows from outside (another app) before Heavy loads: the guard's margin, so 128K.
    std::thread::sleep(Duration::from_millis(300));
    *swap.lock().unwrap() = 11.0;
    let (status, _) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(status, 200);
    assert_eq!(*set.lock().unwrap(), vec![("qwen3.6-35b-coding".to_string(), Some((131_072, Some(128))))]);
    // Swap steady from here: within a few guard windows Heavy is unloaded and loads again at its planned window.
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while set.lock().unwrap().len() < 2 && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    let windows = set.lock().unwrap().clone();
    assert_eq!(windows.last().cloned(), Some(("qwen3.6-35b-coding".to_string(), None)), "{windows:?}");
    let unloads = w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.6-35b-coding").count();
    assert_eq!(unloads, 1, "unloaded once, not in a loop");
    let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let v: Value = serde_json::from_slice(&body).unwrap();
    let text = v["message"]["content"].as_str().unwrap();
    assert!(text.starts_with("_Arc Heavy lavora di nuovo con Qwen3.6 35B-A3B coding alla finestra di 256K: lo swap si è fermato._"), "{text}");
    std::thread::sleep(Duration::from_millis(1500));
    let unloads = w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.6-35b-coding").count();
    assert_eq!(unloads, 1, "at its planned window it stays");
}

/// Never in the middle of an answer: a chat turn that calls tools asks the model again after each tool, with
/// nothing running on it in between. While requests keep starting on Heavy within the guard's window it is not
/// idle, and it goes back to its window only once they stop.
#[test]
fn heavy_made_smaller_by_the_swap_guard_does_not_go_back_between_the_rounds_of_an_answer() {
    let set: Arc<Mutex<Vec<(String, Option<(u32, Option<u32>)>)>>> = Arc::new(Mutex::new(vec![]));
    let record = set.clone();
    let swap = Arc::new(Mutex::new(10.0));
    let read_swap = swap.clone();
    let w = world_with(vec![], move |c| {
        for e in &mut c.catalog.entries {
            if e.role == Role::Heavy {
                e.ctx = 262_144;
                e.memory_gb = Some((38.82, 4.7));
                e.ubatch = Some(128);
                e.costs = vec![(262_144, 38.82, Some(128)), (131_072, 33.2, Some(128))];
            }
        }
        c.one_model = true;
        c.memory_budget_gb = Some(45.0);
        c.available_memory = Some(Arc::new(move || Some(42.0)));
        c.swap_window = Duration::from_millis(800);
        c.pressure_settle = Duration::from_millis(300);
        c.swap = Some(Arc::new(move || Some((*read_swap.lock().unwrap(), 30.0))));
        c.on_window = Some(Arc::new(move |id: &str, w: Option<(u32, Option<u32>)>| record.lock().unwrap().push((id.to_string(), w))));
    });
    std::thread::sleep(Duration::from_millis(300));
    *swap.lock().unwrap() = 11.0;
    let (status, _) = request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.6:35b-coding", "keep_alive": -1})));
    assert_eq!(status, 200);
    assert_eq!(set.lock().unwrap().len(), 1, "128K");
    // The rounds of one answer: a request every 400 ms for 4 s, five guard windows.
    let until = std::time::Instant::now() + Duration::from_secs(4);
    while std::time::Instant::now() < until {
        let (status, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.6:35b-coding", "stream": false, "keep_alive": -1, "messages": [{"role": "user", "content": "round"}]})));
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        std::thread::sleep(Duration::from_millis(400));
    }
    let unloads = || w.seen.lock().unwrap().iter().filter(|(_, p, b)| p == "/models/unload" && b["model"] == "qwen3.6-35b-coding").count();
    assert_eq!(unloads(), 0, "not between the rounds of an answer");
    // The answer ended: once idle for the guard's window it goes back.
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while set.lock().unwrap().len() < 2 && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(set.lock().unwrap().last().cloned(), Some(("qwen3.6-35b-coding".to_string(), None)));
    assert_eq!(unloads(), 1);
}


/// The swap guard's grace after the engine's own load is FacadeConfig::pressure_settle, the same as the memory
/// pressure's (coordinator's decision, 2026-12-11): once it is over, swap growing from outside refuses Medium again;
/// within it, the load's own swap does not.
#[test]
fn the_swap_guards_grace_after_an_own_load_is_the_pressure_settle() {
    for (settle, refused) in [(Duration::from_millis(300), true), (Duration::from_secs(60), false)] {
        let swap = Arc::new(Mutex::new(10.0));
        let read = swap.clone();
        let w = world_plan_with(Arc::new(Mutex::new(28.0)), move |c| {
            c.swap = Some(Arc::new(move || Some((*read.lock().unwrap(), 20.0))));
            c.swap_window = Duration::from_secs(30);
            c.pressure_settle = settle;
            c.macos_available = Some(Arc::new(|| Some(45.0)));
        });
        request(w.port, "POST", "/api/generate", Some(json!({"model": "qwen3.5:9b", "keep_alive": -1})));
        // The reaper reads swap steady after the grace (or within it), then it grows by 2 GB.
        std::thread::sleep(Duration::from_millis(1200));
        *swap.lock().unwrap() = 12.0;
        let (_, body) = request(w.port, "POST", "/api/chat", Some(json!({"model": "qwen3.8:27b", "stream": false, "messages": [{"role": "user", "content": "ciao"}]})));
        let v: Value = serde_json::from_slice(&body).unwrap();
        let text = v["message"]["content"].as_str().unwrap_or_default();
        assert_eq!(text.contains("lo swap sta crescendo"), refused, "grace {settle:?}: {text}");
    }
}
