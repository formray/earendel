//! The person's Workspace models (contract 1.37.0), read from Open WebUI while it stays the one place
//! they are kept: `GET /models` lists after Arc's models each one today's selector lists (Open
//! WebUI's `GET /api/models`: a `base_model_id`, active, not hidden) whose base the host serves, with
//! its base's levels and availability, its own name, description and vision, and the composer's
//! defaults today's page fills on choosing it (`Chat.svelte`: `meta.toolIds`, the active ones of
//! `meta.skillIds`, `meta.defaultFilterIds` among its filters, web search from `meta.defaultFeatureIds`).
//! Arc's own models carry their pinned rows' defaults the same way. Open WebUI down: Arc's models
//! alone, without defaults. A Workspace id (hidden too) is a model the chat takes; while
//! Open WebUI cannot be asked it is taken too, and the turn says why it cannot run.

mod common;

use common::*;
use earendel_chat::model::{ModelChoice, ModelList, ReasoningLevel};
use earendel_chat::service::{Config, OpenWebUi};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

struct FakeWebUi {
    models: Mutex<Value>,
    seen: Mutex<Vec<String>>,
}

impl OpenWebUi for FakeWebUi {
    fn get(&self, path: &str) -> Result<Value, String> {
        self.seen.lock().unwrap().push(path.to_string());
        match path {
            "/api/models" => Ok(self.models.lock().unwrap().clone()),
            "/api/v1/skills/" => Ok(json!([
                {"id": "brevity", "name": "Brevity", "is_active": true, "updated_at": 1},
                {"id": "off", "name": "Off", "is_active": false, "updated_at": 1}
            ])),
            "/api/v1/models/model?id=reviewer" => Ok(json!({"id": "reviewer", "base_model_id": "qwen3.5:9b", "is_active": true, "meta": {},
                "params": {"system": "Review in {{chat.variables.language | select:options=[\"Rust\",\"Go\"]:required}} for {{USER_NAME}}."}})),
            // Open WebUI's row of each other model of the list, as `GET /api/v1/models/model?id=` answers.
            _ => {
                let id = path.strip_prefix("/api/v1/models/model?id=").ok_or("HTTP Error 404: Not Found")?;
                let models = self.models.lock().unwrap();
                let entry = models["data"].as_array().unwrap().iter().find(|m| m["id"] == id).ok_or("HTTP Error 404: Not Found")?;
                let info = &entry["info"];
                Ok(json!({"id": id, "base_model_id": info["base_model_id"], "is_active": info["is_active"], "meta": info["meta"], "params": {}}))
            }
        }
    }
}

struct DownWebUi;

impl OpenWebUi for DownWebUi {
    fn get(&self, _path: &str) -> Result<Value, String> {
        Err("<urlopen error [Errno 61] Connection refused>".into())
    }
}

fn arc(id: &str, available: bool, vision: bool) -> ModelChoice {
    ModelChoice {
        id: id.into(),
        slot: Some("light".into()),
        name: format!("Model {id}"),
        label: Some("Arc Light".into()),
        quant: Some("Q8_0".into()),
        available,
        reason: (!available).then(|| "not downloaded".to_string()),
        downloading: None,
        state: None,
        reasoning: vec![ReasoningLevel { id: "spento".into(), name: "Off".into(), hint: None }],
        vision,
        cloud: false,
        base: None,
        description: None,
        defaults: None,
    }
}

fn config(webui: Arc<dyn OpenWebUi>) -> Config {
    Config {
        models: Box::new(|| ModelList { models: vec![arc("qwen3.5:9b", true, true), arc("qwen3.8:27b", false, false)], default: Some("qwen3.5:9b".into()) }),
        known_model: Some(Box::new(|m| m == "qwen3.5:9b" || m == "qwen3.8:27b")),
        open_webui: Some(webui),
        ..Config::default()
    }
}

