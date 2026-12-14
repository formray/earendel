//! A chat's Controls (contract 1.31.0): the person's own system prompt and model parameters on a
//! conversation, as the Open WebUI chat's Controls panel keeps them per chat. Set and cleared with
//! `PATCH /conversations/{id}`, checked by name and type, kept across a restart, inherited by a fork.

mod common;

use common::*;
use earendel_chat::ChatService;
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
async fn a_chat_keeps_its_controls() {
    let dir = temp_dir("controls");
    let svc = open(&dir);
    let conv = conversation(&svc).await;
    let fresh = conversation_of(&svc, &conv).await;
    assert_eq!((fresh.get("system_prompt"), &fresh["params"]), (None, &json!({})), "none set: {fresh}");

    let params = json!({"temperature": 0.2, "top_k": 20, "num_predict": 300, "stop": ["FINE"], "seed": 7});
    let (status, patched) = call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"system_prompt": "Rispondi in rima.", "params": params})).await;
    assert_eq!(status, 200, "{patched}");
    assert_eq!((&patched["system_prompt"], &patched["params"]), (&json!("Rispondi in rima."), &params));

    // A name the Controls do not have, or a value of the wrong kind, is refused and changes nothing.
    for bad in [
        json!({"params": {"num_ctx": 4096}}),
        json!({"params": {"temperature": "hot"}}),
        json!({"params": {"top_k": 1.5}}),
        json!({"params": {"stop": "FINE"}}),
        json!({"system_prompt": 3}),
    ] {
        let (status, body) = call(&svc, "PATCH", &format!("/conversations/{conv}"), bad.clone()).await;
        assert_eq!(status, 400, "{bad} -> {body}");
    }
    assert_eq!(conversation_of(&svc, &conv).await["params"], params, "unchanged by a refused patch");

    // `params` replaces the whole set.
    let (_, patched) = call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"params": {"min_p": 0.05}})).await;
    assert_eq!(patched["params"], json!({"min_p": 0.05}));

    drop(svc);
    let svc = open(&dir);
    let kept = conversation_of(&svc, &conv).await;
    assert_eq!((&kept["system_prompt"], &kept["params"]), (&json!("Rispondi in rima."), &json!({"min_p": 0.05})), "kept across a restart");

    // A fork carries them.
    let sent = send(&svc, &conv, "m1", "hello").await;
    let answer = sent["assistant"]["id"].as_str().unwrap().to_string();
    settled(&svc, &conv, &answer).await;
    let (status, fork) = call(&svc, "POST", &format!("/conversations/{conv}/fork"), json!({"message_id": answer, "id": "fork-controls"})).await;
    assert_eq!(status, 201, "{fork}");
    assert_eq!((&fork["system_prompt"], &fork["params"]), (&json!("Rispondi in rima."), &json!({"min_p": 0.05})));

    // `null`, or an empty prompt, clears it; `{}` clears the parameters.
    for clear in [json!(null), json!("   ")] {
        call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"system_prompt": "x"})).await;
        let (_, cleared) = call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"system_prompt": clear, "params": {}})).await;
        assert_eq!((cleared.get("system_prompt"), &cleared["params"]), (None, &json!({})), "{cleared}");
    }
}

#[tokio::test]
async fn a_chat_saved_before_the_controls_has_none() {
    let dir = temp_dir("controls-old");
    let svc = open(&dir);
    let conv = conversation(&svc).await;
    // The store as 1.30 left it: no columns (nor the later variables one), schema version 4.
    svc.store()
        .conn()
        .execute_batch("ALTER TABLE conversations DROP COLUMN system_prompt; ALTER TABLE conversations DROP COLUMN params; ALTER TABLE conversations DROP COLUMN variables; ALTER TABLE messages DROP COLUMN refs; ALTER TABLE messages DROP COLUMN skills; ALTER TABLE messages DROP COLUMN reasoning; PRAGMA user_version = 4;")
        .unwrap();
    drop(svc);
    let svc = open(&dir);
    let c = conversation_of(&svc, &conv).await;
    assert_eq!((c.get("system_prompt"), &c["params"]), (None, &json!({})));
}

/// The parameters are the engine's sampling options plus `num_predict`, by the same names: one the
/// engine does not read would be a control with no effect.
#[test]
fn the_parameters_are_the_engines_sampling_options() {
    let source = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/src/translate.rs")).unwrap();
    let list = source.split("const SAMPLING").nth(1).and_then(|s| s.split("];").next()).unwrap();
    let mut engine: Vec<String> = list.split('"').skip(1).step_by(2).map(str::to_string).collect();
    engine.push("num_predict".into());
    engine.sort();
    let all = earendel_chat::model::ChatParams::NAMES.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut ours = all.clone();
    ours.sort();
    assert_eq!(ours, engine);
    assert_eq!(engine.len(), 15);
}
