//! Real chat database and event streams, with a controllable job runner.
mod common;
use common::*;
use earendel_chat::{ChatService, Config};
use serde_json::{json, Value};
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restart_permission_belongs_to_one_live_job_and_survives_only_a_crash() {
    let dir = temp_dir("restart-job");
    let open = || {
        ChatService::open(
            &dir,
            Config::default(),
            Arc::new(Scripted {
                release: Arc::new(tokio::sync::Notify::new()),
            }),
        )
        .unwrap()
    };
    let service = open();
    let mut ids = Vec::new();
    for action in ["resume", "disarm", "manual", "stop", "correction", "moved"] {
        let (code, conv) = call(
            &service,
            "POST",
            "/conversations",
            json!({"project":"demo"}),
        )
        .await;
        assert_eq!(code, 201, "{conv}");
        let chat = conv["id"].as_str().unwrap().to_string();
        let path = format!("/conversations/{chat}");
        let mut events = Stream::open(&service, &format!("{path}/stream")).await;
        events.next().await.unwrap();
        let (code, sent) = call(
            &service,
            "POST",
            &format!("{path}/messages"),
            json!({"model":"qwen3.6:35b-coding","text":"[job] hold","client_message_id":"start"}),
        )
        .await;
        assert_eq!(code, 202, "{sent}");
        events.until(|f| f.1 == "job.file_changed").await;
        let (_, snap) = call(&service, "GET", &path, Value::Null).await;
        let id = snap["jobs"][0]["id"].as_str().unwrap();
        let url = format!("/jobs/{id}/restart");
        assert_eq!(
            call(&service, "GET", &url, Value::Null).await,
            (200, json!({"enabled":false}))
        );
        if action != "manual" {
            assert_eq!(
                call(&service, "POST", &url, json!({"enabled":true})).await,
                (200, json!({"enabled":true}))
            );
        }
        match action {
            "disarm" => assert_eq!(
                call(&service, "POST", &url, json!({"enabled":false}))
                    .await
                    .0,
                200
            ),
            "stop" => {
                call(&service, "POST", &format!("{path}/stop"), json!({})).await;
            }
            "correction" => {
                send(&service, &chat, "change", "change course").await;
            }
            _ => {}
        }
        ids.push((id.to_string(), chat, sent["assistant"]["id"].clone()));
    }
    // Optional real-time soak. A still-open job must retain the exact grant on disk
    // even after hours of waiting. Normal CI exercises the same restart without delay.
    let minutes = std::env::var("EARENDEL_RESTART_SOAK_MINUTES")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or_default();
    for minute in 0..minutes {
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        let (id, _, _) = &ids[0];
        let (code, job) = call(&service, "GET", &format!("/jobs/{id}"), Value::Null).await;
        assert_eq!((code, job["status"].as_str()), (200, Some("running")));
        assert_eq!(
            call(&service, "GET", &format!("/jobs/{id}/restart"), Value::Null).await,
            (200, json!({"enabled":true}))
        );
        eprintln!("{} min, active job with valid permission", minute + 1);
    }
    let reopened = open();
    let moved = ids.last().unwrap();
    let (status, body) = call(
        &reopened,
        "PATCH",
        &format!("/conversations/{}", moved.1),
        json!({"project":"other"}),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let work = reopened.restart_candidates().unwrap();
    assert_eq!(
        work,
        vec![(ids[0].0.clone(), "qwen3.6:35b-coding".to_string())]
    );
    assert!(reopened.restart_once(&ids[0].0, "wrong", "en").is_err());
    let sent = reopened.restart_once(&ids[0].0, &work[0].1, "en").unwrap();
    assert_eq!(sent["user"]["parent_id"], ids[0].2);
    assert_eq!(sent["user"]["conversation_id"], ids[0].1);
    assert!(reopened.restart_candidates().unwrap().is_empty());
    assert!(reopened.restart_once(&ids[0].0, &work[0].1, "en").is_err());
    assert!(open().restart_candidates().unwrap().is_empty());
}
