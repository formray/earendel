//! Review, undo and redo of a chat's job (contract §4.8, 1.45.6; events 1.47.0): the routes, their bodies and
//! every refusal as the client shows it in words, answered by the host's [`JobJournal`] (a fake
//! here; the host's reader of the real journal is tested in the host crate).

mod common;

use common::*;
use earendel_chat::model::{Job, JobCommand, JobRedo, JobReview, JobUndo, RestoredFile, ReviewFile, ReviewJob, UndoStopped, UndoneJob};
use earendel_chat::{ChatService, Config, JobJournal, UndoRefused};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// A journal that answers one review and records each undo and redo it was asked for.
#[derive(Default)]
struct Fake {
    asked: Mutex<Vec<String>>,
    refuse: Mutex<Option<UndoRefused>>,
}

impl Fake {
    fn refused(&self) -> Option<UndoRefused> {
        self.refuse.lock().unwrap().clone()
    }
}

impl JobJournal for Fake {
    fn commands(&self, _job: &Job) -> Result<Vec<JobCommand>, String> {
        Ok(Vec::new())
    }

    fn output(&self, _job: &Job, _output_id: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }

    fn review(&self, job: &Job) -> Result<JobReview, UndoRefused> {
        self.asked.lock().unwrap().push(format!("review {} {}", job.id, job.project_dir));
        if let Some(refused) = self.refused() {
            return Err(refused);
        }
        Ok(JobReview {
            project_id: "demo".into(),
            job_id: Some(job.id.clone()),
            request: Some("make a page".into()),
            files: vec![ReviewFile { path: "index.html".into(), op: "added".into(), plus: Some(1), minus: Some(0), diff: Some("+<p>hi</p>\n".into()), ..ReviewFile::default() }],
            restorable: true,
            restorable_skipping: true,
            history: vec![ReviewJob { job_id: job.id.clone(), files: vec!["index.html".into()], ..ReviewJob::default() }],
            ..JobReview::default()
        })
    }

    fn undo(&self, job: &Job, through: Option<&str>, skip_changed: bool) -> Result<JobUndo, UndoRefused> {
        self.asked.lock().unwrap().push(format!("undo {} through={through:?} skip={skip_changed}", job.id));
        if let Some(refused) = self.refused() {
            return Err(refused);
        }
        Ok(match through {
            None => JobUndo { project_id: "demo".into(), job_id: job.id.clone(), restored: Some(vec![RestoredFile { path: "index.html".into(), op: "removed".into() }]), skipped: Some(Vec::new()), ..JobUndo::default() },
            Some(oldest) => JobUndo {
                project_id: "demo".into(),
                job_id: oldest.into(),
                undone: Some(vec![UndoneJob { job_id: job.id.clone(), restored: vec![RestoredFile { path: "index.html".into(), op: "removed".into() }], skipped: Vec::new() }]),
                stopped: Some(UndoStopped { job_id: oldest.into(), reason: "changed_outside_arc".into(), paths: vec!["app.js".into()] }),
                ..JobUndo::default()
            },
        })
    }

    fn redo(&self, job: &Job) -> Result<JobRedo, UndoRefused> {
        self.asked.lock().unwrap().push(format!("redo {}", job.id));
        if let Some(refused) = self.refused() {
            return Err(refused);
        }
        Ok(JobRedo { project_id: "demo".into(), job_id: job.id.clone(), redone: vec!["index.html".into()] })
    }
}

