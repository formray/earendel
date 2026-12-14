//! The per-chat Memoria switch (contract 1.28.0): `personal_memory` on a conversation, on by default,
//! turned off and on with `PATCH /conversations/{id}`, kept across a restart, inherited by a fork, and
//! read as on for a conversation saved before the field existed.

mod common;

use common::*;
use earendel_chat::service::Config;
use earendel_chat::ChatService;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

fn open(dir: &std::path::Path) -> ChatService {
    open_with(dir, Config::default())
}

fn open_with(dir: &std::path::Path, config: Config) -> ChatService {
    ChatService::open(dir, config, Arc::new(Scripted { release: Arc::new(Notify::new()) })).unwrap()
}

/// The Open WebUI chat's per-chat Memoria marker, as the host keeps it: the ids turned off.
#[derive(Default)]
struct Markers(Mutex<BTreeSet<String>>);

impl earendel_chat::PersonMemory for Markers {
    fn write(&self, _: &[earendel_chat::MemoryLine]) -> Vec<String> {
        Vec::new()
    }
    fn follow_language(&self, _: bool) {}
    fn chat_off(&self, chats: &[&str]) -> bool {
        let off = self.0.lock().unwrap();
        chats.iter().any(|c| off.contains(*c))
    }
    fn set_chat(&self, chats: &[&str], on: bool) -> Result<(), String> {
        let mut off = self.0.lock().unwrap();
        for c in chats {
            if on {
                off.remove(*c);
            } else {
                off.insert(c.to_string());
            }
        }
        Ok(())
    }
}

async fn memory_of(svc: &ChatService, conv: &str) -> Value {
    let (status, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    assert_eq!(status, 200, "{snap}");
    snap["conversation"]["personal_memory"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chat_keeps_its_memoria_switch() {
    let dir = temp_dir("memory-switch");
    let svc = open(&dir);
    let conv = conversation(&svc).await;
    assert_eq!(memory_of(&svc, &conv).await, json!(true), "on by default");
    let (_, list) = call(&svc, "GET", "/conversations", Value::Null).await;
    assert_eq!(list["conversations"][0]["personal_memory"], json!(true), "the list shows it too: {list}");

    let (status, patched) = call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"personal_memory": false})).await;
    assert_eq!(status, 200, "{patched}");
    assert_eq!(patched["personal_memory"], json!(false));
    assert_eq!(memory_of(&svc, &conv).await, json!(false));
    let (status, bad) = call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"personal_memory": "no"})).await;
    assert_eq!(status, 400, "not a boolean: {bad}");

    drop(svc);
    let svc = open(&dir);
    assert_eq!(memory_of(&svc, &conv).await, json!(false), "kept across a restart");

    // A fork of a chat with Memoria off stays off.
    let sent = send(&svc, &conv, "m1", "hello").await;
    let answer = sent["assistant"]["id"].as_str().unwrap().to_string();
    settled(&svc, &conv, &answer).await;
    let (status, fork) = call(&svc, "POST", &format!("/conversations/{conv}/fork"), json!({"message_id": answer, "id": "fork-off"})).await;
    assert_eq!(status, 201, "{fork}");
    assert_eq!(fork["personal_memory"], json!(false), "a fork inherits the switch");

    call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"personal_memory": true})).await;
    assert_eq!(memory_of(&svc, &conv).await, json!(true), "back on");
}

#[tokio::test]
async fn a_chat_saved_before_the_switch_reads_as_on() {
    let dir = temp_dir("memory-switch-old");
    let svc = open(&dir);
    let conv = conversation(&svc).await;
    // The store as 1.24 left it: no column, schema version 3.
    svc.store()
        .conn()
        .execute_batch(
            "ALTER TABLE conversations DROP COLUMN personal_memory; ALTER TABLE conversations DROP COLUMN system_prompt; \
             ALTER TABLE conversations DROP COLUMN params; ALTER TABLE conversations DROP COLUMN variables; ALTER TABLE messages DROP COLUMN refs; ALTER TABLE messages DROP COLUMN skills; ALTER TABLE messages DROP COLUMN reasoning; PRAGMA user_version = 3;",
        )
        .unwrap();
    drop(svc);
    let svc = open(&dir);
    assert_eq!(memory_of(&svc, &conv).await, json!(true));
}

