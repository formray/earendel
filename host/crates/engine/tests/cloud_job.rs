//! A developer job on a cloud model, end to end: the job crate's own request (earendel_job::ollama)
//! to the facade, the facade to a fake Anthropic on loopback. The job sends the engine's cloud pass
//! read from the support folder, and the engine answers it only while a job on that model holds
//! its estimate. One test in its own process: it points `EARENDEL_SUPPORT_DIR` at its own folder.

mod common;

use common::{scratch, FakeOllama};
use earendel_engine::catalog::{Catalog, Entry, Role};
use earendel_engine::cloud::{config::CloudConfig, keys::MemoryKeys, Cloud, Provider};
use earendel_engine::facade::{Facade, FacadeConfig};
use earendel_engine::store::Store;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SONNET: &str = "cloud/anthropic/claude-sonnet-5-5";
const ADMIN: &str = "admin-token-for-tests-0123456789abcdef";

fn sse(event: &str, data: Value) -> String {
    format!("event: {event}\ndata: {data}\n\n")
}

/// A fake Anthropic that answers every request with «Ciao» and counts the requests.
fn anthropic() -> (u16, Arc<Mutex<usize>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let calls = Arc::new(Mutex::new(0));
    let seen = calls.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let seen = seen.clone();
            std::thread::spawn(move || {
                let mut stream = stream;
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; length];
                let _ = reader.read_exact(&mut body);
                *seen.lock().unwrap() += 1;
                let events = [
                    sse("message_start", json!({"type": "message_start", "message": {"id": "m", "usage": {"input_tokens": 10, "output_tokens": 1}}})),
                    sse("content_block_start", json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})),
                    sse("content_block_delta", json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Ciao"}})),
                    sse("content_block_stop", json!({"type": "content_block_stop", "index": 0})),
                    sse("message_delta", json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 2}})),
                    sse("message_stop", json!({"type": "message_stop"})),
                ]
                .concat();
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{events}", events.len());
            });
        }
    });
    (port, calls)
}

fn post_admin(port: u16, path: &str, body: Value) -> Value {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let b = body.to_string();
    write!(s, "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nX-Earendel-Admin: {ADMIN}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len()).unwrap();
    let mut raw = String::new();
    s.read_to_string(&mut raw).unwrap();
    serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap()
}

fn turn(port: u16) -> earendel_job::ollama::ChatTurn {
    earendel_job::ollama::ChatTurn {
        model: SONNET.into(),
        messages: json!([{"role": "user", "content": "Ciao"}]),
        tools: json!([]),
        timeout: Some(20.0),
        port,
        format_schema: None,
        think: json!(false),
        num_predict: json!(256),
        num_ctx: json!(8192),
        model_sampling: false,
        think_budget: None,
        actor_num_ctx: json!(8192),
        keep_alive: json!("5m"),
        stream_limit: 1 << 20,
        max_plan_bytes: 1 << 20,
        silence_s: Some(20.0),
        options: Default::default(),
        wire: earendel_job::ollama::Wire::Ollama,
    }
}

#[test]
fn a_jobs_own_requests_reach_a_cloud_model_only_while_its_hold_stands() {
    let dir = scratch("cloud-job");
    let support = dir.join("support");
    std::fs::create_dir_all(&support).unwrap();
    // This process only: the job crate reads the cloud pass from here.
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    let (provider, calls) = anthropic();
    let mut c = CloudConfig::default();
    c.enabled = true;
    c.daily_budget_usd = 2.0;
    c.anthropic.enabled = true;
    c.anthropic.base_url = format!("http://127.0.0.1:{provider}");
    c.write(&support.join(earendel_engine::cloud::config::FILE)).unwrap();
    let keys = MemoryKeys::default();
    earendel_engine::cloud::keys::KeyStore::set(&keys, Provider::Anthropic, "sk-ant-test-0000000000000000000000000000").unwrap();
    let ollama = FakeOllama::new(&dir.join("ollama"));
    let light = ollama.model_v2("qwen3.5", "9b", b"L", None, json!({}));
    let catalog = Catalog::new(vec![Entry::new("qwen3.5:9b", Role::Light, "qwen3.5", "9b-q4_K_M", &light.manifest)]);
    let mut fc = FacadeConfig::new(catalog, Store::new(dir.join("own"), Some(dir.join("ollama"))), 1);
    fc.listen_port = 0;
    fc.registry = String::new();
    fc.cloud = Some(Arc::new(Cloud::new(&support, Box::new(keys), ADMIN.into())));
    let facade = Facade::start(fc).unwrap();
    let port = facade.port();
    assert!(earendel_address::cloud_pass().is_some(), "the engine made the pass the job reads");

    let refused = earendel_job::bridge::block_on(async { earendel_job::ollama::chat_turn(&turn(port), &mut earendel_core::ollama_stream::NoSink, std::future::pending()).await });
    assert!(refused.is_err(), "no job holds the model: {refused:?}");
    assert_eq!(*calls.lock().unwrap(), 0, "nothing left the Mac");

    let hold = post_admin(port, "/earendel/cloud/job", json!({"model": SONNET, "turns": 2}));
    assert!(hold["id"].as_str().is_some_and(|i| !i.is_empty()), "{hold}");
    let (reply, _) = earendel_job::bridge::block_on(async { earendel_job::ollama::chat_turn(&turn(port), &mut earendel_core::ollama_stream::NoSink, std::future::pending()).await })
        .expect("the job's request with the pass and a hold is answered");
    assert!(reply["content"].as_str().unwrap().ends_with("Ciao"), "{reply}");
    assert_eq!(*calls.lock().unwrap(), 1);
    drop(facade);
}
