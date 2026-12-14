//! The status bar (`GET /earendel/status`) of the local person counts the new chat's work: an answer
//! being written and a job running are in `busy`, so «Arc is working» and keep-awake tell the truth.
//! Another account sees only its own Open WebUI turns.
//!
//! One process, one scratch support folder and HOME; no engine is asked.

use earendel_host::task_loop::services::{Sink, Writer};
use earendel_host::task_loop::testing::{host_with, ok, quiet_services};
use earendel_host::task_loop::view::Headers;
use serde_json::{json, Value};

fn status(host: &std::sync::Arc<earendel_host::task_loop::Host>, projects: &std::path::Path, bearer: &str) -> Value {
    let headers: Headers = [("authorization".to_string(), json!(format!("Bearer {bearer}")))].into_iter().collect();
    let writer = Writer::buffer();
    earendel_host::task_loop::testing::run(host, earendel_host::task_loop::workspace::handle_in(host, projects, "GET", "/earendel/status", &headers, &writer)).unwrap();
    let raw = match &*writer.inner().try_lock().unwrap() {
        Sink::Buffer(bytes) => bytes.clone(),
        _ => unreachable!(),
    };
    let text = String::from_utf8(raw).unwrap();
    assert_eq!(&text[9..12], "200", "{text}");
    serde_json::from_str(text.split("\r\n\r\n").nth(1).unwrap()).unwrap()
}

#[test]
fn the_local_persons_status_counts_the_new_chats_answers_and_jobs() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-status-busy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var("OLLAMA_URL", "http://127.0.0.1:9");
    std::env::remove_var("EARENDEL_TEST_TASK_LOOP_PORT");
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    // Another account's Open WebUI login.
    let (host, _calls) = host_with(&dir, quiet_services(), Box::new(|call| match call.path.as_str() {
        "/api/v1/auths/" => ok(200, br#"{"id": "someone-else"}"#),
        _ => ok(404, b"{}"),
    }));
    let chat = earendel_host::chat_v1::service().expect("the chat opens in the scratch support folder");
    let token = chat.token().to_string();
    assert_eq!(status(&host, &projects, &token)["busy"], json!([]), "nothing runs yet");

    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    chat.store()
        .conn()
        .execute_batch(&format!(
            "INSERT INTO conversations (id, title, created_at, updated_at, model) VALUES ('conv-a', 'a', 0, 0, 'qwen3.6:35b-coding'), ('conv-b', 'b', 0, 0, 'qwen3.5:9b'), ('conv-c', 'c', 0, 0, 'qwen3.5:9b'); \
             INSERT INTO messages (id, conversation_id, role, status, created_at, updated_at, model, parts, attachments) \
             VALUES ('m-a', 'conv-a', 'assistant', 'running', {start}, {start}, 'qwen3.6:35b-coding', '[]', '[]'), \
                    ('m-b', 'conv-b', 'assistant', 'complete', {start}, {start}, 'qwen3.6:35b-coding', '[]', '[]'); \
             INSERT INTO jobs (id, conversation_id, status, started_at, data) VALUES ('job-b', 'conv-b', 'running', {start}, '{{\"message_id\": \"m-b\"}}'), \
                    ('job-c', 'conv-c', 'running', {start}, '{{}}');",
            start = now - 5000
        ))
        .unwrap();

    let busy = status(&host, &projects, &token)["busy"].as_array().cloned().unwrap_or_default();
    let mut chats: Vec<&str> = busy.iter().filter_map(|b| b["chat_id"].as_str()).collect();
    chats.sort();
    assert_eq!(chats, ["conv-a", "conv-b", "conv-c"], "an answer being written and jobs running: {busy:?}");
    let a = busy.iter().find(|b| b["chat_id"] == "conv-a").unwrap();
    assert_eq!(a["model"], "qwen3.6:35b-coding");
    let elapsed = a["elapsed_ms"].as_i64().unwrap();
    assert!((5000..60_000).contains(&elapsed), "counted from the answer's start: {elapsed}");
    let b = busy.iter().find(|b| b["chat_id"] == "conv-b").unwrap();
    // 6a, trunk build 9b9198f22: a job on Qwen4 in a chat on Auto showed «Loading Light into memory…».
    assert_eq!(b["model"], "qwen3.6:35b-coding", "a job's row names the model its message names (the job's)");
    let c = busy.iter().find(|b| b["chat_id"] == "conv-c").unwrap();
    assert_eq!(c["model"], "qwen3.5:9b", "without its message: the conversation's model");

    assert_eq!(status(&host, &projects, "someone-else")["busy"], json!([]), "another account does not see the local person's chat");

    chat.store().conn().execute_batch("UPDATE messages SET status = 'complete'; UPDATE jobs SET status = 'delivered';").unwrap();
    assert_eq!(status(&host, &projects, &token)["busy"], json!([]), "ended: not working");
}