/// An entry of Open WebUI's `GET /api/models` as the rig's answered (oracle-b17 MODELS.md).
fn entry(id: &str, base: Option<&str>, meta: Value, active: bool) -> Value {
    json!({"id": id, "name": format!("Name of {id}"), "object": "model", "owned_by": "ollama", "preset": base.is_some(),
           "info": {"id": id, "base_model_id": base, "name": format!("Name of {id}"), "meta": meta, "is_active": active},
           "actions": [], "filters": [], "tags": []})
}

/// A model with each default set, ids repeated as the page's lists may hold them, one default filter
/// it does not have.
fn reviewer() -> Value {
    let mut reviewer = entry("reviewer", Some("qwen3.5:9b"), json!({"description": "Reviews code", "capabilities": {"vision": false, "web_search": true},
        "toolIds": ["write_file", "weather", "server:mcp:earendel-sessioni", "weather"], "skillIds": ["off", "brevity", "gone", "brevity"],
        "defaultFilterIds": ["f2", "f1", "f2", "gone"], "defaultFeatureIds": ["web_search", "image_generation"]}), true);
    reviewer["filters"] = json!([{"id": "f1", "name": "F1"}, {"id": "f2", "name": "F2"}, {"id": "f3", "name": "F3"}]);
    reviewer
}

