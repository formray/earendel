//! 6a (2026-12-06, coordinator-approved): the composer's tools menu as 0.5 had it. `GET /tools` lists
//! the tools the person can switch for a turn, in their language, each with whether a new chat has it
//! on and whether it stays on this Mac (a cloud model never gets it); a send, an edit, a regenerate and
//! a continue carry `tools.ids` (null or absent: the defaults), which reaches the turn as it was sent.
//! An id the host does not list is refused with `400 invalid`, as an unknown model is.

mod common;
use common::*;
use earendel_chat::model::{ToolEntry, ToolKind};
use earendel_chat::Config;
use serde_json::{json, Value};

fn listed() -> Vec<ToolEntry> {
    let entry = |id: &str, name: &str, kind: ToolKind, default_on: bool, local_only: bool| ToolEntry {
        id: id.into(),
        name: name.into(),
        description: format!("{name}."),
        kind,
        default_on,
        local_only,
    };
    vec![
        entry("write_file", "Write a file", ToolKind::Tool, true, false),
        entry("earendel-connettori", "Connectors", ToolKind::Server, false, false),
        entry("earendel-sessioni", "Past sessions", ToolKind::Server, true, true),
    ]
}

fn config() -> Config {
    Config { tools: Some(Box::new(listed)), ..Config::default() }
}

/// The text the scripted runner wrote for `[tools]`: the ids the turn received.
async fn received(svc: &earendel_chat::ChatService, conv: &str, answer: &str) -> String {
    let m = settled(svc, conv, answer).await;
    m["parts"].as_array().unwrap().iter().filter_map(|p| p["text"].as_str()).collect::<String>()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_tools_are_listed_with_their_defaults() {
    let (svc, _) = service_with("tools-list", config());
    let (status, body) = call(&svc, "GET", "/tools", Value::Null).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        json!({"tools": [
            {"id": "write_file", "name": "Write a file", "description": "Write a file.", "kind": "tool", "default_on": true, "local_only": false},
            {"id": "earendel-connettori", "name": "Connectors", "description": "Connectors.", "kind": "server", "default_on": false, "local_only": false},
            {"id": "earendel-sessioni", "name": "Past sessions", "description": "Past sessions.", "kind": "server", "default_on": true, "local_only": true},
        ]})
    );
    let (bare, _) = service("tools-none");
    assert_eq!(call(&bare, "GET", "/tools", Value::Null).await, (200, json!({"tools": []})), "a host that lends no list has none");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_receives_the_chosen_tools_and_null_means_the_defaults() {
    let (svc, _) = service_with("tools-turn", config());
    let conv = conversation(&svc).await;
    let send = |cmid: &str, tools: Value| {
        let mut body = json!({"client_message_id": cmid, "text": "[tools]"});
        if !tools.is_null() {
            body["tools"] = tools;
        }
        body
    };
    let path = format!("/conversations/{conv}/messages");
    let (status, sent) = call(&svc, "POST", &path, send("t1", json!({"ids": ["earendel-connettori"]}))).await;
    assert_eq!(status, 202, "{sent}");
    let first = sent["assistant"]["id"].as_str().unwrap().to_string();
    assert_eq!(received(&svc, &conv, &first).await, r#"tools: ["earendel-connettori"]"#);

    let (_, sent) = call(&svc, "POST", &path, send("t2", json!({"ids": []}))).await;
    assert_eq!(received(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await, "tools: []", "none chosen is not the defaults");
    let (_, sent) = call(&svc, "POST", &path, send("t3", json!({"ids": null, "web_search": true}))).await;
    assert_eq!(received(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await, "tools: null");
    let (_, sent) = call(&svc, "POST", &path, send("t4", Value::Null)).await;
    let last = sent["assistant"]["id"].as_str().unwrap().to_string();
    let question = sent["user"]["id"].as_str().unwrap().to_string();
    assert_eq!(received(&svc, &conv, &last).await, "tools: null");

    // Regenerate, edit and continue carry the menu's state as a send does.
    let (status, again) = call(&svc, "POST", &format!("/messages/{last}/regenerate"), json!({"client_message_id": "t5", "tools": {"ids": ["write_file"]}})).await;
    assert_eq!(status, 202, "{again}");
    let regenerated = again["assistant"]["id"].as_str().unwrap().to_string();
    assert_eq!(received(&svc, &conv, &regenerated).await, r#"tools: ["write_file"]"#);
    let (status, edited) = call(&svc, "POST", &format!("/messages/{question}/edit"), json!({"client_message_id": "t6", "text": "[tools] again", "tools": {"ids": ["earendel-sessioni"]}})).await;
    assert_eq!(status, 202, "{edited}");
    let answer = edited["assistant"]["id"].as_str().unwrap().to_string();
    assert_eq!(received(&svc, &conv, &answer).await, r#"tools: ["earendel-sessioni"]"#);
    let (status, more) = call(&svc, "POST", &format!("/messages/{answer}/continue"), json!({"tools": {"ids": []}})).await;
    assert_eq!(status, 202, "{more}");
    assert_eq!(received(&svc, &conv, &answer).await, r#"tools: ["earendel-sessioni"]tools: []"#);
    // A continue that names only web search keeps the tools the answer ran with.
    let (status, more) = call(&svc, "POST", &format!("/messages/{answer}/continue"), json!({"tools": {"web_search": true}})).await;
    assert_eq!(status, 202, "{more}");
    assert_eq!(received(&svc, &conv, &answer).await, r#"tools: ["earendel-sessioni"]tools: []tools: []"#);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unknown_tool_is_refused_where_a_client_names_one() {
    let (svc, _) = service_with("tools-unknown", config());
    let conv = conversation(&svc).await;
    let (status, body) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "u1", "text": "hi", "tools": {"ids": ["write_file", "nope"]}})).await;
    assert_eq!((status, body["error"]["code"].clone()), (400, json!("invalid")), "{body}");
    assert!(body["error"]["message"].as_str().unwrap().contains("nope"), "{body}");
    let sent = send(&svc, &conv, "u2", "hi").await;
    let answer = sent["assistant"]["id"].as_str().unwrap().to_string();
    settled(&svc, &conv, &answer).await;
    let bad = json!({"ids": ["nope"]});
    assert_eq!(call(&svc, "POST", &format!("/messages/{answer}/regenerate"), json!({"client_message_id": "u3", "tools": bad})).await.0, 400);
    assert_eq!(call(&svc, "POST", &format!("/messages/{answer}/continue"), json!({"tools": bad})).await.0, 400);
    let question = sent["user"]["id"].as_str().unwrap();
    assert_eq!(call(&svc, "POST", &format!("/messages/{question}/edit"), json!({"client_message_id": "u4", "text": "hi", "tools": bad})).await.0, 400);
}
