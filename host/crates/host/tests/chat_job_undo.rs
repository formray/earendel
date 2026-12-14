//! Review, undo and redo of the chat's jobs (contract §4.8) on real journals: two jobs of the chat
//! run by the real job runner (a scripted engine, no model) in one of the chat's projects,
//! `<projects>/chat/demo`, then the chat's routes review them, undo both back to the first and redo
//! the first, through the `/earendel/projects` controller; each undo and redo, the chat's or another
//! client's on that controller, is a `job.undone` or `job.redone` event of the conversation and the
//! app stream (1.47.0). Its own process: the controller is made once per process from
//! `EARENDEL_PROJECTS_DIR`.

use earendel_chat::model::Job;
use earendel_chat::{Body, Request};
use earendel_job::job_runner::{run, Out, Outcome, Spec};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;

/// An engine that answers each `/api/chat` with the next scripted message (then «done»).
fn scripted_engine(replies: Vec<Value>) -> u16 {
    use std::io::{BufRead, BufReader, Read};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut replies = replies.into_iter();
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut len) = (String::new(), 0);
            let _ = reader.read_line(&mut first);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; len];
            let _ = reader.read_exact(&mut body);
            let whole = if first.starts_with("POST /api/chat") {
                let message = replies.next().unwrap_or(json!({"role": "assistant", "content": "done"}));
                let streamed = serde_json::from_slice::<Value>(&body).map(|r| r["stream"] != false).unwrap_or(true);
                if streamed {
                    format!("{}\n{}\n", json!({"message": message, "done": false}), json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5}))
                } else {
                    json!({"message": message, "done": true}).to_string()
                }
            } else {
                "{}".to_string()
            };
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{whole}", whole.len());
        }
    });
    port
}

fn call(name: &str, arguments: Value) -> Value {
    json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": name, "arguments": arguments}}]})
}

/// One job of the chat, run by the job runner in `root` with the scripted tool calls.
fn job(root: &Path, conversation: &str, message: &str, id: &str, calls: Vec<Value>) -> Job {
    let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"].into_iter().find(|p| Path::new(p).exists()).unwrap();
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts");
    let port = scripted_engine(calls);
    let mut spec = Spec::from_json(&json!({"request": format!("job {id}"), "task": {"language": "javascript"},
        "model": "fixture", "project": root.to_string_lossy(), "python": python, "scripts_dir": scripts.to_string_lossy(),
        "ollama_url": format!("http://127.0.0.1:{port}"), "review_model": "fixture", "brief": false, "shell": true, "max_turns": 6}))
    .unwrap();
    spec.chat = Some(earendel_host::chat_v1::gate::key(conversation, message, id));
    let outcome = earendel_job::bridge::block_on(run(&spec, &Out::to(Box::new(std::io::sink()))));
    assert!(!matches!(outcome, Outcome::Harness(_) | Outcome::Exception { .. }), "{}", outcome.to_line());
    serde_json::from_value(json!({
        "id": id, "conversation_id": conversation, "message_id": message, "project": "demo",
        "project_dir": root.to_string_lossy(), "status": "delivered", "started_at": 1, "steps": [], "changes": []
    }))
    .unwrap()
}

fn send(chat: &earendel_chat::ChatService, method: &str, route: &str, body: Value) -> (u16, Value) {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let reply = rt.block_on(chat.handle(Request {
        method: method.into(),
        target: format!("{}{route}", earendel_chat::BASE),
        headers: vec![("Authorization".into(), format!("Bearer {}", chat.token()))],
        body: if body.is_null() { Vec::new() } else { body.to_string().into_bytes() },
    }));
    match reply.body {
        Body::Bytes(b) => (reply.status, serde_json::from_slice(&b).unwrap_or(Value::Null)),
        Body::Stream(_) => panic!("a stream"),
    }
}

/// The undo and redo events of `stream` (`""`: the app stream): `{conversation_id, type, data}`.
fn undo_events(chat: &earendel_chat::ChatService, stream: &str) -> Vec<Value> {
    chat.store()
        .events_after(stream, 0, 10_000)
        .unwrap()
        .iter()
        .map(|e| serde_json::to_value(e).unwrap())
        .filter(|e| e["type"] == "job.undone" || e["type"] == "job.redone")
        .map(|e| json!({"conversation_id": e["conversation_id"], "type": e["type"], "data": e["data"]}))
        .collect()
}

