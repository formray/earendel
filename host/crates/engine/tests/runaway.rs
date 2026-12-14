//! Runaway answers (2026-10-30, task 28804: Heavy generated 78,000 tokens for 38 minutes after its
//! caller had gone). Every answer is bounded, and an upstream request ends as soon as its caller
//! disconnects. The upstream here never stops on its own.

mod common;

use common::{scratch, FakeOllama};
use earendel_engine::catalog::{Catalog, Entry, Role};
use earendel_engine::facade::{Facade, FacadeConfig};
use earendel_engine::store::Store;
use earendel_engine::translate;
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// When the facade closed its upstream request, and the bodies it sent.
#[derive(Default)]
struct Upstream {
    closed: Option<Instant>,
    sent: Vec<Value>,
    /// The model's child process is gone while the router still lists it as loaded.
    dead: bool,
    /// Reloading does not bring it back.
    stays_dead: bool,
    /// `/models/load` and `/models/unload` calls, in order.
    calls: Vec<String>,
    /// Unloaded and not loaded since: listed `unloaded`, as llama-server's router lists a model whose server exited.
    unloaded: bool,
}

type Shared = Arc<Mutex<Upstream>>;

fn closed(stream: &TcpStream) -> bool {
    let mut b = [0u8; 1];
    stream.set_nonblocking(true).unwrap();
    let r = stream.peek(&mut b);
    stream.set_nonblocking(false).unwrap();
    matches!(r, Ok(0)) || matches!(&r, Err(e) if e.kind() != std::io::ErrorKind::WouldBlock)
}

/// A llama-server that generates forever (one token every 20 ms) or, for "long", stops by length.
fn endless_router() -> (u16, Shared) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let shared: Shared = Arc::default();
    let log = shared.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = log.clone();
            std::thread::spawn(move || serve(stream, &log));
        }
    });
    (port, shared)
}

