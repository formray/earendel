//! A scripted runner and helpers: the turn rules are tested without a model. The runner reads the
//! question's text: `[wait]` holds until released or stopped (and then takes 300 ms to end), `[job]` runs a project job that takes
//! corrections, `[ask]` asks a question, `[tool]` makes a tool call; otherwise it answers with
//! a thought and the question repeated.
#![allow(dead_code)]

use earendel_chat::model::*;
use earendel_chat::service::{Ask, Config, Runner, TurnEnd, TurnFuture, TurnInput, TurnSink};
use earendel_chat::{api, Body, ChatService, Request};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, Notify};

pub struct Scripted {
    pub release: Arc<Notify>,
}

impl Runner for Scripted {
    fn run(&self, input: TurnInput, sink: TurnSink) -> TurnFuture {
        let release = self.release.clone();
        Box::pin(async move {
            let question = input.history.last().map(|m| m.text()).unwrap_or_default();
            if question.contains("[tools]") {
                // The tools the turn was given (`tools.ids`), as it received them.
                sink.text(&format!("tools: {}", serde_json::to_string(&input.options.tool_ids).unwrap())).unwrap();
                return TurnEnd::complete();
            }
            if !input.answer_so_far.is_empty() {
                // `POST /messages/{id}/continue`: the answer goes on from where it is.
                sink.text(" and more.").unwrap();
                return TurnEnd::complete();
            }
            if question.contains("[prompt]") {
                // The person's settings as the turn read them.
                sink.text(&format!("prompt: {}", input.settings.system_prompt.clone().unwrap_or_default())).unwrap();
                return TurnEnd::complete();
            }
            if question.contains("[file]") {
                sink.file("note.txt", "text/plain", b"made by Arc", AttachmentSource::Arc, None).unwrap();
            }
            if question.contains("[wait]") {
                sink.text("waiting").unwrap();
                tokio::select! {
                    _ = release.notified() => {}
                    _ = sink.wait_stop() => {
                        // A model takes a moment to cancel: the turn is still ending meanwhile.
                        tokio::time::sleep(Duration::from_millis(300)).await;
                        return TurnEnd::complete();
                    }
                }
                sink.text(" released").unwrap();
                return TurnEnd::complete();
            }
            if question.contains("[last-job]") {
                // What a runner reads to keep working in the conversation's project folder.
                let last = sink.last_job().unwrap();
                sink.text(&last.map(|j| j.project_dir).unwrap_or_else(|| "none".into())).unwrap();
                return TurnEnd::complete();
            }
            if let Some(id) = question.split("[project ").nth(1).and_then(|rest| rest.split(']').next()) {
                // The project a job made becomes the conversation's own (the host's runner).
                sink.set_project(id).unwrap();
                return TurnEnd::complete();
            }
            if let Some(dir) = question.split("[jobin ").nth(1).and_then(|rest| rest.split(']').next()) {
                // A job in a real folder: delivered at once, or running until released with `[hold]`.
                let (job, _corrections) = sink.start_job("demo", dir).unwrap();
                if question.contains("[hold]") {
                    tokio::select! {
                        _ = release.notified() => {}
                        _ = sink.wait_stop() => {}
                    }
                }
                job.finish(JobStatus::Delivered, None, None).unwrap();
                return TurnEnd::complete();
            }
            if question.contains("[longjob]") {
                // 40 model turns, each its reasoning then a command (B13): more rows than a job keeps.
                let (job, _corrections) = sink.start_job("demo", "/tmp/demo").unwrap();
                for turn in 0..40 {
                    let (thinking, command) = (2 * turn + 1, 2 * turn + 2);
                    let step = |seq, kind, title: String| JobStep { seq, at: seq, kind, title, detail: None, status: ToolStatus::Ok, exit_code: None };
                    job.step(step(thinking, JobStepKind::Thinking, format!("turn {turn}"))).unwrap();
                    job.step(step(command, JobStepKind::Command, format!("command {turn}"))).unwrap();
                }
                job.finish(JobStatus::Delivered, None, None).unwrap();
                return TurnEnd::complete();
            }
            if question.contains("[manyfiles]") {
                // 15 added files of 3 lines and one modified (+2 −1): more files than the 12 diffs a job keeps;
                // the counts come from the whole change at the end, as the journal's review gives them.
                let (job, _corrections) = sink.start_job("demo", "/tmp/demo").unwrap();
                for i in 0..15 {
                    job.file_changed(FileChange { path: format!("f{i:02}.txt"), change: ChangeKind::Added, diff: Some("+a\n+b\n+c\n".into()), diff_truncated: false, plus: None, minus: None }).unwrap();
                }
                job.file_changed(FileChange { path: "main.js".into(), change: ChangeKind::Modified, diff: None, diff_truncated: false, plus: None, minus: None }).unwrap();
                let mut counts: Vec<(String, Option<u64>, Option<u64>)> = (0..15).map(|i| (format!("f{i:02}.txt"), Some(3), Some(0))).collect();
                counts.push(("main.js".into(), Some(2), Some(1)));
                counts.push(("not-in-the-job.txt".into(), Some(9), Some(9)));
                job.line_counts(&counts).unwrap();
                job.finish(JobStatus::Delivered, None, None).unwrap();
                return TurnEnd::complete();
            }
            if question.contains("[jobend]") {
                let (job, _corrections) = sink.start_job("demo", "/tmp/demo").unwrap();
                job.finish(
                    JobStatus::Delivered,
                    Some(Delivery {
                        summary: "done".into(),
                        ..Delivery::default()
                    }),
                    None,
                )
                .unwrap();
                tokio::select! {
                    _ = release.notified() => {}
                    _ = sink.wait_stop() => {}
                }
                return TurnEnd::complete();
            }
            if question.contains("[updates]") {
                let (job, mut corrections) = sink.start_job("demo", "/tmp/demo").unwrap();
                job.update("Parsed the input.", 0).unwrap();
                corrections.recv().await.unwrap();
                corrections.recv().await.unwrap();
                job.update("Building.", 1).unwrap();
                job.update("Running the checks.", 2).unwrap();
                for seq in 1..=64 {
                    job.step(JobStep { seq, at: seq, kind: JobStepKind::Note, title: "progress".into(),
                        detail: None, status: ToolStatus::Ok, exit_code: None }).unwrap();
                }
                job.finish(JobStatus::Delivered, Some(Delivery::default()), None).unwrap();
                assert!(job.update("Too late.", 2).is_err());
                sink.text("Ready.").unwrap();
                return TurnEnd::complete();
            }
            if question.contains("[job]") {
                let (job, mut corrections) = sink.start_job("demo", "/tmp/demo").unwrap();
                job.progress(JobProgress {
                    phase: "generation".into(),
                    round: Some(1),
                    ..JobProgress::default()
                })
                .unwrap();
                if question.contains("[prepare]") {
                    for phase in ["preparing_file", "preparing_file", "preparing_edit", "generation"] {
                        job.progress(JobProgress {
                            phase: phase.into(),
                            round: Some(1),
                            ..JobProgress::default()
                        }).unwrap();
                    }
                }
                job.step(JobStep {
                    seq: 1,
                    at: 1,
                    kind: JobStepKind::Command,
                    title: "npm test".into(),
                    detail: None,
                    status: ToolStatus::Running,
                    exit_code: None,
                })
                .unwrap();
                job.file_changed(FileChange {
                    path: "index.html".into(),
                    change: ChangeKind::Added,
                    diff: Some("+<p>hi</p>".into()),
                    diff_truncated: false,
                    plus: None,
                    minus: None,
                })
                .unwrap();
                let mut stop = sink.stop_receiver();
                tokio::select! {
                    Some(words) = corrections.recv() => {
                        job.step(JobStep { seq: 1, at: 2, kind: JobStepKind::Command, title: "npm test".into(), detail: None, status: ToolStatus::Ok, exit_code: Some(0) }).unwrap();
                        let delivery = Delivery { summary: format!("Done; noted: {words}"), commands: vec![DeliveredCommand { command: "npm test".into(), exit_code: Some(0), output_tail: Some("1 passed".into()) }], ..Delivery::default() };
                        job.finish(JobStatus::Delivered, Some(delivery), None).unwrap();
                        sink.text("The page is ready.").unwrap();
                    }
                    _ = stop.wait_for(|v| *v) => {
                        job.finish(JobStatus::Stopped, None, None).unwrap();
                    }
                }
                return TurnEnd::complete();
            }
            if question.contains("[ask]") {
                let answer = sink
                    .ask(Ask {
                        kind: Some(ApprovalKind::Question),
                        question: Some("Which colour?".into()),
                        options: Some(vec!["red".into(), "blue".into()]),
                        ..Ask::default()
                    })
                    .await
                    .unwrap();
                let said = match answer.and_then(|a| a.choice) {
                    Some(Some(i)) => format!("You chose option {i}."),
                    _ => "I decided myself.".to_string(),
                };
                sink.text(&said).unwrap();
                return TurnEnd::complete();
            }
            if question.contains("[tool]") {
                let i = sink
                    .tool_start("call-1", "run_command", json!({"command": "ls"}))
                    .unwrap();
                sink.tool_finish(i, true, Some("a.txt\n".into())).unwrap();
            }
            sink.thinking("Thinking about it.").unwrap();
            sink.thinking_done(5).unwrap();
            for piece in ["You said: ", &question] {
                sink.text(piece).unwrap();
            }
            TurnEnd::complete()
        })
    }
}