/// The conversation stream and the app stream both carry `expected`, in order (1.47.0).
fn assert_undo_events(chat: &earendel_chat::ChatService, expected: &[Value]) {
    let expected: Vec<Value> = expected.iter().map(|e| json!({"conversation_id": "conv-1", "type": e[0], "data": e[1]})).collect();
    assert_eq!(undo_events(chat, "conv-1"), expected, "the conversation's stream");
    assert_eq!(undo_events(chat, ""), expected, "the app stream");
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// The store's `undone` flag of each job (1.56.0, C1).
fn undone_flags(chat: &earendel_chat::ChatService, ids: &[&str]) -> Vec<Option<bool>> {
    chat.store().read(|c| ids.iter().map(|id| earendel_chat::store::get_job(c, id).map(|j| j.undone)).collect()).unwrap()
}

#[test]
fn a_chats_jobs_are_reviewed_undone_and_redone_on_their_journal() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-undo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, projects) = (dir.join("support"), dir.join("projects"));
    let root = projects.join("chat/demo");
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("EARENDEL_NATIVE_PROJECT_ACCESS", support.join("native-project-access"));
    std::env::set_var("EARENDEL_SCRIPTS_DIR", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts"));
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var("OLLAMA_URL", "http://127.0.0.1:9");
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();
    let original = "export const n = 1;\n";
    std::fs::write(root.join("app.js"), original).unwrap();

    // Two jobs: the first creates a page and changes app.js, the second adds notes.
    let first = job(&root, "conv-1", "msg-a", "job-a", vec![
        call("write_file", json!({"path": "index.html", "content": "<p>hi</p>\n"})),
        call("apply_edit", json!({"path": "app.js", "old": "n = 1", "new": "n = 2"})),
        call("finish", json!({"summary": "Made the page."})),
    ]);
    let edited = read(&root.join("app.js")).unwrap();
    assert_eq!(edited, "export const n = 2;\n", "the job changed app.js");
    let second = job(&root, "conv-1", "msg-b", "job-b", vec![call("write_file", json!({"path": "notes.md", "content": "notes\n"})), call("finish", json!({"summary": "Notes."}))]);
    assert!(root.join("notes.md").is_file() && root.join("index.html").is_file());
    // Each delivery rewrote the project's ARC.md; the person then adds their own notes to it.
    let arc = root.join("ARC.md");
    let memory = read(&arc).expect("the jobs wrote ARC.md");
    assert!(memory.contains("Notes.") && !memory.contains("Made the page."), "{memory}");
    std::fs::write(&arc, format!("{memory}\n## Your notes\nKeep it blue.\n")).unwrap();

    let chat = earendel_host::chat_v1::service().expect("the chat opens in the scratch support folder");
    // A job of the chat whose folder is gone, and one outside the chat's projects.
    let mut gone = first.clone();
    (gone.id, gone.project_dir) = ("job-gone".into(), projects.join("chat/gone").to_string_lossy().into_owned());
    let outside = dir.join("elsewhere/demo");
    std::fs::create_dir_all(&outside).unwrap();
    let mut elsewhere = first.clone();
    (elsewhere.id, elsewhere.project_dir) = ("job-elsewhere".into(), outside.to_string_lossy().into_owned());
    chat.store()
        .write(|tx| {
            for job in [&first, &second, &gone, &elsewhere] {
                earendel_chat::store::save_job(&tx.tx, job)?;
            }
            Ok(())
        })
        .unwrap();

    // The review names the chat's jobs: the last one that changed files, the jobs it can undo.
    let (status, review) = send(chat, "GET", "/jobs/job-b/review", Value::Null);
    assert_eq!(status, 200, "{review}");
    assert_eq!((review["project_id"].as_str(), review["job_id"].as_str()), (Some("chat/demo"), Some("job-b")), "{review}");
    assert_eq!(review["files"][0]["path"], "notes.md");
    assert_eq!(review["files"][0]["op"], "added");
    assert!(review["started"].is_i64() && review["ended"].is_i64(), "times in ms: {review}");
    let history: Vec<&str> = review["history"].as_array().unwrap().iter().filter_map(|j| j["job_id"].as_str()).collect();
    assert_eq!(history, ["job-b", "job-a"], "{review}");
    assert_eq!(review["restorable"], true, "{review}");

    // Undo back to the first job: both are undone, newest first; the answer names the oldest.
    let (status, undone) = send(chat, "POST", "/jobs/job-b/undo", json!({"through_job_id": "job-a"}));
    assert_eq!(status, 200, "{undone}");
    assert_eq!((undone["project_id"].as_str(), undone["job_id"].as_str()), (Some("chat/demo"), Some("job-a")), "{undone}");
    let jobs: Vec<&str> = undone["undone"].as_array().unwrap().iter().filter_map(|j| j["job_id"].as_str()).collect();
    assert_eq!(jobs, ["job-b", "job-a"], "{undone}");
    assert!(undone.get("stopped").is_none(), "{undone}");
    assert!(!root.join("notes.md").exists() && !root.join("index.html").exists());
    assert_eq!(read(&root.join("app.js")).as_deref(), Some(original), "app.js is back as it was");
    // ARC.md is back as it was before the first job (there was none), the person's notes kept (C1).
    let memory = read(&arc).unwrap_or_default();
    assert!(memory.contains("Keep it blue.") && !memory.contains("Made the page.") && !memory.contains("Notes."), "{memory}");
    // Both jobs are undone in the store, so every view shows them so after a reload (1.56.0, C1).
    assert_eq!(undone_flags(chat, &["job-a", "job-b"]), [Some(true), Some(true)]);
    // Every view of the chat hears it (1.47.0): the chat's job ids, newest first.
    let mut events = vec![json!(["job.undone", {"project_id": "chat/demo", "job_ids": ["job-b", "job-a"]}])];
    assert_undo_events(chat, &events);

    // The review now offers to redo the last undo (the first job), and the redo brings it back.
    let (status, review) = send(chat, "GET", "/jobs/job-b/review", Value::Null);
    assert_eq!(status, 200, "{review}");
    assert_eq!(review["redo"]["job_id"], "job-a", "{review}");
    let (status, redone) = send(chat, "POST", "/jobs/job-a/redo", json!({}));
    assert_eq!(status, 200, "{redone}");
    assert_eq!((redone["project_id"].as_str(), redone["job_id"].as_str()), (Some("chat/demo"), Some("job-a")), "{redone}");
    assert_eq!(read(&root.join("app.js")).as_deref(), Some("export const n = 2;\n"));
    assert_eq!(read(&root.join("index.html")).as_deref(), Some("<p>hi</p>\n"));
    assert!(!root.join("notes.md").exists(), "the second job stays undone");
    let memory = read(&arc).unwrap_or_default();
    assert!(memory.contains("Made the page.") && memory.contains("Keep it blue.") && !memory.contains("Notes."), "{memory}");
    assert_eq!(undone_flags(chat, &["job-a", "job-b"]), [None, Some(true)]);
    events.push(json!(["job.redone", {"project_id": "chat/demo", "job_id": "job-a"}]));
    assert_undo_events(chat, &events);

    // After the redo the first job is the last again, and alone it is undone file by file.
    let (status, review) = send(chat, "GET", "/jobs/job-a/review", Value::Null);
    assert_eq!((status, review["job_id"].as_str()), (200, Some("job-a")), "{review}");
    // app.js changed outside Arc: refused with that file, then undone leaving it as the person left it.
    std::fs::write(root.join("app.js"), "export const n = 3;\n").unwrap();
    let (status, body) = send(chat, "POST", "/jobs/job-a/undo", json!({}));
    assert_eq!((status, body["error"]["code"].as_str(), body["paths"].clone()), (409, Some("changed_outside_arc"), json!(["app.js"])), "{body}");
    assert!(root.join("index.html").is_file(), "a refusal touches nothing");
    assert_undo_events(chat, &events);
    // The person took their notes out again: with no ARC.md before the first job, the undo removes it.
    let memory = read(&arc).unwrap();
    std::fs::write(&arc, &memory[..memory.find("\n## Your notes").unwrap() + 1]).unwrap();
    let (status, undone) = send(chat, "POST", "/jobs/job-a/undo", json!({"skip_changed": true}));
    assert_eq!(status, 200, "{undone}");
    assert_eq!(undone, json!({"project_id": "chat/demo", "job_id": "job-a", "restored": [{"path": "index.html", "op": "removed"}], "skipped": ["app.js"]}));
    assert!(!root.join("index.html").exists());
    assert_eq!(read(&root.join("app.js")).as_deref(), Some("export const n = 3;\n"), "the person's change stays");
    assert!(!arc.exists(), "no ARC.md before the first job, no notes: it goes");
    let (status, redone) = send(chat, "POST", "/jobs/job-a/redo", json!({}));
    assert_eq!((status, redone["redone"].clone()), (200, json!(["index.html"])), "{redone}");
    assert!(read(&arc).is_some_and(|m| m.contains("Made the page.") && !m.contains("Keep it blue.")), "the redo brings it back");
    events.push(json!(["job.undone", {"project_id": "chat/demo", "job_ids": ["job-a"]}]));
    events.push(json!(["job.redone", {"project_id": "chat/demo", "job_id": "job-a"}]));
    assert_undo_events(chat, &events);

    // Refusals in the client's words, nothing touched: a second redo, an undo through a job that
    // is not in this folder, a folder gone, a folder outside the chat's projects, an unknown job.
    let (status, body) = send(chat, "POST", "/jobs/job-a/redo", json!({}));
    assert_eq!((status, body["error"]["code"].as_str()), (409, Some("nothing_to_redo")), "{body}");
    let (status, body) = send(chat, "POST", "/jobs/job-a/undo", json!({"through_job_id": "job-elsewhere"}));
    assert_eq!((status, body["error"]["code"].as_str()), (409, Some("not_last_job")), "{body}");
    for id in ["job-gone", "job-elsewhere"] {
        let (status, body) = send(chat, "GET", &format!("/jobs/{id}/review"), Value::Null);
        assert_eq!((status, body["error"]["code"].as_str()), (409, Some("workspace_refused")), "{id}: {body}");
        let (status, body) = send(chat, "POST", &format!("/jobs/{id}/undo"), json!({}));
        assert_eq!((status, body["error"]["code"].as_str()), (409, Some("workspace_refused")), "{id}: {body}");
    }
    let (status, body) = send(chat, "GET", "/jobs/nope/review", Value::Null);
    assert_eq!((status, body["error"]["code"].as_str()), (404, Some("job_not_found")), "{body}");
    assert_eq!(read(&root.join("app.js")).as_deref(), Some("export const n = 3;\n"));
    assert_eq!(read(&root.join("index.html")).as_deref(), Some("<p>hi</p>\n"));
    assert_undo_events(chat, &events);

    // Another client undoes and redoes through `/earendel/projects/review/restore` and `/redo`, as
    // the app does, with the journal's own id: the chat's views hear it as well, by the chat's id.
    let (sessions, resources) = earendel_host::task_loop::app::native_controller();
    let person = json!(earendel_host::task_loop::identity::local_id());
    let journal_a = earendel_job::journal::chat_ids(&root).unwrap().into_iter().rev().find(|(_, chat)| chat.ends_with(":job-a")).unwrap().0;
    let undone = sessions.restore_job(resources, &person, &Value::Null, &json!("chat/demo"), &json!({"job_id": journal_a, "skip_changed": true})).unwrap_or_else(|e| panic!("{}", e.message));
    assert_eq!(undone["job_id"], json!(journal_a), "the app's route names the journal: {undone}");
    assert!(!root.join("index.html").exists());
    events.push(json!(["job.undone", {"project_id": "chat/demo", "job_ids": ["job-a"]}]));
    assert_undo_events(chat, &events);
    sessions.redo_job(resources, &person, &Value::Null, &json!("chat/demo"), &json!(journal_a)).unwrap_or_else(|e| panic!("{}", e.message));
    events.push(json!(["job.redone", {"project_id": "chat/demo", "job_id": "job-a"}]));
    assert_undo_events(chat, &events);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The card's «+X −Y» is the whole change, counted on the job's journal as Review or undo counts it
/// (0.5's «N files · +X −Y»): 15 new files of 3 lines and one line changed in app.js, more files than the
/// 12 diffs a job keeps for display (rc.17 walk, 2026-12-09: 41 files showed +12 for 45 lines).
#[test]
fn a_chat_jobs_line_counts_come_from_its_journal() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-counts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let root = dir.join("chat/demo");
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    std::fs::write(root.join("app.js"), "export const n = 1;\nconsole.log(n);\n").unwrap();
    // Five files a turn (a model's parallel calls): the scripted job has six turns.
    let mut calls: Vec<Value> = (0..3)
        .map(|t| {
            let batch: Vec<Value> = (0..5).map(|i| json!({"function": {"name": "write_file", "arguments": {"path": format!("part{:02}.txt", t * 5 + i), "content": "a\nb\nc\n"}}})).collect();
            json!({"role": "assistant", "content": "", "tool_calls": batch})
        })
        .collect();
    calls.push(call("apply_edit", json!({"path": "app.js", "old": "n = 1", "new": "n = 2"})));
    calls.push(call("finish", json!({"summary": "done"})));
    let _ = job(&root, "conv-c", "msg-c", "job-c", calls);

    let counts = earendel_host::chat_v1::runner::line_counts(&root, &earendel_host::chat_v1::gate::key("conv-c", "msg-c", "job-c"));
    let mut seen: Vec<(String, Option<u64>, Option<u64>)> = counts.into_iter().filter(|(p, _, _)| p != "ARC.md").collect();
    seen.sort();
    let mut truth: Vec<(String, Option<u64>, Option<u64>)> = (0..15).map(|i| (format!("part{i:02}.txt"), Some(3), Some(0))).collect();
    truth.insert(0, ("app.js".to_string(), Some(1), Some(1)));
    assert_eq!(seen, truth);
    // Another job's key gets nothing: the folder's last job is this one.
    assert!(earendel_host::chat_v1::runner::line_counts(&root, &earendel_host::chat_v1::gate::key("conv-c", "msg-c", "other")).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
