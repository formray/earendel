//! The host is the single owner of the language (coordinator, 2026-12-04): `PATCH /settings
//! {language}` on the new chat writes `<support>/language`, and the host's own texts (`tr`, the job
//! phases, the status line, schedule lines) follow it from the next read. Isolated support folder.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::language::HostLanguage;
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::sync::Arc;

async fn call(svc: &ChatService, method: &str, path: &str, body: Value) -> (u16, Value) {
    let headers = vec![("Authorization".into(), format!("Bearer {}", svc.token())), ("Content-Type".into(), "application/json".into())];
    let body = if body.is_null() { Vec::new() } else { serde_json::to_vec(&body).unwrap() };
    let reply = svc.handle(Request { method: method.into(), target: format!("{}{path}", api::BASE), headers, body }).await;
    match reply.body {
        Body::Bytes(b) => (reply.status, serde_json::from_slice(&b).unwrap_or(Value::Null)),
        Body::Stream(_) => (reply.status, Value::Null),
    }
}

#[tokio::test]
async fn patching_the_chats_language_writes_the_hosts_file_and_its_texts_follow() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-language-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let support = dir.join("support");
    std::fs::create_dir_all(&support).unwrap();
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::remove_var("EARENDEL_LANGUAGE");
    std::env::set_var("HOME", dir.join("home"));
    earendel_i18n::install();
    std::fs::write(support.join("language"), "en\n").unwrap();

    let config = Config { app_language: Some(Arc::new(HostLanguage)), ..Config::default() };
    let runner = ArcRunner { projects: dir.join("projects"), engine_port: None, web: None };
    let svc = ChatService::open(&dir.join("chat"), config, Arc::new(runner)).unwrap();
    let phase = "Progetto: eseguo build e test.";
    assert_eq!(earendel_i18n::tr(phase), "Project: running build and tests.");

    let (status, s) = call(&svc, "PATCH", "/settings", json!({"language": "it"})).await;
    assert_eq!((status, s["language"].as_str()), (200, Some("it")), "{s}");
    assert_eq!(std::fs::read_to_string(support.join("language")).unwrap(), "it\n", "the host's file");
    assert_eq!(earendel_i18n::tr(phase), phase, "the host's texts follow at once");
    assert_eq!(call(&svc, "GET", "/settings", Value::Null).await.1["language"], "it");

    call(&svc, "PATCH", "/settings", json!({"language": "en"})).await;
    assert_eq!(std::fs::read_to_string(support.join("language")).unwrap(), "en\n");
    assert_eq!(earendel_i18n::tr(phase), "Project: running build and tests.");
    let _ = std::fs::remove_dir_all(&dir);
}
