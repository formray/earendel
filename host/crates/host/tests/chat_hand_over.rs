//! «The zip please» in a chat with a project (walk 2026-12-08, C2): the host answers with one sentence
//! and the project's ZIP, no model and no job. The sentence says «below», so it comes first and the
//! attachment after it (the chat draws an answer's parts in order); and the ZIP holds the project's
//! sources, never the project.zip an earlier hand-over or job left at the project's top.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

async fn call(svc: &ChatService, method: &str, path: &str, body: Value) -> (u16, Value) {
    let headers = vec![("Authorization".into(), format!("Bearer {}", svc.token())), ("Content-Type".into(), "application/json".into())];
    let body = if body.is_null() { Vec::new() } else { body.to_string().into_bytes() };
    let reply = svc.handle(Request { method: method.into(), target: format!("{}{path}", api::BASE), headers, body }).await;
    match reply.body {
        Body::Bytes(b) => (reply.status, serde_json::from_slice(&b).unwrap_or(Value::Null)),
        _ => (reply.status, Value::Null),
    }
}

async fn bytes(svc: &ChatService, path: &str) -> Vec<u8> {
    let headers = vec![("Authorization".into(), format!("Bearer {}", svc.token()))];
    let reply = svc.handle(Request { method: "GET".into(), target: format!("{}{path}", api::BASE), headers, body: Vec::new() }).await;
    match reply.body {
        Body::Bytes(b) => b,
        _ => panic!("a stream"),
    }
}

/// The names stored in a ZIP's central directory.
fn zip_names(data: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    let mut i = 0;
    while i + 46 <= data.len() {
        if data[i..i + 4] == [0x50, 0x4b, 0x01, 0x02] {
            let n = u16::from_le_bytes([data[i + 28], data[i + 29]]) as usize;
            let (m, k) = (u16::from_le_bytes([data[i + 30], data[i + 31]]) as usize, u16::from_le_bytes([data[i + 32], data[i + 33]]) as usize);
            names.push(String::from_utf8_lossy(&data[i + 46..i + 46 + n]).into_owned());
            i += 46 + n + m + k;
        } else {
            i += 1;
        }
    }
    names
}

#[tokio::test]
async fn the_zip_comes_after_its_sentence_and_never_holds_an_old_project_zip() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-hand-over-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();
    let root = projects.join("chat/today-1a2b3c");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("today.html"), "<p>today</p>\n").unwrap();
    std::fs::write(root.join("project.zip"), b"PK\x05\x06an earlier hand-over").unwrap();

    // No engine: the hand-over never asks a model.
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(closed), web: None };
    let svc = ChatService::open(&dir.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({"project": "chat/today-1a2b3c"})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "m1", "text": "the zip please"})).await;
    assert_eq!(status, 202, "{sent}");
    let answer = sent["assistant"]["id"].as_str().unwrap().to_string();
    let mut m = Value::Null;
    for _ in 0..400 {
        let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
        m = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == answer).cloned().unwrap();
        if !["running", "queued"].contains(&m["status"].as_str().unwrap()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(m["status"], "complete", "{m}");
    let kinds: Vec<&str> = m["parts"].as_array().unwrap().iter().filter_map(|p| p["type"].as_str()).collect();
    assert_eq!(kinds, ["text", "file"], "the sentence, then the attachment it says is below: {m}");
    let text = m["parts"][0]["text"].as_str().unwrap();
    assert!(text.contains("below") && text.contains("project.zip"), "{text}");
    // One file in the ZIP, said in the singular (C9: «the project's 1 files»).
    assert!(text.contains("the project's only file") && !text.contains("1 files"), "one file in the ZIP: {text}");
    let id = m["parts"][1]["attachment_id"].as_str().unwrap();
    let zip = bytes(&svc, &format!("/attachments/{id}/content")).await;
    assert_eq!(zip_names(&zip), ["today.html"], "the project's sources only");
    let _ = std::fs::remove_dir_all(&dir);
}