async fn job_in(svc: &ChatService, conv: &str, cmid: &str, dir: &str) -> String {
    let sent = send(svc, conv, cmid, &format!("[jobin {dir}]")).await;
    settled(svc, conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let (_, jobs) = call(svc, "GET", &format!("/jobs?conversation={conv}"), Value::Null).await;
    jobs["jobs"].as_array().unwrap().last().unwrap()["id"].as_str().unwrap().to_string()
}

fn code(body: &Value) -> &str {
    body["error"]["code"].as_str().unwrap_or("")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_jobs_review_undo_and_redo_go_to_the_hosts_journal() {
    let fake = Arc::new(Fake::default());
    let (svc, _) = service_with("jobundo", Config { job_journal: Some(fake.clone()), ..Config::default() });
    let conv = conversation(&svc).await;
    let job = job_in(&svc, &conv, "a", "/tmp/demo-undo").await;

    let (status, review) = call(&svc, "GET", &format!("/jobs/{job}/review"), Value::Null).await;
    assert_eq!(status, 200, "{review}");
    assert_eq!((review["project_id"].as_str(), review["job_id"].as_str(), review["restorable"].as_bool()), (Some("demo"), Some(job.as_str()), Some(true)));
    assert_eq!(review["files"][0], json!({"path": "index.html", "op": "added", "changed_outside": false, "plus": 1, "minus": 0, "diff": "+<p>hi</p>\n", "diff_truncated": false}));
    assert_eq!(review["history"][0]["job_id"], job.as_str());

    // One job: the files it changed go back.
    let (status, undone) = call(&svc, "POST", &format!("/jobs/{job}/undo"), json!({})).await;
    assert_eq!(status, 200, "{undone}");
    assert_eq!(undone, json!({"project_id": "demo", "job_id": job, "restored": [{"path": "index.html", "op": "removed"}], "skipped": []}));
    // Back to an earlier job, files changed outside Arc left as they are: the answer names the
    // oldest job undone (as /earendel/projects/review/restore does), the jobs undone and where it stopped.
    let (status, through) = call(&svc, "POST", &format!("/jobs/{job}/undo"), json!({"skip_changed": true, "through_job_id": "older"})).await;
    assert_eq!(status, 200, "{through}");
    assert_eq!((through["job_id"].as_str(), through["undone"][0]["job_id"].as_str()), (Some("older"), Some(job.as_str())));
    assert_eq!(through["stopped"], json!({"job_id": "older", "reason": "changed_outside_arc", "paths": ["app.js"]}));
    assert!(through.get("restored").is_none(), "{through}");
    let (status, redone) = call(&svc, "POST", &format!("/jobs/{job}/redo"), json!({})).await;
    assert_eq!(status, 200, "{redone}");
    assert_eq!(redone, json!({"project_id": "demo", "job_id": job, "redone": ["index.html"]}));
    assert_eq!(
        fake.asked.lock().unwrap().as_slice(),
        [format!("review {job} /tmp/demo-undo"), format!("undo {job} through=None skip=false"), format!("undo {job} through=Some(\"older\") skip=true"), format!("redo {job}")]
    );

    // Bodies: only the two options, each of its own type.
    for body in [json!({"skip_changed": "yes"}), json!({"through_job_id": 3}), json!({"through_job_id": ""}), json!({"other": 1}), json!([])] {
        let (status, refused) = call(&svc, "POST", &format!("/jobs/{job}/undo"), body.clone()).await;
        assert_eq!((status, code(&refused)), (400, "invalid"), "{body}");
    }
    let (status, refused) = call(&svc, "POST", &format!("/jobs/{job}/redo"), json!({"job_id": "x"})).await;
    assert_eq!((status, code(&refused)), (400, "invalid"));
    assert_eq!(fake.asked.lock().unwrap().len(), 4, "a refused body never reaches the journal");

    // An unknown job is not a missing route: the client tells them apart.
    for (method, route) in [("GET", "review"), ("POST", "undo"), ("POST", "redo")] {
        let (status, body) = call(&svc, method, &format!("/jobs/nope/{route}"), json!({})).await;
        assert_eq!((status, code(&body)), (404, "job_not_found"), "{method} {route}");
    }
    let (status, _) = call(&svc, "POST", &format!("/jobs/{job}/review"), json!({})).await;
    assert_eq!(status, 405);
    let (status, _) = call(&svc, "GET", &format!("/jobs/{job}/undo"), Value::Null).await;
    assert_eq!(status, 405);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_refusal_keeps_the_journals_reason_and_files() {
    let fake = Arc::new(Fake::default());
    let (svc, _) = service_with("jobundo-refused", Config { job_journal: Some(fake.clone()), ..Config::default() });
    let conv = conversation(&svc).await;
    let job = job_in(&svc, &conv, "a", "/tmp/demo-undo-refused").await;
    for reason in ["not_last_job", "changed_outside_arc", "job_interrupted_during_write", "snapshot_missing", "nothing_to_redo", "newer_job", "workspace_refused", "journal_unreadable"] {
        *fake.refuse.lock().unwrap() = Some(UndoRefused::journal(reason, vec!["app.js".into()]));
        for (method, route) in [("GET", "review"), ("POST", "undo"), ("POST", "redo")] {
            let (status, body) = call(&svc, method, &format!("/jobs/{job}/{route}"), json!({})).await;
            assert_eq!((status, code(&body)), (409, reason), "{route}: {body}");
            assert_eq!(body["paths"], json!(["app.js"]), "{route}: {body}");
            assert!(body["error"]["message"].as_str().is_some_and(|m| !m.is_empty()));
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_is_undone_while_arc_works_in_the_project() {
    let fake = Arc::new(Fake::default());
    let (svc, release) = service_with("jobundo-busy", Config { job_journal: Some(fake.clone()), ..Config::default() });
    let conv = conversation(&svc).await;
    let job = job_in(&svc, &conv, "a", "/tmp/demo-undo-busy").await;
    // Another conversation's job in the same folder, still running.
    let other = conversation(&svc).await;
    let sent = send(&svc, &other, "b", "[jobin /tmp/demo-undo-busy] [hold]").await;
    let mut running = false;
    for _ in 0..200 {
        let (_, jobs) = call(&svc, "GET", &format!("/jobs?conversation={other}"), Value::Null).await;
        if jobs["jobs"].as_array().is_some_and(|j| j.iter().any(|j| j["status"] == "running")) {
            running = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(running, "the other job never showed as running");
    for route in ["undo", "redo"] {
        let (status, body) = call(&svc, "POST", &format!("/jobs/{job}/{route}"), json!({})).await;
        assert_eq!((status, code(&body)), (423, "project_busy"), "{route}: {body}");
    }
    // Reading the review is still allowed.
    let (status, _) = call(&svc, "GET", &format!("/jobs/{job}/review"), Value::Null).await;
    assert_eq!(status, 200);
    release.notify_one();
    settled(&svc, &other, sent["assistant"]["id"].as_str().unwrap()).await;
    let (status, _) = call(&svc, "POST", &format!("/jobs/{job}/undo"), json!({})).await;
    assert_eq!(status, 200);
    assert_eq!(fake.asked.lock().unwrap().iter().filter(|a| a.starts_with("undo") || a.starts_with("redo")).count(), 1, "nothing reached the journal while busy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_journal_reader_the_routes_say_so() {
    let (svc, _) = service("jobundo-off");
    let conv = conversation(&svc).await;
    let job = job_in(&svc, &conv, "a", "/tmp/demo-undo-off").await;
    for (method, route) in [("GET", "review"), ("POST", "undo"), ("POST", "redo")] {
        let (status, body) = call(&svc, method, &format!("/jobs/{job}/{route}"), json!({})).await;
        assert_eq!((status, code(&body)), (503, "unavailable"), "{route}");
    }
}

/// The undo and redo events of `stream` (`""`: the app stream), as `{conversation_id, type, data}`.
fn undo_events(svc: &ChatService, stream: &str) -> Vec<Value> {
    undo_events_in(svc.store(), stream)
}

/// The same, read in `store` (a temporary chat's events are in the memory store, `stores()[1]`).
fn undo_events_in(store: &earendel_chat::store::Store, stream: &str) -> Vec<Value> {
    store
        .events_after(stream, 0, 10_000)
        .unwrap()
        .iter()
        .map(|e| serde_json::to_value(e).unwrap())
        .filter(|e| e["type"] == "job.undone" || e["type"] == "job.redone")
        .map(|e| json!({"conversation_id": e["conversation_id"], "type": e["type"], "data": e["data"]}))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_undo_or_redo_is_told_on_the_conversation_and_the_app_stream() {
    let (svc, _) = service("jobundo-events");
    let conv = conversation(&svc).await;
    svc.jobs_undone(&conv, "chat/demo", vec!["job-b".into(), "job-a".into()]).unwrap();
    svc.jobs_undone(&conv, "chat/demo", Vec::new()).unwrap();
    svc.job_redone(&conv, "chat/demo", "job-a").unwrap();
    let expected = vec![
        json!({"conversation_id": conv, "type": "job.undone", "data": {"project_id": "chat/demo", "job_ids": ["job-b", "job-a"]}}),
        json!({"conversation_id": conv, "type": "job.redone", "data": {"project_id": "chat/demo", "job_id": "job-a"}}),
    ];
    assert_eq!(undo_events(&svc, &conv), expected, "the conversation's stream; nothing for no job");
    assert_eq!(undo_events(&svc, ""), expected, "the app stream");
}

/// A temporary chat is never saved (1.39.0): its undo and redo events go on its own stream, in
/// memory, as its jobs' other events do; nothing of it reaches `chat.db` or the app stream.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_chats_undo_is_told_on_its_own_stream_only() {
    let (svc, _) = service("jobundo-events-temporary");
    let (status, conv) = call(&svc, "POST", "/conversations", json!({"temporary": true})).await;
    assert_eq!(status, 201);
    let conv = conv["id"].as_str().unwrap().to_string();
    svc.jobs_undone(&conv, "chat/demo", vec!["job-a".into()]).unwrap();
    svc.job_redone(&conv, "chat/demo", "job-a").unwrap();
    let expected = vec![
        json!({"conversation_id": conv, "type": "job.undone", "data": {"project_id": "chat/demo", "job_ids": ["job-a"]}}),
        json!({"conversation_id": conv, "type": "job.redone", "data": {"project_id": "chat/demo", "job_id": "job-a"}}),
    ];
    assert_eq!(undo_events_in(svc.stores()[1], &conv), expected, "the temporary chat's own stream");
    assert_eq!(undo_events(&svc, &conv), Vec::<Value>::new(), "nothing in chat.db");
    assert_eq!(undo_events(&svc, ""), Vec::<Value>::new(), "nothing on the app stream");
}