fn workspace() -> Value {
    json!({"data": [
        // Arc's pinned row as setup writes it (cloud_gate.rs, pin_chat_models.rs).
        entry("qwen3.5:9b", None, json!({"toolIds": ["write_file", "server:mcp:earendel-sessioni"], "defaultFeatureIds": ["web_search"],
            "capabilities": {"web_search": true, "file_upload": true, "vision": true, "code_interpreter": false}}), true),
        reviewer(),
        entry("writer", Some("qwen3.8:27b"), json!({}), true),
        entry("terse", Some("qwen3.5:9b"), json!({"capabilities": {"web_search": true}, "toolIds": [], "defaultFeatureIds": []}), true),
        entry("plain", Some("qwen3.5:9b"), json!({"defaultFeatureIds": ["web_search"], "defaultFilterIds": ["f1"]}), true),
        entry("hidden", Some("qwen3.5:9b"), json!({"hidden": true}), true),
        entry("asleep", Some("qwen3.5:9b"), json!({}), false),
        entry("elsewhere", Some("llama3:8b"), json!({}), true)
    ]})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_workspace_models_follow_arcs_with_their_base_and_defaults() {
    let webui = Arc::new(FakeWebUi { models: Mutex::new(workspace()), seen: Mutex::new(vec![]) });
    let (svc, _) = service_with("models-workspace", config(webui.clone()));
    let (status, body) = call(&svc, "GET", "/models", Value::Null).await;
    assert_eq!(status, 200, "{body}");
    let ids: Vec<&str> = body["models"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["qwen3.5:9b", "qwen3.8:27b", "reviewer", "writer", "terse", "plain"], "hidden, inactive and on a base the host does not serve: left out");
    assert_eq!(body["default"], "qwen3.5:9b");
    // Arc's own: their pinned row's defaults, as today's page selects them on choosing one, less
    // Earendel's own tools (the new chat offers those itself); a model with no row has none.
    assert!(body["models"][0].get("base").is_none());
    assert_eq!(body["models"][0]["defaults"], json!({"tools": [], "skills": [], "web_search": true}));
    assert!(body["models"][1].get("defaults").is_none());
    assert_eq!(
        body["models"][2],
        json!({"id": "reviewer", "name": "Name of reviewer", "available": true,
               "reasoning": [{"id": "spento", "name": "Off"}], "vision": false, "cloud": false,
               "base": "qwen3.5:9b", "description": "Reviews code",
               "defaults": {"tools": ["weather"], "skills": ["brevity"], "filters": ["f2", "f1"], "web_search": true}})
    );
    // No capabilities of its own: the base's vision; its base not on disk: not available, the base's reason.
    assert_eq!(
        body["models"][3],
        json!({"id": "writer", "name": "Name of writer", "available": false, "reason": "not downloaded",
               "reasoning": [{"id": "spento", "name": "Off"}], "vision": false, "cloud": false,
               "base": "qwen3.8:27b", "defaults": {"skills": []}})
    );
    // Names no tools but a list (empty): none selected; default features named, web search not among
    // them, on a model that allows it: off. No web search capability: left as it is; its filter list
    // has none of the defaults.
    assert_eq!(body["models"][4]["defaults"], json!({"tools": [], "skills": [], "web_search": false}));
    assert_eq!(body["models"][5]["defaults"], json!({"skills": [], "filters": []}));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_open_webui_down_the_models_are_arcs_alone() {
    let (svc, _) = service_with("models-down", config(Arc::new(DownWebUi)));
    let (status, body) = call(&svc, "GET", "/models", Value::Null).await;
    assert_eq!(status, 200, "{body}");
    let ids: Vec<&str> = body["models"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["qwen3.5:9b", "qwen3.8:27b"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_workspace_id_is_a_model_the_chat_takes() {
    let webui = Arc::new(FakeWebUi { models: Mutex::new(workspace()), seen: Mutex::new(vec![]) });
    let (svc, _) = service_with("models-take", config(webui.clone()));
    let (status, body) = call(&svc, "POST", "/conversations", json!({"model": "reviewer"})).await;
    assert_eq!(status, 201, "{body}");
    assert_eq!(body["model"], "reviewer");
    // Hidden takes a model off the selector, not out of a chat that names it.
    let (status, body) = call(&svc, "POST", "/conversations", json!({"model": "hidden"})).await;
    assert_eq!(status, 201, "{body}");
    for refused in ["asleep", "elsewhere", "nobody"] {
        let (status, body) = call(&svc, "POST", "/conversations", json!({"model": refused})).await;
        assert_eq!(status, 400, "{refused}: {body}");
    }
    // Arc's own ids never ask Open WebUI.
    webui.seen.lock().unwrap().clear();
    let (status, _) = call(&svc, "POST", "/conversations", json!({"model": "qwen3.8:27b"})).await;
    assert_eq!(status, 201);
    assert!(webui.seen.lock().unwrap().is_empty());

    // Open WebUI down or starting: a chat keeps the Workspace model it names; the turn says why it
    // cannot run (not a refusal the client could not explain).
    let (svc, _) = service_with("models-take-down", config(Arc::new(DownWebUi)));
    let (status, body) = call(&svc, "POST", "/conversations", json!({"model": "reviewer"})).await;
    assert_eq!(status, 201, "{body}");
}

/// As today, a Workspace model's own System Prompt opens the chat's variables form
/// (`info.meta.chat_variables_schema`); Arc's models have none, and Open WebUI down opens none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_workspace_models_prompt_opens_the_variables_form() {
    let webui = Arc::new(FakeWebUi { models: Mutex::new(workspace()), seen: Mutex::new(vec![]) });
    let (svc, _) = service_with("models-fields", config(webui));
    let field = json!([{"key": "language", "type": "select", "required": true, "options": ["Rust", "Go"]}]);
    let (status, body) = call(&svc, "GET", "/variable-fields?model=reviewer", Value::Null).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["fields"], field);
    let (_, conv) = call(&svc, "POST", "/conversations", json!({"model": "reviewer"})).await;
    let (_, body) = call(&svc, "GET", &format!("/conversations/{}/variable-fields", conv["id"].as_str().unwrap()), Value::Null).await;
    assert_eq!(body["fields"], field);
    let (_, body) = call(&svc, "GET", "/variable-fields?model=qwen3.5:9b", Value::Null).await;
    assert_eq!(body["fields"], json!([]));

    let (svc, _) = service_with("models-fields-down", config(Arc::new(DownWebUi)));
    let (_, body) = call(&svc, "GET", "/variable-fields?model=reviewer", Value::Null).await;
    assert_eq!(body["fields"], json!([]));
}
