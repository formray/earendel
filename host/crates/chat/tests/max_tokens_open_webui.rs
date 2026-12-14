//! Settings › Chat › Model parameters › max_tokens reaches both chats (bug 060 A5, founder 2026-12-09):
//! the new chat reads it from the host's settings; Open WebUI's chat sends its person's own
//! `ui.params` (`max_tokens`, which it maps to the engine's `num_predict`), so a change here is written
//! there through Open WebUI's own `POST /api/v1/users/user/settings/update`. Left at «Default» there is
//! no bound of ours: the key is taken away, and the engine bounds the answer at the model's maximum.

mod common;

use common::*;
use earendel_chat::service::{Config, OpenWebUi};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const READ: &str = "/api/v1/users/user/settings?raw=true";
const UPDATE: &str = "/api/v1/users/user/settings/update";

/// Open WebUI with the person's settings as given, recording every update posted.
struct FakeWebUi {
    settings: Value,
    posted: Mutex<Vec<(String, Value)>>,
}

impl OpenWebUi for FakeWebUi {
    fn get(&self, path: &str) -> Result<Value, String> {
        if path == READ {
            Ok(self.settings.clone())
        } else {
            Err(format!("HTTP Error 404: {path}"))
        }
    }

    fn post(&self, path: &str, body: &Value) -> Result<Value, String> {
        self.posted.lock().unwrap().push((path.to_string(), body.clone()));
        Ok(body.clone())
    }
}

impl FakeWebUi {
    /// The updates posted so far, once `n` have come (the write runs beside the settings' answer).
    fn wait_for(&self, n: usize) -> Vec<(String, Value)> {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            let posted = self.posted.lock().unwrap().clone();
            if posted.len() >= n {
                return posted;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        self.posted.lock().unwrap().clone()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn max_tokens_set_in_settings_reaches_open_webui_and_default_takes_it_away() {
    let webui = Arc::new(FakeWebUi {
        settings: json!({"ui": {"params": {"temperature": 0.3, "max_tokens": 128}, "models": ["qwen3.5:9b"]}}),
        posted: Mutex::new(vec![]),
    });
    let svc = service_with("max-tokens-open-webui", Config { open_webui: Some(webui.clone()), ..Config::default() }).0;

    let (status, body) = call(&svc, "PATCH", "/settings", json!({"params": {"num_predict": 4096}})).await;
    assert_eq!(status, 200, "{body}");
    let posted = webui.wait_for(1);
    assert_eq!(posted, [(UPDATE.to_string(), json!({"ui": {"params": {"temperature": 0.3, "max_tokens": 4096}}}))], "only params, the other keys kept");

    // The same bound again, with another parameter: nothing to write.
    let (status, _) = call(&svc, "PATCH", "/settings", json!({"params": {"num_predict": 4096, "temperature": 0.5}})).await;
    assert_eq!(status, 200);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(webui.posted.lock().unwrap().len(), 1, "max_tokens did not change");

    // Back to «Default»: no bound of ours in Open WebUI either.
    let (status, _) = call(&svc, "PATCH", "/settings", json!({"params": {}})).await;
    assert_eq!(status, 200);
    let posted = webui.wait_for(2);
    assert_eq!(posted.len(), 2, "{posted:?}");
    assert_eq!(posted[1], (UPDATE.to_string(), json!({"ui": {"params": {"temperature": 0.3}}})));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn open_webui_down_does_not_refuse_the_setting() {
    struct Down;
    impl OpenWebUi for Down {
        fn get(&self, _path: &str) -> Result<Value, String> {
            Err("connection refused".into())
        }
    }
    let svc = service_with("max-tokens-open-webui-down", Config { open_webui: Some(Arc::new(Down)), ..Config::default() }).0;
    let (status, body) = call(&svc, "PATCH", "/settings", json!({"params": {"num_predict": 2048}})).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["params"]["num_predict"], json!(2048));
}
