//! The presentation's answers through the host's chat (contract 1.12.0): «seen» is the 0.5 app's
//! marker in the support folder and the memory lines land in the local person's profile. One scratch
//! support folder and HOME; no engine is asked.

use serde_json::{json, Value};

#[test]
fn the_presentation_saves_the_person_the_marker_and_the_memory() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-onboarding-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home) = (dir.join("support"), dir.join("home"));
    for d in [&support, &home] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", dir.join("projects"));
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    let chat = earendel_host::chat_v1::service().expect("the chat opens in the scratch support folder");
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let (before, done) = runtime.block_on(async {
        let call = |method: &str, path: &str, body: Value| earendel_chat::Request {
            method: method.into(),
            target: format!("{}{path}", earendel_chat::BASE),
            headers: vec![("Authorization".into(), format!("Bearer {}", chat.token())), ("Content-Type".into(), "application/json".into())],
            body: if body.is_null() { Vec::new() } else { serde_json::to_vec(&body).unwrap() },
        };
        let bytes = |reply: earendel_chat::Reply| match reply.body {
            earendel_chat::api::Body::Bytes(b) => (reply.status, serde_json::from_slice::<Value>(&b).unwrap()),
            earendel_chat::api::Body::Stream(_) => (reply.status, Value::Null),
        };
        let before = bytes(chat.handle(call("GET", "/settings", Value::Null)).await).1;
        let done = bytes(chat.handle(call("POST", "/onboarding", json!({"name": "Ada", "about": "I build engines", "language": "en"}))).await);
        (before, done)
    });
    runtime.shutdown_background();

    assert_eq!(before["onboarding_seen"], false, "{before}");
    assert_eq!(done.0, 200, "{}", done.1);
    assert_eq!((done.1["settings"]["onboarding_seen"].as_bool(), done.1["memory_failures"].clone()), (Some(true), json!([])), "{}", done.1);
    assert!(support.join("onboarding-seen").is_file(), "the 0.5 app's marker");
    let profile = earendel_host::personal_memory::load(&earendel_host::personal_memory::path_for_user("test-person")).unwrap();
    let texts: Vec<&str> = profile.entries.iter().filter(|e| e.confirmed).map(|e| e.text.as_str()).collect();
    assert_eq!(texts, ["My name is Ada.", "Answer me in English.", "About me and Earendel: I build engines"]);
    assert!(support.join("chat/onboarding-memory.json").is_file(), "the entries' ids stay in the host");
    let _ = std::fs::remove_dir_all(&dir);
}
