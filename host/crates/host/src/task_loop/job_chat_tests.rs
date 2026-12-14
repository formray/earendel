//! A message in the chat of a running job, and after its Stop (final2, 2026-11-25).

use super::completion::handle_completion;
use super::http::Exchanged;
use super::services::{DeveloperRuntime, Writer};
use super::state::{Host, LocalFuture, Task, TraceRef, Turn, TurnRef};
use super::testing::{host_with, ok, quiet_services, run, scratch};
use super::view::Headers;
use super::{monotonic, Res};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// A developer runtime whose job takes messages; `dispatch` records that the request went on.
#[derive(Default)]
struct Taking {
    corrections: Arc<Mutex<Vec<String>>>,
    dispatched: Arc<Mutex<Vec<String>>>,
}

impl DeveloperRuntime for Taking {
    fn pending_clarification<'a>(&'a self, _h: &'a Arc<Host>, _b: &'a Value, _hd: &'a Headers) -> LocalFuture<'a, Res<Option<Value>>> {
        Box::pin(async { Ok(None) })
    }
    fn dispatch<'a>(&'a self, h: &'a Arc<Host>, w: &'a Writer, b: &'a Value, _hd: &'a Headers, _t: &'a TraceRef) -> LocalFuture<'a, Res<bool>> {
        Box::pin(async move {
            // As `dispatch_inner`: a busy job of the same chat refuses the request.
            let chat = b["chat_id"].clone();
            if h.active_values().iter().any(|t| super::state::turn_busy(Some(t)) && t.truthy("developer_contract") && t.get("chat_id") == chat) {
                w.write(&super::http::reply_json(409, "{\"detail\": \"Una richiesta è già in corso.\"}")).await?;
                return Ok(true);
            }
            self.dispatched.lock().unwrap().push(b["id"].as_str().unwrap_or("").to_string());
            w.write(&super::http::reply_json(200, "{\"status\": true}")).await?;
            Ok(true)
        })
    }
    fn stop_owned<'a>(&'a self, _h: &'a Arc<Host>, _t: &'a TurnRef) -> LocalFuture<'a, Res<bool>> {
        Box::pin(async { Ok(false) })
    }
    fn correct(&self, _turn: &TurnRef, text: &str) -> bool {
        self.corrections.lock().unwrap().push(text.to_string());
        true
    }
}

/// The saved chat Open WebUI keeps: the person's new message and its empty answer.
fn chat_answer(call: &super::testing::Call) -> Res<Exchanged> {
    if call.method == "GET" && call.path == "/api/v1/chats/chat-a" {
        return ok(200, &super::view::dumps(&json!({"chat": {"history": {"currentId": "a2", "messages": {
            "u2": {"id": "u2", "role": "user", "content": "Le lancette rosse."},
            "a2": {"id": "a2", "parentId": "u2", "role": "assistant", "content": "", "done": false}}}}})));
    }
    ok(200, b"{}")
}

/// A job of chat-a that is running (its task not done).
fn running_job(host: &Arc<Host>) -> (TurnRef, Arc<Task>) {
    let job = Turn::new(json!({"message_id": "a1", "chat_id": "chat-a", "developer_contract": {"runtime": "python"},
                               "cancelled": false, "pending_forward": false, "started_at": monotonic()}), true);
    let task = Task::new();
    job.set_task(Some(task.clone()));
    host.active_set("a1", job.clone());
    (job, task)
}

fn follow_up(id: &str, chat: &str, text: &str) -> Vec<u8> {
    super::view::dumps(&json!({"id": id, "chat_id": chat, "model": "qwen3.6:35b-coding",
        "user_message": {"id": "u2", "parentId": "a1", "content": text}, "messages": [{"role": "user", "content": text}]}))
}

/// final2: a correction typed in the job's chat waited in the queue until the job ended. It now goes
/// to the running job, and the chat answers at once; another chat's request is not taken by it.
#[test]
fn a_message_in_the_chat_of_a_running_job_goes_to_that_job() {
    let dir = scratch("job-chat-correction");
    let runtime = Taking::default();
    let (corrections, dispatched) = (runtime.corrections.clone(), runtime.dispatched.clone());
    let mut services = quiet_services();
    services.runtime = Box::new(runtime);
    let (host, calls) = host_with(&dir, services, Box::new(chat_answer));
    let (_job, _task) = running_job(&host);
    let answer = run(&host, async {
        let writer = Writer::buffer();
        handle_completion(&host, &writer, "/api/chat/completions", &Headers::new(), follow_up("a2", "chat-a", "Le lancette rosse.")).await.unwrap();
        writer.written().await
    });
    let text = String::from_utf8_lossy(&answer).to_string();
    assert!(text.starts_with("HTTP/1.1 200") && text.contains("\"task_ids\": []"), "{text}");
    assert_eq!(*corrections.lock().unwrap(), vec!["Le lancette rosse.".to_string()]);
    assert!(dispatched.lock().unwrap().is_empty(), "not a new job");
    let saved = calls.lock().unwrap().iter().any(|c| c.method == "POST" && c.path == "/api/v1/chats/chat-a"
        && String::from_utf8_lossy(c.body.as_deref().unwrap_or_default()).contains("lo passo al lavoro in corso"));
    assert!(saved, "the chat says the message went to the job");

    // Replaying the same correction must not enqueue the change a second time.
    run(&host, async {
        let writer = Writer::buffer();
        handle_completion(&host, &writer, "/api/chat/completions", &Headers::new(), follow_up("a2", "chat-a", "Le lancette rosse.")).await.unwrap();
        assert!(writer.written().await.starts_with(b"HTTP/1.1 200"));
    });
    assert_eq!(corrections.lock().unwrap().len(), 1, "the retried message changed the job once");

    // Another chat is not a message to this job.
    run(&host, async {
        let writer = Writer::buffer();
        let _ = handle_completion(&host, &writer, "/api/chat/completions", &Headers::new(), follow_up("a3", "chat-b", "Un altro progetto.")).await;
    });
    assert_eq!(corrections.lock().unwrap().len(), 1, "another chat's request is not the job's");
    let _ = std::fs::remove_dir_all(&dir);
}

