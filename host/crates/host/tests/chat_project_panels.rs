//! The new chat's panels on the host (6c's bug): with the composer's chip on a project, Files and
//! the `@` picker list that project's folder, found by the runner's own `named_folder` (an imported
//! `progetto-<hex>` of the person's folder, a chat's `chat/<name>`), not the last job's.
//!
//! One process, one scratch support folder, projects folder and HOME; no engine is asked.

use serde_json::{json, Value};

#[test]
fn the_panels_follow_the_project_the_chip_names() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-panels-{}", std::process::id()));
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

    // An imported project in the person's own folder, and a chat's project.
    let owner = earendel_host::routines::service::owner_of(&earendel_host::task_loop::identity::local_id());
    let imported = projects.join(&owner).join("progetto-0a1b2c");
    std::fs::create_dir_all(imported.join("src")).unwrap();
    std::fs::write(imported.join("src/imported.py"), "print(1)\n").unwrap();
    let chat_project = projects.join("chat/demo-abc123");
    std::fs::create_dir_all(&chat_project).unwrap();
    std::fs::write(chat_project.join("demo.txt"), "demo\n").unwrap();

    let chat = earendel_host::chat_v1::service().expect("the chat opens in the scratch support folder");
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let call = |method: &str, path: String, body: Value| earendel_chat::Request {
            method: method.into(),
            target: format!("{}{path}", earendel_chat::BASE),
            headers: vec![("Authorization".into(), format!("Bearer {}", chat.token())), ("Content-Type".into(), "application/json".into())],
            body: if body.is_null() { Vec::new() } else { serde_json::to_vec(&body).unwrap() },
        };
        let json = |reply: earendel_chat::Reply| match reply.body {
            earendel_chat::Body::Bytes(b) => (reply.status, serde_json::from_slice::<Value>(&b).unwrap_or(Value::Null)),
            _ => (reply.status, Value::Null),
        };
        let (status, conv) = json(chat.handle(call("POST", "/conversations".into(), json!({}))).await);
        assert_eq!(status, 201, "{conv}");
        let id = conv["id"].as_str().unwrap().to_string();

        for (named, folder, file) in [("progetto-0a1b2c", &imported, "src/imported.py"), ("chat/demo-abc123", &chat_project, "demo.txt")] {
            let (status, _) = json(chat.handle(call("PATCH", format!("/conversations/{id}"), json!({"project": named}))).await);
            assert_eq!(status, 200);
            let (status, files) = json(chat.handle(call("GET", format!("/conversations/{id}/project/files"), Value::Null)).await);
            assert_eq!(status, 200, "{files}");
            let folder = folder.canonicalize().unwrap();
            assert_eq!(files["project_dir"].as_str(), folder.to_str(), "{named}: {files}");
            assert_eq!(files["files"], json!([file]), "{named}");
            let (_, info) = json(chat.handle(call("GET", format!("/conversations/{id}/project"), Value::Null)).await);
            assert_eq!((info["dir"].as_str(), info["exists"].as_bool()), (folder.to_str(), Some(true)), "{named}: {info}");
        }

        // Outside the projects folder: never a panel's folder.
        chat.handle(call("PATCH", format!("/conversations/{id}"), json!({"project": "../support"}))).await;
        let (_, files) = json(chat.handle(call("GET", format!("/conversations/{id}/project/files"), Value::Null)).await);
        assert_eq!(files.get("project_dir"), None, "{files}");
    });
}
