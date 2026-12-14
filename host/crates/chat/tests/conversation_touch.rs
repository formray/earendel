//! Which `PATCH /conversations/{id}` fields touch a chat (move `updated_at`, so the list's order,
//! the unread mark and the idle days before the automatic archive) — as today's Open WebUI chat
//! does (`models/chats.py`, `routers/chats.py` in the app bundle's open-webui), except pinning:
//! - archiving and moving to a folder touch it and mark it read (`last_read_at` = the same time);
//!   archiving takes it out of its folder; moving it to a folder unpins it, and to a folder (not out
//!   of one) takes it out of the archive;
//! - pinning and unpinning do not (6c's rc.1 row 1.15, «Opening or pinning a chat keeps its place»;
//!   0.5's Open WebUI set `updated_at` and `last_read_at` to now, so an unpinned chat jumped to the
//!   top of the list as «now»);
//! - switching the branch (`current_message_id`) touches it, without marking it read;
//! - renaming, the model, the reasoning level, the project, the Memoria switch, the Controls and the
//!   reading itself do not.
//!
//! One test per field.

mod common;

use common::*;
use earendel_chat::ChatService;
use serde_json::{json, Value};

const IDLE: i64 = 1_700_000_000_000;
const READ: i64 = IDLE - 1_000;

/// A chat last changed at `IDLE` and read before that (unread), so a touch and a reading both show.
async fn idle_chat(svc: &ChatService) -> String {
    let conv = conversation(svc).await;
    svc.store()
        .conn()
        .execute("UPDATE conversations SET updated_at = ?1, last_read_at = ?2 WHERE id = ?3", rusqlite::params![IDLE, READ, &conv])
        .unwrap();
    conv
}

async fn patch(svc: &ChatService, conv: &str, body: Value) -> Value {
    let (status, c) = call(svc, "PATCH", &format!("/conversations/{conv}"), body.clone()).await;
    assert_eq!(status, 200, "{body} -> {c}");
    c
}

fn times(c: &Value) -> (i64, i64) {
    (c["updated_at"].as_i64().unwrap(), c["last_read_at"].as_i64().unwrap_or(0))
}

/// Not touched, not marked read.
fn untouched(c: &Value) {
    assert_eq!(times(c), (IDLE, READ), "untouched: {c}");
}

/// Touched and read at that same time.
fn touched_and_read(c: &Value) {
    let (updated, read) = times(c);
    assert!(updated > IDLE, "touched: {c}");
    assert_eq!(read, updated, "read when touched, so not unread: {c}");
}

/// Pinning then unpinning a chat leaves it where it was in the list, with its age (row 1.15).
#[tokio::test]
async fn pinning_and_unpinning_keep_the_chats_place() {
    let (svc, _) = service("touch-pin");
    let conv = idle_chat(&svc).await;
    let newer = conversation(&svc).await;
    svc.store().conn().execute("UPDATE conversations SET updated_at = ?1 WHERE id = ?2", rusqlite::params![IDLE + 5_000, &newer]).unwrap();
    let order = |list: &Value| -> Vec<String> { list["conversations"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_string()).collect() };
    let (_, before) = call(&svc, "GET", "/conversations", Value::Null).await;
    assert_eq!(order(&before), [newer.clone(), conv.clone()]);

    let c = patch(&svc, &conv, json!({"pinned": true})).await;
    assert_eq!(c["pinned"], json!(true));
    untouched(&c);
    let c = patch(&svc, &conv, json!({"pinned": false})).await;
    assert_eq!(c["pinned"], json!(false));
    untouched(&c);
    let (_, after) = call(&svc, "GET", "/conversations", Value::Null).await;
    assert_eq!(order(&after), order(&before), "back in its place, not at the top: {after}");
}

#[tokio::test]
async fn archiving_touches_marks_read_and_leaves_the_folder() {
    let (svc, _) = service("touch-archive");
    call(&svc, "POST", "/folders", json!({"id": "work", "name": "Work"})).await;
    let conv = idle_chat(&svc).await;
    svc.store().conn().execute("UPDATE conversations SET folder_id = 'work'", []).unwrap();
    let c = patch(&svc, &conv, json!({"archived": true})).await;
    assert_eq!((&c["archived"], c.get("folder_id")), (&json!(true), None), "{c}");
    touched_and_read(&c);
    svc.store().conn().execute("UPDATE conversations SET updated_at = ?1, last_read_at = ?2", rusqlite::params![IDLE, READ]).unwrap();
    let c = patch(&svc, &conv, json!({"archived": false})).await;
    assert_eq!(c["archived"], json!(false));
    touched_and_read(&c);
}

