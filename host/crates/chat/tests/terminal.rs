//! The chat's terminal (contract §4.3): a real shell on a PTY, its output on SSE, input, resize and
//! close as commands, several at once, resumed after a reconnect.

mod common;

use common::*;
use earendel_chat::Config;
use serde_json::{json, Value};
use std::time::Duration;

fn with_sh(name: &str) -> earendel_chat::ChatService {
    service_with(name, Config { shell: Some("/bin/sh".into()), ..Config::default() }).0
}

const SESSIONS: &str = "/terminals/sessions";

fn project_service(level: &'static str, dir: &std::path::Path) -> earendel_chat::ChatService {
    let path = dir.to_path_buf();
    service_with("session-server", Config {
        terminal_level: Some(Box::new(move || level.to_owned())),
        project_folder: Some(Box::new(move |name: &str| {
            matches!(name, "one" | "two").then(|| (name.to_owned(), path.join(name)))
        })),
        ..Config::default()
    }).0
}

async fn select(svc: &earendel_chat::ChatService, id: &str, name: &str) {
    assert_eq!(call(svc, "PATCH", &format!("/conversations/{id}"), json!({"project": name})).await.0, 200);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn managed_sessions_never_open_without_a_project_or_escape_a_fenced_terminal() {
    let dir = temp_dir("session-fences");
    std::fs::create_dir(dir.join("one")).unwrap();
    for level in ["protected", "ask", "open"] {
        let svc = project_service(level, &dir);
        let id = conversation(&svc).await;
        let list = format!("{SESSIONS}?conversation_id={id}");
        assert_eq!(call(&svc, "GET", &list, Value::Null).await.0, 409);
        select(&svc, &id, "one").await;
        if level != "open" {
            assert_eq!(call(&svc, "GET", &list, Value::Null).await.0, 409);
            assert_eq!(call(&svc, "POST", SESSIONS, json!({"conversation_id": id, "kind":"shell", "name":"one"})).await.0, 409);
            assert_eq!(call(&svc, "POST", SESSIONS, json!({"conversation_id": id, "kind":"grok", "name":"review"})).await.0, 409);
            assert_eq!(call(&svc, "POST", &format!("{SESSIONS}/stop"), json!({"conversation_id": id, "id":"other"})).await.0, 409);
        } else {
            for mut body in [
                json!({"kind":"shell", "name":"x", "cwd":"/tmp"}),
                json!({"kind":"codex", "name":"x", "command":"untrusted"}),
                json!({"kind":"grok", "name":"x", "command":"untrusted"}),
                json!({"kind":"grok", "name":"x", "host":"other"}),
                json!({"kind":"grok", "name":"x", "env":{"GROK_HOME":"other"}}),
                json!({"kind":"shell", "name":"x", "id":"stale"}),
                json!({"kind":"shell", "name":"x", "env":{}}),
                json!({"kind":"ssh", "name":"x", "host":"-t", "folder":"a"}),
                json!({"kind":"ssh", "name":"x", "host":"worker", "folder":"a/../b"}),
                json!({"kind":"unknown", "name":"x"}),
                json!({"kind":"shell", "name":"x", "cols":0}),
            ] {
                body["conversation_id"] = json!(id);
                assert_eq!(call(&svc, "POST", SESSIONS, body.clone()).await.0, 400, "{body}");
            }
        }
        assert_eq!(call(&svc, "GET", "/terminals", Value::Null).await.1["terminals"], json!([]));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn managed_sessions_recover_the_same_shell_in_a_new_host_and_enforce_ownership() {
    let dir = temp_dir("session-continuity");
    for name in ["one", "two"] { std::fs::create_dir(dir.join(name)).unwrap(); }
    let svc = project_service("open", &dir);
    let conv = conversation(&svc).await;
    select(&svc, &conv, "one").await;
    let list = format!("{SESSIONS}?conversation_id={conv}");
    let (status, catalog) = call(&svc, "GET", &list, Value::Null).await;
    assert_eq!(status, 200, "{catalog}");
    if catalog["tmux"] == false {
        assert_eq!(call(&svc, "POST", SESSIONS, json!({"conversation_id":conv, "kind":"shell","name":"offline"})).await.0, 503);
        return;
    }
    let (status, client) = call(&svc, "POST", SESSIONS, json!({"conversation_id":conv, "kind":"shell","name":"My session"})).await;
    assert_eq!(status, 201, "{client}");
    let session = client["session_id"].as_str().unwrap();
    let tab = client["id"].as_str().unwrap();
    assert_ne!(session, tab);
    let mut out = Stream::open(&svc, &format!("/terminals/{tab}/stream")).await;
    assert_eq!(input(&svc, tab, "export CHECK_VALUE=123; echo token-$((CHECK_VALUE+1))\n").await, 204);
    assert!(read_until(&mut out, "token-124").await.0.contains("token-124"));
    drop(out);
    assert_eq!(call(&svc, "DELETE", &format!("/terminals/{tab}"), Value::Null).await.0, 204);
    drop(svc);
    let svc = project_service("open", &dir);
    let conv = conversation(&svc).await;
    let list = format!("{SESSIONS}?conversation_id={conv}");
    let request = json!({"conversation_id":conv, "id":session});
    select(&svc, &conv, "two").await;
    assert_eq!(call(&svc, "GET", &list, Value::Null).await.1["sessions"], json!([]));
    for path in [SESSIONS, "/terminals/sessions/stop"] {
        assert_eq!(call(&svc, "POST", path, request.clone()).await.0, 404);
    }
    select(&svc, &conv, "one").await;
    assert_eq!(call(&svc, "GET", &list, Value::Null).await.1["sessions"][0]["id"], session);
    let (status, next) = call(&svc, "POST", SESSIONS, request.clone()).await;
    assert_eq!(status, 201, "{next}");
    assert_ne!(next["id"], tab);
    let tab = next["id"].as_str().unwrap();
    let mut out = Stream::open(&svc, &format!("/terminals/{tab}/stream")).await;
    assert_eq!(input(&svc, tab, "echo resumed-$((CHECK_VALUE+2))\n").await, 204);
    let (text, _, _) = read_until(&mut out, "resumed-125").await;
    let stop = call(&svc, "POST", "/terminals/sessions/stop", request.clone()).await;
    assert_eq!(stop.0, 200, "{stop:?}");
    assert!(text.contains("resumed-125"), "{text:?}");
    assert_eq!(call(&svc, "POST", SESSIONS, request).await.0, 404);
    assert_eq!(call(&svc, "GET", &list, Value::Null).await.1["sessions"], json!([]));
    eprintln!("Preserved shell state across a new service. Other project and stale session rejected.");
}

fn decode(b64: &str) -> Vec<u8> {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in b64.bytes().filter(|c| *c != b'=') {
        acc = (acc << 6) | T.iter().position(|t| *t == c).unwrap() as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

/// Reads the terminal's stream until its text holds `needle` (or it exits): (text, last id, exit).
async fn read_until(stream: &mut Stream, needle: &str) -> (String, i64, Option<i64>) {
    let mut text = String::new();
    let mut last = 0;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < deadline {
        let Ok(Some(frame)) = tokio::time::timeout(Duration::from_secs(10), stream.next()).await else { break };
        if let Some(id) = frame.0 {
            last = id;
        }
        match frame.1.as_str() {
            "output" => text.push_str(&String::from_utf8_lossy(&decode(frame.2["data"].as_str().unwrap()))),
            "exit" => return (text, last, frame.2["code"].as_i64()),
            _ => {}
        }
        if text.contains(needle) {
            break;
        }
    }
    (text, last, None)
}

async fn input(svc: &earendel_chat::ChatService, id: &str, data: &str) -> u16 {
    call(svc, "POST", &format!("/terminals/{id}/input"), json!({"data": data})).await.0
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shell_runs_on_a_pty_takes_input_resizes_and_ends() {
    let svc = with_sh("term");
    let dir = temp_dir("term-cwd");
    let (status, t) = call(&svc, "POST", "/terminals", json!({"cwd": dir.to_str().unwrap(), "cols": 80, "rows": 24})).await;
    assert_eq!(status, 201, "{t}");
    let id = t["id"].as_str().unwrap().to_string();
    assert_eq!((t["shell"].as_str(), t["cols"].as_i64(), t["rows"].as_i64()), (Some("/bin/sh"), Some(80), Some(24)));
    assert_eq!(t["cwd"].as_str(), Some(dir.to_str().unwrap()));

    let mut out = Stream::open(&svc, &format!("/terminals/{id}/stream")).await;
    assert_eq!(input(&svc, &id, "echo hi-$((40+2)); pwd; tty\n").await, 204);
    let (text, _, _) = read_until(&mut out, "/dev/ttys").await;
    assert!(text.contains("hi-42"), "{text}");
    assert!(text.contains(dir.file_name().unwrap().to_str().unwrap()), "started in cwd: {text}");
    assert!(text.contains("/dev/ttys"), "a real terminal: {text}");

    let (status, _) = call(&svc, "POST", &format!("/terminals/{id}/resize"), json!({"cols": 100, "rows": 30})).await;
    assert_eq!(status, 204);
    input(&svc, &id, "stty size\n").await;
    let (text, last, _) = read_until(&mut out, "30 100").await;
    assert!(text.contains("30 100"), "{text}");

    // A reconnect from the last id gets only what came after it.
    input(&svc, &id, "echo after-reconnect\n").await;
    let mut again = Stream::open(&svc, &format!("/terminals/{id}/stream?after={last}")).await;
    let (text, _, _) = read_until(&mut again, "after-reconnect\r\n").await;
    assert!(!text.contains("30 100") && text.contains("after-reconnect"), "{text}");

    let (_, list) = call(&svc, "GET", "/terminals", Value::Null).await;
    assert_eq!(list["terminals"].as_array().unwrap().len(), 1);

    input(&svc, &id, "exit 3\n").await;
    let (_, _, code) = read_until(&mut again, "\u{0}never").await;
    assert_eq!(code, Some(3), "the shell's own exit code");
    let (_, t) = call(&svc, "GET", &format!("/terminals/{id}"), Value::Null).await;
    assert_eq!(t["exit_code"], 3);
    assert_eq!(input(&svc, &id, "echo no\n").await, 409, "an ended terminal takes no input");
    assert_eq!(call(&svc, "DELETE", &format!("/terminals/{id}"), Value::Null).await.0, 204);
    assert_eq!(call(&svc, "GET", &format!("/terminals/{id}"), Value::Null).await.0, 404);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn several_terminals_at_once_and_closing_one_ends_its_shell() {
    let svc = with_sh("terms");
    let (_, a) = call(&svc, "POST", "/terminals", json!({})).await;
    let (_, b) = call(&svc, "POST", "/terminals", json!({})).await;
    let (a, b) = (a["id"].as_str().unwrap().to_string(), b["id"].as_str().unwrap().to_string());
    assert_ne!(a, b);
    let mut sa = Stream::open(&svc, &format!("/terminals/{a}/stream")).await;
    let mut sb = Stream::open(&svc, &format!("/terminals/{b}/stream")).await;
    input(&svc, &a, "echo only-a\n").await;
    input(&svc, &b, "echo only-b\n").await;
    let (ta, _, _) = read_until(&mut sa, "only-a\r\n").await;
    let (tb, _, _) = read_until(&mut sb, "only-b\r\n").await;
    assert!(ta.contains("only-a") && !ta.contains("only-b"), "{ta}");
    assert!(tb.contains("only-b") && !tb.contains("only-a"), "{tb}");

    // A long-running command ends with its terminal (the whole process group).
    input(&svc, &b, "sleep 600\n").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(call(&svc, "DELETE", &format!("/terminals/{b}"), Value::Null).await.0, 204);
    let (_, _, code) = read_until(&mut sb, "\u{0}never").await;
    assert!(code.is_some(), "the shell ended");
    let (_, list) = call(&svc, "GET", "/terminals", Value::Null).await;
    assert_eq!(list["terminals"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()).collect::<Vec<_>>(), vec![a.as_str()]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bad_requests_are_refused_with_their_reason() {
    let svc = with_sh("term-bad");
    let (status, body) = call(&svc, "POST", "/terminals", json!({"cwd": "/no/such/folder"})).await;
    assert_eq!((status, body["error"]["code"].as_str()), (400, Some("invalid")));
    let (status, _) = call(&svc, "POST", "/terminals", json!({"cols": 0, "rows": 24})).await;
    assert_eq!(status, 400, "a size of zero");
    assert_eq!(call(&svc, "POST", "/terminals/nope/input", json!({"data": "x"})).await.0, 404);
    assert_eq!(call(&svc, "GET", "/terminals/nope/stream", Value::Null).await.0, 404);
    let (_, t) = call(&svc, "POST", "/terminals", json!({})).await;
    let id = t["id"].as_str().unwrap();
    assert_eq!(call(&svc, "POST", &format!("/terminals/{id}/input"), json!({})).await.0, 400, "no data");
    assert_eq!(call(&svc, "GET", &format!("/terminals/{id}/input"), Value::Null).await.0, 405);
    call(&svc, "DELETE", &format!("/terminals/{id}"), Value::Null).await;
}
