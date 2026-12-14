//! Arc's commands in a job (contract §4.5): each command and its saved output on request, from the
//! host's reader of the job's journal; and the jobs of one project.

mod common;

use common::*;
use earendel_chat::model::{Job, JobCommand};
use earendel_chat::{ChatService, Config, JobJournal};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// A journal reader that knows one command with output `j1.1` and remembers which jobs it was asked about.
struct Fake(Mutex<Vec<String>>);

impl JobJournal for Fake {
    fn commands(&self, job: &Job) -> Result<Vec<JobCommand>, String> {
        self.0.lock().unwrap().push(job.project_dir.clone());
        Ok(vec![
            JobCommand { call_id: "1.1".into(), command: "npm test".into(), exit_code: Some(1), output_id: Some("j1.1".into()), ..JobCommand::default() },
            JobCommand { call_id: "2.1".into(), command: "python3 main.py".into(), running: true, ..JobCommand::default() },
        ])
    }

    fn output(&self, _job: &Job, output_id: &str) -> Result<Option<Vec<u8>>, String> {
        Ok((output_id == "j1.1").then(|| format!("$ npm test\n{}[exit 1]\n", "x".repeat(20_000)).into_bytes()))
    }
}

async fn job_in(svc: &ChatService, conv: &str, cmid: &str, dir: &str) -> String {
    let sent = send(svc, conv, cmid, &format!("[jobin {dir}]")).await;
    settled(svc, conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let (_, jobs) = call(svc, "GET", &format!("/jobs?conversation={conv}"), Value::Null).await;
    jobs["jobs"].as_array().unwrap().last().unwrap()["id"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_jobs_commands_and_output_are_read_on_request() {
    let asked = Arc::new(Fake(Mutex::new(Vec::new())));
    let (svc, _) = service_with("jobcmds", Config { job_journal: Some(asked.clone()), ..Config::default() });
    let conv = conversation(&svc).await;
    let job = job_in(&svc, &conv, "a", "/tmp/demo-commands").await;

    let (status, list) = call(&svc, "GET", &format!("/jobs/{job}/commands"), Value::Null).await;
    assert_eq!(status, 200, "{list}");
    assert_eq!(list["job_id"], job.as_str());
    assert_eq!(list["commands"][0], json!({"call_id": "1.1", "command": "npm test", "exit_code": 1, "timed_out": false, "cancelled": false, "running": false, "output_id": "j1.1"}));
    assert_eq!((list["commands"][1]["running"].as_bool(), list["commands"][1].get("output_id")), (Some(true), None));
    assert_eq!(asked.0.lock().unwrap().as_slice(), ["/tmp/demo-commands"]);

    let (status, out) = call(&svc, "GET", &format!("/jobs/{job}/commands/j1.1/output"), Value::Null).await;
    assert_eq!(status, 200, "{out}");
    let text = out["text"].as_str().unwrap();
    assert_eq!((text.len(), out["truncated"].as_bool(), out["size"].as_i64()), (16 * 1024, Some(true), Some(20_020)));
    assert!(text.ends_with("x[exit 1]\n"));
    let (_, short) = call(&svc, "GET", &format!("/jobs/{job}/commands/j1.1/output?tail=9"), Value::Null).await;
    assert_eq!(short["text"], "[exit 1]\n");
    let (status, _) = call(&svc, "GET", &format!("/jobs/{job}/commands/j1.1/output?tail=0"), Value::Null).await;
    assert_eq!(status, 400);
    let (status, _) = call(&svc, "GET", &format!("/jobs/{job}/commands/j9.9/output"), Value::Null).await;
    assert_eq!(status, 404);
    let (status, _) = call(&svc, "GET", "/jobs/nope/commands", Value::Null).await;
    assert_eq!(status, 404);
    let (status, _) = call(&svc, "POST", &format!("/jobs/{job}/commands"), Value::Null).await;
    assert_eq!(status, 405);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_journal_reader_the_route_says_so() {
    let (svc, _) = service("jobcmds-off");
    let conv = conversation(&svc).await;
    let job = job_in(&svc, &conv, "a", "/tmp/demo-commands").await;
    let (status, body) = call(&svc, "GET", &format!("/jobs/{job}/commands"), Value::Null).await;
    assert_eq!((status, body["error"]["code"].as_str()), (503, Some("unavailable")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_jobs_of_one_project_are_listed_apart() {
    let (svc, _) = service("jobs-project");
    let conv = conversation(&svc).await;
    job_in(&svc, &conv, "a", "/tmp/demo-one").await;
    // The scripted job names every project «demo»: another name lists none.
    let (_, demo) = call(&svc, "GET", "/jobs?project=demo", Value::Null).await;
    assert_eq!(demo["jobs"].as_array().unwrap().len(), 1);
    let (_, other) = call(&svc, "GET", "/jobs?project=other", Value::Null).await;
    assert_eq!(other["jobs"].as_array().unwrap().len(), 0);
}