#[tokio::test]
async fn moving_to_a_folder_touches_marks_read_unpins_and_unarchives() {
    let (svc, _) = service("touch-folder");
    call(&svc, "POST", "/folders", json!({"id": "work", "name": "Work"})).await;
    let conv = idle_chat(&svc).await;
    svc.store().conn().execute("UPDATE conversations SET pinned = 1, archived = 1", []).unwrap();
    let c = patch(&svc, &conv, json!({"folder_id": "work"})).await;
    assert_eq!((&c["folder_id"], &c["pinned"], &c["archived"]), (&json!("work"), &json!(false), &json!(false)), "{c}");
    touched_and_read(&c);
    // Out of the folder: touched, and an archived chat stays archived.
    svc.store()
        .conn()
        .execute("UPDATE conversations SET updated_at = ?1, last_read_at = ?2, archived = 1", rusqlite::params![IDLE, READ])
        .unwrap();
    let c = patch(&svc, &conv, json!({"folder_id": null})).await;
    assert_eq!((c.get("folder_id"), &c["archived"]), (None, &json!(true)), "{c}");
    touched_and_read(&c);
    // A field given with the move is the person's: it wins over the move's own changes.
    let c = patch(&svc, &conv, json!({"folder_id": "work", "pinned": true, "archived": true})).await;
    assert_eq!((&c["folder_id"], &c["pinned"], &c["archived"]), (&json!("work"), &json!(true), &json!(true)), "{c}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn switching_the_branch_touches_without_marking_read() {
    let (svc, _) = service("touch-branch");
    let conv = conversation(&svc).await;
    let sent = send(&svc, &conv, "m1", "hello").await;
    let answer = sent["assistant"]["id"].as_str().unwrap().to_string();
    let question = sent["user"]["id"].as_str().unwrap().to_string();
    settled(&svc, &conv, &answer).await;
    svc.store().conn().execute("UPDATE conversations SET updated_at = ?1, last_read_at = ?2", rusqlite::params![IDLE, READ]).unwrap();
    let c = patch(&svc, &conv, json!({"current_message_id": question})).await;
    let (updated, read) = times(&c);
    assert!(updated > IDLE && read == READ, "touched, still unread: {c}");
}

#[tokio::test]
async fn renaming_does_not_touch() {
    let (svc, _) = service("touch-title");
    let conv = idle_chat(&svc).await;
    let c = patch(&svc, &conv, json!({"title": "Plans"})).await;
    assert_eq!(c["title"], json!("Plans"));
    untouched(&c);
}

#[tokio::test]
async fn the_model_and_the_reasoning_do_not_touch() {
    let (svc, _) = service("touch-model");
    let conv = idle_chat(&svc).await;
    let c = patch(&svc, &conv, json!({"model": "qwen3.5:9b"})).await;
    assert_eq!(c["model"], json!("qwen3.5:9b"));
    untouched(&c);
    let c = patch(&svc, &conv, json!({"reasoning": "low"})).await;
    assert_eq!(c["reasoning"], json!("low"));
    untouched(&c);
}

#[tokio::test]
async fn the_project_does_not_touch() {
    let (svc, _) = service("touch-project");
    let conv = idle_chat(&svc).await;
    let c = patch(&svc, &conv, json!({"project": "/tmp/p"})).await;
    assert_eq!(c["project"], json!("/tmp/p"));
    untouched(&c);
}

#[tokio::test]
async fn the_memoria_switch_does_not_touch() {
    let (svc, _) = service("touch-memory");
    let conv = idle_chat(&svc).await;
    let c = patch(&svc, &conv, json!({"personal_memory": false})).await;
    assert_eq!(c["personal_memory"], json!(false));
    untouched(&c);
}

#[tokio::test]
async fn the_controls_do_not_touch() {
    let (svc, _) = service("touch-controls");
    let conv = idle_chat(&svc).await;
    let c = patch(&svc, &conv, json!({"system_prompt": "Brief.", "params": {"temperature": 0.3}})).await;
    assert_eq!(c["system_prompt"], json!("Brief."));
    untouched(&c);
}

#[tokio::test]
async fn reading_does_not_touch() {
    let (svc, _) = service("touch-read");
    let conv = idle_chat(&svc).await;
    let c = patch(&svc, &conv, json!({"last_read_at": IDLE + 5})).await;
    assert_eq!(times(&c), (IDLE, IDLE + 5));
}
