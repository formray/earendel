//! The composer's «/» prompts and «$» skills (contract 1.37.0), read from Open WebUI's Workspace while
//! it stays the one place they are kept: `GET /prompts` lists what today's «/» lists (Open WebUI's
//! `GET /api/v1/prompts/`: the active ones, newest first), `GET /skills?q=` what today's «$» lists
//! (`GET /api/v1/skills/list?query=`, its first page). Open WebUI down or starting: 503
//! `open_webui_unavailable`.

mod common;

use common::*;
use earendel_chat::service::{Config, OpenWebUi};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// Open WebUI answering from a table of paths, recording each path asked.
struct FakeWebUi {
    answers: Vec<(&'static str, Value)>,
    seen: Mutex<Vec<String>>,
}

impl OpenWebUi for FakeWebUi {
    fn get(&self, path: &str) -> Result<Value, String> {
        self.seen.lock().unwrap().push(path.to_string());
        self.answers.iter().find(|(p, _)| *p == path).map(|(_, v)| v.clone()).ok_or_else(|| format!("{path}: 404"))
    }
}

struct DownWebUi;

impl OpenWebUi for DownWebUi {
    fn get(&self, _path: &str) -> Result<Value, String> {
        Err("connection refused".into())
    }
}

fn with(name: &str, webui: Arc<dyn OpenWebUi>) -> earendel_chat::service::ChatService {
    service_with(name, Config { open_webui: Some(webui), ..Config::default() }).0
}

fn prompt(command: &str, name: &str, content: &str) -> Value {
    // What `GET /api/v1/prompts/` answers: Open WebUI's whole PromptModel.
    json!({"id": format!("p-{command}"), "command": command, "user_id": "u1", "name": name, "content": content,
           "data": {}, "meta": {}, "tags": ["x"], "is_active": true, "version_id": null,
           "created_at": 1, "updated_at": 2, "access_grants": []})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_prompts_are_open_webuis_in_its_order() {
    let webui = Arc::new(FakeWebUi {
        answers: vec![(
            "/api/v1/prompts/",
            json!([prompt("riassumi", "Riassumi", "Riassumi in tre righe:\n{{CLIPBOARD}}"), prompt("traduci-en", "Traduci", "Traduci in inglese: ")]),
        )],
        seen: Mutex::new(vec![]),
    });
    let svc = with("composer-prompts", webui.clone());
    let (status, body) = call(&svc, "GET", "/prompts", Value::Null).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        json!({"prompts": [
            {"command": "riassumi", "name": "Riassumi", "content": "Riassumi in tre righe:\n{{CLIPBOARD}}"},
            {"command": "traduci-en", "name": "Traduci", "content": "Traduci in inglese: "}
        ]})
    );
    assert_eq!(*webui.seen.lock().unwrap(), ["/api/v1/prompts/"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_skills_are_open_webuis_first_page_for_the_typed_text() {
    let skill = |id: &str, name: &str, description: Value, active: bool| {
        json!({"id": id, "user_id": "u1", "name": name, "description": description, "content": "Do it well.",
               "meta": {"tags": []}, "is_active": active, "access_grants": [], "updated_at": 2, "created_at": 1,
               "user": {"id": "u1", "name": "Giulia"}, "write_access": true})
    };
    let webui = Arc::new(FakeWebUi {
        answers: vec![
            ("/api/v1/skills/list", json!({"items": [skill("code-review", "Code review", json!("Reviews a diff"), true), skill("old", "Old", Value::Null, false)], "total": 2})),
            ("/api/v1/skills/list?query=code%20rev%26x", json!({"items": [skill("code-review", "Code review", json!(""), true)], "total": 1})),
        ],
        seen: Mutex::new(vec![]),
    });
    let svc = with("composer-skills", webui.clone());
    let (status, body) = call(&svc, "GET", "/skills", Value::Null).await;
    assert_eq!(status, 200, "{body}");
    // An inactive skill is listed as today's «$» lists it; `active: false` says a turn will not use it.
    assert_eq!(
        body,
        json!({"skills": [
            {"id": "code-review", "name": "Code review", "description": "Reviews a diff", "active": true},
            {"id": "old", "name": "Old", "active": false}
        ]})
    );
    let (status, body) = call(&svc, "GET", "/skills?q=code%20rev%26x", Value::Null).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body, json!({"skills": [{"id": "code-review", "name": "Code review", "active": true}]}), "an empty description is left out");
    // A blank query asks for the whole first page.
    call(&svc, "GET", "/skills?q=%20%20", Value::Null).await;
    assert_eq!(*webui.seen.lock().unwrap(), ["/api/v1/skills/list", "/api/v1/skills/list?query=code%20rev%26x", "/api/v1/skills/list"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_open_webui_the_lists_say_it_is_unavailable() {
    for (name, svc) in [("composer-none", service("composer-none").0), ("composer-down", with("composer-down", Arc::new(DownWebUi)))] {
        for path in ["/prompts", "/skills", "/skills?q=x"] {
            let (status, body) = call(&svc, "GET", path, Value::Null).await;
            assert_eq!((status, &body["error"]["code"]), (503, &json!("open_webui_unavailable")), "{name} {path}: {body}");
        }
    }
    // An answer that is not the list Open WebUI gives is not taken for an empty one.
    let odd = with("composer-odd", Arc::new(FakeWebUi { answers: vec![("/api/v1/prompts/", json!({"detail": "x"}))], seen: Mutex::new(vec![]) }));
    let (status, body) = call(&odd, "GET", "/prompts", Value::Null).await;
    assert_eq!((status, &body["error"]["code"]), (503, &json!("open_webui_unavailable")), "{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_lists_are_read_only() {
    let svc = with("composer-methods", Arc::new(DownWebUi));
    for path in ["/prompts", "/skills"] {
        let (status, _) = call(&svc, "POST", path, json!({})).await;
        assert_eq!(status, 405, "{path}");
    }
}
