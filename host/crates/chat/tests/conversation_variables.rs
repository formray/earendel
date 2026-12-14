//! The variables a System Prompt reads (contract 1.34.0), kept as today's Open WebUI keeps them:
//! a chat's values for `{{chat.variables.…}}` (the form above the composer, `chat.variables`) and the
//! person's `{{user.variables.…}}` (Settings › Account › User Variables, `user.variables`); the form's
//! fields read from the chat's prompt; both brought by the import.

mod common;

use common::*;
use earendel_chat::{import, ChatService};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::Notify;

fn open(dir: &std::path::Path) -> ChatService {
    ChatService::open(dir, earendel_chat::service::Config::default(), Arc::new(Scripted { release: Arc::new(Notify::new()) })).unwrap()
}

async fn conversation_of(svc: &ChatService, conv: &str) -> Value {
    let (status, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    assert_eq!(status, 200, "{snap}");
    snap["conversation"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chat_keeps_its_variables_as_given() {
    let dir = temp_dir("variables-chat");
    let svc = open(&dir);
    let conv = conversation(&svc).await;
    assert_eq!(conversation_of(&svc, &conv).await["variables"], json!({}), "none set");
    let before = conversation_of(&svc, &conv).await["updated_at"].clone();

    // Saved as given, as today's chat saves them (no check, `touch=False`).
    let values = json!({"tono": "lungo", "n": 3, "flag": true, "Strana": "kept"});
    let (status, patched) = call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"variables": values})).await;
    assert_eq!((status, &patched["variables"]), (200, &values), "{patched}");
    assert_eq!(patched["updated_at"], before, "a chat's variables do not move it");

    // The whole map is replaced; something other than an object is refused by name.
    let (_, patched) = call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"variables": {"tono": "breve"}})).await;
    assert_eq!(patched["variables"], json!({"tono": "breve"}));
    let (status, body) = call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"variables": ["tono"]})).await;
    assert_eq!((status, &body["error"]["field"]), (400, &json!("variables")), "{body}");

    drop(svc);
    let svc = open(&dir);
    assert_eq!(conversation_of(&svc, &conv).await["variables"], json!({"tono": "breve"}), "kept across a restart");

    // A fork carries them, as today's fork does.
    let sent = send(&svc, &conv, "m1", "hello").await;
    let answer = sent["assistant"]["id"].as_str().unwrap().to_string();
    settled(&svc, &conv, &answer).await;
    let (status, fork) = call(&svc, "POST", &format!("/conversations/{conv}/fork"), json!({"message_id": answer, "id": "fork-variables"})).await;
    assert_eq!((status, &fork["variables"]), (201, &json!({"tono": "breve"})), "{fork}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_persons_variables_are_checked_as_todays_account_page_saves_them() {
    let (svc, _) = service("variables-person");
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["variables"], json!({}), "none set: {s}");

    let (status, s) = call(&svc, "PATCH", "/settings", json!({"variables": {"sede": "Roma", "firma": "Ada\r\nRossi"}})).await;
    assert_eq!((status, &s["variables"]), (200, &json!({"sede": "Roma", "firma": "Ada\nRossi"})), "{s}");

    for bad in [
        json!({"variables": {"Sede": "Roma"}}),
        json!({"variables": {"1sede": "Roma"}}),
        json!({"variables": {"sede": 3}}),
        json!({"variables": {"sede": "x".repeat(20_001)}}),
        json!({"variables": "sede"}),
    ] {
        let (status, body) = call(&svc, "PATCH", "/settings", bad.clone()).await;
        assert_eq!((status, &body["error"]["code"], &body["error"]["field"]), (400, &json!("invalid"), &json!("variables")), "{body}");
    }
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["variables"], json!({"sede": "Roma", "firma": "Ada\nRossi"}), "unchanged by a refused patch");

    let (_, s) = call(&svc, "PATCH", "/settings", json!({"variables": {}})).await;
    assert_eq!(s["variables"], json!({}), "{{}} clears them");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_persons_and_the_chats_prompts_give_no_form_as_today() {
    // Today the form's fields come only from a Workspace model's own System Prompt
    // (`info.meta.chat_variables_schema`: Chat.svelte 640-689, utils/models.py 187-189,
    // routers/models.py 60-66). The person's prompt and the chat's Controls prompt are rendered with
    // the chat's stored values and their inline defaults, and never open a form.
    let (svc, _) = service("variables-fields");
    let conv = conversation(&svc).await;
    let fields = |svc: &ChatService, path: String| {
        let svc = svc.clone();
        async move {
            let (status, body) = call(&svc, "GET", &path, Value::Null).await;
            assert_eq!(status, 200, "{body}");
            body["fields"].clone()
        }
    };
    let of_chat = format!("/conversations/{conv}/variable-fields");
    assert_eq!(fields(&svc, of_chat.clone()).await, json!([]), "no prompt, no fields");

    call(&svc, "PATCH", "/settings", json!({"system_prompt": "Firma come {{chat.variables.firma|text:label=\"Firma\":required}}."})).await;
    assert_eq!(fields(&svc, of_chat.clone()).await, json!([]), "the person's prompt gives no form");
    assert_eq!(fields(&svc, "/variable-fields".into()).await, json!([]), "nor for a new chat");
    assert_eq!(fields(&svc, "/variable-fields?model=qwen3.8%3A27b".into()).await, json!([]), "an engine model has no prompt of its own");

    call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"system_prompt": "Tono {{chat.variables.tono|select:options=[\"breve\",\"lungo\"]:default=\"breve\"}}."})).await;
    assert_eq!(fields(&svc, of_chat).await, json!([]), "the chat's own prompt gives no form");

    let (status, _) = call(&svc, "GET", "/conversations/nope/variable-fields", Value::Null).await;
    assert_eq!(status, 404);
    let (status, _) = call(&svc, "POST", "/variable-fields", json!({})).await;
    assert_eq!(status, 405, "a known path, read only");
    let (status, _) = call(&svc, "POST", &format!("/conversations/{conv}/variable-fields"), json!({})).await;
    assert_eq!(status, 405);
}

