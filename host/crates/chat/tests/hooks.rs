//! What the chat asks the host to do beyond conversations (contract §4.2): download a model from
//! the selector, and say the person is typing so the app's own check («Verifica
//! Earendel») gives the engine back. These lived on native-only routes behind Open WebUI's login.

mod common;

use common::*;
use earendel_chat::Config;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

type Calls = Arc<Mutex<Vec<String>>>;

fn hooked(name: &str) -> (earendel_chat::ChatService, Calls) {
    let calls: Calls = Arc::default();
    let (c1, c2) = (calls.clone(), calls.clone());
    let config = Config {
        download_model: Some(Box::new(move |model: &str| {
            c1.lock().unwrap().push(format!("download {model}"));
            match model {
                "unknown:model" => Err((400, "unknown model".into())),
                "admin:only" => Err((403, "Earendel's settings only".into())),
                _ => Ok(json!({"started": true, "model": "overwritten?"})),
            }
        })),
        activity: Some(Box::new(move || c2.lock().unwrap().push("activity".into()))),
        ..Config::default()
    };
    let (svc, _) = service_with(name, config);
    (svc, calls)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_selector_downloads_a_model_through_the_host() {
    let (svc, calls) = hooked("download");
    let mut app = Stream::open(&svc, "/stream").await;
    app.next().await.unwrap();

    let (status, body) = call(&svc, "POST", "/models/download", json!({"model": "qwen3.8:27b"})).await;
    assert_eq!((status, body["model"].as_str(), body["started"].as_bool()), (200, Some("qwen3.8:27b"), Some(true)));
    let frames = app.until(|f| f.1 == "models.updated").await;
    assert_eq!(frames.last().unwrap().1, "models.updated", "clients read GET /models again");

    assert_eq!(call(&svc, "POST", "/models/download/cancel", json!({"model": "qwen3.8:27b"})).await.0, 404, "the engine cancels a file, from Settings, not a chat model");

    let (status, body) = call(&svc, "POST", "/models/download", json!({"model": "unknown:model"})).await;
    assert_eq!((status, body["error"]["code"].as_str()), (400, Some("invalid")), "the host's refusal, with its reason");
    assert!(body["error"]["message"].as_str().unwrap().contains("unknown model"));
    let (status, body) = call(&svc, "POST", "/models/download", json!({"model": "admin:only"})).await;
    assert_eq!((status, body["error"]["code"].as_str()), (403, Some("forbidden")));
    let (status, _) = call(&svc, "POST", "/models/download", json!({})).await;
    assert_eq!(status, 400, "a model is named");
    let (status, _) = call(&svc, "GET", "/models/download", Value::Null).await;
    assert_eq!(status, 405, "never a GET: a page elsewhere on 127.0.0.1 could send one with the cookie");

    assert_eq!(*calls.lock().unwrap(), vec!["download qwen3.8:27b", "download unknown:model", "download admin:only"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typing_tells_the_host_the_person_is_here() {
    let (svc, calls) = hooked("activity");
    let (status, _) = call(&svc, "POST", "/activity", Value::Null).await;
    assert_eq!(status, 204);
    assert_eq!(*calls.lock().unwrap(), vec!["activity"]);
    assert_eq!(call(&svc, "GET", "/activity", Value::Null).await.0, 405);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_host_without_these_says_so() {
    let (svc, _) = service("no-hooks");
    let (status, body) = call(&svc, "POST", "/models/download", json!({"model": "qwen3.8:27b"})).await;
    assert_eq!((status, body["error"]["code"].as_str()), (503, Some("unavailable")));
    assert_eq!(call(&svc, "POST", "/activity", Value::Null).await.0, 204, "nothing to stop: fine");
}