/// final2 (Stop at 5 s, 07:19): the Stop never reached the host, the job ran on, and the page held
/// the correction until the job ended (07:20:46, 64 s later). With a Stop that does reach the host,
/// the correction arrives while the stopped job is still ending (its final checks, its last message)
/// and was refused with «Il progetto sta lavorando». It now waits for that job to end, then goes on.
#[test]
fn a_correction_right_after_a_stop_waits_for_the_stopped_job_to_end() {
    let dir = scratch("job-chat-after-stop");
    let runtime = Taking::default();
    let corrections = runtime.corrections.clone();
    let mut services = quiet_services();
    services.runtime = Box::new(runtime);
    let (host, _calls) = host_with(&dir, services, Box::new(chat_answer));
    let (job, task) = running_job(&host);
    job.set("cancelled", json!(true));
    let (answer, waited) = run(&host, async {
        let ending = task.clone();
        tokio::task::spawn_local(async move {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            ending.finish(true);
        });
        let started = monotonic();
        let writer = Writer::buffer();
        let _ = handle_completion(&host, &writer, "/api/chat/completions", &Headers::new(), follow_up("a2", "chat-a", "Ora fai le lancette rosse.")).await;
        (writer.written().await, monotonic() - started)
    });
    let text = String::from_utf8_lossy(&answer).to_string();
    assert!(!text.contains("HTTP/1.1 409"), "refused while the stopped job ended ({waited:.1} s): {text}");
    assert!(waited >= 4.5, "it waited for the stopped job: {waited}");
    assert!(corrections.lock().unwrap().is_empty(), "a stopped job takes no message: the request goes on as a new one");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The saved chat as Open WebUI keeps it when the page sent a message the server never saw: the
/// pair is not there. Every POST of the chat is kept and read back.
fn saved_chat(saved: Arc<Mutex<Value>>) -> impl Fn(&super::testing::Call) -> Res<Exchanged> + Send + Sync + 'static {
    move |call| {
        if call.path == "/api/v1/chats/chat-a" {
            if call.method == "POST" {
                let body: Value = serde_json::from_slice(call.body.as_deref().unwrap_or(b"{}")).unwrap();
                *saved.lock().unwrap() = body["chat"].clone();
                return ok(200, b"{}");
            }
            return ok(200, &super::view::dumps(&json!({"chat": saved.lock().unwrap().clone()})));
        }
        ok(200, b"true")
    }
}