fn webui_db(dir: &std::path::Path) -> std::path::PathBuf {
    let db = dir.join("webui.db");
    let c = Connection::open(&db).unwrap();
    c.execute_batch(
        "CREATE TABLE chat (id TEXT PRIMARY KEY, user_id TEXT, title TEXT, created_at BIGINT, updated_at BIGINT, archived BOOLEAN,
           chat JSON, pinned BOOLEAN, folder_id TEXT, variables JSON);
         CREATE TABLE folder (id TEXT, parent_id TEXT, user_id TEXT, name TEXT, is_expanded BOOLEAN, created_at BIGINT, updated_at BIGINT);
         CREATE TABLE file (id TEXT PRIMARY KEY, filename TEXT, meta JSON, path TEXT);
         CREATE TABLE user (id TEXT PRIMARY KEY, name TEXT, email TEXT, role TEXT, settings JSON, info JSON, created_at BIGINT, variables JSON);",
    )
    .unwrap();
    let chat = |at: i64| json!({"history": {"currentId": "m1", "messages": {"m1": {"id": "m1", "parentId": null, "role": "user", "content": "Hi", "timestamp": at}}}});
    c.execute("INSERT INTO chat VALUES ('V', 'u1', 'Chat V', 1700000500, 1700000500, 0, ?1, 0, NULL, ?2)", [chat(1700000500).to_string(), json!({"tono": "lungo", "n": 2}).to_string()]).unwrap();
    c.execute("INSERT INTO chat VALUES ('W', 'u1', 'Chat W', 1700000600, 1700000600, 0, ?1, 0, NULL, NULL)", [chat(1700000600).to_string()]).unwrap();
    c.execute("INSERT INTO user VALUES ('u2', 'Ospite', 'o@example.org', 'user', NULL, NULL, 1600000000, ?1)", [json!({"sede": "Not the person's."}).to_string()]).unwrap();
    // Today's page saves only text values under snake-case keys; anything else is left out, as
    // `normalize_user_variables` reads them.
    c.execute("INSERT INTO user VALUES ('u1', 'Giulia', 'g@example.org', 'admin', NULL, NULL, 1700000000, ?1)", [json!({"sede": "Roma", "n": 3}).to_string()]).unwrap();
    db
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_import_brings_both_and_fills_chats_imported_before() {
    let dir = temp_dir("variables-import-src");
    let db = webui_db(&dir);
    let (svc, _) = service("variables-import");
    import::open_webui(&svc, &db, None, &dir.join("copy"), false).unwrap();
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["variables"], json!({"sede": "Roma"}), "the admin's text values: {s}");
    let of = |list: &Value, title: &str| list["conversations"].as_array().unwrap().iter().find(|c| c["title"] == title).unwrap().clone();
    let (_, list) = call(&svc, "GET", "/conversations", Value::Null).await;
    assert_eq!(of(&list, "Chat V")["variables"], json!({"tono": "lungo", "n": 2}));
    assert_eq!(of(&list, "Chat W")["variables"], json!({}));

    // A chat imported before 1.34.0 had none: a later import fills it, never over a value set here.
    let v = of(&list, "Chat V")["id"].as_str().unwrap().to_string();
    let w = of(&list, "Chat W")["id"].as_str().unwrap().to_string();
    svc.store().conn().execute("UPDATE conversations SET variables = NULL WHERE id = ?1", [&v]).unwrap();
    call(&svc, "PATCH", &format!("/conversations/{w}"), json!({"variables": {"mia": "scelta"}})).await;
    Connection::open(&db).unwrap().execute("UPDATE chat SET variables = ?1 WHERE id = 'W'", [json!({"tono": "breve"}).to_string()]).unwrap();
    call(&svc, "PATCH", "/settings", json!({"variables": {"sede": "Milano"}})).await;
    import::open_webui(&svc, &db, None, &dir.join("copy2"), false).unwrap();
    assert_eq!(conversation_of(&svc, &v).await["variables"], json!({"tono": "lungo", "n": 2}), "filled");
    assert_eq!(conversation_of(&svc, &w).await["variables"], json!({"mia": "scelta"}), "kept");
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["variables"], json!({"sede": "Milano"}), "the person's own kept");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_open_webui_without_variables_still_imports() {
    let dir = temp_dir("variables-old-src");
    let db = dir.join("webui.db");
    let c = Connection::open(&db).unwrap();
    c.execute_batch(
        "CREATE TABLE chat (id TEXT PRIMARY KEY, user_id TEXT, title TEXT, created_at BIGINT, updated_at BIGINT, archived BOOLEAN,
           chat JSON, pinned BOOLEAN, folder_id TEXT);
         CREATE TABLE folder (id TEXT, parent_id TEXT, user_id TEXT, name TEXT, is_expanded BOOLEAN, created_at BIGINT, updated_at BIGINT);
         CREATE TABLE file (id TEXT PRIMARY KEY, filename TEXT, meta JSON, path TEXT);
         CREATE TABLE user (id TEXT PRIMARY KEY, name TEXT, email TEXT, role TEXT, settings JSON, info JSON, created_at BIGINT);",
    )
    .unwrap();
    let chat = json!({"history": {"currentId": "m1", "messages": {"m1": {"id": "m1", "parentId": null, "role": "user", "content": "Hi", "timestamp": 1700000500}}}});
    c.execute("INSERT INTO chat VALUES ('O', 'u1', 'Chat O', 1700000500, 1700000500, 0, ?1, 0, NULL)", [chat.to_string()]).unwrap();
    c.execute("INSERT INTO user VALUES ('u1', 'Giulia', 'g@example.org', 'admin', NULL, NULL, 1700000000)", []).unwrap();
    drop(c);
    let (svc, _) = service("variables-old");
    import::open_webui(&svc, &db, None, &dir.join("copy"), false).unwrap();
    let (_, list) = call(&svc, "GET", "/conversations", Value::Null).await;
    assert_eq!(list["conversations"][0]["variables"], json!({}), "{list}");
}
