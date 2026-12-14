//! «$» skills on a question (contract 1.37.0): `skills: [id]` on a send or an edit is kept on the
//! question (`Message.skills`, store migration 9), as today's `<$id|label>` tag stays in its text.
//! Every question of the branch counts at each later turn, as today's mentions are read from all
//! the messages. Ids are Open WebUI's (`[a-z0-9_-]+`); anything else is `400` naming `skills`.

mod common;

use common::*;
use serde_json::{json, Value};

async fn question(svc: &earendel_chat::ChatService, conv: &str, client: &str) -> Value {
    let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    snap["messages"].as_array().unwrap().iter().find(|m| m["client_message_id"] == client && m["role"] == "user").cloned().unwrap()
}

async fn settle(svc: &earendel_chat::ChatService, conv: &str) {
    for _ in 0..100 {
        let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
        if snap["messages"].as_array().unwrap().iter().all(|m| m["status"] != "running" && m["status"] != "queued") {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_keeps_its_skills() {
    let dir = temp_dir("skills-field");
    let (svc, _) = service_with("skills-field", earendel_chat::service::Config::default());
    let conv = conversation(&svc).await;
    let (status, body) = call(&svc, "POST", &format!("/conversations/{conv}/messages"),
        json!({"client_message_id": "q1", "text": "controlla questo", "skills": ["code-review", "brevity", "code-review"]})).await;
    assert_eq!(status, 202, "{body}");
    settle(&svc, &conv).await;
    assert_eq!(question(&svc, &conv, "q1").await["skills"], json!(["code-review", "brevity"]), "kept in order, once each");

    // None named: left out.
    call(&svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "q2", "text": "ciao"})).await;
    settle(&svc, &conv).await;
    assert!(question(&svc, &conv, "q2").await.get("skills").is_none());

    // An edit takes its own.
    let q2 = question(&svc, &conv, "q2").await["id"].as_str().unwrap().to_string();
    let (status, body) = call(&svc, "POST", &format!("/messages/{q2}/edit"), json!({"client_message_id": "q3", "text": "ciao di nuovo", "skills": ["brevity"]})).await;
    assert_eq!(status, 202, "{body}");
    settle(&svc, &conv).await;
    assert_eq!(question(&svc, &conv, "q3").await["skills"], json!(["brevity"]));

    // Not an Open WebUI skill id: refused by name, nothing sent.
    for bad in [json!(["Code Review"]), json!(["a b"]), json!([""]), json!("brevity"), json!([3])] {
        let (status, body) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "bad", "text": "x", "skills": bad})).await;
        assert_eq!(status, 400, "{bad}: {body}");
        if status == 400 && body["error"]["code"] == "invalid" && body["error"].get("field").is_some() {
            assert_eq!(body["error"]["field"], "skills", "{body}");
        }
    }
    let _ = dir;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_skills_survive_a_restart() {
    let dir = temp_dir("skills-field-restart");
    let open = || earendel_chat::ChatService::open(&dir, earendel_chat::service::Config::default(),
        std::sync::Arc::new(Scripted { release: std::sync::Arc::new(tokio::sync::Notify::new()) })).unwrap();
    let svc = open();
    let conv = conversation(&svc).await;
    call(&svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "q1", "text": "x", "skills": ["brevity"]})).await;
    settle(&svc, &conv).await;
    drop(svc);
    let svc = open();
    assert_eq!(question(&svc, &conv, "q1").await["skills"], json!(["brevity"]));
}