/// The switch and the Open WebUI chat's marker agree: turning it off writes the marker (on the
/// imported chat's old id too), turning it on removes it.
#[tokio::test]
async fn the_switch_writes_the_open_webui_chats_marker() {
    let dir = temp_dir("memory-switch-marker");
    let markers = Arc::new(Markers::default());
    let svc = open_with(&dir, Config { person_memory: Some(markers.clone()), ..Config::default() });
    let conv = conversation(&svc).await;
    svc.store()
        .conn()
        .execute("UPDATE conversations SET imported_source = 'open-webui', imported_id = 'owui-1', imported_at = 1 WHERE id = ?1", [&conv])
        .unwrap();
    call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"personal_memory": false})).await;
    let off: Vec<String> = markers.0.lock().unwrap().iter().cloned().collect();
    let mut expected = vec![conv.clone(), "owui-1".to_string()];
    expected.sort();
    assert_eq!(off, expected, "the marker on both ids");
    call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"personal_memory": true})).await;
    assert!(markers.0.lock().unwrap().is_empty(), "on again: no marker");
    assert_eq!(memory_of(&svc, &conv).await, json!(true));
}

/// Reading a chat is not touching it (today's app): `last_read_at` leaves `updated_at`, so the
/// list's order and the idle days before the automatic archive stay as they were.
#[tokio::test]
async fn reading_a_chat_does_not_touch_it() {
    let dir = temp_dir("read-not-touch");
    let svc = open(&dir);
    let old = conversation(&svc).await;
    let new = conversation(&svc).await;
    let idle = 1_700_000_000_000_i64; // more than any archive's days ago
    svc.store().conn().execute("UPDATE conversations SET updated_at = ?1 WHERE id = ?2", rusqlite::params![idle, &old]).unwrap();
    svc.store().conn().execute("UPDATE conversations SET updated_at = ?1 WHERE id = ?2", rusqlite::params![idle + 1, &new]).unwrap();

    let (status, read) = call(&svc, "PATCH", &format!("/conversations/{old}"), json!({"last_read_at": 1_800_000_000_000_i64})).await;
    assert_eq!(status, 200, "{read}");
    assert_eq!((read["updated_at"].as_i64(), read["last_read_at"].as_i64()), (Some(idle), Some(1_800_000_000_000)));
    let (_, list) = call(&svc, "GET", "/conversations", Value::Null).await;
    let order: Vec<&str> = list["conversations"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(order, [new.as_str(), old.as_str()], "the order is the one before the reading");

    // A change that touches (archiving; a rename or a pin does not: conversation_touch.rs) still
    // touches it when the reading comes with it.
    let (_, archived) = call(&svc, "PATCH", &format!("/conversations/{old}"), json!({"archived": true, "last_read_at": 1_800_000_000_001_i64})).await;
    assert!(archived["updated_at"].as_i64().unwrap() > idle, "a change with the reading still touches it: {archived}");
}

/// Answers the host saw for `memory` cards.
#[derive(Default)]
struct Answers(Mutex<Vec<(String, bool, Option<String>)>>);

impl earendel_chat::PersonMemory for Answers {
    fn write(&self, _: &[earendel_chat::MemoryLine]) -> Vec<String> {
        Vec::new()
    }
    fn follow_language(&self, _: bool) {}
    fn proposal_answered(&self, card: &earendel_chat::model::Approval, allow: bool, text: Option<&str>) -> Result<(), String> {
        self.0.lock().unwrap().push((card.id.clone(), allow, text.map(str::to_string)));
        Ok(())
    }
}

/// A `memory` card (1.30.0): nothing waits on it, so an answer after its time finds it expired and
/// the host is not told; one in time reaches the host once, with the person's words.
#[tokio::test]
async fn a_memory_card_is_answered_in_time_or_expires() {
    use earendel_chat::model::ApprovalKind;
    let dir = temp_dir("memory-card");
    let answers = Arc::new(Answers::default());
    let svc = open_with(&dir, Config { person_memory: Some(answers.clone()), ..Config::default() });
    let conv = conversation(&svc).await;
    let ask = || earendel_chat::Ask { kind: Some(ApprovalKind::Memory), text: Some("Uso Zed".into()), ..Default::default() };
    let late = svc.request_approval(Some(&conv), None, None, ask(), std::time::Duration::ZERO).unwrap();
    let (status, card) = call(&svc, "POST", &format!("/approvals/{}", late.id), json!({"answer_id": "a1", "allow": true})).await;
    assert_eq!((status, card["status"].as_str()), (200, Some("expired")), "{card}");
    assert!(answers.0.lock().unwrap().is_empty(), "an expired card does not reach the host");

    let card = svc.request_approval(Some(&conv), None, None, ask(), std::time::Duration::from_secs(60)).unwrap();
    for id in ["a2", "a3"] {
        let (status, done) = call(&svc, "POST", &format!("/approvals/{}", card.id), json!({"answer_id": id, "allow": true, "text": " Uso Zed ogni giorno "})).await;
        assert_eq!((status, done["status"].as_str()), (200, Some("answered")), "{done}");
    }
    assert_eq!(*answers.0.lock().unwrap(), [(card.id.clone(), true, Some("Uso Zed ogni giorno".to_string()))], "once, trimmed");
}

/// A memory that refuses with `reason`, as the person's memory does (`personal_memory`).
struct Refusing(&'static str);

impl earendel_chat::PersonMemory for Refusing {
    fn write(&self, _: &[earendel_chat::MemoryLine]) -> Vec<String> {
        Vec::new()
    }
    fn follow_language(&self, _: bool) {}
    fn proposal_answered(&self, _: &earendel_chat::model::Approval, _: bool, _: Option<&str>) -> Result<(), String> {
        Err(self.0.to_string())
    }
}

/// A memory card the memory refuses (1.47.1) answers as the Memoria page's own route does: the
/// memory's reason as the code, 409 for a full memory or too many proposals, 404 for a proposal
/// gone, 400 for a rewritten text it cannot keep; only a memory that cannot be read or written is
/// 500 `storage`. The card stays pending, so the person can answer again.
#[tokio::test]
async fn a_memory_cards_refusal_says_the_memorys_reason() {
    use earendel_chat::model::ApprovalKind;
    for (reason, status, code) in [
        ("full", 409, "full"),
        ("too_many_pending", 409, "too_many_pending"),
        ("not_found", 404, "not_found"),
        ("too_long", 400, "too_long"),
        ("empty", 400, "empty"),
        ("Permission denied (os error 13)", 500, "storage"),
    ] {
        let dir = temp_dir("memory-refused");
        let svc = open_with(&dir, Config { person_memory: Some(Arc::new(Refusing(reason))), ..Config::default() });
        let conv = conversation(&svc).await;
        let ask = earendel_chat::Ask { kind: Some(ApprovalKind::Memory), text: Some("Uso Zed".into()), ..Default::default() };
        let card = svc.request_approval(Some(&conv), None, None, ask, std::time::Duration::from_secs(60)).unwrap();
        let (got, body) = call(&svc, "POST", &format!("/approvals/{}", card.id), json!({"answer_id": "a1", "allow": true})).await;
        assert_eq!((got, body["error"]["code"].as_str()), (status, Some(code)), "{reason}: {body}");
        let (_, still) = call(&svc, "GET", &format!("/approvals?conversation={conv}&status=all"), Value::Null).await;
        assert_eq!(still["approvals"][0]["status"], "pending", "{reason}");
    }
}
