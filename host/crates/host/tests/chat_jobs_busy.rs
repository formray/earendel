//! A job of Earendel's own chat counts as the Open WebUI chat's jobs do: while it runs or stops,
//! the projects are busy (a restore, a redo, a data change or a recipe edit answers
//! `project_busy`) and the host is not idle (no lesson or learning run starts beside it).
//!
//! One process, one scratch support folder and HOME; no engine is asked.

use earendel_host::task_loop::testing::{host_with, ok, quiet_services};

#[test]
fn a_running_job_of_the_new_chat_keeps_the_projects_busy_and_the_host_working() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-jobs-busy-{}", std::process::id()));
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
    std::env::set_var("OLLAMA_URL", "http://127.0.0.1:9");
    std::env::remove_var("EARENDEL_TEST_TASK_LOOP_PORT");
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    let (host, _calls) = host_with(&dir, quiet_services(), Box::new(|_| ok(200, b"[]")));
    assert!(!earendel_host::chat_v1::jobs_running() && host.idle(), "a chat that never opened has no jobs");

    let chat = earendel_host::chat_v1::service().expect("the chat opens in the scratch support folder");
    assert!(!earendel_host::chat_v1::jobs_running() && host.idle(), "nothing runs yet");

    let set = |status: &str| {
        chat.store()
            .conn()
            .execute(
                "INSERT INTO jobs (id, conversation_id, status, started_at, data) VALUES ('job-1', 'conv-1', ?1, 0, '{}') \
                 ON CONFLICT (id) DO UPDATE SET status = excluded.status",
                [status],
            )
            .unwrap();
    };
    for working in ["running", "stopping"] {
        set(working);
        assert!(earendel_host::chat_v1::jobs_running(), "{working}: the projects are busy");
        assert!(!host.idle(), "{working}: the host is working");
    }
    for ended in ["delivered", "stopped", "failed"] {
        set(ended);
        assert!(!earendel_host::chat_v1::jobs_running(), "{ended}: free again");
        assert!(host.idle(), "{ended}: idle again");
    }

    // The new chat's answer being written is inference too: not idle, but no project is busy.
    chat.store()
        .conn()
        .execute_batch(
            "INSERT INTO conversations (id, title, created_at, updated_at) VALUES ('conv-1', 't', 0, 0); \
             INSERT INTO messages (id, conversation_id, role, status, created_at, updated_at, parts, attachments) \
             VALUES ('m-1', 'conv-1', 'assistant', 'running', 0, 0, '[]', '[]');",
        )
        .unwrap();
    assert!(!earendel_host::chat_v1::jobs_running(), "an answer writes no project");
    assert!(!host.idle(), "an answer being written is the person's run");
}
