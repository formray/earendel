//! 6a (2026-12-06, coordinator-approved): the composer's tools menu as 0.5 had it. `GET /tools` lists
//! the tools the person can switch for a turn, in their language, each with whether a new chat has it
//! on and whether it stays on this Mac (a cloud model never gets it); a send, an edit, a regenerate and
//! a continue carry `tools.ids` (null or absent: the defaults), which reaches the turn as it was sent.
//! An id the host does not list is refused with `400 invalid`, as an unknown model is.

mod common;
use common::*;
use earendel_chat::model::{ToolEntry, ToolKind};
use earendel_chat::service::{Runner, TurnEnd, TurnFuture, TurnInput, TurnSink};
use earendel_chat::{ChatService, Config};
use serde_json::{json, Value};
use std::sync::Arc;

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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn project_job_requires_a_real_request_in_an_idle_saved_chat() {
    let (svc, _) = service_with("project-job-invalid", config());
    let saved = conversation(&svc).await;
    let (_, temporary) = call(&svc, "POST", "/conversations", json!({"temporary":true})).await;
    let temporary = temporary["id"].as_str().unwrap();
    let path = |id: &str| format!("/conversations/{id}/messages");
    let request = |text: &str| json!({"text": text, "client_message_id":"job", "tools":{"project_job":true}});
    for (chat, body) in [
        (temporary, request("Update the project")),
        (saved.as_str(), request("  \n ")),
        (&saved, request("Resume the interrupted project job")),
        (&saved, json!({"client_message_id":"job","tools":{"project_job":true}})),
        (&saved, json!({"client_message_id":"job","text":"Build this","tools":{"project_job":"true"}})),
    ] {
        let (status, error) = call(&svc, "POST", &path(chat), body).await;
        assert_eq!((status, &error["error"]["code"]), (400, &json!("invalid")), "{error}");
        let (_, snap) = call(&svc, "GET", &format!("/conversations/{chat}"), Value::Null).await;
        assert_eq!(snap["messages"], json!([]));
    }
    let mut stream = Stream::open(&svc, &format!("/conversations/{saved}/stream")).await;
    let running = send(&svc, &saved, "source", "[job] hold").await;
    stream.until(|f| f.1 == "job.file_changed").await;
    let (status, error) = call(&svc, "POST", &path(&saved), request("A different project")).await;
    assert_eq!((status, &error["error"]["code"]), (409, &json!("busy")), "{error}");
    call(&svc, "POST", &format!("/conversations/{saved}/stop"), json!({})).await;
    settled(&svc, &saved, running["assistant"]["id"].as_str().unwrap()).await;
}

// Echo only what actually reached the runner, independently of the stored request.
struct ProjectChoice;
impl Runner for ProjectChoice {
    fn run(&self, input: TurnInput, sink: TurnSink) -> TurnFuture {
        Box::pin(async move {
            sink.text(if input.options.project_job { "job" } else { "chat" }).unwrap();
            TurnEnd::complete()
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn project_job_is_bound_to_the_initial_send_and_cannot_replay() {
    let svc = ChatService::open(&temp_dir("single-project-send"), config(), Arc::new(ProjectChoice)).unwrap();
    let conv = conversation(&svc).await;
    let path = format!("/conversations/{conv}/messages");
    let tools = json!({"ids":[],"project_job":true});
    let body = json!({"client_message_id":"first","text":"Build this","tools":tools});
    let (status, first) = call(&svc, "POST", &path, body.clone()).await;
    assert_eq!(status, 202, "{first}");
    let answer = first["assistant"]["id"].as_str().unwrap();
    let user = first["user"]["id"].as_str().unwrap();
    assert_eq!(received(&svc, &conv, answer).await, "job");
    assert_eq!(call(&svc, "POST", &path, body).await, (200, first.clone()));
    let stored = svc.store().read(|c| earendel_chat::store::message_extra(c, answer)).unwrap().unwrap();
    assert!(stored.get("project_job").is_none());
    for (i, request) in [json!({}), json!({"tools":tools})].into_iter().enumerate() {
        let (status, more) = call(&svc, "POST", &format!("/messages/{answer}/continue"), request).await;
        assert_eq!(status, 202, "{more}");
        assert_eq!(received(&svc, &conv, answer).await, format!("job{}", "chat".repeat(i + 1)));
    }
    for (route, request) in [
        (format!("/messages/{answer}/regenerate"), json!({"client_message_id":"again","tools":tools})),
        (format!("/messages/{user}/edit"), json!({"client_message_id":"edited","tools":tools,"text":"Redo this"})),
        (path.clone(), json!({"client_message_id":"next","text":"Hi"})),
        (path.clone(), json!({"client_message_id":"off","text":"Hi","tools":{"project_job":false}})),
        (path.clone(), json!({"client_message_id":"null","text":"Hi","tools":{"project_job":null}})),
    ] {
        let (status, sent) = call(&svc, "POST", &route, request).await;
        assert_eq!(status, 202, "{sent}");
        assert_eq!(received(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await, "chat");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn project_job_is_not_inherited_by_an_armed_automatic_restart() {
    let dir = temp_dir("single-project-restart");
    let original = Arc::new(Scripted { release: Arc::new(tokio::sync::Notify::new()) });
    let svc = ChatService::open(&dir, config(), original).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({"project":"demo"})).await;
    let chat = conv["id"].as_str().unwrap();
    let path = format!("/conversations/{chat}");
    let mut stream = Stream::open(&svc, &format!("{path}/stream")).await;
    let model = "qwen3.6:35b-coding";
    let body = json!({"model":model,"text":"[job] hold","client_message_id":"start","tools":{"project_job":true}});
    let (status, sent) = call(&svc, "POST", &format!("{path}/messages"), body).await;
    assert_eq!(status, 202, "{sent}");
    stream.until(|f| f.1 == "job.file_changed").await;
    let (_, snapshot) = call(&svc, "GET", &path, Value::Null).await;
    let id = snapshot["jobs"][0]["id"].as_str().unwrap();
    let arm = format!("/jobs/{id}/restart");
    assert_eq!(call(&svc, "POST", &arm, json!({"enabled":true})).await.0, 200);
    let reopened = ChatService::open(&dir, config(), Arc::new(ProjectChoice)).unwrap();
    let resumed = reopened.restart_once(id, model, "en").unwrap();
    assert_eq!(received(&reopened, chat, resumed["assistant"]["id"].as_str().unwrap()).await, "chat");
}