/// The page does not save the person's message (Open WebUI's server does, and this one never reaches
/// it): the host saves the pair, fills the answer and tells the page.
#[test]
fn a_message_to_the_job_is_saved_with_its_answer_when_the_chat_lacks_it() {
    let dir = scratch("job-chat-saved-pair");
    let mut services = quiet_services();
    services.runtime = Box::new(Taking::default());
    let saved = Arc::new(Mutex::new(json!({"title": "Orologio", "models": ["qwen3.6:35b-coding"], "history": {"currentId": "a1", "messages": {
        "u1": {"id": "u1", "role": "user", "content": "Un orologio.", "childrenIds": ["a1"]},
        "a1": {"id": "a1", "parentId": "u1", "role": "assistant", "content": "Preparo il progetto locale.", "done": false, "childrenIds": []}}}})));
    let (host, calls) = host_with(&dir, services, Box::new(saved_chat(saved.clone())));
    let (_job, _task) = running_job(&host);
    run(&host, async {
        let writer = Writer::buffer();
        handle_completion(&host, &writer, "/api/chat/completions", &Headers::new(), follow_up("a2", "chat-a", "Le lancette rosse.")).await.unwrap();
        assert!(writer.written().await.starts_with(b"HTTP/1.1 200"));
    });
    let chat = saved.lock().unwrap().clone();
    let messages = &chat["history"]["messages"];
    assert_eq!(messages["u2"]["content"], json!("Le lancette rosse."), "{chat}");
    assert_eq!(messages["u2"]["parentId"], json!("a1"));
    assert!(messages["a1"]["childrenIds"].as_array().unwrap().contains(&json!("u2")));
    assert_eq!((messages["a2"]["parentId"].clone(), messages["a2"]["done"].clone()), (json!("u2"), json!(true)));
    assert!(messages["a2"]["content"].as_str().unwrap().contains("lo passo al lavoro in corso"));
    assert_eq!(chat["history"]["currentId"], json!("a2"));
    assert_eq!(messages["a1"]["content"], json!("Preparo il progetto locale."), "the job's own message is untouched");
    let event = calls.lock().unwrap().iter().any(|c| c.path == "/api/v1/chats/chat-a/messages/a2/event"
        && String::from_utf8_lossy(c.body.as_deref().unwrap_or_default()).contains("chat:completion"));
    assert!(event, "the page is told");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Prova guidata 2026-11-27 (chat 05e35d28): a correction sent 4 s after a job request, while the
/// job was still being admitted. Admission reads the chat, sets up the project, then saves the
/// request's answer (the job's own message, where the delivery is written) with the whole chat; the
/// correction read and saved the whole chat in between. One write lost the other: the job's message
/// was gone, the delivery found nowhere to land, and the chat showed «Loading…» for good. The
/// correction now waits for the admission to finish its write, and both stay.
#[test]
fn a_correction_during_the_jobs_admission_keeps_the_jobs_message() {
    let dir = scratch("job-chat-during-admission");
    let mut services = quiet_services();
    services.runtime = Box::new(Taking::default());
    let saved = Arc::new(Mutex::new(json!({"title": "Allenamenti", "models": ["qwen3.6:35b-coding"], "history": {"currentId": "u1", "messages": {
        "u1": {"id": "u1", "role": "user", "content": "Uno strumento per gli allenamenti.", "childrenIds": []}}}})));
    let (host, _calls) = host_with(&dir, services, Box::new(saved_chat(saved.clone())));
    let (_job, _task) = running_job(&host);
    run(&host, async {
        // The admission: holds its lock, read the chat before the correction, saves its answer later.
        let guard = host.admission.clone().lock_owned().await;
        let snapshot = saved.lock().unwrap().clone();
        let admitted = saved.clone();
        tokio::task::spawn_local(async move {
            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
            let mut chat = snapshot;
            chat["history"]["messages"]["u1"]["childrenIds"] = json!(["a1"]);
            chat["history"]["messages"]["a1"] = json!({"id": "a1", "parentId": "u1", "role": "assistant",
                "content": "Preparo il progetto locale.", "done": false, "childrenIds": []});
            chat["history"]["currentId"] = json!("a1");
            *admitted.lock().unwrap() = chat;
            drop(guard);
        });
        let writer = Writer::buffer();
        handle_completion(&host, &writer, "/api/chat/completions", &Headers::new(), follow_up("a2", "chat-a", "Accetta anche le miglia.")).await.unwrap();
        assert!(writer.written().await.starts_with(b"HTTP/1.1 200"));
    });
    let chat = saved.lock().unwrap().clone();
    let messages = &chat["history"]["messages"];
    assert_eq!(messages["a1"]["parentId"], json!("u1"), "the job's message stays: {chat}");
    assert_eq!(messages["u1"]["childrenIds"], json!(["a1"]));
    assert_eq!(messages["u2"]["parentId"], json!("a1"), "the correction follows it: {chat}");
    assert!(messages["a1"]["childrenIds"].as_array().unwrap().contains(&json!("u2")));
    assert!(messages["a2"]["content"].as_str().unwrap().contains("lo passo al lavoro in corso"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn scoped_stop_notice_fills_only_the_requested_empty_answer_after_a_branch_change() {
    let saved = Arc::new(Mutex::new(json!({"history":{"currentId":"sibling","messages":{
        "sibling":{"id":"sibling","role":"assistant","content":""},
        "stopped":{"id":"stopped","role":"assistant","content":""}
    }}})));
    let (host, _) = host_with(&scratch("fill-stopped-branch"), quiet_services(), Box::new(saved_chat(saved.clone())));
    run(&host, async {
        for (target, ok) in [("absent",false),("stopped",true),("stopped",false)] {
            assert_eq!(super::completion::fill_stopped_answer(&host,"chat-a",&Headers::new(),Some(target)).await.unwrap(),ok);
        }
    });
    let stored = saved.lock().unwrap();
    assert_eq!(stored["history"]["currentId"], "sibling");
    assert_eq!(stored["history"]["messages"]["sibling"]["content"], "");
    assert_eq!(stored["history"]["messages"]["stopped"]["done"], true);
    assert_eq!(stored["history"]["messages"]["stopped"][super::completion::STOP_BEFORE_ANSWER], true);
    assert!(stored["history"]["messages"]["sibling"].get(super::completion::STOP_BEFORE_ANSWER).is_none());
}

/// Prova guidata 2026-11-28 (chat 6aa8291b): a message sent by accident, then Stop before Arc's first
/// word (Light was being loaded back beside Medium): Open WebUI saved the answer empty, and the chat
/// showed an empty bubble. After a chat's Stop that matched no job, an empty answer at the chat's
/// end says it was stopped before Arc wrote anything; an answer with text, or with an error, stays.
#[test]
fn an_answer_stopped_before_its_first_word_says_so() {
    let dir = scratch("stopped-empty-answer");
    let mut services = quiet_services();
    services.runtime = Box::new(Taking::default());
    let chat = |content: &str, error: Value| json!({"title": "x", "models": ["m"], "history": {"currentId": "a2", "messages": {
        "u2": {"id": "u2", "role": "user", "content": "E' la mia vita.", "childrenIds": ["a2"]},
        "a2": {"id": "a2", "parentId": "u2", "role": "assistant", "content": content, "done": true, "error": error, "childrenIds": []}}}});
    for (content, error, filled) in [("", Value::Null, true), ("Ciao!", Value::Null, false), ("", json!({"content": "boom"}), false)] {
        let saved = Arc::new(Mutex::new(chat(content, error.clone())));
        let (host, _calls) = host_with(&dir, services_again(), Box::new(saved_chat(saved.clone())));
        run(&host, async { super::completion::fill_stopped_answer(&host, "chat-a", &Headers::new(), None).await.unwrap() });
        let after = saved.lock().unwrap()["history"]["messages"]["a2"]["content"].clone();
        if filled {
            assert_eq!(after, json!("Fermata prima della risposta: Arc non aveva ancora scritto niente."), "{after}");
        } else {
            assert_eq!(after, json!(content), "left as it was");
        }
    }
    let _ = services;
    let _ = std::fs::remove_dir_all(&dir);
}

fn services_again() -> super::services::Services {
    let mut services = quiet_services();
    services.runtime = Box::new(Taking::default());
    services
}

/// The same bound project can be continued after every interrupted ending, including when
/// WebUI lost both history entries. The authenticated repair is exercised against a saved chat.
fn interrupted_ending(state: &str, reason: &str, missing: bool, expected: &str) {
    use super::recall::recover_project;
    use crate::developer_runtime::{ancestor_project, py};
    let account = scratch("interrupted-project").canonicalize().unwrap();
    let records = account.join(".earendel-jobs");
    let root = account.join("progetto-test");
    std::fs::create_dir_all(&records).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("main.js"), "let x = 1").unwrap();
    let sha = |s: &str| pycompat::text::sha256_hex(s.as_bytes());
    let receipt = json!({"chat_id":"chat-a","assistant_message_id":"reply","user_message_id":"user",
        "user_parent_id":null,"user_message_sha256":sha("make a program"),"workspace_slug":"progetto-test",
        "state":state,"reason":reason,"last_live_sha256":sha("Working")});
    let record = records.join(format!("{}.json", sha("reply")));
    std::fs::write(&record, receipt.to_string()).unwrap();
    if state != "running" || !missing {
        std::fs::write(records.join(format!("chat-{}.ref", sha("chat-a"))), b"\"reply\"").unwrap();
    } // The restarted host can also reopen an older job that predates the pointer.
    let user = json!({"id":"user","role":"user","content":"make a program","parentId":null,"childrenIds":["reply"]});
    let saved = Arc::new(Mutex::new(if missing {
        json!({"history":{"currentId":null,"messages":{}}})
    } else {
        json!({"history":{"currentId":"reply","messages":{"user":user,"reply":{
            "id":"reply","parentId":"user","role":"assistant","childrenIds":[],"content":"Working","done":true}}}})
    }));
    let history = saved.clone();
    let (host, _) = host_with(
        &account,
        quiet_services(),
        Box::new(move |c| {
            let mut chat = history.lock().unwrap();
            if c.method == "GET" {
                return ok(200, &serde_json::to_vec(&json!({"id":"chat-a","chat":*chat})).unwrap());
            }
            if c.path.ends_with("/restore-project-reply") {
                let form: Value = serde_json::from_slice(c.body.as_ref().unwrap()).unwrap();
                assert_eq!(form["user_message_sha256"], sha("make a program"));
                assert_eq!(form["closing_project"], true);
                assert_eq!(form["reopening"], true);
                assert_eq!(form["reply"]["parentId"], "user");
                chat["history"]["messages"]["user"] = user.clone();
                chat["history"]["messages"]["reply"] = form["reply"].clone();
                chat["history"]["currentId"] = json!("reply");
            }
            ok(200, b"true")
        }),
    );
    run(&host, async {
        let snapshot = saved.lock().unwrap().clone();
        host.active_set("reply", Turn::new(json!({"chat_id":"chat-a"}), false));
        assert!(!recover_project(&host, &account, "chat-a", &Headers::new(), &snapshot).await.unwrap());
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(&record).unwrap()).unwrap()["state"], state);
        host.active_pop("reply");
        assert!(recover_project(&host, &account, "chat-a", &Headers::new(), &snapshot).await.unwrap());
        let snapshot = saved.lock().unwrap().clone();
        assert!(!recover_project(&host, &account, "chat-a", &Headers::new(), &snapshot).await.unwrap());
    });
    let chat = saved.lock().unwrap();
    let messages = &chat["history"]["messages"];
    assert_eq!(messages.as_object().unwrap().len(), 2);
    assert_eq!(chat["history"]["currentId"], "reply");
    assert_eq!(messages["reply"]["done"], true);
    let text = messages["reply"]["content"].as_str().unwrap();
    assert!(text.contains(expected) && text.contains("main.js"), "{text}");
    assert_ne!(serde_json::from_slice::<Value>(&std::fs::read(record).unwrap()).unwrap()["state"], "running");
    let found = ancestor_project(
        &py::path_value(&records.to_string_lossy()),
        &json!("chat-a"),
        messages,
        &json!({"id":"next","parentId":"reply"}),
        &host.routes(),
        &|_| Ok(Value::Null),
    )
    .unwrap();
    assert_eq!(found["workspace_slug"], "progetto-test");
    assert_eq!(std::fs::read(root.join("main.js")).unwrap(), b"let x = 1");
    std::fs::remove_dir_all(account).unwrap();
}

#[test]
fn interrupted_job_error() {
    interrupted_ending("failed", "developer_failed", true, "errore");
}
#[test]
fn interrupted_stop() {
    interrupted_ending("cancelled", "", true, "fermato");
}
#[test]
fn interrupted_app_quit() {
    interrupted_ending("running", "", false, "interrotto");
}
#[test]
fn interrupted_engine_death() {
    for reason in ["local_model_unreachable", "engine_silent", "[Errno 61] Connect call failed ('127.0.0.1', 1)"] {
        interrupted_ending("failed", reason, true, "modello");
    }
}
#[test]
fn interrupted_host_restart() {
    interrupted_ending("running", "", true, "interrotto");
}

/// The classifier the live chat used, with the rules in front of it: the task loop's
/// `DELIVERED_KEY` for `root` (as `delivered_program` sets it), then the real `route_request`, whose
/// classifier answers develop (as it did live) and counts how often it was asked.
struct DeliveredRouting {
    root: Option<std::path::PathBuf>,
    asked: Arc<Mutex<usize>>,
    archived: bool,
}

struct NoModel;

impl crate::chat_agent::ModelStream for NoModel {
    fn start(&mut self, _: &Value, _: f64) -> Result<(), crate::chat_agent::StreamError> {
        panic!("no model is asked")
    }
    fn next_chunk(&mut self) -> Result<Option<Value>, crate::chat_agent::StreamError> {
        Ok(None)
    }
}

impl super::services::RouteModel for DeliveredRouting {
    fn route_request(&self, _host: &Host, body: &mut Value, project_mode: bool, history: Option<&Value>) -> Res<Option<Value>> {
        if let Some(root) = &self.root {
            body[crate::chat_agent::DELIVERED_KEY] = json!({"root":root,"files":crate::chat_commands::delivered_sources(root)});
        }
        if self.archived {
            let delivered = &mut body[crate::chat_agent::DELIVERED_KEY];
            delivered["cards"] = json!([{"id":"archived-1","name":"report.pdf","type":"file","size":9,"content_type":"application/pdf"}]);
            delivered["unfinished"] = json!(true); // a subsequent edit was interrupted
        }
        let asked = self.asked.clone();
        let mut decide = move |_: Value, _: bool| {
            *asked.lock().unwrap() += 1;
            Ok(json!({"route": "develop", "runtime": "web", "graphical": false, "desktop": false, "task": "", "command": "", "file_format": ""}))
        };
        let mut routes = earendel_core::developer_intent::Routes::new();
        Ok(crate::chat_agent::route_request(body, project_mode, history, Some(&mut decide), &mut routes, None, &mut NoModel).unwrap())
    }
}

/// Every file under `root` with its bytes and modification time.
fn folder_state(root: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>, std::time::SystemTime)> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                stack.push(path.clone());
            }
            found.push((path.clone(), if meta.is_file() { std::fs::read(&path).unwrap() } else { Vec::new() }, meta.modified().unwrap()));
        }
    }
    found.sort();
    found
}