static N: AtomicUsize = AtomicUsize::new(0);

pub fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "chat-{name}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn service(name: &str) -> (ChatService, Arc<Notify>) {
    service_with(name, Config::default())
}

pub fn service_with(name: &str, config: Config) -> (ChatService, Arc<Notify>) {
    let release = Arc::new(Notify::new());
    let svc = ChatService::open(
        &temp_dir(name),
        config,
        Arc::new(Scripted {
            release: release.clone(),
        }),
    )
    .unwrap();
    (svc, release)
}

pub async fn call(svc: &ChatService, method: &str, path: &str, body: Value) -> (u16, Value) {
    let raw = if body.is_null() {
        vec![]
    } else {
        serde_json::to_vec(&body).unwrap()
    };
    call_raw(svc, method, path, raw, vec![]).await
}

pub async fn call_raw(
    svc: &ChatService,
    method: &str,
    path: &str,
    body: Vec<u8>,
    mut headers: Vec<(String, String)>,
) -> (u16, Value) {
    headers.push(("Authorization".into(), format!("Bearer {}", svc.token())));
    let reply = svc
        .handle(Request {
            method: method.into(),
            target: format!("{}{path}", api::BASE),
            headers,
            body,
        })
        .await;
    match reply.body {
        Body::Bytes(b) => (
            reply.status,
            serde_json::from_slice(&b).unwrap_or(Value::Null),
        ),
        Body::Stream(_) => (reply.status, Value::Null),
    }
}

