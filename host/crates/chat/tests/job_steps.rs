//! The rows a job keeps (60): a model turn's reasoning (B13, 1.56.0) never pushes out a step that ran.

mod common;

use common::*;
use serde_json::Value;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_jobs_reasoning_goes_before_its_steps() {
    let (svc, _release) = service("job-steps");
    let conv = conversation(&svc).await;
    let sent = send(&svc, &conv, "c1", "[longjob]").await;
    settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let (_, jobs) = call(&svc, "GET", &format!("/jobs?conversation={conv}"), Value::Null).await;
    let steps = jobs["jobs"][0]["steps"].as_array().unwrap().clone();
    let kind = |k: &str| steps.iter().filter(|s| s["kind"] == k).count();
    assert_eq!(steps.len(), 60);
    // All 40 commands stay, as before reasoning rows existed; the newest 20 turns keep their reasoning.
    assert_eq!(kind("command"), 40);
    assert_eq!(kind("thinking"), 20);
    let first_thinking = steps.iter().find(|s| s["kind"] == "thinking").unwrap();
    assert_eq!(first_thinking["title"], "turn 20");
}

/// «Changed N files +X −Y» is the whole change (0.5's «N files · +X −Y»), not the 12 diffs kept for display
/// (rc.17 walk, 2026-12-09: 41 files showed +12 where the files held 45 lines).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_jobs_line_counts_are_the_whole_change() {
    let (svc, _release) = service("job-counts");
    let conv = conversation(&svc).await;
    let sent = send(&svc, &conv, "c1", "[manyfiles]").await;
    settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let (_, jobs) = call(&svc, "GET", &format!("/jobs?conversation={conv}"), Value::Null).await;
    let changes = jobs["jobs"][0]["changes"].as_array().unwrap().clone();
    assert_eq!(changes.len(), 16);
    assert_eq!(changes.iter().filter(|c| c["diff"].is_string()).count(), 12, "the display keeps 12 diffs");
    let sum = |k: &str| changes.iter().map(|c| c[k].as_u64().expect(k)).sum::<u64>();
    assert_eq!((sum("plus"), sum("minus")), (47, 1));
    // The diffs it kept are untouched.
    assert_eq!(changes[0]["diff"], "+a\n+b\n+c\n");
}

/// A skill learned from a job after its turn ended (2026-12-10): one quiet line at the end of the
/// latest ended answer of that job's conversation, saved and announced as any part.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_line_after_the_fact_lands_on_the_latest_ended_answer() {
    use earendel_chat::model::NoticeLevel;
    let (svc, _release) = service("job-notice");
    let conv = conversation(&svc).await;
    let sent = send(&svc, &conv, "c1", "[longjob]").await;
    settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let next = send(&svc, &conv, "c2", "perfetto, grazie").await;
    let latest = next["assistant"]["id"].as_str().unwrap().to_string();
    settled(&svc, &conv, &latest).await;
    let (_, jobs) = call(&svc, "GET", &format!("/jobs?conversation={conv}"), Value::Null).await;
    let job = jobs["jobs"][0]["id"].as_str().unwrap().to_string();
    let at = svc.notice_after_job(&job, NoticeLevel::Info, "Ho imparato una skill: strict-format-reports").unwrap();
    assert_eq!(at.as_deref(), Some(latest.as_str()));
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    let answer = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == latest.as_str()).unwrap().clone();
    let last = answer["parts"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last, serde_json::json!({"type": "notice", "level": "info", "text": "Ho imparato una skill: strict-format-reports"}));
    assert_eq!(svc.notice_after_job("no-such-job", NoticeLevel::Info, "x").unwrap(), None);
}