/// Live 2026-12-01 (SPACE X): «no dammi il file da scaricare soltanto e lo provo grazie», after the
/// delivery, started a job that reopened the project for 8 minutes. The host now answers it at once:
/// the delivered file is stored in the chat and attached to the answer, with one Italian sentence; no
/// classifier, no job, and the project folder's files and times are as they were.
#[test]
fn a_request_for_the_delivered_file_attaches_it_without_a_job_or_a_change() {
    check_file_hand_over(false, false);
}

#[test]
fn a_request_for_the_delivered_file_fails_without_a_job_when_the_chat_is_unavailable() {
    check_file_hand_over(true, false);
}

#[test]
fn a_request_for_the_delivered_file_reuses_the_original_attachment_after_an_interrupted_edit() {
    check_file_hand_over(false, true);
}

fn check_file_hand_over(unavailable: bool, archived: bool) {
    let dir = scratch(if unavailable { "hand-over-unavailable" } else { "hand-over-file" });
    let root = dir.join("progetto-c5ff3da406df");
    std::fs::create_dir_all(root.join(".earendel/journal")).unwrap();
    std::fs::write(root.join("index.html"), b"<!doctype html><title>Space</title><script src='vendor/three-r128/three.min.js'></script><canvas></canvas>").unwrap();
    std::fs::write(root.join(".earendel/ARC.md"), b"notes").unwrap();
    let before = folder_state(&root);
    let asked = Arc::new(Mutex::new(0));
    let runtime = Taking::default();
    let dispatched = runtime.dispatched.clone();
    let mut services = quiet_services();
    services.runtime = Box::new(runtime);
    services.route_model = Box::new(DeliveredRouting { root: Some(root.clone()), asked: asked.clone(), archived });
    let stored = Arc::new(Mutex::new(Vec::<u8>::new()));
    let kept = stored.clone();
    let answer = move |call: &super::testing::Call| -> Res<Exchanged> {
        match (call.method.as_str(), call.path.as_str()) {
            ("GET", "/api/v1/auths/") => ok(200, br#"{"id": "user-1"}"#),
            ("POST", "/api/v1/files/?process=false") => {
                let body = call.body.clone().unwrap_or_default();
                let start = body.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                let end = body.windows(4).rposition(|w| w == b"\r\n--").unwrap();
                *kept.lock().unwrap() = body[start..end].to_vec();
                ok(200, br#"{"id": "file-1"}"#)
            }
            ("GET", "/api/v1/files/archived-1/content") => ok(200, b"saved PDF"),
            ("GET", "/api/v1/files/file-1/content") => ok(200, &kept.lock().unwrap()),
            ("GET", "/api/v1/chats/chat-a") if unavailable => ok(503, b"{}"),
            ("GET", "/api/v1/chats/chat-a") => ok(200, &super::view::dumps(&json!({"chat": {"history": {"currentId": "a2", "messages": {
                "u2": {"id": "u2", "role": "user", "content": "no dammi il file da scaricare soltanto e lo provo grazie"},
                "a2": {"id": "a2", "parentId": "u2", "role": "assistant", "content": "", "done": false}}}}}))),
            (_, path) if path.ends_with("/event") => ok(200, b"true"),
            _ => ok(200, b"{}"),
        }
    };
    let (host, calls) = host_with(&dir, services, Box::new(answer));
    let mut headers = Headers::new();
    if !unavailable {
        headers.insert(crate::chat_agent::PROJECT_HEADER.into(), json!("1"));
    }
    headers.insert("authorization".into(), json!("Bearer test"));
    let written = run(&host, async {
        let writer = Writer::buffer();
        handle_completion(&host, &writer, "/api/chat/completions", &headers,
            follow_up("a2", "chat-a", "no dammi il file da scaricare soltanto e lo provo grazie")).await.unwrap();
        writer.written().await
    });
    let text = String::from_utf8_lossy(&written).to_string();
    assert_eq!(*asked.lock().unwrap(), 0, "no classifier");
    assert!(dispatched.lock().unwrap().is_empty(), "no job");
    assert_eq!(folder_state(&root), before, "the project folder is not touched");
    if unavailable {
        assert!(text.starts_with("HTTP/1.1 502"), "{text}");
        std::fs::remove_dir_all(&dir).unwrap();
        return;
    }
    assert!(text.starts_with("HTTP/1.1 200") && text.contains("\"task_ids\": []"), "{text}");
    let saved = calls.lock().unwrap().iter().find(|c| c.method == "POST" && c.path == "/api/v1/chats/chat-a")
        .map(|c| String::from_utf8_lossy(c.body.as_deref().unwrap_or_default()).to_string()).expect("the answer is saved");
    if archived {
        assert!(saved.contains("archived-1") && saved.contains("report.pdf"), "{saved}");
        assert!(!calls.lock().unwrap().iter().any(|c| c.method == "POST" && c.path.starts_with("/api/v1/files/")), "reuse the existing file ID");
    } else {
        let bytes = stored.lock().unwrap();
        assert!(std::str::from_utf8(&bytes).unwrap().contains("data:text/javascript;base64,"), "download needs a sibling script");
        assert!(saved.contains("\"name\": \"index.html\"") && saved.contains("file-1"), "the file is attached: {saved}");
        assert!(saved.contains("Ecco `index.html`") && saved.contains("nel browser"), "one Italian sentence: {saved}");
    }
    assert_eq!(folder_state(&root), before, "the project folder is not touched");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Replay the native follow-up after the flight demo. Its authenticated project's receipt and
/// original file card are read by the host. A subprocess gives this test its own projects directory.
#[test]
fn asking_for_the_same_file_again_uses_the_saved_branch_and_original_card() {
    const TEST: &str = "asking_for_the_same_file_again_uses_the_saved_branch_and_original_card";
    if std::env::var("EARENDEL_TEST_NATIVE_REDELIVERY").is_err() {
        let dir = scratch("native-redelivery");
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args([TEST, "--nocapture"]).env("EARENDEL_TEST_NATIVE_REDELIVERY", "1")
            .env("EARENDEL_PROJECTS_DIR", dir.join("Projects")).env("HOME", &dir).output().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(run.status.success(), "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
        return;
    }
    let initial = "Make me a small 3D flying game I can download as a single file called flight.html and play offline.";
    let owner = super::services::projects_dir().join(&pycompat::text::sha256_hex(b"test-pilot")[..24]);
    let root = owner.join("progetto-flight");
    let records = owner.join(".earendel-jobs");
    std::fs::create_dir_all(&records).unwrap();
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("flight.html"), b"workspace source").unwrap();
    let receipt = json!({"state":"verified_build","workspace_slug":"progetto-flight","chat_id":"chat-a",
        "assistant_message_id":"a1","user_message_id":"u1","user_message_sha256":pycompat::text::sha256_hex(initial.as_bytes()),
        "user_parent_id":null});
    std::fs::write(records.join(format!("{}.json", pycompat::text::sha256_hex(b"a1"))), serde_json::to_vec(&receipt).unwrap()).unwrap();
    let before = folder_state(&owner);
    for (text, archive, ambiguous) in [("Just give me the file again.",false,false), ("Mandami di nuovo il file, grazie.",false,false),
        ("Just give me the existing file.",true,false), ("Dammi solo il file esistente.",true,false),
        ("Please send the existing file.",true,true)] {
        let actor = if archive { "cloud/chatgpt/gpt-6.2-sol" } else { "qwen3.6:35b-coding" };
        let asked = Arc::new(Mutex::new(0));
        let runtime = Taking::default();
        let dispatched = runtime.dispatched.clone();
        let mut services = quiet_services();
        services.runtime = Box::new(runtime);
        services.route_model = Box::new(DeliveredRouting { root: None, asked: asked.clone(), archived: false });
        let (name, kind, data) = if archive {
            let mut zip = crate::runtime_diagnostics::zip::ZipWriter::default();
            zip.writestr("totals.lua", b"print(3)", [2026,12,2,12,30,0]);
            zip.writestr("sample.tsv", b"x\n3", [2026,12,2,12,30,0]);
            ("progetto.zip","application/zip",zip.finish())
        } else {
            ("flight.html","text/html",b"<!doctype html><title>Standalone flight</title>".to_vec())
        };
        let card = json!({"type":"file","name":name,"id":"original-flight","size":data.len(),"content_type":kind});
        let cards = if ambiguous { json!([card,{"type":"file","name":"report.pdf","id":"original-pdf","size":9}]) } else { json!([card]) };
        let chat = json!({"chat":{"history":{"currentId":"a2","messages":{
            "u1":{"id":"u1","role":"user","parentId":null,"content":initial},
            "a1":{"id":"a1","role":"assistant","model":actor,"parentId":"u1","done":true,"files":cards},
            "u2":{"id":"u2","role":"user","parentId":"a1","content":text},
            "a2":{"id":"a2","role":"assistant","parentId":"u2","done":false,"content":""}
        }}}});
        let (host, calls) = host_with(&owner.parent().unwrap().join("redelivery-host"), services, Box::new(move |call| match (call.method.as_str(),call.path.as_str()) {
            ("GET","/api/v1/auths/") => ok(200, br#"{"id":"test-pilot"}"#),
            ("GET","/api/v1/chats/chat-a") => ok(200, &super::view::dumps(&chat)),
            ("GET","/api/v1/files/original-flight/content") => ok(200, &data),
            ("POST", path) if path.ends_with("/event") => ok(200, b"true"),
            _ => ok(200, b"{}"),
        }));
        let headers = Headers::from_iter([("authorization".to_string(), json!("Bearer test"))]);
        let written = run(&host, async {
            let writer = Writer::buffer();
            handle_completion(&host, &writer, "/api/chat/completions", &headers, follow_up("a2", "chat-a", text)).await.unwrap();
            writer.written().await
        });
        assert_eq!(*asked.lock().unwrap(), 0, "{text}: no classifier");
        assert!(dispatched.lock().unwrap().is_empty(), "{text}: no job");
        let response = String::from_utf8_lossy(&written);
        assert!(response.starts_with("HTTP/1.1 200") && response.contains("\"task_ids\": []"), "{response}");
        let calls = calls.lock().unwrap();
        if ambiguous {
            assert!(!calls.iter().any(|c| c.path.starts_with("/api/v1/files/")));
            assert!(calls.iter().filter(|c| c.method == "POST" && c.path == "/api/v1/chats/chat-a")
                .filter_map(|c| serde_json::from_slice::<Value>(c.body.as_deref()?).ok())
                .any(|c| c["chat"]["history"]["messages"]["a2"]["content"].as_str().is_some_and(|s| s.contains("Which project file"))));
            assert_eq!(folder_state(&owner), before);
            continue;
        }
        assert!(calls.iter().any(|c| c.method == "GET" && c.path == "/api/v1/files/original-flight/content"));
        assert!(!calls.iter().any(|c| c.method == "POST" && c.path.starts_with("/api/v1/files/")));
        let saved = calls.iter().filter(|c| c.method == "POST" && c.path == "/api/v1/chats/chat-a")
            .filter_map(|c| serde_json::from_slice::<Value>(c.body.as_deref()?).ok())
            .find(|c| c["chat"]["history"]["messages"]["a2"]["files"].is_array()).unwrap();
        let messages = &saved["chat"]["history"]["messages"];
        assert_eq!(messages["a1"]["model"], actor, "redelivery preserves original attribution");
        let saved = messages["a2"]["files"].as_array().unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0]["id"], "original-flight");
        assert_eq!(saved[0]["name"], name);
        assert_eq!(folder_state(&owner), before);
    }
}

/// A chat-only tool stores files on the assistant message without a project receipt.
#[test]
fn inline_chat_attachment_is_downloadable_on_the_same_branch_without_inference() {
    let dir = scratch("inline-attachment");
    let asked = Arc::new(Mutex::new(0));
    let runtime = Taking::default();
    let dispatched = runtime.dispatched.clone();
    let mut services = quiet_services();
    services.runtime = Box::new(runtime);
    services.route_model = Box::new(DeliveredRouting { root: None, asked: asked.clone(), archived: false });
    let text = "dammi solo il file";
    let card = json!({"type":"file","name":"lantern.html","id":"inline-original","size":9,"content_type":"text/html"});
    let chat = json!({"chat":{"history":{"currentId":"a2","messages":{
        "u0":{"id":"u0","role":"user","parentId":null,"content":"Make a lantern page."},
        "a0":{"id":"a0","role":"assistant","parentId":"u0","done":true,"files":[card]},
        "u1":{"id":"u1","role":"user","parentId":"a0","content":"Thanks"},
        "a1":{"id":"a1","role":"assistant","parentId":"u1","done":true,"content":"You're welcome."},
        "sibling":{"id":"sibling","role":"assistant","parentId":"u1","files":[{"type":"file","id":"wrong","name":"wrong.html"}]},
        "u2":{"id":"u2","role":"user","parentId":"a1","content":text},
        "a2":{"id":"a2","role":"assistant","parentId":"u2","done":false,"content":""}
    }}}});
    let (host,calls) = host_with(&dir, services, Box::new(move |call| match (call.method.as_str(),call.path.as_str()) {
        ("GET","/api/v1/auths/") => ok(200,br#"{"id":"inline-user"}"#),
        ("GET","/api/v1/chats/chat-a") => ok(200,&super::view::dumps(&chat)),
        ("GET","/api/v1/files/inline-original/content") => ok(200,b"same file"),
        _ => ok(200,b"{}"),
    }));
    let headers = Headers::from_iter([("authorization".to_string(),json!("Bearer test"))]);
    run(&host,async {
        let writer = Writer::buffer();
        handle_completion(&host,&writer,"/api/chat/completions",&headers,follow_up("a2","chat-a",text)).await.unwrap();
    });
    assert_eq!(*asked.lock().unwrap(),0,"the saved attachment must bypass the classifier");
    assert!(dispatched.lock().unwrap().is_empty());
    let calls = calls.lock().unwrap();
    let published = calls.iter().filter(|c| c.method=="POST" && c.path=="/api/v1/chats/chat-a")
        .filter_map(|c| serde_json::from_slice::<Value>(c.body.as_deref()?).ok())
        .find_map(|c| c["chat"]["history"]["messages"]["a2"]["files"].as_array().cloned());
    assert_eq!(published,Some(vec![card]));
    assert!(calls.iter().any(|c| c.method=="GET" && c.path=="/api/v1/files/inline-original/content"));
    assert!(!calls.iter().any(|c| c.path.contains("/wrong/") || c.method=="POST" && c.path.starts_with("/api/v1/files/")));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn inline_handover_respects_project_boundaries_and_newer_user_uploads() {
    let card = json!({"type":"file","name":"report.pdf","id":"original","size":9});
    let direct = json!({"id":"u2","role":"user","parentId":"a1"});
    let mut messages = json!({"a1":{"role":"assistant","parentId":"u1","content":"OK"},
        "u1":{"role":"user","parentId":"a0","content":"Thanks"},
        "a0":{"role":"assistant","parentId":null,"files":[card]},"u2":direct});
    let pick = |body: &Value, request, project| super::completion::inline_delivery(request, body, &direct, project);
    assert!(pick(&messages,"Send me report.pdf",None).is_some());
    assert!(pick(&messages,"Just give me the existing file.",None).is_some());
    assert!(pick(&messages,"Update report.pdf",None).is_none());
    assert!(pick(&messages,"Send me wrong.pdf",None).is_none());
    assert!(pick(&messages,"dammi solo il file",Some("a1")).is_none());
    assert!(pick(&messages,"Just give me the existing file.",Some("a1")).is_none());
    messages["u1"]["files"] = json!([card]);
    assert!(pick(&messages,"dammi solo il file",None).is_none());
    messages["u1"]["files"] = json!([]);
    messages["u2"]["parentId"] = json!("sibling");
    assert!(pick(&messages,"dammi solo il file",None).is_none());
}

/// A cancelled job has no attachment yet: retrieve only the named source from the
/// authenticated receipt on this branch. Other projects may contain the same name.
#[test]
fn a_download_after_stop_reads_the_saved_file_without_a_job_or_workspace_changes() {
    const TEST: &str = "a_download_after_stop_reads_the_saved_file_without_a_job_or_workspace_changes";
    if std::env::var("EARENDEL_TEST_STOPPED_FILE").is_err() {
        let dir = scratch("stopped-handover");
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args([TEST,"--nocapture"]).env("EARENDEL_TEST_STOPPED_FILE","1")
            .env("EARENDEL_PROJECTS_DIR",dir.join("Projects")).env("HOME",&dir).output().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(run.status.success(),"{}{}", String::from_utf8_lossy(&run.stdout),String::from_utf8_lossy(&run.stderr));
        return;
    }
    let initial = "Make an offline game. Deliver one self-contained file named last-light.html.";
    let owner = super::services::projects_dir().join(&pycompat::text::sha256_hex(b"test-pilot")[..24]);
    let root = owner.join("progetto-light");
    let records = owner.join(".earendel-jobs");
    let page = br#"<!doctype html><title>Last Light</title><script src="vendor/three-r128/three.min.js"></script>"#;
    std::fs::create_dir_all(&records).unwrap();
    for (name, bytes) in [("progetto-light/last-light.html",page.as_slice()),("progetto-light/build_check.js",b"setup".as_slice()),
        ("progetto-light/a/notes.txt",b"first"),("progetto-light/b/notes.txt",b"second"),
        ("progetto-light/src/a/b/c/d/e/mod.rs",b"pub const FUEL: u8 = 8;"),
        ("progetto-light/.gitignore",b"/target\n"),("progetto-light/.git/config",b"private"),
        ("progetto-light/.env",b"private"),("progetto-light/credentials.json",b"private"),
        ("progetto-light/Cargo.toml",b"[package]"),("progetto-light/assets/empty.txt",b""),
        ("progetto-light/target/debug/game",b"compiled binary"),("other/last-light.html",b"other chat"),("other/foreign.html",b"other chat")] {
        let file = owner.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file,bytes).unwrap();
    }
    for i in 0..45 {
        std::fs::write(root.join(format!("00-{i:02}.txt")), b"unrelated").unwrap();
    }
    let receipt = json!({"state":"cancelled","workspace_slug":"progetto-light","chat_id":"chat-a","user_message_id":"u1",
        "assistant_message_id":"a1","user_message_sha256":pycompat::text::sha256_hex(initial.as_bytes()),"user_parent_id":null});
    std::fs::write(records.join(format!("{}.json", pycompat::text::sha256_hex(b"a1"))), serde_json::to_vec(&receipt).unwrap()).unwrap();
    let before = folder_state(&owner);
    let cases = [("Give me only the existing last-light.html as a downloadable file.",None),
        ("Just give me the existing project as a ZIP file.",None),
        ("Mandami il progetto esistente in formato ZIP.",None),
        ("Send me only the existing notes.txt.",Some("relative path")),
        ("Just give me the file.",Some("Which project file")),
        ("Send me only the existing foreign.html.",Some("could not find"))];
    for (text, issue, cloud) in cases.into_iter().map(|(t, i)| (t, i, false))
        .chain([("Give me only the existing last-light.html as a downloadable file.", None, true),
            ("I would like to inspect last-light.html. Please attach it unchanged.", None, true)]) {
        let runtime = Taking::default();
        let dispatched = runtime.dispatched.clone();
        let asked = Arc::new(Mutex::new(0));
        let mut services = quiet_services();
        services.runtime = Box::new(runtime);
        services.route_model = Box::new(DeliveredRouting { root:None, asked:asked.clone(), archived:false });
        let chat = json!({"chat":{"history":{"currentId":"a2","messages":{
            "u1":{"id":"u1","role":"user","parentId":null,"content":initial},
            "a1":{"id":"a1","role":"assistant","parentId":"u1","done":true,"content":"Stopped."},
            "u2":{"id":"u2","role":"user","parentId":"a1","content":text},
            "a2":{"id":"a2","role":"assistant","parentId":"u2","done":false,"content":""}
        }}}});
        let uploaded = Arc::new(Mutex::new(Vec::new()));
        let (host,calls) = host_with(&owner.parent().unwrap().join("host"),services,Box::new(move |call| match (call.method.as_str(),call.path.as_str()) {
            ("GET","/api/v1/auths/") => ok(200,br#"{"id":"test-pilot"}"#),
            ("GET","/api/v1/chats/chat-a") => ok(200,&super::view::dumps(&chat)),
            ("POST","/api/v1/files/?process=false") => {
                let body=call.body.as_deref().unwrap();
                let start=body.windows(4).position(|w| w==b"\r\n\r\n").unwrap()+4;
                let end=body.windows(4).rposition(|w| w==b"\r\n--").unwrap();
                *uploaded.lock().unwrap()=body[start..end].to_vec();
                ok(200,br#"{"id":"download-light"}"#)
            },
            ("GET","/api/v1/files/download-light/content") => ok(200,&uploaded.lock().unwrap()),
            (_,path) if path.ends_with("/event") => ok(200,b"true"),
            _ => ok(200,b"{}"),
        }));
        let mut headers = Headers::from_iter([("authorization".to_string(),json!("Bearer test")),(crate::chat_agent::PROJECT_HEADER.into(),json!("1"))]);
        let mut request = follow_up("a2", "chat-a", text);
        let approval = if cloud {
            let model = "cloud/chatgpt/test";
            let account = crate::cloud_gate::account_key("test-pilot");
            headers.insert("x-earendel-expected-cloud-model".into(), json!(model));
            let mut body: Value = serde_json::from_slice(&request).unwrap();
            body["model"] = json!(model);
            request = super::view::dumps(&body);
            if text.starts_with("I would like") {
                headers.insert("x-earendel-local-handover".into(), json!("1"));
                None
            } else {
                let grant = crate::cloud_projects::turn::issue(&account, "a2", &root, model, crate::cloud_projects::turn::Scope::Existing, false, text).unwrap();
                headers.insert("x-earendel-project-grant".into(), json!(grant));
                Some((account, grant, model))
            }
        } else { None };
        let raw = run(&host,async {
            let writer = Writer::buffer();
            handle_completion(&host,&writer,"/api/chat/completions",&headers,request).await.unwrap();
            writer.written().await
        });
        assert!(String::from_utf8_lossy(&raw).contains("\"task_ids\": []"));
        if let Some((account, grant, model)) = approval {
            assert!(crate::cloud_projects::turn::target(&account, "a2", model, &grant, text).is_err(), "local delivery must close the single-use grant");
        }
        assert_eq!(*asked.lock().unwrap(),0);
        assert!(dispatched.lock().unwrap().is_empty());
        let calls = calls.lock().unwrap();
        let uploads: Vec<_> = calls.iter().filter(|c| c.method=="POST" && c.path.starts_with("/api/v1/files/")).collect();
        let saved = calls.iter().filter(|c| c.method=="POST" && c.path=="/api/v1/chats/chat-a")
            .filter_map(|c| serde_json::from_slice::<Value>(c.body.as_deref()?).ok())
            .map(|chat| chat["chat"]["history"]["messages"]["a2"].clone()).last().unwrap();
        if let Some(issue) = issue {
            assert!(uploads.is_empty());
            assert!(saved["content"].as_str().unwrap().contains(issue),"{saved}");
        } else {
            assert_eq!(uploads.len(),1);
            let body = uploads[0].body.as_deref().unwrap();
            let start = body.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            let end = body.windows(4).rposition(|w| w == b"\r\n--").unwrap();
            if text.to_lowercase().contains("zip") {
                // The archive is named in the answer's language, like its text (6a, 2026-12-04).
                let name = if text.starts_with("Mandami") { "progetto.zip" } else { "project.zip" };
                assert_eq!(saved["files"][0]["name"],name,"{text}");
                let archive = owner.parent().unwrap().join("download.zip");
                std::fs::write(&archive,&body[start..end]).unwrap();
                let verify = r#"import sys,zipfile
with zipfile.ZipFile(sys.argv[1]) as z:
 assert z.testzip() is None
 assert len(z.namelist()) == 53, z.namelist()
 assert z.read('src/a/b/c/d/e/mod.rs') == b'pub const FUEL: u8 = 8;'
 assert z.read('.gitignore') == b'/target\n'
 assert all(name not in z.namelist() for name in ['.git/config', '.env', 'credentials.json'])
 assert z.read('Cargo.toml') == b'[package]'
 assert z.read('assets/empty.txt') == b''
 assert 'target/debug/game' not in z.namelist() and 'foreign.html' not in z.namelist()
"#;
                let verified = std::process::Command::new("python3").args(["-I","-c",verify]).arg(archive).output().unwrap();
                assert!(verified.status.success(),"{}",String::from_utf8_lossy(&verified.stderr));
            } else {
                assert_eq!(&body[start..end],page);
                assert_eq!(saved["files"][0]["name"],"last-light.html");
            }
            assert_eq!(saved["files"][0]["id"],"download-light");
        }
        assert_eq!(folder_state(&owner), before);
        assert_eq!(std::fs::read(root.join("last-light.html")).unwrap(), page);
    }
}

#[test]
fn the_original_attachment_must_be_on_the_same_project_branch() {
    let owned = json!({"workspace_slug":"owned","user_message_id":"u1","assistant_message_id":"a1"});
    let interrupted = json!({"workspace_slug":"owned","user_message_id":"u2","assistant_message_id":"a2","unfinished":{"state":"cancelled"}});
    let messages = json!({"u2":{"id":"u2","parentId":"a1"},
        "a1":{"files":[{"type":"file","name":"map.pdf","id":"original","size":9,"url":"ignored"},
                       {"type":"image","url":"other"}]},
        "a2":{"files":[{"type":"file","id":"partial","name":"draft.pdf"}]},
        "sibling":{"files":[{"type":"file","id":"wrong","name":"branch.pdf"}]}});
    let cards = super::completion::original_cards(&interrupted, &messages, |previous| {
        assert_eq!(previous["parentId"], "a1");
        Some(owned.clone())
    });
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["id"], "original");
    assert!(cards[0].get("url").is_none());
    let wrong = json!({"workspace_slug":"elsewhere","assistant_message_id":"sibling"});
    assert!(super::completion::original_cards(&interrupted, &messages, |_| Some(wrong.clone())).is_empty());
    assert!(super::completion::original_cards(&interrupted, &messages, |_| Some(interrupted.clone())).is_empty());
}

/// A project of several files is handed over as one `progetto.zip` of its sources (not `build/`, not
/// the host's dot folders), with its page to open; its one file, as itself.
#[test]
fn a_project_of_several_files_is_handed_over_as_its_zip() {
    let dir = scratch("hand-over-zip");
    let root = dir.join("progetto-zip");
    for (path, text) in [("index.html", "<html></html>"), ("vendor/three.min.js", "var THREE={};"), ("build/test/shot.png", "png"), (".earendel/ARC.md", "notes")] {
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        std::fs::write(root.join(path), text).unwrap();
    }
    #[cfg(unix)]
    {
        let outside = dir.join("private.txt");
        std::fs::write(&outside, "outside").unwrap();
        std::os::unix::fs::symlink(outside, root.join("linked-secret.txt")).unwrap();
    }
    let (name, kind, data, count, page) = super::completion::hand_over_payload(&root, None, false).unwrap();
    assert_eq!((name.as_str(), kind, count, page.as_deref()), ("progetto.zip", "application/zip", 2, Some("index.html")));
    let listed = String::from_utf8_lossy(&data).to_string();
    assert!(listed.contains("index.html") && listed.contains("vendor/three.min.js") && !listed.contains("shot.png") && !listed.contains("ARC.md"), "{listed}");
    let (name, kind, data, _, page) = super::completion::hand_over_payload(&root, Some("index.html"), false).unwrap();
    assert_eq!((name.as_str(), kind, data.as_slice(), page.as_deref()), ("index.html", "text/html", b"<html></html>".as_slice(), Some("index.html")));
    assert!(super::completion::hand_over_payload(&root, Some("gone.html"), false).is_none());
    let too_large = std::fs::File::create(root.join("large.dat")).unwrap();
    too_large.set_len(32 * 1024 * 1024 + 1).unwrap();
    assert!(super::completion::hand_over_payload(&root, None, false).is_none(), "never deliver an archive missing an oversized source");
    let _ = std::fs::remove_dir_all(&dir);
}
