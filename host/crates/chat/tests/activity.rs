//! What Arc's activity page reads at load (contract 1.10.0): the person's request on each job, and
//! the answers under way, with the app stream's seq to follow from (6d's G6; before this a page opened
//! during an answer did not show it until its next event).

mod common;

use common::*;
use serde_json::Value;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_carries_the_request_that_started_it() {
    let (svc, _) = service("job-request");
    let dir = temp_dir("job-request-folder");
    let conv = conversation(&svc).await;
    let asked = format!("[jobin {}] make a page with a blue title", dir.display());
    let turn = send(&svc, &conv, "a", &asked).await;
    settled(&svc, &conv, turn["assistant"]["id"].as_str().unwrap()).await;

    let (_, list) = call(&svc, "GET", "/jobs", Value::Null).await;
    let job = list["jobs"][0].clone();
    assert_eq!(job["request"], asked.as_str(), "{job}");
    let (_, one) = call(&svc, "GET", &format!("/jobs/{}", job["id"].as_str().unwrap()), Value::Null).await;
    assert_eq!(one["request"], asked.as_str());
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    assert_eq!(snap["jobs"][0]["request"], asked.as_str());

    // A long request is cut, never sent whole with every job of the list.
    let long = format!("[jobin {}] {}", dir.display(), "a".repeat(800));
    let turn = send(&svc, &conv, "b", &long).await;
    settled(&svc, &conv, turn["assistant"]["id"].as_str().unwrap()).await;
    let (_, list) = call(&svc, "GET", "/jobs", Value::Null).await;
    let cut = list["jobs"][1]["request"].as_str().unwrap().to_string();
    assert_eq!(cut.chars().count(), 501, "500 characters and the ellipsis");
    assert!(cut.ends_with('…') && long.starts_with(cut.trim_end_matches('…')));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_answers_under_way_are_listed_with_the_app_streams_seq() {
    let (svc, release) = service("turns");
    let (status, idle) = call(&svc, "GET", "/turns", Value::Null).await;
    assert_eq!(status, 200, "{idle}");
    assert_eq!(idle["turns"], serde_json::json!([]));

    let conv = conversation(&svc).await;
    let turn = send(&svc, &conv, "a", "[wait] hold on").await;
    let answer = turn["assistant"]["id"].as_str().unwrap().to_string();
    let mut listed = Value::Null;
    for _ in 0..200 {
        let (_, now) = call(&svc, "GET", "/turns", Value::Null).await;
        if now["turns"][0]["status"] == "running" {
            listed = now;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let first = &listed["turns"][0];
    assert_eq!((first["conversation_id"].as_str(), first["message_id"].as_str()), (Some(conv.as_str()), Some(answer.as_str())), "{listed}");
    assert!(first["created_at"].as_i64().unwrap() > 0, "{listed}");

    // The page follows the app stream from that seq: the next event is this answer's end.
    let seq = listed["seq"].as_i64().unwrap();
    let mut app = Stream::open(&svc, &format!("/stream?after={seq}")).await;
    release.notify_one();
    let frames = app.until(finished(&answer)).await;
    assert_eq!(frames.iter().filter_map(|f| f.0).min(), Some(seq + 1), "no event lost between the list and the stream");
    let (_, after) = call(&svc, "GET", "/turns", Value::Null).await;
    assert_eq!(after["turns"], serde_json::json!([]));
}