fn serve(mut stream: TcpStream, log: &Shared) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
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
    if path.starts_with("/models/load") || path.starts_with("/models/unload") {
        let mut l = log.lock().unwrap();
        l.calls.push(path.trim_start_matches("/models/").to_string());
        if path.starts_with("/models/load") && !l.stays_dead {
            l.dead = false;
        }
        l.unloaded = path.starts_with("/models/unload");
        drop(l);
        let b = json!({"success": true}).to_string();
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}", b.len());
        return;
    }
    if path.starts_with("/models") {
        let status = if log.lock().unwrap().unloaded { "unloaded" } else { "loaded" };
        let b = json!({"data": [{"id": "qwen3.6-35b-coding", "status": {"value": status}}]}).to_string();
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}", b.len());
        return;
    }
    log.lock().unwrap().sent.push(body.clone());
    if log.lock().unwrap().dead {
        // What llama-server's router answers when the model's own server is gone (its port closed).
        let b = json!({"error": {"code": 500, "message": "http client error: Could not establish connection", "type": "server_error"}}).to_string();
        let _ = write!(stream, "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}", b.len());
        return;
    }
    let text = body["messages"][0]["content"].as_str().unwrap_or("").to_string();
    if text == "long" {
        // Stops by the token cap: llama-server's finish_reason "length".
        if body["stream"] == true {
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n");
            // A reading step first (`return_progress`), as llama-server sends it for a long prompt.
            for e in [json!({"choices": [], "prompt_progress": {"total": 600, "cache": 0, "processed": 512, "time_ms": 3}}),
                      json!({"choices": [{"index": 0, "delta": {"content": "molto testo"}}]}),
                      json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "length"}], "timings": {"prompt_n": 600, "predicted_n": 2}})] {
                let c = format!("data: {e}\n\n");
                let _ = write!(stream, "{:x}\r\n{c}\r\n", c.len());
            }
            let done = "data: [DONE]\n\n";
            let _ = write!(stream, "{:x}\r\n{done}\r\n0\r\n\r\n", done.len());
        } else {
            let b = json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": "molto testo"}, "finish_reason": "length"}]}).to_string();
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}", b.len());
        }
        return;
    }
    if text == "silent" {
        // A stuck server that never sends a head: nothing at all until the caller closes the request.
        while !closed(&stream) {
            std::thread::sleep(Duration::from_millis(20));
        }
        log.lock().unwrap().closed = Some(Instant::now());
        return;
    }
    if text == "late" {
        // Waits 3 s (behind another request), then answers.
        std::thread::sleep(Duration::from_secs(3));
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n");
        for e in [json!({"choices": [{"index": 0, "delta": {"content": "late-ok"}}]}), json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]})] {
            let c = format!("data: {e}\n\n");
            let _ = write!(stream, "{:x}\r\n{c}\r\n", c.len());
        }
        let done = "data: [DONE]\n\n";
        let _ = write!(stream, "{:x}\r\n{done}\r\n0\r\n\r\n", done.len());
        return;
    }
    if text == "stall" {
        // A stuck server: one token, then nothing until the caller closes the request.
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n");
        let c = format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": {"content": "x"}}]}));
        let _ = write!(stream, "{:x}\r\n{c}\r\n", c.len());
        let _ = stream.flush();
        while !closed(&stream) {
            std::thread::sleep(Duration::from_millis(20));
        }
        log.lock().unwrap().closed = Some(Instant::now());
        return;
    }
    if text == "die" {
        // The model's server dies while it streams: three tokens, then the connection closes.
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n");
        for _ in 0..3 {
            let c = format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": {"content": "x"}}]}));
            let _ = write!(stream, "{:x}\r\n{c}\r\n", c.len());
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = stream.shutdown(std::net::Shutdown::Both);
        return;
    }
    // Never stops: a token every 20 ms while streaming; a whole answer that never comes otherwise.
    let streaming = body["stream"] == true;
    if streaming {
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n");
    }
    loop {
        if closed(&stream) {
            break;
        }
        if streaming {
            let c = format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": {"content": "x"}}]}));
            if write!(stream, "{:x}\r\n{c}\r\n", c.len()).and_then(|_| stream.flush()).is_err() {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    log.lock().unwrap().closed = Some(Instant::now());
}

fn facade(tweak: impl FnOnce(&mut FacadeConfig)) -> (Facade, Shared) {
    let dir = scratch("runaway");
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let heavy = ollama.model_v2("qwen3.6", "35b-coding", b"H", Some(b"HP"), json!({"temperature": 0.6}));
    let catalog = Catalog::new(vec![Entry::new("qwen3.6:35b-coding", Role::Heavy, "qwen3.6", "35b-a3b-coding-mtp-q4_K_M", &heavy.manifest)]);
    let (router, shared) = endless_router();
    let mut cfg = FacadeConfig::new(catalog, Store::new(dir.join("own"), Some(dir.join("ollama"))), router);
    cfg.listen_port = 0;
    cfg.registry = String::new();
    cfg.slots = None;
    tweak(&mut cfg);
    (Facade::start(cfg).unwrap(), shared)
}

fn send(port: u16, body: &Value) -> TcpStream {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let b = body.to_string();
    write!(s, "POST /api/chat HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len()).unwrap();
    s
}

fn body_of(mut s: TcpStream) -> String {
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut raw = vec![];
    s.read_to_end(&mut raw).unwrap();
    String::from_utf8_lossy(&raw).into_owned()
}

fn wait_closed(shared: &Shared, since: Instant, limit: Duration) -> Option<Duration> {
    while since.elapsed() < limit {
        if let Some(at) = shared.lock().unwrap().closed {
            return Some(at.saturating_duration_since(since));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

#[test]
fn every_request_is_bounded_and_explicit_bounds_are_kept() {
    let chat = |options: Value, think: Value| json!({"model": "m", "messages": [{"role": "user", "content": "hi"}], "options": options, "think": think});
    let defaults = Map::new();
    let sent = translate::chat_request(&chat(json!({}), Value::Null), &defaults, "id").unwrap();
    // Bounded by the model's maximum (the largest served context; the facade lowers it to the
    // level's), never by a smaller number of ours; thinking has no cap of ours (founder, 2026-11-29).
    assert_eq!(sent["max_tokens"], json!(translate::DEFAULT_OUTPUT_TOKENS));
    assert_eq!(translate::DEFAULT_OUTPUT_TOKENS, i64::from(earendel_engine::catalog::NATIVE_CTX));
    assert!(sent.get("thinking_budget_tokens").is_none(), "no thinking cap of the engine's");
    for unbounded in [json!(-1), json!(-2), json!(0)] {
        let sent = translate::chat_request(&chat(json!({"num_predict": unbounded}), Value::Null), &defaults, "id").unwrap();
        assert_eq!(sent["max_tokens"], json!(translate::DEFAULT_OUTPUT_TOKENS), "{unbounded}");
    }
    let sent = translate::chat_request(&chat(json!({"num_predict": 1_000_000}), Value::Null), &defaults, "id").unwrap();
    assert_eq!(sent["max_tokens"], json!(translate::MAX_OUTPUT_TOKENS));
    // A caller's own bound stays, and no thinking budget is imposed on it (the jobs set their own).
    let sent = translate::chat_request(&chat(json!({"num_predict": 600}), json!(true)), &defaults, "id").unwrap();
    assert_eq!(sent["max_tokens"], json!(600));
    assert!(sent.get("thinking_budget_tokens").is_none());
    let sent = translate::chat_request(&chat(json!({}), json!(false)), &defaults, "id").unwrap();
    assert!(sent.get("thinking_budget_tokens").is_none(), "no thinking, no budget");
    let sent = translate::chat_request(&chat(json!({"thinking_budget_tokens": 300}), Value::Null), &defaults, "id").unwrap();
    assert_eq!(sent["thinking_budget_tokens"], json!(300), "the chat filter's own budget wins");
    assert!(translate::default_cap(&chat(json!({}), Value::Null), &defaults));
    assert!(!translate::default_cap(&chat(json!({"num_predict": 600}), Value::Null), &defaults));
}

#[test]
fn an_answer_cut_by_the_cap_says_so() {
    let (f, _shared) = facade(|_| {});
    for stream in [true, false] {
        let body = json!({"model": "qwen3.6:35b-coding", "stream": stream, "messages": [{"role": "user", "content": "long"}]});
        let text = body_of(send(f.port(), &body));
        assert!(text.contains("Risposta interrotta: troppo lunga."), "stream {stream}: {text}");
        assert!(text.contains("\"done_reason\":\"length\""), "stream {stream}: {text}");
    }
    // A caller that set its own bound handles "length" itself: no text added to its answer.
    let body = json!({"model": "qwen3.6:35b-coding", "stream": false, "options": {"num_predict": 50}, "messages": [{"role": "user", "content": "long"}]});
    assert!(!body_of(send(f.port(), &body)).contains("troppo lunga"));
}

#[test]
fn a_caller_that_disconnects_cancels_the_upstream_request_streaming_or_not() {
    let (f, shared) = facade(|_| {});
    for stream in [true, false] {
        shared.lock().unwrap().closed = None;
        let s = send(f.port(), &json!({"model": "qwen3.6:35b-coding", "stream": stream, "messages": [{"role": "user", "content": "go"}]}));
        std::thread::sleep(Duration::from_millis(500));
        assert!(shared.lock().unwrap().closed.is_none(), "still generating while the caller waits");
        let gone = Instant::now();
        drop(s);
        let after = wait_closed(&shared, gone, Duration::from_secs(5));
        assert!(after.is_some_and(|d| d < Duration::from_millis(1500)), "stream {stream}: upstream closed after {after:?}");
    }
}

/// One second of silence after a piece, one more before the first (a load): the shortened limits.
fn short(c: &mut FacadeConfig) {
    c.silence_between = Duration::from_secs(1);
    c.load_timeout = Duration::from_secs(1);
}

/// Founder, 2026-11-29: a slow model is never cut, only a dead one is. The answer limit counted from
/// the start (a full-length answer at 8 tokens/s) and cut an answer still being written («Risposta
/// interrotta: troppo lunga.»): that old expectation was the defect. It now counts silence: a server
/// still sending is never cut; one that sends nothing for the limit is stopped, the slot freed, and
/// the answer says the model's server stopped sending and what to do. Review of 2026-11-29: a whole
/// answer was stopped the same way while its server was still writing (nothing arrives until it is
/// whole): that expectation was the defect too. It is now streamed from the server and gathered, so a
/// whole answer still being written is never cut either, and a silent one is.
#[test]
fn only_a_model_server_that_sends_nothing_is_stopped_at_the_limit() {
    let (f, shared) = facade(short);
    // Still writing (a token every 20 ms) after twice the limit: not cut, streamed or whole.
    for stream in [true, false] {
        shared.lock().unwrap().closed = None;
        let mut writing = send(f.port(), &json!({"model": "qwen3.6:35b-coding", "stream": stream, "messages": [{"role": "user", "content": "go"}]}));
        std::thread::sleep(Duration::from_millis(3_200));
        assert!(shared.lock().unwrap().closed.is_none(), "stream {stream}: a model still writing is not cut");
        writing.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
        let mut buf = [0u8; 4096];
        let mut seen = Vec::new();
        while let Ok(n) = writing.read(&mut buf) {
            if n == 0 || seen.len() > 64 * 1024 {
                break;
            }
            seen.extend_from_slice(&buf[..n]);
        }
        assert!(!String::from_utf8_lossy(&seen).contains("Risposta interrotta"), "stream {stream}: no cut note while it writes");
        drop(writing);
        assert!(wait_closed(&shared, Instant::now(), Duration::from_secs(3)).is_some());
    }
    // Stuck after one token: stopped about the limit after its last token, with what arrived and the note.
    for stream in [true, false] {
        shared.lock().unwrap().closed = None;
        let started = Instant::now();
        let text = body_of(send(f.port(), &json!({"model": "qwen3.6:35b-coding", "stream": stream, "messages": [{"role": "user", "content": "stall"}]})));
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        assert!(text.contains("il server del modello non mandava più niente") && !text.contains("troppo lunga"), "stream {stream}: {text}");
        assert!(text.contains("\"done\":true") && text.contains('x'), "stream {stream}: the answer still closes properly: {text}");
        assert!(wait_closed(&shared, started, Duration::from_secs(3)).is_some());
    }
}

/// Review of 2026-11-29: a server that never sends a head (stuck while it loads or before its first
/// piece) is stopped after a model load and one reading step, not after the old ≈ 9 h.
#[test]
fn a_server_silent_from_the_start_is_stopped_after_a_load_and_one_step() {
    let (f, shared) = facade(short);
    for stream in [true, false] {
        shared.lock().unwrap().closed = None;
        let started = Instant::now();
        let text = body_of(send(f.port(), &json!({"model": "qwen3.6:35b-coding", "stream": stream, "messages": [{"role": "user", "content": "silent"}]})));
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(1_800) && took < Duration::from_secs(5), "stream {stream}: {took:?}");
        assert!(text.contains("il server del modello non mandava più niente"), "stream {stream}: {text}");
        assert!(wait_closed(&shared, started, Duration::from_secs(3)).is_some());
    }
}

/// A request waiting in llama-server behind another one of the same model sends nothing until its turn:
/// it is not stuck, and it is not stopped while the other one works.
#[test]
fn a_request_waiting_behind_another_is_not_stopped() {
    let (f, _shared) = facade(short);
    let busy = send(f.port(), &json!({"model": "qwen3.6:35b-coding", "stream": true, "messages": [{"role": "user", "content": "go"}]}));
    std::thread::sleep(Duration::from_millis(200));
    let text = body_of(send(f.port(), &json!({"model": "qwen3.6:35b-coding", "stream": true, "messages": [{"role": "user", "content": "late"}]})));
    assert!(text.contains("late-ok") && !text.contains("Risposta interrotta"), "{text}");
    drop(busy);
}

/// Review of 2026-11-29: an answer whose caller set its own `num_predict` had no watch at all, so a
/// stuck server held it forever. The silence is the server's liveness, not a bound: it holds for every
/// answer.
#[test]
fn an_answer_the_caller_bounds_is_watched_for_silence_too() {
    let (f, shared) = facade(short);
    for stream in [true, false] {
        shared.lock().unwrap().closed = None;
        let started = Instant::now();
        let text = body_of(send(f.port(), &json!({"model": "qwen3.6:35b-coding", "stream": stream, "options": {"num_predict": 50},
                                                  "messages": [{"role": "user", "content": "stall"}]})));
        assert!(started.elapsed() < Duration::from_secs(5), "stream {stream}: {:?}", started.elapsed());
        assert!(text.contains("il server del modello non mandava più niente"), "stream {stream}: {text}");
    }
}

/// The silence limits come from the longest gap a working server has, not from an answer's length:
/// one reading step (512 tokens at the slowest measured 80 tokens/s, ten times over for swap) = 64 s,
/// and before the first piece a model load (900 s) more: about 16 minutes where the old limit was ≈ 9 h.
#[test]
fn the_silence_limits_come_from_a_load_and_one_reading_step() {
    let dir = scratch("runaway-limits");
    let cfg = FacadeConfig::new(Catalog::new(vec![]), Store::new(dir.join("own"), None), 0);
    assert_eq!(cfg.silence_between, Duration::from_secs(64));
    assert_eq!(earendel_engine::facade::SILENCE_BETWEEN, Duration::from_secs(64));
    assert_eq!(cfg.load_timeout, Duration::from_secs(900));
    assert!(cfg.load_timeout + cfg.silence_between < Duration::from_secs(20 * 60));
}

#[test]
fn the_openai_path_is_bounded_and_cancelled_the_same_way() {
    let (f, shared) = facade(|_| {});
    let post = |body: &Value| {
        let mut s = TcpStream::connect(("127.0.0.1", f.port())).unwrap();
        let b = body.to_string();
        write!(s, "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len()).unwrap();
        s
    };
    for stream in [true, false] {
        shared.lock().unwrap().closed = None;
        let s = post(&json!({"model": "qwen3.6:35b-coding", "stream": stream, "messages": [{"role": "user", "content": "go"}]}));
        std::thread::sleep(Duration::from_millis(500));
        let gone = Instant::now();
        drop(s);
        let after = wait_closed(&shared, gone, Duration::from_secs(5));
        assert!(after.is_some_and(|d| d < Duration::from_millis(1500)), "stream {stream}: upstream closed after {after:?}");
    }
    let sent = shared.lock().unwrap().sent.clone();
    assert!(sent.iter().all(|b| b["max_tokens"] == json!(translate::DEFAULT_OUTPUT_TOKENS)), "{sent:?}");
    shared.lock().unwrap().sent.clear();
    let s = post(&json!({"model": "qwen3.6:35b-coding", "stream": false, "max_tokens": 1_000_000, "messages": [{"role": "user", "content": "long"}]}));
    let text = body_of(s);
    assert_eq!(shared.lock().unwrap().sent[0]["max_tokens"], json!(translate::MAX_OUTPUT_TOKENS));
    // A whole answer is streamed from the server and gathered: the caller gets the whole answer.
    let answer: Value = serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap_or("")).unwrap_or(Value::Null);
    assert_eq!(answer["object"], "chat.completion", "{text}");
    assert_eq!(answer["choices"][0]["message"]["content"], "molto testo", "{text}");
    assert_eq!(answer["choices"][0]["finish_reason"], "length", "{text}");
    assert_eq!(answer["timings"]["prompt_n"], 600, "{text}");
    let sent = shared.lock().unwrap().sent[0].clone();
    assert_eq!((&sent["stream"], &sent["return_progress"]), (&json!(true), &json!(true)), "{sent}");
    // A streamed one gets the server's pieces, without the engine's reading steps.
    let text = body_of(post(&json!({"model": "qwen3.6:35b-coding", "stream": true, "messages": [{"role": "user", "content": "long"}]})));
    assert!(text.contains("molto testo") && text.contains("[DONE]") && !text.contains("prompt_progress"), "{text}");
}

/// The OpenAI path keeps the same liveness: a server that goes silent is stopped and the caller told
/// what happened and what to do, streamed (an error event) or whole (504).
#[test]
fn the_openai_path_stops_a_silent_server_and_says_so() {
    let (f, shared) = facade(short);
    for stream in [true, false] {
        shared.lock().unwrap().closed = None;
        let mut s = TcpStream::connect(("127.0.0.1", f.port())).unwrap();
        let b = json!({"model": "qwen3.6:35b-coding", "stream": stream, "messages": [{"role": "user", "content": "stall"}]}).to_string();
        write!(s, "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len()).unwrap();
        let started = Instant::now();
        let text = body_of(s);
        assert!(started.elapsed() < Duration::from_secs(5), "stream {stream}: {:?}", started.elapsed());
        assert!(text.contains("il server del modello non mandava più niente"), "stream {stream}: {text}");
        if !stream {
            assert_eq!(status_of(&text), 504, "{text}");
        }
        assert!(wait_closed(&shared, started, Duration::from_secs(3)).is_some());
    }
}

fn status_of(text: &str) -> u16 {
    text.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0)
}

#[test]
fn a_model_whose_server_died_is_reloaded_and_the_request_answered() {
    let (f, shared) = facade(|_| {});
    shared.lock().unwrap().dead = true;
    let text = body_of(send(f.port(), &json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "long"}]})));
    assert_eq!(status_of(&text), 200, "{text}");
    assert!(text.contains("molto testo"), "{text}");
    assert_eq!(shared.lock().unwrap().calls, ["unload", "load"], "unloaded, then loaded again");
    // Streaming requests recover the same way.
    shared.lock().unwrap().dead = true;
    shared.lock().unwrap().calls.clear();
    let text = body_of(send(f.port(), &json!({"model": "qwen3.6:35b-coding", "stream": true, "messages": [{"role": "user", "content": "long"}]})));
    assert!(text.contains("molto testo"), "{text}");
    assert_eq!(shared.lock().unwrap().calls, ["unload", "load"]);
}

#[test]
fn a_model_that_stays_dead_is_reloaded_a_bounded_number_of_times_with_a_clear_error() {
    let (f, shared) = facade(|_| {});
    {
        let mut l = shared.lock().unwrap();
        l.dead = true;
        l.stays_dead = true;
    }
    for _ in 0..6 {
        let text = body_of(send(f.port(), &json!({"model": "qwen3.6:35b-coding", "stream": false, "messages": [{"role": "user", "content": "long"}]})));
        assert_eq!(status_of(&text), 500, "{text}");
        assert!(text.contains("non risponde"), "{text}");
    }
    let loads = shared.lock().unwrap().calls.iter().filter(|c| *c == "load").count();
    assert!((1..=earendel_engine::facade::MAX_RELOADS).contains(&loads), "{loads} reloads for six requests");
}

/// `GET /earendel/reading` of the facade at `port`.
fn reading(port: u16) -> Value {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "GET /earendel/reading HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").unwrap();
    let raw = body_of(s);
    serde_json::from_str(raw.split("\r\n\r\n").nth(1).unwrap_or("")).unwrap_or(Value::Null)
}

fn working_until(port: u16, wanted: bool, limit: Duration) -> bool {
    let since = Instant::now();
    while since.elapsed() < limit {
        if reading(port)["working"].as_array().is_some_and(|w| w.contains(&json!("m1"))) == wanted {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Founder, 2026-11-29: a slow model is never cut, only a dead engine is. The engine lists the chat
/// answers it works on by their message id (`options.earendel_turn`) for as long as their request is
/// in it, so the host cuts a silent answer only when the engine does not hold it: an answer still
/// generating is listed; one whose caller went away, or whose model server died mid-stream, is not.
#[test]
fn the_answers_in_progress_are_listed_until_their_request_ends() {
    let (f, _shared) = facade(|_| {});
    let caller = send(f.port(), &json!({"model": "qwen3.6:35b-coding", "stream": true, "options": {"earendel_turn": "m1"},
                                        "messages": [{"role": "user", "content": "go"}]}));
    assert!(working_until(f.port(), true, Duration::from_secs(5)), "listed while it generates: {}", reading(f.port()));
    std::thread::sleep(Duration::from_millis(300));
    assert!(working_until(f.port(), true, Duration::from_millis(200)), "still listed");
    drop(caller);
    assert!(working_until(f.port(), false, Duration::from_secs(5)), "gone with its caller: {}", reading(f.port()));
    let dying = send(f.port(), &json!({"model": "qwen3.6:35b-coding", "stream": true, "options": {"earendel_turn": "m1"},
                                       "messages": [{"role": "user", "content": "die"}]}));
    let text = body_of(dying);
    assert!(text.contains("\"x\""), "{text}");
    assert!(working_until(f.port(), false, Duration::from_secs(2)), "gone with the dead server: {}", reading(f.port()));
    // A request that names no answer (a job's turn) is not listed.
    let job = send(f.port(), &json!({"model": "qwen3.6:35b-coding", "stream": true, "messages": [{"role": "user", "content": "go"}]}));
    std::thread::sleep(Duration::from_millis(300));
    assert!(reading(f.port()).get("working").is_none(), "{}", reading(f.port()));
    drop(job);
}
