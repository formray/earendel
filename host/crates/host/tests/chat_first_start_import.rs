//! 6c's parity walk, rc.1 (row 10.35): someone upgrading from 0.5 opened 0.6 with the native chat
//! and saw none of their conversations. The Open WebUI import ran only from the CLI
//! (`earendel-host chat import-open-webui`), while the chat protocol (§9) promises it at the first
//! start too. Now the host's chat start imports a 0.5 support folder's `open-webui/webui.db` (with its
//! uploads) once, in the background, and records it; the source is only read.
//!
//! The source is b17's own Open WebUI database (2 chats), copied into a 0.5-shaped support folder.

use earendel_chat::{api, Body, ChatService, Request};
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

async fn titles(svc: &ChatService) -> Vec<String> {
    let headers = vec![("Authorization".into(), format!("Bearer {}", svc.token()))];
    let reply = svc.handle(Request { method: "GET".into(), target: format!("{}/conversations", api::BASE), headers, body: Vec::new() }).await;
    let Body::Bytes(bytes) = reply.body else { return Vec::new() };
    let listed: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let items = listed["items"].as_array().or_else(|| listed["conversations"].as_array()).or_else(|| listed.as_array()).cloned().unwrap_or_default();
    items.iter().filter_map(|c| c["title"].as_str().map(str::to_string)).collect()
}

#[tokio::test]
async fn a_05_support_folder_comes_up_with_its_chats() {
    let dir = std::env::temp_dir().join(format!("earendel-first-start-import-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    // A 0.5 install: Open WebUI's data where the 0.5 app kept it.
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../chat/tests/fixtures/b17-cited");
    let open_webui = support.join("open-webui");
    copy_dir(&fixture, &open_webui);
    let source = std::fs::read(open_webui.join("webui.db")).unwrap();
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::remove_var("EARENDEL_OPENWEBUI_DATA");
    std::env::set_var("OLLAMA_URL", "http://127.0.0.1:9");
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    // The host's start, as task_loop::app runs it: nobody asks for the import.
    earendel_host::chat_v1::start();
    let svc = earendel_host::chat_v1::service().expect("the chat opens");
    let mut seen = Vec::new();
    for _ in 0..400 {
        seen = titles(svc).await;
        if seen.len() >= 2 && support.join("chat").join(earendel_host::chat_v1::IMPORT_RECORD).is_file() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(seen.len(), 2, "both of b17's chats are in the new chat: {seen:?}");
    let record: Value = serde_json::from_slice(&std::fs::read(support.join("chat").join(earendel_host::chat_v1::IMPORT_RECORD)).unwrap()).unwrap();
    assert_eq!((record["chats_imported"].clone(), record["failed"].clone()), (serde_json::json!(2), serde_json::json!([])), "{record}");
    assert_eq!(std::fs::read(open_webui.join("webui.db")).unwrap(), source, "Open WebUI's database is only read");
    let headers = vec![("Authorization".into(), format!("Bearer {}", svc.token()))];
    let reply = svc.handle(Request { method: "GET".into(), target: format!("{}/import", api::BASE), headers, body: Vec::new() }).await;
    let Body::Bytes(bytes) = reply.body else { panic!("GET /import answers") };
    let shown: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!((&shown["import"]["state"], &shown["import"]["chats_imported"]), (&serde_json::json!("done"), &serde_json::json!(2)), "the app sees it: {shown}");
    assert!(!std::fs::read_dir(support.join("chat")).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("import-")), "the private copy is gone");

    // Once per support folder: a later start does not import again, even with new chats in the source.
    let again = earendel_host::chat_v1::import_open_webui_once(svc, &support.join("chat"), &open_webui);
    assert!(again.is_none(), "already imported: {again:?}");
    // No 0.5 data: nothing to do, nothing recorded.
    let empty = dir.join("fresh-chat");
    std::fs::create_dir_all(&empty).unwrap();
    assert!(earendel_host::chat_v1::import_open_webui_once(svc, &empty, &dir.join("no-open-webui")).is_none());
    assert!(!empty.join(earendel_host::chat_v1::IMPORT_RECORD).exists());
    assert_eq!(titles(svc).await.len(), 2);

    let _ = std::fs::remove_dir_all(&dir);
}