/// An open stream: frames as (id, event, data).
pub struct Stream(pub mpsc::Receiver<Vec<u8>>, String);

pub type Frame = (Option<i64>, String, Value);

impl Stream {
    pub async fn open(svc: &ChatService, path: &str) -> Stream {
        let reply = svc
            .handle(Request {
                method: "GET".into(),
                target: format!("{}{path}", api::BASE),
                headers: vec![("Authorization".into(), format!("Bearer {}", svc.token()))],
                body: vec![],
            })
            .await;
        assert_eq!(reply.status, 200);
        match reply.body {
            Body::Stream(rx) => Stream(rx, String::new()),
            Body::Bytes(_) => panic!("not a stream"),
        }
    }

    /// The next frame (keep-alive comments skipped).
    pub async fn next(&mut self) -> Option<Frame> {
        loop {
            if let Some(i) = self.1.find("\n\n") {
                let block: String = self.1[..i].to_string();
                self.1 = self.1[i + 2..].to_string();
                if block.starts_with(':') {
                    continue;
                }
                let mut id = None;
                let mut event = String::new();
                let mut data = Value::Null;
                for line in block.lines() {
                    if let Some(v) = line.strip_prefix("id: ") {
                        id = v.parse().ok();
                    } else if let Some(v) = line.strip_prefix("event: ") {
                        event = v.to_string();
                    } else if let Some(v) = line.strip_prefix("data: ") {
                        data = serde_json::from_str(v).unwrap();
                    }
                }
                return Some((id, event, data));
            }
            let chunk = tokio::time::timeout(Duration::from_secs(10), self.0.recv())
                .await
                .ok()??;
            self.1.push_str(&String::from_utf8(chunk).unwrap());
        }
    }

    /// Frames up to and including the first one `stop` accepts.
    pub async fn until(&mut self, stop: impl Fn(&Frame) -> bool) -> Vec<Frame> {
        let mut out = Vec::new();
        while let Some(f) = self.next().await {
            let done = stop(&f);
            out.push(f);
            if done {
                return out;
            }
        }
        panic!(
            "the stream ended before the expected event; got {:?}",
            out.iter().map(|f| f.1.clone()).collect::<Vec<_>>()
        );
    }
}

pub fn finished(id: &str) -> impl Fn(&Frame) -> bool + '_ {
    move |f: &Frame| f.1 == "turn.finished" && f.2["data"]["message_id"] == id
}

pub async fn conversation(svc: &ChatService) -> String {
    let (status, c) = call(svc, "POST", "/conversations", json!({})).await;
    assert_eq!(status, 201);
    c["id"].as_str().unwrap().to_string()
}

pub async fn send(svc: &ChatService, conv: &str, cmid: &str, text: &str) -> Value {
    let (status, v) = call(
        svc,
        "POST",
        &format!("/conversations/{conv}/messages"),
        json!({"client_message_id": cmid, "text": text}),
    )
    .await;
    assert_eq!(status, 202, "{v}");
    v
}

/// Waits until the message reaches a final status; returns it.
pub async fn settled(svc: &ChatService, conv: &str, id: &str) -> Value {
    for _ in 0..500 {
        let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
        let m = snap["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id)
            .cloned()
            .unwrap();
        if !["running", "queued"].contains(&m["status"].as_str().unwrap()) {
            return m;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("message {id} did not finish");
}
