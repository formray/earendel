//! Rust tests named after the Python tests they replace (`tests/rust_port/task_loop/mapping.tsv`),
//! plus the test-isolation guard.

use crate::resident_model::io;
use std::path::PathBuf;

fn real_support() -> PathBuf {
    // The account's home, as the guard reads it (not $HOME).
    let home = unsafe {
        let pw = libc::getpwuid(libc::getuid());
        std::ffi::CStr::from_ptr((*pw).pw_dir).to_string_lossy().into_owned()
    };
    PathBuf::from(home).join("Library/Application Support/Earendel")
}

#[test]
fn isolation_is_on_in_unit_tests() {
    assert!(io::test_isolation());
}

#[test]
fn isolation_refuses_the_real_support_folder_in_every_spelling() {
    let real = real_support();
    for path in [
        real.clone(),
        real.join("native-project-access"),
        real.join("Projects/.earendel-routes.json"),
        real.join("Projects/../RuntimeDiagnostics"),
        PathBuf::from(real.to_string_lossy().to_uppercase()),
    ] {
        assert!(io::in_real_support(&path), "{}", path.display());
        assert!(io::guard_path(&path).is_err(), "{}", path.display());
    }
    let scratch = super::testing::scratch("isolation");
    assert!(!io::in_real_support(&scratch));
    assert!(io::guard_path(&scratch.join("Library/Application Support/Earendel")).is_ok());
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn isolation_stops_sessions_and_projects_resolvers_before_any_access() {
    let real = real_support();
    let host = earendel_sandbox::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let caught = std::panic::catch_unwind(|| {
        crate::developer_sessions::ProjectSessions::new(&real.join("Projects"), &real.join("native-project-access"), host, PathBuf::new())
    });
    assert!(caught.is_err());
    let caught = std::panic::catch_unwind(|| io::guard_support(&real.join("ChatSandboxes")));
    assert!(caught.is_err());
}

// ---------------------------------------------------------------------------------------------
// Ports of the Python tests that patch task_loop internals (names kept; see mapping.tsv)

use super::completion::{handle_completion, prepare_completion, route_entry};
use super::http::Exchanged;
use super::recall::{apply_decision, declare_message, file_proof, recall, verify_file_message, Declare};
use super::services::{Writer, *};
use super::state::{lock, Host, LocalFuture, Task, TraceRef, Turn, TurnRef};
use super::testing::{host_slow, host_with, ok, quiet_services, run, scratch, Call};
use super::turns::{begin_turn, cancel_turns, single_forward, stop_window};
use super::view::Headers;
use super::{monotonic, Res};
use earendel_core::reasoning::{CANCELLED, EXPIRED};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

type Calls = Arc<Mutex<Vec<Call>>>;

fn fixture(answer: impl Fn(&Call) -> Res<Exchanged> + Send + Sync + 'static) -> (Arc<Host>, Calls, PathBuf) {
    let dir = scratch("tests");
    let (host, calls) = host_with(&dir, quiet_services(), Box::new(answer));
    (host, calls, dir)
}

fn headers(pairs: &[(&str, &str)]) -> Headers {
    pairs.iter().map(|(k, v)| (k.to_string(), json!(v))).collect()
}

fn paths(calls: &Calls) -> Vec<String> {
    lock(calls).iter().map(|c| c.path.clone()).collect()
}

fn body_json(call: &Call) -> Value {
    serde_json::from_slice(call.body.as_deref().unwrap_or(b"null")).unwrap_or(Value::Null)
}

fn chat_turn(kind: &str, limit: f64, now: f64) -> TurnRef {
    Turn::new(
        json!({"cancelled": false, "pending_forward": false, "chat_id": "chat", "message_id": "asst",
               "auth": {"authorization": "Bearer test"}, "kind": kind, "verified": "", "deadline": now + limit,
               "started_at": now, "limit_s": limit, "plain_limit_s": limit, "phase": "attesa", "outcome": "", "notice": "", "settled": false,
               "window_id": ""}),
        true,
    )
}

fn saved_chat(content: &str, done: bool) -> Vec<u8> {
    super::view::dumps(&json!({"chat": {"history": {"messages": {"asst": {"role": "assistant", "content": content, "done": done, "output": []}}}}}))
}

fn saved_text(calls: &Calls) -> Option<String> {
    lock(calls)
        .iter()
        .find(|c| c.method == "POST" && c.path.starts_with("/api/v1/chats/") && !c.path.ends_with("/event") && c.body.is_some())
        .map(|c| body_json(c)["chat"]["history"]["messages"]["asst"]["content"].as_str().unwrap_or("").to_string())
}

/// The Python OutcomeTests' scripted Open WebUI: saved reply frames (the last repeats).
fn streamed(frames: Vec<(&'static str, bool)>) -> impl Fn(&Call) -> Res<Exchanged> + Send + Sync + 'static {
    let fetch = Mutex::new(0usize);
    move |call: &Call| {
        if call.method == "GET" && call.path.starts_with("/api/v1/chats/") {
            let mut n = lock(&fetch);
            let (content, done) = frames[(*n).min(frames.len() - 1)];
            *n += 1;
            return ok(200, &saved_chat(content, done));
        }
        if call.path.ends_with("/event") {
            return ok(200, b"true");
        }
        ok(200, br#"{"status": true}"#)
    }
}

// test_stability.CancelTests ------------------------------------------------------------------

#[test]
fn test_close_before_ack_cancels_late_provider_task() {
    let (host, calls, _dir) = fixture(|_| ok(200, br#"{"status":true}"#));
    run(&host, async {
        let entered = Arc::new(super::state::Event::new());
        let release = Arc::new(super::state::Event::new());
        let (e, r) = (entered.clone(), release.clone());
        let raw = br#"{"id":"msg","chat_id":"chat"}"#.to_vec();
        let h = host.clone();
        let call = tokio::task::spawn_local(async move {
            let hd = headers(&[("authorization", "Bearer test"), ("x-earendel-window", "window")]);
            single_forward(&h, &raw, || async move {
                e.set();
                r.wait().await;
                ok(200, br#"{"task_ids":["late"],"chat_id":"chat"}"#)
            }, Some(&hd), false, None)
            .await
        });
        entered.wait().await;
        let h2 = host.clone();
        let stop = tokio::task::spawn_local(async move { stop_window(&h2, "window").await });
        tokio::task::yield_now().await;
        release.set();
        call.await.unwrap().unwrap();
        let result = stop.await.unwrap().unwrap();
        assert_eq!(result["stopped"], json!(true));
    });
    assert_eq!(paths(&calls), vec!["/api/tasks/chat/chat/stop"]);
}

#[test]
fn test_other_windows_are_not_stopped() {
    let (host, calls, _dir) = fixture(|_| ok(200, br#"{"status":true}"#));
    run(&host, async {
        begin_turn(&host, "other", "chat", Some(&headers(&[("authorization", "Bearer test"), ("x-earendel-window", "other")])));
        assert_eq!(stop_window(&host, "mine").await.unwrap(), json!({"stopped": true, "turns": 0}));
        assert!(!host.active_get("other").unwrap().truthy("cancelled"));
    });
    assert!(lock(&calls).is_empty());
}

#[test]
fn test_provider_failure_is_not_success() {
    let (host, _calls, _dir) = fixture(|_| ok(401, b"{}"));
    run(&host, async {
        let (_, turn) = begin_turn(&host, "id", "chat", Some(&headers(&[("authorization", "Bearer expired"), ("x-earendel-window", "mine")])));
        turn.unwrap().set("pending_forward", json!(false));
        assert_eq!(stop_window(&host, "mine").await.unwrap()["stopped"], json!(false));
    });
}

// test_first_launch.DeliveryTests -------------------------------------------------------------

#[test]
fn test_auxiliary_generations_stay_off_on_existing_chats() {
    let (host, _calls, _dir) = fixture(|_| ok(200, b"{}"));
    let body = json!({"chat_id": "existing", "messages": [{"role": "user", "content": "Ciao"}],
                      "background_tasks": {"title_generation": true, "follow_up_generation": true, "tags_generation": true}});
    let prepared: Value = serde_json::from_slice(&prepare_completion(&host, &super::view::dumps(&body)).unwrap()).unwrap();
    assert_eq!(prepared["background_tasks"], json!({"title_generation": false, "follow_up_generation": false, "tags_generation": false}));
}

#[test]
fn test_replacement_is_saved_and_sent_to_the_window() {
    let (host, calls, _dir) = fixture(|c| {
        if c.method == "GET" {
            return ok(200, &super::view::dumps(&json!({"chat": {"history": {"messages": {"reply": {"content": "", "done": false, "output": [{"wrong": true}]}}}}})));
        }
        ok(200, b"true")
    });
    run(&host, async { assert!(declare_message(&host, "chat", "reply", &Headers::new(), "391", Declare::default()).await.unwrap()) });
    let calls = lock(&calls).clone();
    let saved = body_json(&calls[1])["chat"]["history"]["messages"]["reply"].clone();
    assert_eq!(saved["content"], json!("391"));
    assert_eq!(saved["output"][0]["content"][0]["text"], json!("391"));
    assert_eq!(saved["done"], json!(true));
    assert_eq!(calls[2].path, "/api/v1/chats/chat/messages/reply/event");
    assert_eq!(body_json(&calls[2]), json!({"type": "chat:completion", "data": {"content": "391", "output": saved["output"], "done": true}}));
}

#[test]
fn test_correct_calculation_is_published_after_provider_shutdown() {
    // Python replaces stop_provider/declare_message; here the turn owns a chat and the upstream
    // acknowledges both, so the order of the requests is the observable.
    let (host, calls, _dir) = fixture(|c| {
        if c.path.ends_with("/stop") {
            return ok(200, br#"{"status": true}"#);
        }
        if c.method == "GET" {
            return ok(200, &super::view::dumps(&json!({"chat": {"history": {"messages": {"reply": {"content": "391"}}}}})));
        }
        ok(200, b"true")
    });
    let turn = Turn::new(json!({"kind": "calculation", "chat_id": "chat", "auth": {"authorization": "Bearer t"}}), true);
    run(&host, async {
        let decided = json!({"text": "391", "outcome": "risposta", "accept": true, "replaced": false});
        apply_decision(&host, &turn, &Headers::new(), "chat", "reply", Some(&json!({"content": "391"})), &decided).await.unwrap();
    });
    let p = paths(&calls);
    assert_eq!(p[0], "/api/tasks/chat/chat/stop");
    assert_eq!(&p[1..], &["/api/v1/chats/chat", "/api/v1/chats/chat", "/api/v1/chats/chat/messages/reply/event"]);
    assert_eq!(turn.get("outcome"), json!("risposta"));
}

#[test]
fn test_refused_save_does_not_emit_success() {
    let (host, calls, _dir) = fixture(|_| ok(401, b"{}"));
    run(&host, async { assert!(!declare_message(&host, "chat", "reply", &Headers::new(), "391", Declare::default()).await.unwrap()) });
    assert_eq!(lock(&calls).len(), 1);
}

#[test]
fn test_ordinary_final_response_remounts_text_and_preserves_tool_receipts() {
    let original = json!([
        {"type": "reasoning", "id": "reason", "summary": []},
        {"type": "function_call", "id": "call", "call_id": "tool-1", "name": "lookup"},
        {"type": "function_call_output", "call_id": "tool-1", "output": "result"},
        {"type": "message", "id": "msg_stream", "status": "completed", "role": "assistant", "content": [{"type": "output_text", "text": "TRACE-OK"}]},
    ]);
    let chat = Arc::new(Mutex::new(json!({"history": {"messages": {"reply": {"content": "TRACE-OK", "done": true, "output": original,
        "files": [{"id": "existing"}], "usage": {"total_tokens": 7}}}}})));
    let events: Arc<Mutex<Vec<Value>>> = Arc::default();
    let (c2, e2) = (chat.clone(), events.clone());
    let (host, calls, _dir) = fixture(move |c| {
        if c.path.ends_with("/stop") {
            return ok(200, br#"{"status": true}"#);
        }
        if c.method == "GET" {
            return ok(200, &super::view::dumps(&json!({"chat": lock(&c2).clone()})));
        }
        let payload = body_json(c);
        if c.path.ends_with("/event") {
            lock(&e2).push(payload);
        } else {
            *lock(&c2) = payload["chat"].clone();
        }
        ok(200, b"true")
    });
    let turn = Turn::new(json!({"kind": "ordinary", "chat_id": "chat", "auth": {"authorization": "Bearer t"}}), true);
    run(&host, async {
        let message = lock(&chat)["history"]["messages"]["reply"].clone();
        let decided = json!({"text": "TRACE-OK", "outcome": "risposta", "accept": true, "replaced": false});
        assert!(apply_decision(&host, &turn, &Headers::new(), "chat", "reply", Some(&message), &decided).await.unwrap());
        let saved = lock(&chat)["history"]["messages"]["reply"].clone();
        assert_eq!(saved["output"].as_array().unwrap()[..3], original.as_array().unwrap()[..3]);
        assert_eq!(saved["output"][3]["content"], original[3]["content"]);
        assert_eq!(saved["output"][3]["id"], json!("reply:final:3"));
        assert_eq!(saved["files"], json!([{"id": "existing"}]));
        assert_eq!(saved["usage"], json!({"total_tokens": 7}));
        assert_eq!(lock(&events)[0]["data"]["output"], saved["output"]);
        assert_eq!(lock(&events).len(), 1);
        declare_message(&host, "chat", "reply", &Headers::new(), "TRACE-OK", Declare { preserve_output: true, ..Default::default() }).await.unwrap();
        let ev = lock(&events).clone();
        assert_eq!(ev[1], ev[0]);
        assert_eq!(lock(&chat)["history"]["messages"].as_object().unwrap().len(), 1);
    });
    assert_eq!(paths(&calls).iter().filter(|p| p.ends_with("/stop")).count(), 1);
}

#[test]
fn test_stop_wins_over_final_response_and_publication_errors_fail() {
    for (cancelled, published) in [(true, true), (false, false)] {
        let turn = Turn::new(json!({"kind": "ordinary", "chat_id": "chat", "auth": {"authorization": "Bearer t"}}), true);
        let t2 = turn.clone();
        let (host, calls, _dir) = fixture(move |c| {
            if c.path.ends_with("/stop") {
                t2.set("cancelled", json!(cancelled));
                return ok(200, br#"{"status": true}"#);
            }
            if c.method == "GET" {
                return ok(200, &super::view::dumps(&json!({"chat": {"history": {"messages": {"reply": {"content": "OK"}}}}})));
            }
            ok(200, if published { b"true" } else { b"false" })
        });
        run(&host, async {
            let decided = json!({"text": "OK", "outcome": "risposta", "accept": true});
            assert!(!apply_decision(&host, &turn, &Headers::new(), "chat", "reply", Some(&json!({"content": "OK"})), &decided).await.unwrap());
        });
        if cancelled {
            assert_eq!(paths(&calls), vec!["/api/tasks/chat/chat/stop"]);
        } else {
            assert_eq!(turn.get("outcome"), json!("fallita"));
        }
    }
}

// test_reasoning ----------------------------------------------------------------------------

/// Founder, 2026-11-29: a slow model is never cut, only a dead engine is. The recall budget cut every
/// turn once it had run that long (the 9 h ceiling plus 15 minutes), however its deadline had moved:
/// that expectation pinned the defect. Now only the turn's own deadline ends it; the budget stands in
/// for a turn that has none.
#[test]
fn test_a_turn_whose_deadline_moves_is_never_cut_by_the_recall_budget() {
    use super::recall::turn_due;
    let budget = super::recall_budget() as f64;
    assert!(!turn_due(Some(10.0 * budget + 60.0), 0.0, 10.0 * budget, budget), "deadline ahead: not due however long it ran");
    assert!(turn_due(Some(100.0), 0.0, 100.0, budget), "deadline passed: due");
    assert!(!turn_due(None, 0.0, budget - 1.0, budget) && turn_due(None, 0.0, budget, budget), "no deadline: the budget");
}

#[test]
fn test_wrong_number_is_replaced_by_the_calculator() {
    let (host, calls, _dir) = fixture(streamed(vec![("105", true)]));
    let now = monotonic();
    let turn = chat_turn("calculation", 20.0, now);
    turn.update(&[("verified", json!("55")), ("phase", json!("calcolo"))]);
    run(&host, async {
        let body = json!({"id": "asst", "messages": [{"role": "user", "content": "Quanto fa 5 per 11?"}]});
        recall(host.clone(), body, headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), turn.clone(), Task::new()).await.unwrap();
    });
    assert_eq!(saved_text(&calls).as_deref(), Some("55"));
    assert_eq!(turn.get("outcome"), json!("risposta"));
}

#[test]
fn test_expired_request_is_declared_and_stops() {
    let (host, calls, _dir) = fixture(streamed(vec![("ancora", false)]));
    let now = monotonic();
    let turn = chat_turn("analysis", -1.0, now - 129.0);
    turn.set("deadline", pycompat::json::float(now - 1.0));
    run(&host, async {
        recall(host.clone(), json!({"id": "asst"}), headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), turn.clone(), Task::new()).await.unwrap();
    });
    assert_eq!(turn.get("outcome"), json!("scaduta"));
    assert_eq!(turn.get("notice"), json!(EXPIRED));
    assert_eq!(saved_text(&calls).as_deref(), Some(EXPIRED));
    assert!(paths(&calls).iter().any(|p| p.ends_with("/stop")));
}

fn fast(host: &Host) {
    *lock(&host.polls) = (0.02, 0.02);
}

#[test]
fn test_an_answer_still_streaming_is_not_cut_at_the_first_limit() {
    let words = ["Il", "Il codice", "Il codice riportato", "Il codice riportato nel", "Il codice riportato nel documento",
                 "Il codice riportato nel documento è", "Il codice riportato nel documento è A-17"];
    let mut frames: Vec<(&'static str, bool)> = words.iter().flat_map(|w| std::iter::repeat_n((*w, false), 3)).collect();
    frames.push(("Il codice riportato nel documento è A-17 pagina.", true));
    let (host, calls, _dir) = fixture(streamed(frames));
    fast(&host);
    let now = monotonic();
    let turn = chat_turn("extraction", 0.3, now);
    let started = monotonic();
    run(&host, async {
        recall(host.clone(), json!({"id": "asst"}), headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), turn.clone(), Task::new()).await.unwrap();
    });
    assert!(monotonic() - started > 0.3);
    assert_eq!(turn.get("outcome"), json!("risposta"));
    assert!(!saved_text(&calls).unwrap_or_default().contains(EXPIRED));
}

#[test]
fn test_a_stalled_answer_is_shown_as_it_was_and_declared_incomplete() {
    let (host, calls, _dir) = fixture(streamed(vec![("Ecco lo script:\n\n```python\nimport csv\n", false)]));
    fast(&host);
    let now = monotonic();
    // Python shortens LIMIT_S to 0.3 s; here the turn's own limit is 0.3 s: the answer stops growing
    // and nothing else holds it, so it expires 0.3 s after its last growth.
    let turn = chat_turn("analysis", 0.3, now);
    run(&host, async {
        recall(host.clone(), json!({"id": "asst"}), headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), turn.clone(), Task::new()).await.unwrap();
    });
    assert_eq!(turn.get("outcome"), json!("scaduta"));
    let saved = saved_text(&calls).unwrap();
    assert!(saved.starts_with("Ecco lo script:\n\n```python\nimport csv\n```"), "{saved}");
    assert!(saved.contains("Risposta incompleta"));
    assert!(paths(&calls).iter().any(|p| p.ends_with("/stop")));
    assert!(!turn.str("notice").contains("Ecco lo script"));
}

/// Open WebUI with one tool call of the reply still running for the first `running` fetches, then its
/// output and `answer`; `/api/tasks/chat/chat` lists the reply's task while `alive` says so.
fn slow_tool(running: usize, answer: &'static str, alive: bool) -> impl Fn(&Call) -> Res<Exchanged> + Send + Sync + 'static {
    let fetch = Mutex::new(0usize);
    move |call: &Call| {
        if call.method == "GET" && call.path == "/api/tasks/chat/chat" {
            return ok(200, if alive { br#"{"task_ids": ["task-1"]}"# } else { br#"{"task_ids": []}"# });
        }
        if call.method == "GET" && call.path.starts_with("/api/v1/chats/") {
            let mut n = lock(&fetch);
            *n += 1;
            let call_item = json!({"type": "function_call", "call_id": "c1", "name": "fetch_url", "status": "in_progress"});
            let message = if *n <= running {
                json!({"role": "assistant", "content": "", "done": false, "output": [call_item]})
            } else {
                json!({"role": "assistant", "content": answer, "done": true, "output": [
                    {"type": "function_call", "call_id": "c1", "name": "fetch_url", "status": "completed"},
                    {"type": "function_call_output", "call_id": "c1", "status": "completed", "output": "page"},
                    {"type": "message", "content": [{"type": "output_text", "text": answer}]}]})
            };
            return ok(200, &super::view::dumps(&json!({"chat": {"history": {"messages": {"asst": message}}}})));
        }
        if call.path.ends_with("/event") {
            return ok(200, b"true");
        }
        ok(200, br#"{"status": true}"#)
    }
}

/// Review of 3799c06a: while an Open WebUI tool ran (a slow fetch_url, a search) the engine held no
/// request, so the turn expired at its silence limit and a slow tool cut the answer. A tool call that has
/// not returned, while Open WebUI still runs the reply's task, is work in progress: the turn waits.
#[test]
fn test_a_slow_tool_that_open_webui_still_runs_does_not_cut_the_answer() {
    let (host, calls, _dir) = fixture(slow_tool(40, "La pagina dice 42.", true));
    fast(&host);
    let turn = chat_turn("analysis", 0.3, monotonic());
    let started = monotonic();
    run(&host, async {
        recall(host.clone(), json!({"id": "asst"}), headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), turn.clone(), Task::new()).await.unwrap();
    });
    assert!(monotonic() - started > 0.6, "the tool ran past the limit: {}", monotonic() - started);
    assert_eq!(turn.get("outcome"), json!("risposta"), "{}", turn.str("notice"));
    assert!(paths(&calls).iter().any(|p| p == "/api/tasks/chat/chat"), "Open WebUI was asked whether it still runs the reply");
}

/// The same tool call when Open WebUI no longer runs the reply (its task is gone): nothing holds the
/// turn, it expires at its limit and says the tool was no longer running, with what to do.
#[test]
fn test_a_tool_open_webui_no_longer_runs_expires_and_says_so() {
    let (host, calls, _dir) = fixture(slow_tool(usize::MAX, "", false));
    fast(&host);
    let turn = chat_turn("analysis", 0.3, monotonic());
    run(&host, async {
        recall(host.clone(), json!({"id": "asst"}), headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), turn.clone(), Task::new()).await.unwrap();
    });
    assert_eq!(turn.get("outcome"), json!("scaduta"));
    let saved = saved_text(&calls).unwrap();
    assert!(saved.contains("1 strumento") && saved.contains("non era più in corso") && saved.contains("Invia di nuovo"), "{saved}");
}

#[test]
fn test_reasoning_that_never_answers_expires_with_what_happened() {
    let (host, calls, _dir) = fixture(streamed(vec![("<details type=\"reasoning\" done=\"false\">\n<summary>Thinking…</summary>\n&gt; Devo scrivere il programma...\n</details>", false)]));
    fast(&host);
    let turn = chat_turn("analysis", 0.3, monotonic());
    run(&host, async {
        recall(host.clone(), json!({"id": "asst"}), headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), turn.clone(), Task::new()).await.unwrap();
    });
    assert_eq!(turn.get("outcome"), json!("scaduta"));
    let saved = saved_text(&calls).unwrap();
    assert!(saved.contains("ragionando"));
    assert!(!saved.contains("Devo scrivere"));
}

/// A saved reply after two native tool calls (as Open WebUI keeps it): `done` and the text given.
fn after_two_tools(text: &str, done: bool) -> Value {
    json!({"role": "assistant", "content": text, "done": done, "output": [
        {"type": "function_call", "call_id": "c1", "name": "query_knowledge_files", "status": "completed"},
        {"type": "function_call_output", "call_id": "c1", "status": "completed", "output": [{"type": "input_text", "text": "..."}]},
        {"type": "function_call", "call_id": "c2", "name": "query_knowledge_files", "status": "completed"},
        {"type": "function_call_output", "call_id": "c2", "status": "completed", "output": [{"type": "input_text", "text": "..."}]},
        {"type": "message", "role": "assistant", "status": "completed", "content": [{"type": "output_text", "text": text}]}
    ]})
}

fn saved_reply(message: Value) -> impl Fn(&Call) -> Res<Exchanged> + Send + Sync + 'static {
    move |call: &Call| {
        if call.method == "GET" && call.path.starts_with("/api/v1/chats/") {
            return ok(200, &super::view::dumps(&json!({"chat": {"history": {"messages": {"asst": message.clone()}}}})));
        }
        if call.path.ends_with("/event") {
            return ok(200, b"true");
        }
        ok(200, br#"{"status": true}"#)
    }
}

/// Live final27c (2026-11-02, `utenze-2023-2025.csv`): Heavy answered three times in 44 s, two
/// native tools ran, then Open WebUI closed the reply with no text; the host waited until the
/// 150 s limit and said only "scaduta". A closed reply with nothing visible ends the turn at once.
#[test]
fn test_a_reply_closed_without_text_ends_at_once_and_says_so() {
    let (host, calls, _dir) = fixture(saved_reply(after_two_tools("", true)));
    fast(&host);
    let turn = chat_turn("analysis", 5.0, monotonic());
    let started = monotonic();
    run(&host, async {
        recall(host.clone(), json!({"id": "asst"}), headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), turn.clone(), Task::new()).await.unwrap();
    });
    assert!(monotonic() - started < 2.0, "waited {:.1} s for a reply already closed", monotonic() - started);
    assert_eq!(turn.get("outcome"), json!("fallita"));
    let saved = saved_text(&calls).unwrap();
    assert!(saved.contains("senza scrivere una risposta") && saved.contains("2 strumenti"), "{saved}");
    assert_eq!(turn.str("notice"), saved);
}

/// Live final27w (2026-11-03 03:40, `utenze-r093e.csv`): Heavy read 1,954 tokens, wrote 4 and stopped;
/// Open WebUI closed the reply empty, no tool ran, and the person read «Arc ha terminato senza
/// scrivere una risposta» 14 s later. A reply closed empty before any tool is asked once more, in the
/// same message; only a second empty close is the failure.
#[test]
fn test_a_reply_closed_empty_before_any_tool_is_asked_once_more() {
    let empty = json!({"role": "assistant", "content": "", "done": true, "output": []});
    let answer = json!({"role": "assistant", "content": "2023: 2.422,49 €; 2024: 2.116,90 €; 2025: 2.015,83 €", "done": true, "output": []});
    let asked = Arc::new(Mutex::new(0usize));
    let seen = asked.clone();
    let (host, calls, _dir) = fixture(move |call: &Call| {
        if call.method == "POST" && call.path == "/api/chat/completions" {
            *lock(&seen) += 1;
            return ok(200, br#"{"status": true, "task_id": "t2"}"#);
        }
        if call.method == "GET" && call.path.starts_with("/api/v1/chats/") {
            let reply = if *lock(&seen) == 0 { empty.clone() } else { answer.clone() };
            return ok(200, &super::view::dumps(&json!({"chat": {"history": {"messages": {"asst": reply}}}})));
        }
        if call.path.ends_with("/event") {
            return ok(200, b"true");
        }
        ok(200, br#"{"status": true}"#)
    });
    fast(&host);
    let turn = chat_turn("analysis", 30.0, monotonic());
    run(&host, async {
        recall(host.clone(), json!({"id": "asst", "messages": [{"role": "user", "content": "Quanto ho speso per anno?"}]}),
               headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), turn.clone(), Task::new()).await.unwrap();
    });
    assert_eq!(*lock(&asked), 1, "asked once more, in the same message: {:?}", paths(&calls));
    assert_eq!(turn.get("outcome"), json!("risposta"));
    assert!(!saved_text(&calls).unwrap_or_default().contains("senza scrivere"));
}

/// Asked once more and closed empty again: the turn ends at once and says so, never a third time.
#[test]
fn test_a_reply_closed_empty_twice_ends_and_says_so() {
    let asked = Arc::new(Mutex::new(0usize));
    let seen = asked.clone();
    let (host, calls, _dir) = fixture(move |call: &Call| {
        if call.method == "POST" && call.path == "/api/chat/completions" {
            *lock(&seen) += 1;
            return ok(200, br#"{"status": true}"#);
        }
        if call.method == "GET" && call.path.starts_with("/api/v1/chats/") {
            // Each attempt saves its own empty reply (a new output id), as Open WebUI does.
            let reply = json!({"role": "assistant", "content": "", "done": true, "output": [], "attempt": *lock(&seen)});
            return ok(200, &super::view::dumps(&json!({"chat": {"history": {"messages": {"asst": reply}}}})));
        }
        if call.path.ends_with("/event") {
            return ok(200, b"true");
        }
        ok(200, br#"{"status": true}"#)
    });
    fast(&host);
    let turn = chat_turn("analysis", 30.0, monotonic());
    let started = monotonic();
    run(&host, async {
        recall(host.clone(), json!({"id": "asst"}), headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), turn.clone(), Task::new()).await.unwrap();
    });
    // The second empty close counts after 10 s unchanged (ASK_AGAIN_S), well before the 30 s limit.
    assert!(monotonic() - started < 15.0, "waited {:.1} s", monotonic() - started);
    assert_eq!(*lock(&asked), 1, "never a third attempt");
    assert_eq!(turn.get("outcome"), json!("fallita"));
    assert!(saved_text(&calls).unwrap().contains("senza scrivere una risposta"));
}

/// The same reply still open at the limit: the notice says tools ran and no answer was written.
#[test]
fn test_tools_that_never_lead_to_an_answer_expire_with_what_happened() {
    let (host, calls, _dir) = fixture(saved_reply(after_two_tools("", false)));
    fast(&host);
    let turn = chat_turn("analysis", 0.3, monotonic());
    run(&host, async {
        recall(host.clone(), json!({"id": "asst"}), headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), turn.clone(), Task::new()).await.unwrap();
    });
    assert_eq!(turn.get("outcome"), json!("scaduta"));
    let saved = saved_text(&calls).unwrap();
    assert!(saved.contains("2 strumenti") && saved.contains("non aveva ancora scritto"), "{saved}");
}

#[test]
fn an_unsaved_file_notice_uses_the_request_language() {
    for english in [false, true] {
        let reply = saved_reply(json!({"role": "assistant", "content": "OK", "done": true, "output": []}));
        let (host, calls, _dir) = fixture(move |call: &Call| {
            match (call.method.as_str(), call.path.as_str()) {
                ("GET", "/api/tasks/chat/chat") => ok(200, br#"{"task_ids":[]}"#),
                ("POST", "/api/chat/completions") => ok(200, br#"{"task_ids":["recovery"]}"#),
                _ => reply(call),
            }
        });
        let turn = chat_turn("analysis", 5.0, monotonic());
        turn.add_provider_tasks(["first".to_string()]);
        turn.update(&[("english", json!(english)), ("file_contract", json!({"operation": "write_file", "suffix": ".txt"}))]);
        earendel_i18n::in_language(!english, || run(&host, async {
            recall(host.clone(), json!({"id": "asst", "messages": []}), headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), turn.clone(), Task::new()).await.unwrap();
        }));
        assert!(paths(&calls).iter().any(|path| path == "/api/chat/completions"), "one attempt to recover the file");
        let expected = earendel_i18n::in_language(english, || crate::language::tr(earendel_core::file_contract::FILE_FAILURE));
        assert_eq!(saved_text(&calls).as_deref(), Some(expected));
    }
}

/// A closed reply with its answer is still accepted as before.
#[test]
fn test_a_closed_reply_with_text_after_tools_is_the_answer() {
    let (host, _calls, _dir) = fixture(saved_reply(after_two_tools("2023: 2064,54 €", true)));
    fast(&host);
    let turn = chat_turn("analysis", 5.0, monotonic());
    run(&host, async {
        recall(host.clone(), json!({"id": "asst"}), headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), turn.clone(), Task::new()).await.unwrap();
    });
    assert_eq!(turn.get("outcome"), json!("risposta"));
}

#[test]
fn test_cancel_stops_the_wait() {
    let dir = scratch("cancel");
    let fetches = Mutex::new(0usize);
    let (host, _calls) = host_slow(
        &dir,
        quiet_services(),
        Box::new(|c| if c.path.ends_with("/stop") { ok(200, br#"{"status": true}"#) } else { ok(200, b"{}") }),
        Box::new(move |c| {
            if c.path.ends_with("/stop") {
                return 0.0;
            }
            let mut n = lock(&fetches);
            *n += 1;
            if *n == 1 { 30.0 } else { 0.0 }
        }),
    );
    let started = monotonic();
    let turn = chat_turn("analysis", 120.0, monotonic());
    turn.set("window_id", json!("11111111-1111-1111-1111-111111111111"));
    run(&host, async {
        host.active_set("asst", turn.clone());
        let task = Task::new();
        turn.set_task(Some(task.clone()));
        let (h, t, tk) = (host.clone(), turn.clone(), task.clone());
        let watcher = tokio::task::spawn_local(async move {
            let r = recall(h, json!({"id": "asst"}), headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), t, tk.clone()).await;
            tk.finish(matches!(r, Ok(true)));
            r
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let result = stop_window(&host, "11111111-1111-1111-1111-111111111111").await.unwrap();
        assert!(watcher.await.unwrap().unwrap(), "CancelledError re-raised");
        assert_eq!(turn.get("outcome"), json!("annullata"));
        assert_eq!(turn.get("notice"), json!(CANCELLED));
        assert!(result["stopped"] == json!(true) || turn.truthy("cancelled"));
    });
    assert!(monotonic() - started < 2.0);
}

/// Tester 2026-11-30 (B2): quitting mid-job left only «Request cancelled.» in the chat, over the job's own
/// closing. The window's stop keeps a project job's closing once the job wrote it, and names the quit.
#[test]
fn quitting_keeps_a_project_jobs_own_closing() {
    let turn = chat_turn("analysis", 120.0, monotonic());
    assert!(!super::turns::closed_by_its_job(&turn), "a chat turn gets the bare notice");
    turn.set("developer_contract", json!({"request": "x"}));
    assert!(!super::turns::closed_by_its_job(&turn), "a job that could not write its closing gets the notice");
    turn.set("developer_terminal_ack", json!(true));
    assert!(super::turns::closed_by_its_job(&turn), "the job's closing stays");
    // Through the quit's own path: the bare notice is declared only when the job wrote no closing.
    for acked in [true, false] {
        let (host, calls, _dir) = fixture(|_| ok(200, b"{}"));
        let job = chat_turn("analysis", 120.0, monotonic());
        job.set("window_id", json!("11111111-1111-1111-1111-111111111111"));
        job.set("developer_contract", json!({"request": "x"}));
        job.set("developer_terminal_ack", json!(acked));
        run(&host, async {
            host.active_set("job", job.clone());
            let _ = stop_window(&host, "11111111-1111-1111-1111-111111111111").await;
        });
        assert_eq!(job.get("developer_failure_reason"), json!("window_closed"));
        let declared = paths(&calls).iter().any(|p| p.starts_with("/api/v1/chats/chat"));
        assert_eq!(declared, !acked, "bare notice declared: {declared} with the job's closing acknowledged: {acked} ({:?})", paths(&calls));
    }
    assert_eq!(crate::task_loop::recall::project_ending("cancelled", "window_closed"),
               Some(crate::language::pick("Earendel è stato chiuso mentre Arc lavorava, e il lavoro si è fermato.",
                                          "Earendel was closed while Arc was working, so the work stopped.")));
}

#[test]
fn test_progress_has_kind_and_limit_without_the_question() {
    let now = monotonic();
    let turn = json!({"kind": "analysis", "phase": "pensiero", "outcome": "", "notice": "", "started_at": now - 2.0, "limit_s": 120});
    let view = super::handle::progress_of(&turn, monotonic(), None);
    assert_eq!(view["kind"], json!("analysis"));
    assert_eq!(view["limit_s"], json!(120));
    assert!(view["elapsed_ms"].as_i64().unwrap() > 0);
    assert!(view.get("question").is_none());
    assert!(view["label"].as_str().unwrap().to_lowercase().contains("ragionando"));
}

// test_runtime_diagnostics.IntegrationTests ---------------------------------------------------

#[test]
fn test_error_then_success_and_cancel_then_success() {
    let (host, _calls, dir) = fixture(|_| ok(200, b"{}"));
    run(&host, async {
        let raw = br#"{"id":"private-message","chat_id":"private-chat","model":"qwen3.5:9b"}"#.to_vec();
        let failed = single_forward(&host, &raw, || async { Err(super::Fail::timeout()) }, None, true, None).await;
        assert!(failed.is_err_and(|e| e.kind == "TimeoutError"));
        single_forward(&host, &raw, || async { ok(200, b"{}") }, None, true, None).await.unwrap();
        let (_, turn) = begin_turn(&host, "cancel", "private-chat", None);
        *lock(&turn.unwrap().diagnostics) = Some(host.new_trace(None));
        cancel_turns(&host, "chat", "private-chat");
        single_forward(&host, &raw, || async { ok(200, b"{}") }, None, true, None).await.unwrap();
    });
    let (events, _) = lock(&host.diagnostics.store).read(&crate::runtime_diagnostics::NativeSeams).unwrap();
    let outcomes: Vec<String> = events
        .iter()
        .filter(|e| e.iter().any(|(k, v)| k == "event" && matches!(v, earendel_data::pyjson::Val::Str(s) if s == "terminal")))
        .filter_map(|e| e.iter().find(|(k, _)| k == "outcome").map(|(_, v)| v.as_str().unwrap_or("").to_string()))
        .collect();
    assert_eq!(outcomes, vec!["timed_out", "unobservable", "cancelled", "unobservable"]);
    let text = std::fs::read_to_string(dir.join("events.jsonl")).unwrap_or_default();
    assert!(!text.contains("private"));
}

#[test]
fn test_duplicate_and_partial_export_during_request() {
    let (host, _calls, _dir) = fixture(|_| ok(200, b"{}"));
    run(&host, async {
        let entered = Arc::new(super::state::Event::new());
        let release = Arc::new(super::state::Event::new());
        let raw = br#"{"id":"same","chat_id":"private"}"#.to_vec();
        let sender = |e: Arc<super::state::Event>, r: Arc<super::state::Event>| move || async move {
            e.set();
            r.wait().await;
            ok(200, b"{}")
        };
        let (h1, h2, r1, r2) = (host.clone(), host.clone(), raw.clone(), raw.clone());
        let s1 = sender(entered.clone(), release.clone());
        let a = tokio::task::spawn_local(async move { single_forward(&h1, &r1, s1, None, true, None).await });
        entered.wait().await;
        let s2 = sender(entered.clone(), release.clone());
        let b = tokio::task::spawn_local(async move { single_forward(&h2, &r2, s2, None, true, None).await });
        tokio::task::yield_now().await;
        release.set();
        a.await.unwrap().unwrap();
        b.await.unwrap().unwrap();
    });
    let (events, _) = lock(&host.diagnostics.store).read(&crate::runtime_diagnostics::NativeSeams).unwrap();
    let forwards = events.iter().filter(|e| e.iter().any(|(k, v)| k == "event" && matches!(v, earendel_data::pyjson::Val::Str(s) if s == "forward"))).count();
    assert_eq!(forwards, 1);
}

// test_heavy_discovery.HeavyAdmissionTests ----------------------------------------------------

struct Absent(Value);

impl HeavyStatus for Absent {
    fn installed(&self) -> Res<Value> {
        Ok(self.0.clone())
    }
    fn status(&self, _details: bool) -> Res<Value> {
        Ok(json!({"installed": self.0}))
    }
}

#[test]
fn test_absent_and_unobservable_are_rejected_before_provider_or_tools() {
    for installed in [json!(false), Value::Null] {
        let dir = scratch("heavy");
        let mut services = quiet_services();
        services.heavy = Box::new(Absent(installed));
        let (host, calls) = host_with(&dir, services, Box::new(|_| ok(200, b"{}")));
        let written = run(&host, async {
            let writer = Writer::buffer();
            let raw = super::view::dumps(&json!({"model": crate::heavy_model::MODEL}));
            handle_completion(&host, &writer, "/api/chat/completions", &Headers::new(), raw).await.unwrap();
            writer.written().await
        });
        assert!(String::from_utf8_lossy(&written).starts_with("HTTP/1.1 409"));
        assert!(lock(&calls).is_empty(), "no provider, no tools");
    }
}

#[test]
fn unavailable_heavy_can_only_redeliver_the_current_owners_saved_attachment() {
    if std::env::var_os("EARENDEL_TEST_ABSENT_RECEIPT").is_none() {
        let dir = scratch("absent-receipt-home");
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["unavailable_heavy_can_only_redeliver", "--nocapture"])
            .env("EARENDEL_TEST_ABSENT_RECEIPT", "1")
            .env("EARENDEL_PROJECTS_DIR", dir.join("Projects")).env("HOME", &dir).output().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(run.status.success(), "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
        return;
    }
    for case in ["saved", "different owner", "sibling receipt", "missing bytes", "forged card", "new work", "finished reply"] {
        let dir = scratch("heavy-receipt");
        let text = if case == "new work" { "Change the colors, then send the last version." } else { "Send the last finished version again." };
        let direct = json!({"id":"u","parentId":"ancestor","role":"user","content":text});
        let file = json!({"id":"saved-file","name":"game.zip","type":"file","size":3});
        let history = json!({"currentId":"reply","messages":{
            "ancestor":{"id":"ancestor","role":"assistant","files":if ["sibling receipt","forged card"].contains(&case) {json!([])} else {json!([file])}},
            "sibling":{"id":"sibling","role":"assistant","files":[file]},
            "u":direct,"reply":{"id":"reply","parentId":"u","role":"assistant","done":case == "finished reply"}}});
        let chat = Arc::new(Mutex::new(json!({"history":history})));
        let saved = chat.clone();
        let mut services = quiet_services();
        services.heavy = Box::new(Absent(json!(false)));
        let (host, calls) = host_with(&dir, services, Box::new(move |call| match (call.method.as_str(),call.path.as_str()) {
            ("GET","/api/v1/auths/") => ok(200,br#"{"id":"owner"}"#),
            ("GET","/api/v1/chats/chat") => ok(200,&super::view::dumps(&json!({"user_id":if case=="different owner" {"other"} else {"owner"}, "chat":lock(&saved).clone()}))),
            ("GET","/api/v1/files/saved-file/content") if case == "missing bytes" => ok(404,b""),
            ("GET","/api/v1/files/saved-file/content") => ok(200,b"zip"),
            ("POST","/api/v1/chats/chat") => {
                let body: Value = serde_json::from_slice(call.body.as_ref().unwrap()).unwrap();
                *lock(&saved) = body["chat"].clone();
                ok(200,b"{}")
            }
            ("POST","/earendel/jobs/declare") => {
                assert_eq!(serde_json::from_slice::<Value>(call.body.as_ref().unwrap()).unwrap()["ids"],json!([]));
                ok(200,b"true")
            }
            ("POST","/api/v1/chats/chat/messages/reply/event") => ok(200,b"true"),
            _ => panic!("unexpected service call {case}: {}",call.path),
        }));
        let mut body = json!({"id":"reply","chat_id":"chat","model":crate::heavy_model::MODEL,"user_message":direct});
        body[crate::chat_agent::DELIVERED_KEY] = json!({"cards":[file]});
        let result = run(&host,async {
            let writer=Writer::buffer();
            handle_completion(&host,&writer,"/api/chat/completions",&headers(&[("authorization","Bearer test")]),super::view::dumps(&body)).await.unwrap();
            writer.written().await
        });
        if case == "saved" {
            assert!(result.starts_with(b"HTTP/1.1 200"));
            assert_eq!(lock(&chat)["history"]["messages"]["reply"]["files"][0]["id"],"saved-file");
        } else {
            assert!(result.starts_with(b"HTTP/1.1 409"),"{case}");
            assert!(lock(&calls).iter().all(|c| c.method != "POST"),"{case}");
        }
    }
}

// test_chat_agent / test_developer_brief: route_entry ------------------------------------------

struct Recording(Arc<Mutex<Vec<bool>>>);

impl RouteModel for Recording {
    fn route_request(&self, _host: &Host, body: &mut Value, project_mode: bool, _history: Option<&Value>) -> Res<Option<Value>> {
        lock(&self.0).push(project_mode);
        body[crate::chat_agent::ROUTE_KEY] = json!({"route": "chat"});
        Ok(Some(json!({"route": "chat", "source": "model", "keyword": "chat"})))
    }
}

#[test]
fn test_task_module_asks_the_model_only_for_authenticated_requests() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let dir = scratch("route");
    let mut services = quiet_services();
    services.route_model = Box::new(Recording(seen.clone()));
    let (host, _calls) = host_with(&dir, services, Box::new(|_| ok(404, b"{}")));
    let raw = super::view::dumps(&json!({"user_message": "Ciao", "model": "qwen3.5:9b", "earendel_route": {"route": "develop"}}));
    run(&host, async {
        let anonymous: Value = serde_json::from_slice(&route_entry(&host, &raw, &Headers::new(), None).await.unwrap()).unwrap();
        assert!(lock(&seen).is_empty());
        assert!(anonymous.get("earendel_route").is_none());
        let signed = route_entry(&host, &raw, &headers(&[("authorization", "Bearer t"), ("x-earendel-project", "1")]), None).await.unwrap();
        let signed: Value = serde_json::from_slice(&signed).unwrap();
        assert_eq!(*lock(&seen), vec![true]);
        assert_eq!(signed["earendel_route"], json!({"route": "chat"}));
        assert!(host.routing_values().is_empty());
    });
}

/// Records whether the router saw the cloud flag.
struct CloudSeen(Arc<Mutex<Vec<bool>>>);

impl RouteModel for CloudSeen {
    fn route_request(&self, _host: &Host, body: &mut Value, _project_mode: bool, _history: Option<&Value>) -> Res<Option<Value>> {
        lock(&self.0).push(body.get(crate::chat_agent::CLOUD_KEY) == Some(&json!(true)));
        Ok(None)
    }
}

/// Live final27d: a turn sent to Claude Haiku waited for the local classifier. The router learns that
/// the turn goes to a cloud model; a client's own flag is dropped, and the flag never leaves the host.
#[test]
fn the_router_learns_that_a_turn_goes_to_a_cloud_model() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let dir = scratch("cloud-route");
    let mut services = quiet_services();
    services.route_model = Box::new(CloudSeen(seen.clone()));
    let (host, _calls) = host_with(&dir, services, Box::new(|_| ok(404, b"{}")));
    run(&host, async {
        for (model, flag, expected) in [("cloud/anthropic/claude-haiku-5-5", false, true), ("qwen3.5:9b", false, false), ("qwen3.5:9b", true, false)] {
            let mut body = json!({"user_message": "Continua pure", "model": model});
            if flag {
                body[crate::chat_agent::CLOUD_KEY] = json!(true);
            }
            let raw = super::view::dumps(&body);
            let sent: Value = serde_json::from_slice(&route_entry(&host, &raw, &headers(&[("authorization", "Bearer t")]), None).await.unwrap()).unwrap();
            assert_eq!(lock(&seen).pop(), Some(expected), "{model} {flag}");
            assert!(sent.get(crate::chat_agent::CLOUD_KEY).is_none(), "the flag stays in the host");
        }
    });
}

/// A routine's monitor note on the Open WebUI path (coordinator, 2026-12-04): a cloud model gets it
/// without the check's command and lines unless the routine's project has cloud consent; a local
/// model always gets it whole. A subprocess gives this test its own projects folder.
#[test]
fn a_routine_note_for_a_cloud_model_keeps_a_project_without_consent_on_the_mac() {
    const TEST: &str = "a_routine_note_for_a_cloud_model_keeps_a_project_without_consent_on_the_mac";
    if std::env::var("EARENDEL_TEST_ROUTINE_NOTE").is_err() {
        let dir = scratch("routine-note-cloud");
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args([TEST, "--nocapture"]).env("EARENDEL_TEST_ROUTINE_NOTE", "1")
            .env("EARENDEL_PROJECTS_DIR", dir.join("Projects")).env("HOME", &dir).output().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(run.status.success(), "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
        return;
    }
    let project = "progetto-0123456789ab";
    let folder = super::services::projects_dir().join(crate::routines::service::owner_of("user-1")).join(project);
    std::fs::create_dir_all(&folder).unwrap();
    let mut routine = crate::routines::Routine::new("r1".into(), "Controllo cartella".into(), "dimmi cosa è cambiato".into(), project.into(),
        crate::routines::schedule::Schedule::EveryHours { hours: 1 }, 0, &crate::routines::schedule::Rome);
    routine.monitor = Some(crate::routines::Monitor { command: "ls -la segreti".into(), hash: Some("h".into()),
        output: "piano-riservato.txt".into(), previous: "vecchio.txt".into() });
    crate::routines::store::save(&folder, std::slice::from_ref(&routine)).unwrap();
    let text = crate::routines::service::run_text(&routine);
    let dir = scratch("routine-note-host");
    let (host, _calls) = host_with(&dir, quiet_services(), Box::new(|call| {
        if call.path == "/api/v1/auths/" { ok(200, br#"{"id":"user-1"}"#) } else { ok(404, b"{}") }
    }));
    let sent = |model: &str| {
        let raw = super::view::dumps(&json!({"user_message": text, "model": model, "messages": [{"role": "user", "content": text}]}));
        let host = host.clone();
        async move { String::from_utf8(route_entry(&host, &raw, &headers(&[("authorization", "Bearer t")]), None).await.unwrap()).unwrap() }
    };
    run(&host, async {
        let local = sent("qwen3.5:9b").await;
        assert!(local.contains("<routine>") && local.contains("ls -la segreti") && local.contains("piano-riservato.txt"), "{local}");
        let cloud = sent("cloud/anthropic/claude-haiku-5-5").await;
        assert!(cloud.contains("<routine>") && cloud.contains("cloud consent"), "the note stays: {cloud}");
        assert!(!cloud.contains("ls -la segreti") && !cloud.contains("piano-riservato.txt") && !cloud.contains("vecchio.txt"), "{cloud}");
        crate::cloud_projects::set_consent(&folder, true, 0).unwrap();
        let consented = sent("cloud/anthropic/claude-haiku-5-5").await;
        assert!(consented.contains("ls -la segreti") && consented.contains("piano-riservato.txt"), "{consented}");
    });
}

/// The composer's Ragionamento level (loader.js, X-Earendel-Thinking) reaches the chat filter in the
/// body (context_budget.cap_chat_thinking turns it into the engine's budget); a client's own copy in
/// the body never does, and a value that is not a plain word is dropped.
#[test]
fn the_composer_thinking_level_travels_in_the_body_from_its_header_only() {
    let dir = scratch("thinking-level");
    let mut services = quiet_services();
    services.route_model = Box::new(Recording(Arc::new(Mutex::new(Vec::new()))));
    let (host, _calls) = host_with(&dir, services, Box::new(|_| ok(404, b"{}")));
    let raw = super::view::dumps(&json!({"user_message": "Ciao", "model": "qwen3.5:9b", "earendel_thinking": "alto"}));
    run(&host, async {
        let sent = |h: Headers| {
            let host = host.clone();
            let raw = raw.clone();
            async move { serde_json::from_slice::<Value>(&route_entry(&host, &raw, &h, None).await.unwrap()).unwrap() }
        };
        let level = sent(headers(&[("authorization", "Bearer t"), ("x-earendel-thinking", " Medio ")])).await;
        assert_eq!(level[crate::chat_agent::THINKING_KEY], json!("medio"));
        let off = sent(headers(&[("x-earendel-thinking", "spento")])).await;
        assert_eq!(off[crate::chat_agent::THINKING_KEY], json!("spento"), "no login needed: it only lowers the work");
        let none = sent(headers(&[("authorization", "Bearer t")])).await;
        assert!(none.get(crate::chat_agent::THINKING_KEY).is_none(), "the client's body copy is dropped");
        assert!(none.get(crate::chat_agent::JOB_THINKING_KEY).is_none());
        // A picked level is also the job's (2026-11-29); Automatico leaves the job its own rules.
        assert_eq!(level[crate::chat_agent::JOB_THINKING_KEY], json!("medio"));
        let auto = sent(headers(&[("authorization", "Bearer t"), ("x-earendel-thinking", "auto")])).await;
        assert!(auto.get(crate::chat_agent::JOB_THINKING_KEY).is_none(), "{auto}");
        let text = "Scrivimi uno script che somma le colonne di un CSV";
        let mut routes = earendel_core::developer_intent::Routes::new();
        routes.remember(text, json!({"route": "develop", "runtime": null, "graphical": false, "desktop": false, "source": "model"}));
        let mut asked = json!({"user_message": text});
        asked[crate::chat_agent::JOB_THINKING_KEY] = json!("massimo");
        let contract = crate::developer_runtime::project_request(&asked, &routes);
        assert!(contract.is_object(), "a developer request: {contract}");
        assert_eq!(contract["thinking"], json!("massimo"));
        for bad in ["9000", "alto; x", "", "unlivellomoltolungoperessereveroo"] {
            let got = sent(headers(&[("x-earendel-thinking", bad)])).await;
            assert!(got.get(crate::chat_agent::THINKING_KEY).is_none(), "{bad}");
        }
    });
}

/// Routes like the rules do for a total over an attached table.
struct FiguresRoute;

impl RouteModel for FiguresRoute {
    fn route_request(&self, _host: &Host, body: &mut Value, _project_mode: bool, _history: Option<&Value>) -> Res<Option<Value>> {
        let route = json!({"route": "chat", "source": "rule", "keyword": "chat", "figures": true});
        body[crate::chat_agent::ROUTE_KEY] = route.clone();
        Ok(Some(route))
    }
}

/// Live final27k: with the table's totals computed by the chat filter, Heavy still reasoned about 2 s
/// before copying them. An answer from the figures thinks only when the person chose a level.
#[test]
fn an_answer_from_the_table_figures_does_not_think_unless_the_person_chose_it() {
    let dir = scratch("thinking-figures");
    let mut services = quiet_services();
    services.route_model = Box::new(FiguresRoute);
    let (host, _calls) = host_with(&dir, services, Box::new(|_| ok(404, b"{}")));
    run(&host, async {
        let sent = |level: &str| {
            let host = host.clone();
            let raw = super::view::dumps(&json!({"user_message": "Quanto ho speso in totale per ogni anno?", "model": "qwen3.6:35b-coding"}));
            let h = headers(&[("authorization", "Bearer t"), ("x-earendel-thinking", level)]);
            async move { serde_json::from_slice::<Value>(&route_entry(&host, &raw, &h, None).await.unwrap()).unwrap() }
        };
        assert_eq!(sent("auto").await[crate::chat_agent::THINKING_KEY], json!("spento"));
        assert_eq!(sent("alto").await[crate::chat_agent::THINKING_KEY], json!("alto"), "the person's level wins");
    });
}

/// final26: «Profondo» by default reasoned 20 s before a three-line answer on warm Heavy. When the
/// person has not chosen a level (the menu says "auto"), the host picks it from the message; a level
/// the person picked always wins.
#[test]
fn an_automatic_thinking_level_is_chosen_from_the_message() {
    let dir = scratch("thinking-auto");
    let mut services = quiet_services();
    services.route_model = Box::new(Recording(Arc::new(Mutex::new(Vec::new()))));
    let (host, _calls) = host_with(&dir, services, Box::new(|_| ok(404, b"{}")));
    run(&host, async {
        let sent = |text: &str, level: &str| {
            let host = host.clone();
            let raw = super::view::dumps(&json!({"user_message": text, "model": "qwen3.6:35b-coding"}));
            let h = headers(&[("authorization", "Bearer t"), ("x-earendel-thinking", level)]);
            async move { serde_json::from_slice::<Value>(&route_entry(&host, &raw, &h, None).await.unwrap()).unwrap() }
        };
        let simple = sent("In tre righe: che differenza pratica c'è tra un mutex e un semaforo?", "auto").await;
        assert_eq!(simple[crate::chat_agent::THINKING_KEY], json!("spento"));
        let code = sent("Perché questo codice va in panic? ```let v = vec![1]; v[3];```", "auto").await;
        assert_eq!(code[crate::chat_agent::THINKING_KEY], json!("medio"));
        // The same plain question on an attached document reads it first: a short reasoning still.
        let file = json!({"type": "file", "id": "f1", "name": "verbale.txt", "size": 2_000});
        let raw = super::view::dumps(&json!({"model": "qwen3.6:35b-coding", "files": [file.clone()],
                                              "messages": [{"role": "user", "content": "Chi firma il verbale?", "files": [file]}]}));
        let h = headers(&[("authorization", "Bearer t"), ("x-earendel-thinking", "auto")]);
        let on_file: Value = serde_json::from_slice(&route_entry(&host, &raw, &h, None).await.unwrap()).unwrap();
        assert_eq!(on_file[crate::chat_agent::THINKING_KEY], json!("minimo"), "{on_file}");
        let plain = sent("Chi firma il verbale di un'assemblea di condominio?", "auto").await;
        assert_eq!(plain[crate::chat_agent::THINKING_KEY], json!("spento"));
        let greeting = sent("Ciao", "auto").await;
        assert_eq!(greeting[crate::chat_agent::THINKING_KEY], json!("spento"));
        let deep = sent("Pensaci bene: conviene il mutuo fisso o variabile?", "auto").await;
        assert_eq!(deep[crate::chat_agent::THINKING_KEY], json!("alto"));
        let chosen = sent("Ciao", "alto").await;
        assert_eq!(chosen[crate::chat_agent::THINKING_KEY], json!("alto"), "the person's level wins");
    });
}

struct Receipt;

impl DeveloperRuntime for Receipt {
    fn pending_clarification<'a>(&'a self, _h: &'a Arc<Host>, _b: &'a Value, _hd: &'a Headers) -> LocalFuture<'a, Res<Option<Value>>> {
        Box::pin(async {
            Ok(Some(json!({"state": "needs_clarification", "chat_id": "chat-1", "request": "Originale in Python", "runtime": "python",
                           "graphical": false, "desktop": true})))
        })
    }
    fn dispatch<'a>(&'a self, _h: &'a Arc<Host>, _w: &'a Writer, _b: &'a Value, _hd: &'a Headers, _t: &'a TraceRef) -> LocalFuture<'a, Res<bool>> {
        Box::pin(async { Ok(false) })
    }
    fn stop_owned<'a>(&'a self, _h: &'a Arc<Host>, _t: &'a TurnRef) -> LocalFuture<'a, Res<bool>> {
        Box::pin(async { Ok(false) })
    }
}

struct NeverAsk;

impl RouteModel for NeverAsk {
    fn route_request(&self, _host: &Host, _body: &mut Value, _project_mode: bool, _history: Option<&Value>) -> Res<Option<Value>> {
        panic!("model asked");
    }
}

#[test]
fn test_task_module_routes_an_answer_by_receipt_without_asking_the_model() {
    let dir = scratch("clarify");
    let mut services = quiet_services();
    services.runtime = Box::new(Receipt);
    services.route_model = Box::new(NeverAsk);
    let (host, _calls) = host_with(&dir, services, Box::new(|_| ok(404, b"{}")));
    let raw = super::view::dumps(&json!({"chat_id": "chat-1", "model": "qwen3.5:9b", "user_message": {"id": "u2", "parentId": "assistant-1", "content": "Per macOS."}}));
    let body: Value = run(&host, async { serde_json::from_slice(&route_entry(&host, &raw, &headers(&[("authorization", "Bearer t")]), None).await.unwrap()).unwrap() });
    let route = &body["earendel_route"];
    assert_eq!((route["route"].clone(), route["source"].clone(), route["clarifies"].clone()), (json!("develop"), json!("clarification"), json!("Originale in Python")));
    let contract = earendel_core::developer_intent::developer_request(&body, true, &host.routes()).unwrap();
    assert_eq!(contract["clarified"], json!(true));
}

// test_file_actions ----------------------------------------------------------------------------

fn pdf_proof() -> (Value, Vec<u8>, Value) {
    let payload = b"%PDF-1.4\nprocedimento\n%%EOF\n".to_vec();
    let card = json!({"type": "file", "id": "file-1", "name": "procedimento.pdf", "size": payload.len(), "content_type": "application/pdf"});
    let receipt = json!({"ok": true, "operation": "write_file", "file": card, "sha256": pycompat::text::sha256_hex(&payload)});
    let message = json!({"content": "", "done": true, "files": [card], "output": [
        {"type": "function_call", "name": "write_file", "call_id": "call", "status": "completed"},
        {"type": "function_call_output", "call_id": "call", "status": "completed",
         "output": [{"type": "input_text", "text": String::from_utf8(super::view::dumps(&receipt)).unwrap()}]}]});
    (message, payload, card)
}

#[test]
fn file_handoff_keeps_the_turn_model_scope_and_verified_inputs_and_runs_only_once() {
    struct Adopting(Arc<Mutex<Vec<Value>>>);
    impl DeveloperRuntime for Adopting {
        fn pending_clarification<'a>(&'a self, _: &'a Arc<Host>, _: &'a Value, _: &'a Headers) -> LocalFuture<'a, Res<Option<Value>>> {
            Box::pin(async { Ok(None) })
        }
        fn dispatch<'a>(&'a self, _: &'a Arc<Host>, _: &'a Writer, _: &'a Value, _: &'a Headers, _: &'a TraceRef) -> LocalFuture<'a, Res<bool>> {
            panic!("must not start a second turn")
        }
        fn stop_owned<'a>(&'a self, _: &'a Arc<Host>, _: &'a TurnRef) -> LocalFuture<'a, Res<bool>> { Box::pin(async { Ok(true) }) }
        fn adopt_file_turn<'a>(&'a self, host: &'a Arc<Host>, turn: &'a TurnRef, body: &'a Value, _: &'a Headers, _: &'a TraceRef) -> LocalFuture<'a, Res<bool>> {
            Box::pin(async move {
                assert!(host.active_is("m", turn));
                lock(&self.0).push(body.clone());
                Ok(true)
            })
        }
    }
    let folder = scratch("file-handoff");
    let attempts = Arc::new(Mutex::new(Vec::new()));
    let mut services = quiet_services();
    services.runtime = Box::new(Adopting(attempts.clone()));
    services.pins = Box::new(super::pins::NativePins { scripts: folder.clone() });
    let (mut message, payload, card) = pdf_proof();
    let items = message["output"].as_array_mut().unwrap();
    for (name, id, result) in [
        ("write_file", "w", json!({"operation":"write_file","ok":false,"refused":"file_conflict"})),
        ("continue_in_workspace", "p", json!({"operation":"continue_in_workspace","ok":true,"previous_refusal":"file_conflict","chat_id":"c","message_id":"m"})),
    ] {
        items.push(json!({"type":"function_call","name":name,"call_id":id}));
        items.push(json!({"type":"function_call_output","call_id":id,"status":"completed","output":result.to_string()}));
    }
    let checked = card.clone();
    let corrupt = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let bad_bytes = corrupt.clone();
    let (host, _) = host_with(&folder, services, Box::new(move |call| {
        assert_eq!(call.headers["authorization"], "Bearer fixture");
        if call.path == "/api/tasks/chat/c" {
            return ok(200, br#"{"task_ids":[]}"#);
        }
        if call.path.ends_with("/content") {
            return ok(200, if bad_bytes.load(std::sync::atomic::Ordering::SeqCst) { b"changed" } else { payload.as_slice() });
        }
        ok(200, &super::view::dumps(&json!({"filename":checked["name"],"meta":checked})))
    }));
    let auth = headers(&[("authorization","Bearer fixture"), ("x-earendel-window","window")]);
    let input = json!({"type":"file","id":"source","name":"original.txt"});
    let body = json!({"id":"m","chat_id":"c","user_message":{"role":"user","id":"u","content":"Create a zipped Python program."},
        "model":"qwen3.6:35b-coding","files":[input],"earendel_route":{"route":"file"}});
    let fresh = || {
        let turn = Turn::new(super::state::begin_data("m","c",super::view::auth_from(&auth),"window",monotonic()), true);
        turn.set("file_contract",json!({"suffix":".pdf"}));
        turn.set("deadline", json!(monotonic() + 60.0));
        *lock(&turn.file_attempt_tasks) = Some(vec!["original-provider-task".into()]);
        *lock(&turn.diagnostics) = Some(host.new_trace(Some(&body)));
        host.active_set("m",turn.clone()); turn
    };
    run(&host, async {
        let transfer = |turn, req| super::recall::transfer_file_turn(&host, turn, req, &auth, "c", "m", &message);
        let turn = fresh();
        turn.set("cancelled",json!(true)); assert!(!transfer(&turn,&body).await.unwrap());
        let turn = fresh();
        let mut cloud = body.clone(); cloud["model"] = json!("cloud/provider/model");
        assert!(!transfer(&turn,&cloud).await.unwrap());
        let mut chat = body.clone(); chat["earendel_route"]["route"] = json!("chat");
        assert!(!transfer(&turn,&chat).await.unwrap());
        assert!(!transfer(&turn,&body).await.unwrap(), "unverified file content");
        corrupt.store(false,std::sync::atomic::Ordering::SeqCst);
        let turn = fresh();
        assert!(transfer(&turn,&body).await.unwrap());
        assert!(!transfer(&turn,&body).await.unwrap());
        let all = lock(&attempts);
        assert_eq!(all.len(),1);
        assert_eq!(all[0]["id"], "m"); assert_eq!(all[0]["chat_id"], "c");
        assert_eq!(all[0]["user_message"],body["user_message"]);
        assert_eq!(all[0]["model"],body["model"]);
        assert_eq!(all[0]["files"],json!([input,card]));
        assert!(crate::developer_runtime::project_request(&all[0],&host.routes()).is_object());
    });
}

#[test]
fn test_authorized_download_metadata_hash_and_pdf_required() {
    let (message, payload, card) = pdf_proof();
    let state = Arc::new(Mutex::new((200i128, payload.clone(), card.clone())));
    let s2 = state.clone();
    let name = card["name"].clone();
    let (host, calls, _dir) = fixture(move |c| {
        let st = lock(&s2);
        if c.path.ends_with("/content") {
            return ok(st.0, &st.1);
        }
        ok(200, &super::view::dumps(&json!({"filename": name, "meta": st.2})))
    });
    let auth = headers(&[("authorization", "Bearer fixture")]);
    run(&host, async {
        let contract = json!({"suffix": ".pdf"});
        assert_eq!(verify_file_message(&host, &message, &contract, &auth).await.unwrap(), Some(vec![card.clone()]));
        let mut partial = message.clone();
        let items = partial["output"].as_array_mut().unwrap();
        items.push(json!({"type":"function_call","name":"write_file","call_id":"second"}));
        items.push(json!({"type":"function_call_output","call_id":"second","status":"completed",
            "output": json!({"operation":"write_file","ok":false,"refused":"file_conflict","message":"Only the first file was saved."}).to_string()}));
        assert_eq!(verify_file_message(&host, &partial, &contract, &auth).await.unwrap(), None);
        lock(&state).0 = 403;
        assert_eq!(verify_file_message(&host, &message, &contract, &auth).await.unwrap(), None);
        lock(&state).0 = 200;
        lock(&state).1 = b"not a PDF".to_vec();
        assert_eq!(verify_file_message(&host, &message, &contract, &auth).await.unwrap(), None);
        lock(&state).1 = payload.clone();
        lock(&state).2["size"] = json!(1);
        assert_eq!(verify_file_message(&host, &message, &contract, &auth).await.unwrap(), None);
    });
    assert!(lock(&calls).iter().all(|c| c.headers.get("authorization") == Some(&json!("Bearer fixture"))));
}

/// Verifica Earendel final27 (2026-11-02, case `extraction`): the file path ended `failed` twice with
/// no reason. Each refused proof names why, and the diagnostics keep that reason.
#[test]
fn test_a_file_not_proven_names_why() {
    let (message, payload, card) = pdf_proof();
    let state = Arc::new(Mutex::new((200i128, payload.clone(), card.clone())));
    let s2 = state.clone();
    let name = card["name"].clone();
    let (host, _calls, _dir) = fixture(move |c| {
        let st = lock(&s2);
        if c.path.ends_with("/content") {
            return ok(st.0, &st.1);
        }
        ok(200, &super::view::dumps(&json!({"filename": name, "meta": st.2})))
    });
    let auth = headers(&[("authorization", "Bearer fixture")]);
    run(&host, async {
        let pdf = json!({"suffix": ".pdf"});
        let prose = json!({"content": "{\"bulloni\": 7}", "done": true});
        assert_eq!(file_proof(&host, &prose, &json!({"suffix": ".json"}), &auth).await.unwrap(), Err("no_receipt"));
        // The name the tool wrote stands, whatever suffix the contract guessed (live test 2026-11-30,
        // defect 12: this was `wrong_suffix` and the chat said the file was not created).
        assert_eq!(file_proof(&host, &message, &json!({"suffix": ".json"}), &auth).await.unwrap(), Ok(vec![card.clone()]));
        assert_eq!(file_proof(&host, &message, &pdf, &auth).await.unwrap(), Ok(vec![card.clone()]));
        lock(&state).1 = b"not a PDF".to_vec();
        assert_eq!(file_proof(&host, &message, &pdf, &auth).await.unwrap(), Err("content_mismatch"));
        lock(&state).1 = payload.clone();
        lock(&state).2["size"] = json!(1);
        assert_eq!(file_proof(&host, &message, &pdf, &auth).await.unwrap(), Err("metadata_mismatch"));
    });
    let event = vec![("event".to_string(), earendel_data::pyjson::Val::Str("artifact".into())),
                     ("file_reason".to_string(), earendel_data::pyjson::Val::Str("no_receipt".into()))];
    let kept: Vec<String> = crate::runtime_diagnostics::clean(&event).into_iter().map(|(k, _)| k).collect();
    assert_eq!(kept, vec!["event", "file_reason"]);
}

/// Live test 2026-11-30, defect 12 (items 13, 16, 20): «Write a LaTeX file…» and «Write an SQL file…» got
/// the contract suffix `.txt` (no format word the keyword rule knows), the tool wrote
/// `quadratic-formula-handout.tex` and `library.sql`, and the host refused them as `wrong_suffix`: the chat
/// said «I could not create a verified attachment» under a file that existed and was right. A file the
/// tool wrote with the name the model gave it is the delivery; a name ending `.pdf` must still be a PDF.
#[test]
fn a_file_the_tool_wrote_is_proven_under_the_name_it_was_given() {
    let made = |name: &str, payload: &[u8], content_type: &str| {
        let card = json!({"type": "file", "id": "file-1", "name": name, "size": payload.len(), "content_type": content_type});
        let receipt = json!({"ok": true, "operation": "write_file", "file": card, "sha256": pycompat::text::sha256_hex(payload)});
        let message = json!({"content": "", "done": true, "files": [card], "output": [
            {"type": "function_call", "name": "write_file", "call_id": "call", "status": "completed"},
            {"type": "function_call_output", "call_id": "call", "status": "completed",
             "output": [{"type": "input_text", "text": String::from_utf8(super::view::dumps(&receipt)).unwrap()}]}]});
        (message, card)
    };
    let cases = [
        ("quadratic-formula-handout.tex", b"\\documentclass{article}\n".to_vec(), "application/x-tex"),
        ("library.sql", b"CREATE TABLE books (id INTEGER);\n".to_vec(), "application/sql"),
        ("bean-and-bloom.pptx", b"PK\x03\x04slides".to_vec(), "application/vnd.openxmlformats-officedocument.presentationml.presentation"),
        ("invoice.pdf", b"plain text, not a PDF".to_vec(), "application/pdf"),
    ];
    for (name, payload, content_type) in cases {
        let (message, card) = made(name, &payload, content_type);
        let meta = card.clone();
        let bytes = payload.clone();
        let (host, _calls, _dir) = fixture(move |c| {
            if c.path.ends_with("/content") {
                return ok(200, &bytes);
            }
            ok(200, &super::view::dumps(&json!({"filename": meta["name"], "meta": meta})))
        });
        let auth = headers(&[("authorization", "Bearer fixture")]);
        let proof = run(&host, async { file_proof(&host, &message, &json!({"operation": "write_file", "suffix": ".txt"}), &auth).await.unwrap() });
        if name.ends_with(".pdf") {
            assert_eq!(proof, Err("not_a_pdf"), "{name}");
        } else {
            assert_eq!(proof, Ok(vec![card]), "{name}");
        }
    }
}

#[test]
fn test_native_elliptical_request_reads_only_its_branch() {
    let history = json!({"parent": {"role": "assistant", "content": "Posso creare un PDF.", "parentId": null},
                         "other": {"role": "assistant", "content": "CSV unrelated branch."}});
    let (host, _calls, _dir) = fixture(move |_| ok(200, &super::view::dumps(&json!({"chat": {"history": {"messages": history}}}))));
    let native = json!({"id": "reply", "chat_id": "chat", "messages": [], "user_message": {"content": "Sì, crealo.", "parentId": "parent"}});
    let resolved: Value = run(&host, async {
        serde_json::from_slice(&super::completion::file_context(&host, super::view::dumps(&native), &Headers::new()).await.unwrap()).unwrap()
    });
    assert_eq!(earendel_core::file_contract::requested_file(&resolved, &host.routes()).unwrap()["suffix"], json!(".pdf"));
    assert!(!String::from_utf8(super::view::dumps(&resolved)).unwrap().contains("unrelated"));
}

#[test]
fn test_rea_turn_busy_while_cleanup_unconfirmed() {
    // test_rea_runtime.test_unconfirmed_cleanup_retains_busy_claim_until_owned_retry_confirms,
    // the task-loop half: a blocked cleanup keeps the claim busy whatever its task.
    let turn = Turn::new(json!({"rea_cleanup_blocked": true, "cancelled": true}), true);
    assert!(super::state::turn_busy(Some(&turn)));
    turn.set("rea_cleanup_blocked", json!(false));
    assert!(!super::state::turn_busy(Some(&turn)));
}

#[test]
fn test_portable_revision_covers_runner_and_suite() {
    let scripts = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../scripts");
    assert_eq!(super::module_revision(&scripts).unwrap().len(), 64);
    for name in ["verification-fixtures/quick-v1.json", "verification-fixtures/extended-v1.json"] {
        assert!(super::REVISION_SOURCES.contains(&name));
    }
    // The Python host is not shipped: nothing of it is read, and a missing source still fails.
    assert!(!super::REVISION_SOURCES.iter().any(|n| *n == "task_loop.py" || n.starts_with("developer_") && *n != "developer_intent.py"));
    assert!(super::module_revision(&scripts.join("missing")).is_err());
}

#[test]
fn pins_match_the_setup_port() {
    let scripts = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../scripts");
    assert_eq!(super::pins::file_tool_source(&scripts).unwrap(), earendel_setup::pin_chat_models::file_tool_source(&scripts).unwrap());
    for ctx in [8192, 32768] {
        assert_eq!(super::pins::budget_source(&scripts, ctx).unwrap(), earendel_setup::pin_chat_models::budget_source(&scripts, ctx).unwrap());
    }
    assert_eq!(
        super::pins::builtin_tools().as_object().unwrap().keys().collect::<Vec<_>>(),
        ["web_search", "memory", "files", "time", "user_input", "knowledge", "chats", "subagents", "image_generation", "code_interpreter", "notes",
         "channels", "tasks", "automations", "calendar", "notifications"].iter().collect::<Vec<_>>()
    );
}

// test_extended_verification: the route's profile parsing ------------------------------------

struct Starting(Arc<Mutex<Vec<Value>>>);

impl Verification for Starting {
    fn unsafe_backend(&self) -> bool {
        false
    }
    fn backend_stop<'a>(&'a self) -> LocalFuture<'a, bool> {
        Box::pin(async { true })
    }
    fn busy(&self) -> bool {
        false
    }
    fn stop<'a>(&'a self, _reason: &'a str) -> LocalFuture<'a, bool> {
        Box::pin(async { true })
    }
    fn wait_task<'a>(&'a self, _seconds: f64) -> LocalFuture<'a, bool> {
        Box::pin(async { true })
    }
    fn owner(&self) -> Value {
        Value::Null
    }
    fn status(&self) -> Value {
        json!({"state": "idle"})
    }
    fn start<'a>(&'a self, _host: &'a Arc<Host>, _auth: &'a Headers, _window: &'a str, profile: &'a Value) -> LocalFuture<'a, (i64, Value)> {
        lock(&self.0).push(profile.clone());
        Box::pin(async { (202, json!({"state": "running"})) })
    }
}

#[test]
fn test_http_profile_body_and_invalid_profile() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let dir = scratch("verify");
    let mut services = quiet_services();
    services.verification = Box::new(Starting(seen.clone()));
    // Open WebUI names the logged-in user; the verification routes act for that account.
    let (host, _calls) = host_with(&dir, services, Box::new(|c| if c.path == "/api/v1/auths/" { ok(200, br#"{"id": "user-1"}"#) } else { ok(200, b"{}") }));
    for (body, expected) in [(json!({"profile": "extended"}), json!("extended")), (json!({}), json!("quick")), (json!([]), json!("invalid"))] {
        let payload = super::view::dumps(&body);
        let mut request = format!(
            "POST /earendel/verification/start HTTP/1.1\r\nAuthorization: Bearer fixture\r\nX-Earendel-Window: 0f0e0d0c-0b0a-4908-8706-050403020100\r\nContent-Length: {}\r\n\r\n",
            payload.len()
        )
        .into_bytes();
        request.extend(payload);
        let answer = run(&host, async {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let h = host.clone();
            tokio::task::spawn_local(async move {
                let (stream, _) = listener.accept().await.unwrap();
                super::handle::connection(h, stream).await;
            });
            let mut client = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            client.write_all(&request).await.unwrap();
            let mut out = Vec::new();
            client.read_to_end(&mut out).await.unwrap();
            out
        });
        assert!(answer.starts_with(b"HTTP/1.1 202"), "{}", String::from_utf8_lossy(&answer));
        assert_eq!(lock(&seen).last().cloned().unwrap(), expected);
    }
}

// test_text_export: diagnostics of a skill turn (skill_flow_diff.py te-e2e, DIAG) ----------------

/// The developer runtime as `earendel-host` runs it: a coroutine on the runtime's own thread, so
/// `dispatch` suspends even when it declines the request. Python's `dispatch` declines a skill
/// request without suspending.
struct Suspending;

impl DeveloperRuntime for Suspending {
    fn pending_clarification<'a>(&'a self, _h: &'a Arc<Host>, _b: &'a Value, _hd: &'a Headers) -> LocalFuture<'a, Res<Option<Value>>> {
        Box::pin(async { Ok(None) })
    }
    fn dispatch<'a>(&'a self, _h: &'a Arc<Host>, _w: &'a Writer, _b: &'a Value, _hd: &'a Headers, _t: &'a TraceRef) -> LocalFuture<'a, Res<bool>> {
        Box::pin(async {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            Ok(false)
        })
    }
    fn stop_owned<'a>(&'a self, _h: &'a Arc<Host>, _t: &'a TurnRef) -> LocalFuture<'a, Res<bool>> {
        Box::pin(async { Ok(false) })
    }
}

/// Python starts the `sample` thread only when `complete_traced` first suspends, after
/// `trace.skill` is set, so a skill turn's sample event always carries the skill identity.
#[test]
fn test_skill_turn_sample_event_carries_the_skill_identity() {
    let dir = scratch("sample-skill");
    let mut services = quiet_services();
    services.runtime = Box::new(Suspending);
    let (host, _calls) = host_with(&dir, services, Box::new(|_| ok(404, b"{}")));
    let text = "Crea un file TXT chiamato nota.txt con questo testo esatto:\n```text\n\n```";
    let raw = super::view::dumps(&json!({"id": "m", "chat_id": "c", "model": "qwen3.5:9b", "messages": [{"role": "user", "content": text}]}));
    let samples = run(&host, async {
        let writer = Writer::buffer();
        handle_completion(&host, &writer, "/api/chat/completions", &Headers::new(), raw).await.unwrap();
        assert!(writer.written().await.starts_with(b"HTTP/1.1 400"));
        for _ in 0..200 {
            let (events, _) = lock(&host.diagnostics.store).read(&crate::runtime_diagnostics::NativeSeams).unwrap();
            let samples: Vec<_> = events.into_iter()
                .filter(|e| e.iter().any(|(k, v)| k == "event" && matches!(v, earendel_data::pyjson::Val::Str(s) if s == "sample")))
                .collect();
            if !samples.is_empty() {
                return samples;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        vec![]
    });
    assert_eq!(samples.len(), 1);
    let skill = samples[0].iter().find(|(k, _)| k == "skill_id").map(|(_, v)| v.clone());
    assert!(matches!(&skill, Some(earendel_data::pyjson::Val::Str(s)) if s == "document.text.export"), "{:?}", samples[0]);
    let _ = std::fs::remove_dir_all(&dir);
}

// The status line inside a pending answer (tests/test_turn_status.py).

fn job_live(progress: Value, elapsed: i64) -> Value {
    json!({"kind": "developer", "elapsed_ms": elapsed, "notice": "Progetto: correggo e verifico.", "developer_progress": progress})
}

fn base_progress() -> Value {
    json!({"phase": "generation", "round": 2, "round_limit": 12, "output_bytes": 0, "thinking_bytes": 0,
           "checks_started": 0, "checks_completed": 0, "checks_passed": 0, "checks_failed": 0,
           "phase_elapsed_ms": 3000, "last_event_age_ms": 3000, "last_fragment_age_ms": null})
}

fn with(mut value: Value, extra: Value) -> Value {
    for (k, v) in extra.as_object().unwrap() {
        value[k] = v.clone();
    }
    value
}

#[test]
fn test_job_progress_is_truthful_and_a_silent_wait_says_so() {
    use super::handle::status_line;
    let line = status_line(&job_live(base_progress(), 65000));
    assert!(line.starts_with("Progetto: genero le modifiche · passo 2 di 12 · Tempo trascorso 1:05"), "{line}");
    assert!(line.contains("Fase 0:03 · Attendo i primi dati dal modello") && !line.contains("correggo") && !line.contains("Dati ricevuti"));
    let line = status_line(&job_live(with(base_progress(), json!({"output_bytes": 64, "thinking_bytes": 192, "last_fragment_age_ms": 21000, "thinking": "SECRET"})), 65000));
    assert!(line.contains("Dati ricevuti 256 B · Ultimo dato dal modello 21 s fa") && !line.contains("SECRET"), "{line}");
    assert!(status_line(&job_live(with(base_progress(), json!({"output_bytes": 1834})), 65000)).contains("Dati ricevuti 1.834 B"));
}

/// test_turn_status.StatusLine.test_the_tool_loop_counter_shows_its_real_limit_past_round_12
#[test]
fn test_the_tool_loop_counter_shows_its_real_limit_past_round_12() {
    use super::handle::status_line;
    let at = |round: i64| status_line(&job_live(with(base_progress(), json!({"round": round, "round_limit": 80})), 65000));
    assert!(at(13).contains("passo 13 di 80"), "{}", at(13));
    assert!(at(80).contains("passo 80 di 80"), "{}", at(80));
    assert!(!at(81).contains("passo 81"), "{}", at(81));
}

#[test]
fn test_check_outcomes_appear_only_when_consistent() {
    let line = super::handle::status_line(&job_live(
        with(base_progress(), json!({"phase": "check", "checks_started": 3, "checks_completed": 2, "checks_passed": 1, "checks_failed": 1})),
        65000,
    ));
    assert!(line.contains("build e test · passo 2 di 12 · verifiche totali concluse 2/3 (1 riuscite, 1 fallite)") && !line.contains("Attendo"), "{line}");
}

#[test]
fn test_invalid_metadata_invents_no_count_check_or_phase() {
    use super::handle::status_line;
    let line = status_line(&job_live(
        with(base_progress(), json!({"round": true, "phase_elapsed_ms": 1.5, "output_bytes": -1, "thinking_bytes": "SECRET",
                                     "last_fragment_age_ms": "<img src=x>", "checks_started": 1, "checks_completed": 2,
                                     "checks_passed": 2, "checks_failed": 0})),
        65000,
    ));
    for word in [" · passo ", "verifiche", "SECRET", "img", "Dati ricevuti", "Fase"] {
        assert!(!line.contains(word), "{word} in {line}");
    }
    assert!(status_line(&job_live(with(base_progress(), json!({"phase": "__proto__"})), 65000)).starts_with("Progetto: correggo e verifico."));
}

#[test]
fn test_terminal_outcomes_show_their_notice_and_an_answer_shows_nothing() {
    use super::handle::status_line;
    let line = status_line(&with(job_live(base_progress(), 65000), json!({"outcome": "annullata", "phase": "annullata", "notice": "Richiesta annullata."})));
    assert!(line.starts_with("Richiesta annullata.") && !line.contains("Attendo") && !line.contains("Dati"));
    assert_eq!(status_line(&with(job_live(base_progress(), 65000), json!({"outcome": "risposta", "phase": "risposta", "notice": ""}))), "");
    assert_eq!(status_line(&json!({"label": "Rispondo.", "elapsed_ms": 9000})), "Rispondo. · Tempo trascorso 0:09");
}

/// Founder, 2026-11-29: the line under the answer read «Thinking. · Time elapsed 16:03 · Path: chat (the
/// model did not choose in time)». The route and who chose it are the host's own wording: they stay in
/// the traces, never in the person's line (until then this test asked the line to name them).
#[test]
fn test_the_route_and_who_chose_it_stay_out_of_the_line() {
    use super::handle::status_line;
    assert_eq!(
        status_line(&json!({"kind": "tool", "phase": "attesa", "label": "File: il modello scrive il contenuto dell'allegato.",
                            "elapsed_ms": 45000, "route": "file", "route_source": "model"})),
        "File: il modello scrive il contenuto dell'allegato. · Tempo trascorso 0:45"
    );
    for source in ["rule", "unavailable", "keyword", "project_unavailable"] {
        let line = status_line(&json!({"kind": "chat", "phase": "attesa", "label": "In attesa della risposta.", "elapsed_ms": 3000, "route": "chat", "route_source": source}));
        assert_eq!(line, "In attesa della risposta. · Tempo trascorso 0:03", "{source}");
    }
    let cleaned = crate::runtime_diagnostics::clean(&[("route_source".into(), crate::resident_model::io::Val::Str("rule".into()))]);
    assert_eq!(cleaned.len(), 1, "the diagnostics keep the rules as a route source");
}

/// Live 2026-11-29: during an npm install of 14 minutes the person saw nothing change: the model was not
/// writing and the line said «Last data from the model … ago». The tool call in flight leads the line,
/// with what it works on and for how long, in the app's language; a call waiting for the person's yes
/// says so; once the call ends the line is the phase's again.
#[test]
fn test_the_line_says_which_tool_runs_and_for_how_long() {
    use super::handle::status_line;
    let job = |tool: Value| json!({"elapsed_ms": 300000, "label": "Thinking.", "tool": tool,
        "developer_progress": {"phase": "generation", "round": 3, "round_limit": 80, "phase_elapsed_ms": 130000, "last_fragment_age_ms": 125000}});
    let install = json!({"name": "install_package", "subject": "express", "elapsed_ms": 125000, "waiting": false});
    crate::language::FORCED.with(|f| f.set(Some(true)));
    let line = status_line(&job(install.clone()));
    assert!(line.starts_with("Installing express… 2 min · Time elapsed 5:00"), "{line}");
    assert!(!line.contains("Last data from the model"), "{line}");
    let write = json!({"name": "write_file", "subject": "", "elapsed_ms": 12000, "waiting": false});
    assert!(status_line(&job(write)).starts_with("Writing the file… 12 s"));
    let asked = json!({"name": "run_command", "subject": "npm install", "elapsed_ms": 4000, "waiting": true});
    assert!(status_line(&job(asked)).starts_with("Waiting for your approval of npm install… 4 s"));
    let ended = status_line(&job(Value::Null));
    assert!(ended.starts_with("Project: generating the changes") && ended.contains("Last data from the model 125 s ago"), "{ended}");
    crate::language::FORCED.with(|f| f.set(Some(false)));
    assert!(status_line(&job(install.clone())).starts_with("Installo express… 2 min · Tempo trascorso 5:00"));
    crate::language::FORCED.with(|f| f.set(None));
    let mut done = job(install);
    done["outcome"] = json!("risposta");
    done["phase"] = json!("risposta");
    assert!(!status_line(&done).contains("express"), "a finished turn shows no tool");
}

#[test]
fn test_a_waiting_answer_shows_its_line_once_per_change_and_loses_it_when_text_arrives() {
    use super::handle::status_tick;
    use super::state::RouteKey;
    let (host, calls, _dir) = fixture(|_| ok(200, b"{}"));
    let auth = json!({"authorization": "Bearer t"});
    host.routing_set(RouteKey::Message("m1".into()), json!({"kind": "routing", "phase": "instradamento", "started_at": 100.0, "limit_s": 30, "chat_id": "c1", "auth": auth}));
    host.routing_set(RouteKey::Object(7), json!({"kind": "routing", "phase": "instradamento", "started_at": 100.0}));
    let mut shown = Vec::new();
    run(&host, async {
        status_tick(&host, &mut shown, 102.0).await;
        status_tick(&host, &mut shown, 102.4).await;
    });
    assert_eq!(paths(&calls), vec!["/api/v1/chats/c1/messages/m1/event"]);
    assert_eq!(body_json(&lock(&calls)[0]), json!({"type": "status", "data": {"description": "Arc legge la richiesta e sceglie cosa fare. · Tempo trascorso 0:02", "done": false}}));
    host.routing_pop(&RouteKey::Message("m1".into()));
    let turn = Turn::new(json!({"chat_id": "c1", "auth": auth, "started_at": 100.0, "phase": "attesa", "kind": "chat", "notice": "", "route": "chat", "route_source": "model"}), true);
    host.active_set("m1", turn.clone());
    run(&host, status_tick(&host, &mut shown, 141.0));
    assert_eq!(body_json(lock(&calls).last().unwrap())["data"]["description"], json!("In attesa della risposta. · Tempo trascorso 0:41"));
    turn.set("shown_chars", json!(12));
    run(&host, status_tick(&host, &mut shown, 142.0));
    assert_eq!(body_json(lock(&calls).last().unwrap())["data"], json!({"description": "", "done": true, "hidden": true}));
    let count = lock(&calls).len();
    run(&host, status_tick(&host, &mut shown, 143.0));
    assert_eq!(lock(&calls).len(), count);
}

/// Audit 2026-11-29: an answer queued behind a job's turn on the one model, or whose prompt the engine
/// is still reading, expired at its 45 / 120 s silence limit. The status tick's reading moves its
/// deadline, with the attribution the status line uses; an empty reading moves nothing.
#[test]
fn test_an_answer_the_engine_still_holds_keeps_its_deadline_moving() {
    use super::handle::keep_engine_waits;
    let (host, _calls, _dir) = fixture(|_| ok(200, b"{}"));
    let auth = json!({"authorization": "Bearer t"});
    let turn = Turn::new(json!({"chat_id": "c1", "auth": auth, "started_at": 100.0, "deadline": 145.0, "plain_limit_s": 45, "limit_s": 45,
                                "phase": "attesa", "kind": "extraction", "notice": ""}), true);
    host.active_set("m1", turn.clone());
    // Queued since about when it started (elapsed 140 s, waited 139.5 s): alive with its limit from now.
    keep_engine_waits(&host, 240.0, &json!({"queued_ms": [139_500]}));
    assert_eq!(turn.get("deadline").as_f64(), Some(285.0));
    // The one answer waiting, while the engine reads its prompt.
    keep_engine_waits(&host, 280.0, &json!({"total": 60_000, "processed": 20_000}));
    assert_eq!(turn.get("deadline").as_f64(), Some(325.0));
    // A dead engine, or a job's request queued long after this answer: nothing moves.
    keep_engine_waits(&host, 320.0, &json!({}));
    keep_engine_waits(&host, 320.0, &json!({"queued_ms": [4_000]}));
    assert_eq!(turn.get("deadline").as_f64(), Some(325.0));
    // Founder, 2026-11-29: after its first text too, an answer the engine reports in progress under its
    // message id (generating a long tool call, which shows nothing) is never cut; another answer's id,
    // or the engine's reading or queue without the id, moves nothing once text has come.
    turn.set("shown_chars", json!(40));
    keep_engine_waits(&host, 320.0, &json!({"working": ["m2"], "total": 9, "processed": 1, "queued_ms": [219_500]}));
    assert_eq!(turn.get("deadline").as_f64(), Some(325.0));
    keep_engine_waits(&host, 40_000.0, &json!({"working": ["m1"]}));
    assert_eq!(turn.get("deadline").as_f64(), Some(40_045.0), "no ceiling");
    turn.set("settled", json!(true));
    keep_engine_waits(&host, 41_000.0, &json!({"working": ["m1"]}));
    assert_eq!(turn.get("deadline").as_f64(), Some(40_045.0), "a settled answer is left alone");
}

#[test]
fn test_a_project_live_view_and_a_finished_turn_take_the_line_away() {
    use super::handle::status_tick;
    let (host, calls, _dir) = fixture(|_| ok(200, b"{}"));
    let auth = json!({"authorization": "Bearer t"});
    let m2 = Turn::new(json!({"chat_id": "c2", "auth": auth, "started_at": 0.0, "phase": "inoltro", "notice": ""}), true);
    let m3 = Turn::new(json!({"chat_id": "c3", "auth": auth, "started_at": 0.0, "phase": "inoltro", "notice": ""}), true);
    host.active_set("m2", m2.clone());
    host.active_set("m3", m3);
    let mut shown = Vec::new();
    run(&host, status_tick(&host, &mut shown, 1.0));
    assert_eq!(lock(&calls).len(), 2);
    m2.set("developer_live", json!({"\u{0}obj": 1}));
    host.active_pop("m3");
    run(&host, status_tick(&host, &mut shown, 2.0));
    let hidden: std::collections::BTreeSet<String> =
        lock(&calls)[2..].iter().filter(|c| body_json(c)["data"]["hidden"] == json!(true)).map(|c| c.path.clone()).collect();
    assert_eq!(hidden, ["/api/v1/chats/c2/messages/m2/event".to_string(), "/api/v1/chats/c3/messages/m3/event".to_string()].into());
}

// GET /earendel/jobs: the native app's notification when a developer job ends ---------------------

fn get_jobs(host: &Arc<Host>) -> String {
    get_jobs_as(host, "fixture")
}

fn get_jobs_as(host: &Arc<Host>, token: &str) -> String {
    let request = format!("GET /earendel/jobs HTTP/1.1\r\nAuthorization: Bearer {token}\r\n\r\n").into_bytes();
    let answer = run(host, async {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let h = host.clone();
        tokio::task::spawn_local(async move {
            let (stream, _) = listener.accept().await.unwrap();
            super::handle::connection(h, stream).await;
        });
        let mut client = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        client.write_all(&request).await.unwrap();
        let mut out = Vec::new();
        client.read_to_end(&mut out).await.unwrap();
        out
    });
    String::from_utf8_lossy(&answer).into_owned()
}

fn ask_raw(host: &Arc<Host>, request: Vec<u8>) -> String {
    let answer = run(host, async {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let h = host.clone();
        tokio::task::spawn_local(async move {
            let (stream, _) = listener.accept().await.unwrap();
            super::handle::connection(h, stream).await;
        });
        let mut client = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        client.write_all(&request).await.unwrap();
        let mut out = Vec::new();
        client.read_to_end(&mut out).await.unwrap();
        out
    });
    String::from_utf8_lossy(&answer).into_owned()
}

// The session search: the sidebar's route (the app's login) and the chat's MCP endpoint (its key).
#[test]
fn test_the_session_search_routes_answer_their_own_callers() {
    use crate::session_search as ss;
    let (host, _calls, dir) = fixture(|call| {
        if call.path == "/api/v1/auths/" {
            ok(200, br#"{"id": "user-http"}"#)
        } else {
            ok(404, b"{}")
        }
    });
    let chats = rusqlite::Connection::open(dir.join("webui.db")).unwrap();
    chats
        .execute_batch(
            "CREATE TABLE chat (id VARCHAR PRIMARY KEY, user_id VARCHAR, title TEXT, updated_at BIGINT, archived BOOLEAN, chat JSON);
             INSERT INTO chat VALUES ('c-pane', 'user-http', 'Ricetta', 10, 0, '{\"messages\": [{\"role\": \"user\", \"content\": \"il lievito madre\"}]}');",
        )
        .unwrap();
    *ss::TEST_SOURCES.lock().unwrap() = Some(ss::Sources { webui_db: dir.join("webui.db"), projects: dir.join("Projects"), memory: dir.join("memory"), chat_db: dir.join("chat").join("chat.db"), chat_owner: None });
    let local = "Host: 127.0.0.1:47321\r\n";
    let found = ask_raw(&host, format!("GET /earendel/sessions/search?q=lievito HTTP/1.1\r\n{local}Authorization: Bearer fixture\r\n\r\n").into_bytes());
    assert!(found.starts_with("HTTP/1.1 200") && found.contains("\"chat_id\": \"c-pane\""), "{found}");
    let anonymous = ask_raw(&host, format!("GET /earendel/sessions/search?q=lievito HTTP/1.1\r\n{local}\r\n").into_bytes());
    assert!(anonymous.starts_with("HTTP/1.1 403"), "{anonymous}");
    let browser = ask_raw(&host, format!("GET /earendel/sessions/search?q=lievito HTTP/1.1\r\n{local}Origin: http://evil.example\r\nAuthorization: Bearer fixture\r\n\r\n").into_bytes());
    assert!(browser.starts_with("HTTP/1.1 403"), "{browser}");

    let call = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"cerca_sessioni","arguments":{"query":"lievito"}}}"#;
    let mcp = |key: &str| {
        ask_raw(
            &host,
            format!(
                "POST /earendel/mcp/sessions HTTP/1.1\r\n{local}Authorization: Bearer {key}\r\nX-Earendel-User: user-http\r\nX-Earendel-Chat: c-altra\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{call}",
                call.len()
            )
            .into_bytes(),
        )
    };
    let refused = mcp("not-the-key");
    assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
    let answered = mcp(ss::local_key().unwrap());
    assert!(answered.starts_with("HTTP/1.1 200") && answered.contains("Ricetta") && answered.contains("id: c-pane"), "{answered}");
    *ss::TEST_SOURCES.lock().unwrap() = None;
}

#[test]
fn test_job_result_follows_the_delivery_headline() {
    use super::state::job_result;
    assert_eq!(job_result("risposta", "verified"), "verified");
    assert_eq!(job_result("risposta", "reserved"), "reserved");
    assert_eq!(job_result("risposta", ""), "answered");
    assert_eq!(job_result("annullata", "verified"), "cancelled");
    for outcome in ["fallita", "scaduta", ""] {
        assert_eq!(job_result(outcome, ""), "failed", "{outcome}");
    }
}

#[test]
fn a_finished_chat_turn_is_told_to_the_routines_but_not_to_the_app() {
    // Live final26: a routine's chat turn expired and its card said «Risposto in chat»; the
    // routines learn each chat turn's end, the app's job notifications stay for jobs only.
    let (host, _calls, _dir) = fixture(|_| ok(200, b"{}"));
    for (message, chat, outcome) in [("m0", "c0", "scaduta"), ("m1", "c1", "risposta"), ("m2", "c2", "annullata"), ("m3", "c3", "fallita")] {
        host.remember(&Turn::new(json!({"message_id": message, "chat_id": chat, "outcome": outcome}), true));
    }
    host.remember(&Turn::new(json!({"message_id": "m4", "chat_id": "", "outcome": "risposta"}), true));
    let finished = crate::routines::http::view(&host).finished;
    let ends: Vec<(String, String)> = finished.iter().map(|(_, chat, result)| (chat.clone(), result.clone())).collect();
    assert_eq!(ends, vec![("c0".into(), "timed_out".into()), ("c1".into(), "answered".into()), ("c2".into(), "cancelled".into()), ("c3".into(), "failed".into())]);
    let seqs: Vec<u64> = finished.iter().map(|(seq, _, _)| *seq).collect();
    assert!(seqs.windows(2).all(|w| w[0] < w[1]), "one counter with the jobs: {seqs:?}");
    assert_eq!(super::handle::finished_jobs(&host), json!({"finished": []}), "no job notification for a chat turn");
}

#[test]
fn test_a_finished_developer_job_is_listed_once_for_the_app() {
    let (host, _calls, _dir) = fixture(|_| ok(200, b"{}"));
    let chat = Turn::new(json!({"message_id": "m0", "chat_id": "c0", "outcome": "risposta"}), true);
    host.remember(&chat);
    let job = Turn::new(json!({"message_id": "m1", "chat_id": "c1", "developer_contract": {"runtime": "python"},
                               "outcome": "fallita"}), true);
    host.remember(&job);
    job.set("outcome", json!("risposta"));
    job.set("delivery", json!("verified"));
    host.remember(&job); // remembered twice: one entry, with the last result
    let listed = super::handle::finished_jobs(&host);
    // The chat turn took seq 1 (the routines' counter is shared), not a place in this list.
    assert_eq!(listed, json!({"finished": [{"seq": 3, "chat_id": "c1", "result": "verified"}]}));
    for n in 0..25 {
        lock(&host.last).finish_job(&format!("x{n}"), "c", "failed");
    }
    let jobs = &lock(&host.last).jobs;
    assert_eq!(jobs.len(), super::state::FINISHED_JOBS);
    assert_eq!(jobs.last().unwrap().seq, 28);
}

#[test]
fn test_jobs_endpoint_needs_the_local_login() {
    let (host, _calls, _dir) = fixture(|_| ok(200, b"{}"));
    lock(&host.last).finish_job("m1", "c1", "reserved");
    let answer = get_jobs(&host);
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.ends_with(r#"{"finished": [{"seq": 1, "chat_id": "c1", "result": "reserved"}]}"#), "{answer}");
    let (refused, _calls, _dir) = fixture(|_| ok(401, b"{}"));
    lock(&refused.last).finish_job("m1", "c1", "reserved");
    let answer = get_jobs(&refused);
    assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
    assert!(!answer.contains("c1"), "{answer}");
}

#[test]
fn test_jobs_endpoint_lists_only_chats_the_caller_can_open() {
    // Open WebUI shows c1 only to alice and c2 only to bob; both are logged in.
    let (host, calls, _dir) = fixture(|call| {
        let who = call.headers.get("authorization").and_then(|v| v.as_str()).unwrap_or("").to_string();
        match (call.path.as_str(), who.as_str()) {
            ("/api/v1/auths/", _) => ok(200, b"{}"),
            ("/api/v1/chats/c1", "Bearer alice") | ("/api/v1/chats/c2", "Bearer bob") => ok(200, b"{}"),
            _ => ok(404, b"{}"),
        }
    });
    {
        let mut last = lock(&host.last);
        last.finish_job("m1", "c1", "verified");
        last.finish_job("m2", "c2", "failed");
        last.finish_job("m3", "c1", "reserved");
    }
    let alice = get_jobs_as(&host, "alice");
    assert!(alice.ends_with(r#"{"finished": [{"seq": 1, "chat_id": "c1", "result": "verified"}, {"seq": 3, "chat_id": "c1", "result": "reserved"}]}"#), "{alice}");
    let bob = get_jobs_as(&host, "bob");
    assert!(bob.ends_with(r#"{"finished": [{"seq": 2, "chat_id": "c2", "result": "failed"}]}"#), "{bob}");
    // One visibility question per chat, not per job.
    let asked = lock(&calls).iter().filter(|c| c.path == "/api/v1/chats/c1" && c.headers.get("authorization") == Some(&json!("Bearer alice"))).count();
    assert_eq!(asked, 1);
}

// Native controls: a second Open WebUI account must not read or stop another account's work ----

const WINDOW_A: &str = "0f0e0d0c-0b0a-4908-8706-050403020100";
const WINDOW_B: &str = "1f1e1d1c-1b1a-4918-8716-151413121110";

/// A verification run in progress, started from WINDOW_A; records every stop it is asked for.
struct Running(Arc<Mutex<Vec<String>>>);

impl Verification for Running {
    fn unsafe_backend(&self) -> bool {
        false
    }
    fn backend_stop<'a>(&'a self) -> LocalFuture<'a, bool> {
        Box::pin(async { true })
    }
    fn busy(&self) -> bool {
        true
    }
    fn stop<'a>(&'a self, reason: &'a str) -> LocalFuture<'a, bool> {
        lock(&self.0).push(reason.to_string());
        Box::pin(async { true })
    }
    fn wait_task<'a>(&'a self, _seconds: f64) -> LocalFuture<'a, bool> {
        Box::pin(async { true })
    }
    fn owner(&self) -> Value {
        json!(WINDOW_A)
    }
    fn status(&self) -> Value {
        json!({"state": "running", "report": {"chat_id": "verification-chat"}})
    }
    fn start<'a>(&'a self, _host: &'a Arc<Host>, _auth: &'a Headers, _window: &'a str, _profile: &'a Value) -> LocalFuture<'a, (i64, Value)> {
        Box::pin(async { (202, json!({"state": "running"})) })
    }
}

/// Open WebUI with two accounts: `Bearer alice` is user `alice`, `Bearer bob` is user `bob`.
fn two_accounts(call: &Call) -> Res<Exchanged> {
    let who = call.headers.get("authorization").and_then(|v| v.as_str()).unwrap_or("").to_string();
    match (call.path.as_str(), who.as_str()) {
        ("/api/v1/auths/", "Bearer alice") => ok(200, br#"{"id": "alice"}"#),
        ("/api/v1/auths/", "Bearer bob") => ok(200, br#"{"id": "bob"}"#),
        ("/api/v1/auths/", _) => ok(401, b"{}"),
        (path, _) if path.ends_with("/stop") => ok(200, br#"{"status": true}"#),
        _ => ok(200, b"{}"),
    }
}

fn native(host: &Arc<Host>, method: &str, route: &str, token: Option<&str>, window: &str) -> String {
    native_scoped(host, method, route, token, window, "")
}

fn native_scoped(host: &Arc<Host>, method: &str, route: &str, token: Option<&str>, window: &str, response: &str) -> String {
    run(host, native_async(host, method, route, token, window, response))
}

async fn native_async(host: &Arc<Host>, method: &str, route: &str, token: Option<&str>, window: &str, response: &str) -> String {
    let login = token.map(|t| format!("Authorization: Bearer {t}\r\n")).unwrap_or_default();
    let request = format!("{method} {route} HTTP/1.1\r\n{login}X-Earendel-Window: {window}\r\nX-Earendel-Stop-Response: {response}\r\nContent-Length: 0\r\n\r\n").into_bytes();
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let h = host.clone();
    tokio::task::spawn_local(async move {
        let (stream, _) = listener.accept().await.unwrap();
        super::handle::connection(h, stream).await;
    });
    let mut client = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    client.write_all(&request).await.unwrap();
    let mut out = Vec::new();
    client.read_to_end(&mut out).await.unwrap();
    String::from_utf8_lossy(&out).into_owned()
}

fn verification_host(stops: &Arc<Mutex<Vec<String>>>) -> Arc<Host> {
    let mut services = quiet_services();
    services.verification = Box::new(Running(stops.clone()));
    let (host, _calls) = host_with(&scratch("verify-owner"), services, Box::new(two_accounts));
    let started = native(&host, "POST", "/earendel/verification/start", Some("alice"), WINDOW_A);
    assert!(started.starts_with("HTTP/1.1 202"), "{started}");
    host
}

#[test]
fn cloud_history_rejects_anonymous_and_webui_admin_without_an_upstream_request() {
    let (host, calls) = host_with(&scratch("cloud-history"), quiet_services(), Box::new(|_| {
        ok(200, br#"{"id":"alice","role":"admin"}"#)
    }));
    for token in [None, Some("alice")] {
        let answer = native(&host, "GET", "/earendel/cloud/history", token, WINDOW_A);
        assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
    }
    assert!(lock(&calls).is_empty());
}

#[test]
fn test_verification_status_is_shown_only_to_the_account_that_started_it() {
    let host = verification_host(&Arc::new(Mutex::new(Vec::new())));
    let alice = native(&host, "GET", "/earendel/verification", Some("alice"), WINDOW_A);
    assert!(alice.contains("verification-chat"), "{alice}");
    let bob = native(&host, "GET", "/earendel/verification", Some("bob"), WINDOW_B);
    assert!(bob.starts_with("HTTP/1.1 200"), "{bob}");
    assert!(bob.ends_with(r#"{"state": "busy"}"#), "{bob}");
}

/// No run since the host started: the latest saved report (V.2), which only the Mac's admin reads.
struct Restored;

impl Verification for Restored {
    fn unsafe_backend(&self) -> bool {
        false
    }
    fn backend_stop<'a>(&'a self) -> LocalFuture<'a, bool> {
        Box::pin(async { true })
    }
    fn busy(&self) -> bool {
        false
    }
    fn stop<'a>(&'a self, _reason: &'a str) -> LocalFuture<'a, bool> {
        Box::pin(async { true })
    }
    fn wait_task<'a>(&'a self, _seconds: f64) -> LocalFuture<'a, bool> {
        Box::pin(async { true })
    }
    fn owner(&self) -> Value {
        Value::Null
    }
    fn status(&self) -> Value {
        json!({"state": "finished", "run_id": "saved-run", "restored": true})
    }
    fn start<'a>(&'a self, _host: &'a Arc<Host>, _auth: &'a Headers, _window: &'a str, _profile: &'a Value) -> LocalFuture<'a, (i64, Value)> {
        Box::pin(async { (202, json!({"state": "running"})) })
    }
}

/// V.2 (6b): after a restart the Verification page reads the Mac's latest saved report; it holds the
/// Mac's diagnostics, so another Open WebUI account still reads idle.
#[test]
fn test_a_restored_verification_report_is_the_admins_only() {
    let mut services = quiet_services();
    services.verification = Box::new(Restored);
    let (host, _calls) = host_with(&scratch("verify-restored"), services, Box::new(|call: &Call| {
        let who = call.headers.get("authorization").and_then(|v| v.as_str()).unwrap_or("").to_string();
        match (call.path.as_str(), who.as_str()) {
            ("/api/v1/auths/", "Bearer alice") => ok(200, br#"{"id": "alice", "role": "admin"}"#),
            ("/api/v1/auths/", "Bearer bob") => ok(200, br#"{"id": "bob", "role": "user"}"#),
            ("/api/v1/auths/", _) => ok(401, b"{}"),
            _ => ok(200, b"{}"),
        }
    }));
    let alice = native(&host, "GET", "/earendel/verification", Some("alice"), WINDOW_A);
    assert!(alice.contains("saved-run"), "{alice}");
    let bob = native(&host, "GET", "/earendel/verification", Some("bob"), WINDOW_B);
    assert!(bob.ends_with(r#"{"state": "idle"}"#), "{bob}");
}

#[test]
fn test_only_the_account_that_started_a_verification_can_stop_or_interrupt_it() {
    let stops = Arc::new(Mutex::new(Vec::new()));
    let host = verification_host(&stops);
    for route in ["/earendel/verification/activity", "/earendel/verification/stop"] {
        let bob = native(&host, "POST", route, Some("bob"), WINDOW_B);
        assert!(bob.starts_with("HTTP/1.1 403"), "{route}: {bob}");
        let bob_with_alices_window = native(&host, "POST", route, Some("bob"), WINDOW_A);
        assert!(bob_with_alices_window.starts_with("HTTP/1.1 403"), "{route}: {bob_with_alices_window}");
    }
    assert!(lock(&stops).is_empty(), "{:?}", lock(&stops));
    let alice = native(&host, "POST", "/earendel/verification/activity", Some("alice"), WINDOW_A);
    assert!(alice.starts_with("HTTP/1.1 200"), "{alice}");
    assert_eq!(*lock(&stops), vec!["user_activity".to_string()]);
}

#[test]
fn test_window_stop_needs_the_login_of_the_account_that_owns_the_window() {
    let stops = Arc::new(Mutex::new(Vec::new()));
    let host = verification_host(&stops);
    let turn = Turn::new(
        json!({"cancelled": false, "pending_forward": false, "chat_id": "c-alice", "message_id": "m-alice",
               "auth": {"authorization": "Bearer alice"}, "kind": "chat", "phase": "attesa", "outcome": "", "notice": "",
               "started_at": monotonic(), "window_id": WINDOW_A}),
        true,
    );
    host.active_set("m-alice", turn.clone());
    let anonymous = native(&host, "POST", "/earendel/stop", None, WINDOW_A);
    assert!(anonymous.starts_with("HTTP/1.1 403"), "{anonymous}");
    let bob = native(&host, "POST", "/earendel/stop", Some("bob"), WINDOW_A);
    assert!(bob.starts_with("HTTP/1.1 403"), "{bob}");
    assert!(!turn.truthy("cancelled"), "another account stopped alice's turn");
    assert!(lock(&stops).is_empty(), "another account stopped alice's verification: {:?}", lock(&stops));
    let alice = native(&host, "POST", "/earendel/stop", Some("alice"), WINDOW_A);
    assert!(alice.starts_with("HTTP/1.1 200"), "{alice}");
    assert!(turn.truthy("cancelled"));
    assert_eq!(*lock(&stops), vec!["window_closed".to_string()]);
}

/// 2026-10-30 live test: the chat's own Stop button goes away once the host takes the job over.
/// The window asks which of its chats still has a job running, to keep its own Stop visible.
#[test]
fn test_running_lists_only_this_windows_jobs_of_this_account() {
    let (host, _calls) = host_with(&scratch("running"), quiet_services(), Box::new(two_accounts));
    let job = |chat: &str, who: &str, window: &str| {
        Turn::new(
            json!({"chat_id": chat, "message_id": format!("m-{chat}"), "auth": {"authorization": format!("Bearer {who}")},
                   "window_id": window, "developer_contract": {"runtime": "python"}, "phase": "strumento", "started_at": monotonic()}),
            true,
        )
    };
    let local = job("a1", "alice", WINDOW_A);
    local.add_provider_tasks(["earendel-project-local".to_owned()]);
    host.active_set("m-a1", local);
    let sibling = job("a1", "alice", WINDOW_A);
    sibling.set("message_id", json!("cloud"));
    sibling.add_provider_tasks(["earendel-project-cloud".to_owned()]);
    host.active_set("cloud", sibling);
    host.active_set("m-a2", job("a2", "alice", WINDOW_B));
    host.active_set("m-b1", job("b1", "bob", WINDOW_A));
    let chat = Turn::new(json!({"chat_id": "a3", "message_id": "m-a3", "auth": {"authorization": "Bearer alice"}, "window_id": WINDOW_A, "phase": "attesa"}), true);
    host.active_set("m-a3", chat);
    let alice = native(&host, "GET", "/earendel/running", Some("alice"), WINDOW_A);
    assert!(alice.starts_with("HTTP/1.1 200"), "{alice}");
    let payload: Value = serde_json::from_str(alice.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(payload["chats"], json!(["a1"]));
    let jobs = payload["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 2);
    assert!(jobs.contains(&json!({"chat":"a1","message":"m-a1","task":"earendel-project-local"})));
    assert!(jobs.contains(&json!({"chat":"a1","message":"cloud","task":"earendel-project-cloud"})));
    let bob = native(&host, "GET", "/earendel/running", Some("bob"), WINDOW_B);
    assert!(bob.ends_with(r#"{"chats": [], "jobs": []}"#), "{bob}");
    let anonymous = native(&host, "GET", "/earendel/running", None, WINDOW_A);
    assert!(anonymous.starts_with("HTTP/1.1 403"), "{anonymous}");
}

#[test]
fn the_elapsed_time_counts_from_the_send_not_from_the_route() {
    // Live test on final5: "Tempo trascorso" restarted at 0:00 once the route was chosen, because the
    // turn took a fresh clock after routing. The turn now keeps the time the message reached the host.
    let (host, _calls, _dir) = fixture(|_| ok(200, b"{}"));
    let sent = monotonic() - 12.0;
    host.sent_set("routed", sent);
    let (_, turn) = begin_turn(&host, "routed", "chat", None);
    assert_eq!(turn.unwrap().get("started_at").as_f64(), Some(sent));
    assert_eq!(host.sent_take("routed"), None, "taken once");
    let line = super::handle::status_line(&super::handle::progress_of(&json!({"phase": "attesa", "started_at": sent}), sent + 12.0, None));
    assert!(line.contains("Tempo trascorso 0:12"), "{line}");
    // A message that was never routed starts its clock now.
    let before = monotonic();
    let (_, plain) = begin_turn(&host, "plain", "chat", None);
    assert!(plain.unwrap().get("started_at").as_f64().unwrap() >= before);
    // Bounded memory.
    for n in 0..100 {
        host.sent_set(&format!("m{n}"), 1.0);
    }
    assert_eq!(host.sent_take("m0"), None);
    assert_eq!(host.sent_take("m99"), Some(1.0));
}

// Live final7 (2026-10-30): "oggi che data abbiamo?" thought 6,024 tokens and expired at 120 s; the
// reply was replaced and its reasoning was not saved anywhere. A failed turn now keeps it.
#[test]
fn a_failed_turn_keeps_its_reasoning_in_the_logs() {
    let message = json!({
        "content": "<details type=\"reasoning\" done=\"false\" duration=\"118\">\n<summary>Ragionamento</summary>\n> Oggi è il 30 ottobre 2026, ma il modello…\n</details>\n",
        "output": [{"type": "reasoning", "id": "r1", "content": [{"type": "output_text", "text": "Il sistema dice venerdì 30 ottobre 2026."}]}],
    });
    let text = super::view::reasoning_text(&message);
    assert!(text.contains("Il sistema dice venerdì 30 ottobre 2026.") && text.contains("Oggi è il 30 ottobre 2026"), "{text}");
    assert!(!text.contains("<summary>") && !text.contains("Ragionamento</summary>"));
    assert_eq!(super::view::reasoning_text(&json!({"content": "Oggi è venerdì."})), "");

    let dir = std::env::temp_dir().join(format!("earendel-failed-reasoning-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = super::recall::keep_failed_reasoning(&dir, "msg/../1", "scaduta", &text).unwrap();
    assert!(path.starts_with(&dir) && path.file_name().unwrap().to_str().unwrap().ends_with("-msg1.txt"), "{path:?}");
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.starts_with("outcome: scaduta\n") && saved.contains("Il sistema dice"));
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    for i in 0..super::recall::FAILED_REASONING_FILES + 5 {
        std::thread::sleep(std::time::Duration::from_millis(2));
        super::recall::keep_failed_reasoning(&dir, &format!("m{i}"), "fallita", "x").unwrap();
    }
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), super::recall::FAILED_REASONING_FILES, "the newest are kept");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_app_commands_that_replaced_the_python_scripts_check_their_arguments() {
    let line = |words: &[&str]| -> Vec<String> { std::iter::once("earendel-host").chain(words.iter().copied()).map(String::from).collect() };
    assert_eq!(super::app::tool(&line(&[])), None, "no command: the task module");
    assert_eq!(super::app::tool(&line(&["check"])), None, "the self-check stays in main_with");
    assert_eq!(super::app::tool(&line(&["diagnostics"])), Some(2));
    assert_eq!(super::app::tool(&line(&["diagnostics", "export"])), Some(2), "a destination is needed");
    assert_eq!(super::app::tool(&line(&["diagnostics", "export", "--destination"])), Some(2));
    assert_eq!(super::app::tool(&line(&["diagnostics", "export", "--other", "x"])), Some(2));
    assert_eq!(super::app::tool(&line(&["resident", "nothing"])), Some(1), "resident_model.py's usage error");
}

/// Live final27f/g: a chat answer that added the rows of a CSV by hand (three wrong yearly totals)
/// ended with `response_verified: true`, which only meant that the turn ended normally. A response is
/// verified only when something checked what it delivered (a verified file, command result or project).
#[test]
fn only_a_checked_result_makes_a_response_verified() {
    let (host, _calls, _dir) = fixture(|_| ok(200, b"{}"));
    let prose = host.new_trace(None);
    prose.finish("succeeded");
    let checked = host.new_trace(None);
    checked.emit("artifact", &[("tool", json!("write_file")), ("tool_outcome", json!("verified"))]);
    checked.finish("succeeded");
    let failed_check = host.new_trace(None);
    failed_check.emit("artifact", &[("tool", json!("write_file")), ("tool_outcome", json!("failed"))]);
    failed_check.finish("succeeded");
    let (events, _) = lock(&host.diagnostics.store).read(&crate::runtime_diagnostics::NativeSeams).unwrap();
    let verified: Vec<bool> = events
        .iter()
        .filter(|e| e.iter().any(|(k, v)| k == "event" && matches!(v, earendel_data::pyjson::Val::Str(s) if s == "terminal")))
        .map(|e| e.iter().any(|(k, v)| k == "response_verified" && matches!(v, earendel_data::pyjson::Val::Bool(true))))
        .collect();
    assert_eq!(verified, vec![false, true, false]);
}

/// Live final27o/p: the first question on a 29K-token document showed only «In attesa della
/// risposta» for 75 s. While the engine reads a long prompt the line says how far it is.
#[test]
fn test_a_long_first_read_shows_how_far_the_model_read() {
    use super::handle::{status_line, with_reading};
    let waiting = json!({"kind": "chat", "phase": "attesa", "label": "In attesa della risposta.", "elapsed_ms": 31000, "route": "chat", "route_source": "rule"});
    let mut live = waiting.clone();
    with_reading(&mut live, &json!({"model": "qwen3.6-35b-coding", "total": 29035, "cache": 0, "processed": 12000}));
    assert_eq!(status_line(&live), "Arc legge il documento: 12.000 di 29.035 token · Tempo trascorso 0:31");
    // Short prompts, a finished read, no reading, or an answer already writing: the usual line.
    for reading in [json!({"total": 900, "processed": 300}), json!({"total": 29035, "processed": 29035}), json!({})] {
        let mut live = waiting.clone();
        with_reading(&mut live, &reading);
        assert!(status_line(&live).starts_with("In attesa della risposta."), "{reading}");
    }
    let mut writing = waiting.clone();
    writing["phase"] = json!("risposta");
    with_reading(&mut writing, &json!({"total": 29035, "processed": 12000}));
    assert!(writing.get("reading").is_none());
}

/// Collaudo 2026-11-25: a question from another chat waited 80 s for a job's turn to end, under
/// «In attesa della risposta.» and a clock. When the engine has a request waiting for a busy slot
/// since about when this answer started, the line says Arc is finishing another step and this
/// answer starts when it ends; in English when the app is in English.
#[test]
fn test_a_question_waiting_for_a_busy_model_says_so() {
    use super::handle::{status_line, with_queue};
    let waiting = json!({"kind": "chat", "phase": "attesa", "label": "In attesa della risposta.", "elapsed_ms": 31000, "route": "chat", "route_source": "unavailable"});
    let mut live = waiting.clone();
    with_queue(&mut live, &json!({"queued_ms": [30400]}), None);
    assert!(status_line(&live).starts_with("Arc sta finendo un passo di un altro lavoro (un progetto o un'altra chat): la risposta parte appena finisce · Tempo trascorso 0:31"), "{}", status_line(&live));
    crate::language::FORCED.with(|f| f.set(Some(true)));
    assert!(status_line(&live).starts_with("Arc is finishing a step of other work (a project or another chat): this answer starts as soon as it ends"), "{}", status_line(&live));
    crate::language::FORCED.with(|f| f.set(None));
    // Nothing queued; only the job's next turn queued, a few seconds ago, behind this question that
    // holds the slot and is thinking: the usual line.
    for reading in [json!({}), json!({"queued_ms": [4000]})] {
        let mut live = waiting.clone();
        with_queue(&mut live, &reading, None);
        assert!(status_line(&live).starts_with("In attesa della risposta."), "{reading}");
    }
    let mut writing = waiting.clone();
    writing["phase"] = json!("risposta");
    with_queue(&mut writing, &json!({"queued_ms": [30400]}), None);
    assert!(writing.get("queued").is_none());
    let mut job = waiting.clone();
    job["developer_progress"] = json!({"phase": "generation"});
    with_queue(&mut job, &json!({"queued_ms": [30400]}), None);
    assert!(job.get("queued").is_none());
}

/// The prewarm registry is the process's own, and a newer upload cancels the running prewarm: the
/// tests that upload run one at a time.
fn prewarm_tests_one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The prewarm's trigger: after an upload the host waits for Open WebUI to store the file's text,
/// then sends the question-to-be with the mark, with the person's login and last settings; a
/// file removed before that sends nothing.
#[test]
fn test_an_uploaded_text_is_read_ahead_once_processed_unless_removed() {
    use super::prewarm::{file_removed, remember, upload_seen, MARK};
    let _one = prewarm_tests_one_at_a_time();
    super::prewarm::set_enabled_for_tests(true);
    let polls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = polls.clone();
    let (host, calls, _dir) = fixture(move |c| {
        if c.method == "GET" && c.path.starts_with("/api/v1/files/") {
            let n = seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let status = if n == 0 { "processing" } else { "completed" };
            let content = if n == 0 { String::new() } else { "Il faro di Capo Sorbo. ".repeat(5000) };
            return ok(200, &serde_json::to_vec(&json!({"id": "f9", "data": {"status": status, "content": content}})).unwrap());
        }
        ok(200, b"{}")
    });
    let login = headers(&[("authorization", "Bearer prewarm-test"), ("x-earendel-window", "w1")]);
    remember(None, &login, &json!({"model": "qwen3.6:35b-coding", "chat_id": "c0", "tool_ids": ["web"], "messages": [{"role": "user", "content": "ciao"}]}));
    let upload = serde_json::to_vec(&json!({"id": "f9", "filename": "cronaca-faro.txt", "meta": {"name": "cronaca-faro.txt", "size": 118500}})).unwrap();
    run(&host, async {
        upload_seen(&host, &login, "w1", &upload);
        for _ in 0..50 {
            if paths(&calls).iter().any(|p| p == "/api/chat/completions") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    });
    let all = lock(&calls).clone();
    let sent: Vec<_> = all.iter().filter(|c| c.path == "/api/chat/completions").collect();
    assert_eq!(sent.len(), 1, "{:?}", paths(&calls));
    assert!(all.iter().filter(|c| c.method == "GET").count() >= 2, "it waited for the processing");
    let body = body_json(sent[0]);
    assert_eq!(body["messages"], json!([{"role": "user", "content": MARK}]));
    assert_eq!(body["files"][0]["id"], "f9");
    assert_eq!(body["tool_ids"], json!(["web"]));
    assert!(body.get("chat_id").is_none());
    assert_eq!(sent[0].headers.get("authorization"), Some(&json!("Bearer prewarm-test")));

    // Removed while Open WebUI still processes it: nothing is sent.
    polls.store(0, std::sync::atomic::Ordering::SeqCst);
    let before = lock(&calls).len();
    run(&host, async {
        upload_seen(&host, &login, "w1", &upload);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(file_removed("f9"));
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    });
    assert!(lock(&calls)[before..].iter().all(|c| c.path != "/api/chat/completions"), "{:?}", paths(&calls));
}

/// Security review 2026-11-02: the engine's reading names no chat, so it must not reach another
/// account's answer. A prewarm's goes only to the login that started it; a question's only when its
/// answer is the one waiting.
#[test]
fn test_a_reading_reaches_only_its_own_answer() {
    use super::handle::reading_for;
    let (mine, other) = (json!({"authorization": "Bearer a"}), json!({"authorization": "Bearer b"}));
    let started = |auth: &Value| *auth == json!({"authorization": "Bearer a"});
    let warm = json!({"total": 29035, "processed": 12000, "prewarm": true});
    assert_eq!(reading_for(&warm, &mine, 2, started), warm);
    assert_eq!(reading_for(&warm, &other, 1, started), json!({}));
    let question = json!({"total": 29035, "processed": 12000, "prewarm": false});
    assert_eq!(reading_for(&question, &other, 1, started), question);
    assert_eq!(reading_for(&question, &mine, 2, started), json!({}), "two answers waiting: whose is it?");
}

/// Live final27v (2026-11-03): after the app started, the first upload logged «prewarm skipped: no
/// local chat settings of this login yet» and the question read 28,834 tokens (49 s). A login with no
/// chat request since the host started is read ahead with the default settings: the chat model
/// the person last used (or Heavy), no system message of their own.
#[test]
fn test_an_upload_before_any_chat_request_is_read_ahead_with_the_defaults() {
    use super::prewarm::{upload_seen, MARK};
    let _one = prewarm_tests_one_at_a_time();
    super::prewarm::set_enabled_for_tests(true);
    let (host, calls, _dir) = fixture(move |c| {
        if c.method == "GET" && c.path.starts_with("/api/v1/files/") {
            return ok(200, &serde_json::to_vec(&json!({"id": "f7", "data": {"status": "completed", "content": "Il faro. ".repeat(14000)}})).unwrap());
        }
        ok(200, b"{}")
    });
    let login = headers(&[("authorization", "Bearer never-chatted"), ("x-earendel-window", "w7")]);
    let upload = serde_json::to_vec(&json!({"id": "f7", "filename": "cronaca-faro.txt", "meta": {"name": "cronaca-faro.txt"}})).unwrap();
    run(&host, async {
        upload_seen(&host, &login, "w7", &upload);
        for _ in 0..50 {
            if paths(&calls).iter().any(|p| p == "/api/chat/completions") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    });
    let all = lock(&calls).clone();
    let sent: Vec<_> = all.iter().filter(|c| c.path == "/api/chat/completions").collect();
    assert_eq!(sent.len(), 1, "{:?}", paths(&calls));
    let body = body_json(sent[0]);
    assert!(body["model"].as_str().is_some_and(|m| !m.is_empty()), "{body}");
    assert_eq!(body["messages"], json!([{"role": "user", "content": MARK}]));
    assert_eq!(body["files"][0]["id"], "f7");
}

/// Live final28a (05:15): attached, waited 75 s, asked. The prewarm read 28,236 tokens in 70.4 s
/// (the documents model indexing on the CPU beside it), the question shared none of them (its
/// tools differed) and read 28,825 again: first text at 74.67 s against 48 s without. Off unless
/// the person turns it on (`prewarm_documents` in arc-settings.json): an upload sends nothing.
#[test]
fn test_an_upload_is_not_read_ahead_unless_the_prewarm_is_on() {
    use super::prewarm::{set_enabled_for_tests, upload_seen};
    let _one = prewarm_tests_one_at_a_time();
    set_enabled_for_tests(false);
    let (host, calls, _dir) = fixture(move |c| {
        if c.method == "GET" && c.path.starts_with("/api/v1/files/") {
            return ok(200, &serde_json::to_vec(&json!({"id": "f8", "data": {"status": "processing", "content": "Il faro. ".repeat(14000)}})).unwrap());
        }
        ok(200, b"{}")
    });
    let login = headers(&[("authorization", "Bearer off"), ("x-earendel-window", "w8")]);
    let upload = serde_json::to_vec(&json!({"id": "f8", "filename": "cronaca-faro.txt", "meta": {"name": "cronaca-faro.txt"}})).unwrap();
    run(&host, async {
        upload_seen(&host, &login, "w8", &upload);
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    });
    assert!(lock(&calls).is_empty(), "nothing polled or sent: {:?}", paths(&calls));
    set_enabled_for_tests(true);
}

/// F-039 (night run 2026-11-04, request d1741761) left only the model's proposal: the live suite sent
/// «[prova] Salva in memoria che …» (scenarios.py TEST_PREFIX), so the opening was not at the start.
/// As a person types it, as a new session's first message, it is kept confirmed before the chat answers.
#[test]
fn salva_in_memoria_as_a_new_chats_first_message_is_kept_confirmed() {
    let dir = scratch("memory-first-message");
    let memory = dir.join("memory");
    std::env::set_var(crate::personal_memory::ENV, &memory);
    let mut services = quiet_services();
    services.route_model = Box::new(Recording(Arc::new(Mutex::new(Vec::new()))));
    let (host, _calls) = host_with(&dir, services, Box::new(|c| match c.path.as_str() {
        "/api/v1/auths/" => ok(200, br#"{"id":"user-1"}"#),
        "/api/v1/chats/new" => ok(200, br#"{"id":"memory-chat"}"#),
        _ => ok(404, b"{}"),
    }));
    let text = "Salva in memoria che preferisco risposte con elenchi puntati.";
    let raw = super::view::dumps(&json!({"model": "qwen3.6:35b-coding", "parent_id": null, "id": "a1",
        "user_message": {"id": "u1", "parentId": null, "childrenIds": [], "role": "user", "content": text, "timestamp": 1},
        "messages": [{"role": "user", "content": text}]}));
    run(&host, async { route_entry(&host, &raw, &headers(&[("authorization", "Bearer t"), ("content-type", "application/json")]), None).await.unwrap() });
    let profile = memory.join(format!("{}.json", crate::personal_memory::key("user-1")));
    let original = std::fs::read(&profile).unwrap();
    let raw = super::view::dumps(&json!({"model": "qwen3.6:35b-coding", "id":"a2", "chat_id":"private-chat",
        "earendel_personal_memory":false, "messages":[{"role":"user","content":"Save to memory that I work in London."}]}));
    let routed = run(&host, async { route_entry(&host, &raw, &headers(&[("authorization","Bearer t")]), None).await.unwrap() });
    assert_eq!(super::view::loads_utf8(&routed).unwrap()["earendel_personal_memory"], false);
    assert_eq!(std::fs::read(&profile).unwrap(), original);
    assert!(!crate::personal_memory::chat_enabled(&profile, "private-chat"));
    assert!(crate::personal_memory::chat_enabled(&profile, "memory-chat"));
    let (api, _) = host_with(&dir, quiet_services(), Box::new(two_accounts));
    let route = "/earendel/memory/chat-capability?chat=private-chat";
    let query = |path, token| native(&api, "GET", path, token, WINDOW_A);
    crate::personal_memory::set_chat_enabled(&crate::personal_memory::path_for_user("alice"), "private-chat", false).unwrap();
    let enabled = |path, token| {
        let reply = query(path, token);
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        let state: Value = serde_json::from_str(reply.split_once("\r\n\r\n").unwrap().1).unwrap();
        state["enabled"].as_bool().unwrap()
    };
    assert!(!enabled(route, Some("alice")));
    assert!(enabled(route, Some("bob")));
    assert!(enabled("/earendel/memory/chat-capability?chat=other-chat", Some("alice")));
    assert!(query(route, None).starts_with("HTTP/1.1 401"));
    assert!(query("/earendel/memory/chat-capability?chat=..", Some("alice")).starts_with("HTTP/1.1 400"));
    std::env::remove_var(crate::personal_memory::ENV);
    let kept = crate::personal_memory::load(&memory.join(format!("{}.json", crate::personal_memory::key("user-1")))).unwrap();
    let entry = kept.entries.iter().find(|e| e.text.contains("elenchi puntati")).expect("an entry");
    assert!(entry.confirmed && entry.source == "chat", "{entry:?}");
    assert_eq!(entry.said.as_ref().map(|(chat, _)| chat.as_str()), Some("memory-chat"));
}

#[test]
fn publication_repairs_only_the_owned_missing_reply() {
    let parent = json!({"id":"user","role":"user","content":"trial","parentId":null,"childrenIds":["reply"]});
    let (host, calls, _dir) = fixture(move |c| {
        if c.method == "GET" {
            return ok(200,&super::view::dumps(&json!({"id":"chat","chat":{"history":{"currentId":"user","messages":{"user":parent}}}})));
        }
        ok(200,b"true")
    });
    let receipt = json!({"assistant_message_id":"reply","user_message_id":"user","user_parent_id":null,
                          "user_message_sha256":pycompat::text::sha256_hex(b"trial")});
    let turn = Turn::new(json!({"chat_id":"chat","message_id":"reply","developer_receipt":receipt,"developer_job_model":"cloud/chatgpt/gpt-6.2-sol"}),true);
    let card = json!({"id":"file","type":"file","name":"project.zip"});
    run(&host, async {
        let opts = Declare { files: Some(vec![card.clone()]), guard:Some(&turn), file_event:true, ..Default::default() };
        assert!(declare_message(&host,"chat","reply",&Headers::new(),"done",opts).await.unwrap());
    });
    let calls = lock(&calls);
    let patch = body_json(&calls[1]);
    assert_eq!(calls[1].path,"/api/v1/chats/chat/messages/reply/restore-project-reply");
    assert!(patch.get("chat").is_none());
    assert_eq!(patch["user_message_sha256"],pycompat::text::sha256_hex(b"trial"));
    assert_eq!(patch["reply"]["role"],"assistant");
    assert_eq!(patch["reply"]["model"],"cloud/chatgpt/gpt-6.2-sol");
    assert_eq!(patch["reply"]["parentId"],"user");
    assert_eq!(patch["reply"]["files"],json!([card]));
    assert_eq!(patch["reply"]["content"],"done");
    assert_eq!(body_json(&calls[2])["type"],"chat:message:files");
    assert_eq!(body_json(&calls[3])["type"],"chat:completion");
}

#[test]
fn closing_a_saved_cloud_queue_placeholder_after_reload_uses_the_bound_actor() {
    let pending = "The project is waiting to start. Requested model: GPT. Model assigned on the Mac: Heavy.";
    for observed in [None, Some("qwen3.6:35b-coding")] {
        let (host, calls, _dir) = fixture(move |c| {
            if c.method == "GET" {
                return ok(200,&super::view::dumps(&json!({"chat":{"history":{"messages":{"reply":{
                    "role":"assistant","id":"reply","parentId":"user","content":pending,"done":true,"childrenIds":[],
                    "model":"cloud/chatgpt/gpt-6.2-sol"}}}}})));
            }
            ok(200,b"true")
        });
        let receipt = json!({"assistant_message_id":"reply","user_message_id":"user","user_parent_id":null,
            "user_message_sha256":pycompat::text::sha256_hex(b"request"), "placeholder":pending, "requested_model":"cloud/chatgpt/gpt-6.2-sol",
            "answer_model":"qwen3.6:35b-coding", "applied_model":observed});
        let turn = Turn::new(json!({"chat_id":"chat","message_id":"reply","developer_receipt":receipt}),false);
        run(&host, async {
            let opts = Declare { files:Some(vec![]),guard:Some(&turn),terminal:true,..Default::default() };
            assert!(declare_message(&host,"chat","reply",&Headers::new(),"Interrupted.",opts).await.unwrap());
        });
        let calls = lock(&calls);
        let form = body_json(&calls[1]);
        assert_eq!(form["placeholder"],pending);
        assert_eq!(form["reply"]["model"],observed.unwrap_or("cloud/chatgpt/gpt-6.2-sol"));
        assert_eq!(form["reply"]["content"],"Interrupted.");
    }
}

#[test]
fn publication_refuses_a_missing_reply_of_another_or_cancelled_turn() {
    for (chat, reply, cancelled) in [("other", "reply", false), ("chat", "other", false), ("chat", "reply", true)] {
        let (host, calls, _dir) = fixture(|_| ok(200, br#"{"chat":{"history":{"messages":{}}}}"#));
        let turn = Turn::new(json!({"chat_id":chat,"message_id":reply,"cancelled":cancelled,"developer_receipt":{
            "assistant_message_id":"reply","user_message_id":"user","user_parent_id":null,
            "user_message_sha256":pycompat::text::sha256_hex(b"trial")}}), true);
        run(&host, async {
            let opts = Declare { files: Some(vec![json!({"id":"file"})]), guard: Some(&turn), file_event: true, ..Default::default() };
            assert!(!declare_message(&host, "chat", "reply", &Headers::new(), "done", opts).await.unwrap());
        });
        assert_eq!(lock(&calls).len(), 1);
    }
}

// The chat Stop over a real socket (2026-11-25, build d3769b0d) ---------------------------------
// The founder pressed the «■ Stop» of the Comandi di Arc panel about a hundred times while a job ran and
// nothing stopped: that Stop only interrupted shells. The panel now sends the chat Stop the page
// sends; these tests send that request to a host over TCP, the way the page's fetch reaches it.

/// A developer runtime that records which chats' jobs it was asked to stop.
struct Halting(Arc<Mutex<Vec<String>>>);

impl DeveloperRuntime for Halting {
    fn pending_clarification<'a>(&'a self, _h: &'a Arc<Host>, _b: &'a Value, _hd: &'a Headers) -> LocalFuture<'a, Res<Option<Value>>> {
        Box::pin(async { Ok(None) })
    }
    fn dispatch<'a>(&'a self, _h: &'a Arc<Host>, _w: &'a Writer, _b: &'a Value, _hd: &'a Headers, _t: &'a TraceRef) -> LocalFuture<'a, Res<bool>> {
        Box::pin(async { Ok(false) })
    }
    fn stop_owned<'a>(&'a self, _h: &'a Arc<Host>, t: &'a TurnRef) -> LocalFuture<'a, Res<bool>> {
        let chat = t.str("chat_id");
        Box::pin(async move {
            lock(&self.0).push(chat);
            Ok(true)
        })
    }
}

fn stop_host(name: &str) -> (Arc<Host>, Calls, Arc<Mutex<Vec<String>>>) {
    let stopped = Arc::new(Mutex::new(Vec::new()));
    let mut services = quiet_services();
    services.runtime = Box::new(Halting(stopped.clone()));
    let (host, calls) = host_with(&scratch(name), services, Box::new(two_accounts));
    (host, calls, stopped)
}

#[test]
fn test_the_chat_stop_over_tcp_ends_a_running_developer_job() {
    let (host, calls, stopped) = stop_host("stop-tcp-job");
    let job = Turn::new(
        json!({"chat_id": "a1", "message_id": "m-a1", "auth": {"authorization": "Bearer alice"}, "window_id": WINDOW_A,
               "developer_contract": {"runtime": "python"}, "phase": "strumento", "started_at": monotonic()}),
        true,
    );
    host.active_set("m-a1", job.clone());
    let answer = native(&host, "POST", "/api/tasks/chat/a1/stop", Some("alice"), WINDOW_A);
    assert!(answer.starts_with("HTTP/1.1 200") && answer.ends_with(r#"{"status": true}"#), "{answer}");
    assert_eq!(*lock(&stopped), vec!["a1".to_string()], "the job's own stop ran");
    assert!(job.truthy("cancelled"), "the job's model turn is cancelled");
    assert!(!paths(&calls).contains(&"/api/tasks/chat/a1/stop".to_string()), "the job's stop is the host's, not Open WebUI's");
}

#[test]
fn the_composer_stop_is_bound_to_the_displayed_reply_across_branches() {
    let (host, _, stopped) = stop_host("stop-sibling");
    let job = |id: &str| Turn::new(json!({"chat_id":"same","message_id":id,"auth":{"authorization":"Bearer alice"},
        "window_id":WINDOW_A,"developer_contract":{"runtime":"python"}}), true);
    let local = job("local");
    host.active_set("local", local.clone());
    let stop = |response: &str| native_scoped(&host, "POST", "/api/tasks/chat/same/stop", Some("alice"), WINDOW_A, response);
    assert!(stop("cloud").starts_with("HTTP/1.1 409"));
    assert!(!local.truthy("cancelled") && lock(&stopped).is_empty());
    let cloud = job("cloud");
    host.active_set("cloud", cloud.clone());
    assert!(stop("cloud").starts_with("HTTP/1.1 200"));
    assert!(cloud.truthy("cancelled") && !local.truthy("cancelled"));
    assert_eq!(lock(&stopped).len(), 1);
    assert!(stop("*").starts_with("HTTP/1.1 200"));
    assert!(local.truthy("cancelled"));
}

#[test]
fn scoped_stop_before_first_text_leaves_the_other_ordinary_reply_running() {
    let (host, calls) = host_with(&scratch("ordinary-stop"), quiet_services(), Box::new(|call| {
        if call.path.starts_with("/api/tasks/stop/") { ok(200, br#"{"status":true}"#) } else { two_accounts(call) }
    }));
    let auth = headers(&[("authorization","Bearer alice"),("x-earendel-window", WINDOW_A)]);
    let a = begin_turn(&host, "a", "chat", Some(&auth)).1.unwrap();
    let b = begin_turn(&host, "b", "chat", Some(&auth)).1.unwrap();
    b.add_provider_tasks(["provider-b".into()]);
    b.set("pending_forward", json!(false));
    let answer = native_scoped(&host,"POST","/api/tasks/chat/chat/stop",Some("alice"),WINDOW_A,"b");
    assert!(!a.truthy("cancelled"), "sibling was cancelled");
    assert!(answer.starts_with("HTTP/1.1 200") && b.truthy("cancelled"), "{answer}");
    let paths = paths(&calls);
    assert!(paths.iter().any(|p| p == "/api/tasks/stop/provider-b"));
    assert!(!paths.iter().any(|p| p == "/api/tasks/chat/chat/stop"));
}

#[test]
fn scoped_stop_before_provider_ack_waits_for_the_exact_task_id() {
    let (host, calls, _) = fixture(|_| ok(200, br#"{"status":true}"#));
    let auth = headers(&[("authorization","Bearer alice"),("x-earendel-window",WINDOW_A)]);
    let sibling = begin_turn(&host, "a", "chat", Some(&auth)).1.unwrap();
    run(&host, async {
        single_forward(&host, br#"{"id":"b","chat_id":"chat"}"#, || async {
            let answer = native_async(&host,"POST","/api/tasks/chat/chat/stop",Some("alice"),WINDOW_A,"b").await;
            assert!(answer.starts_with("HTTP/1.1 202"), "{answer}");
            assert!(paths(&calls).is_empty(), "no upstream cancellation before its task ID exists");
            ok(200, br#"{"task_ids":["late-b"],"chat_id":"chat"}"#)
        }, Some(&auth), true, None).await.unwrap();
    });
    assert_eq!(paths(&calls), vec!["/api/tasks/stop/late-b"]);
    assert!(!sibling.truthy("cancelled"));
}

#[test]
fn scoped_stop_during_routing_discards_only_its_own_route_before_admission() {
    struct Waiting(tokio::sync::Notify, Mutex<std::sync::mpsc::Receiver<()>>);
    impl RouteModel for Arc<Waiting> {
        fn route_request(&self, _: &Host, _: &mut Value, _: bool, _: Option<&Value>) -> Res<Option<Value>> {
            self.0.notify_one();
            lock(&self.1).recv_timeout(std::time::Duration::from_secs(8)).unwrap();
            Ok(Some(json!({"route":"project"})))
        }
    }
    let (release, wait) = std::sync::mpsc::channel();
    let router = Arc::new(Waiting(tokio::sync::Notify::new(), Mutex::new(wait)));
    let mut services = quiet_services();
    services.route_model = Box::new(router.clone());
    let (host, _) = host_with(&scratch("route-stop"), services, Box::new(two_accounts));
    let auth = headers(&[("authorization","Bearer alice"),("x-earendel-window",WINDOW_A)]);
    let sibling = host.routing_key("a");
    host.routing_set(sibling.clone(), json!({"chat_id":"chat","message_id":"a","auth":{"authorization":"Bearer alice"},"window_id":WINDOW_A}));
    let raw = super::view::dumps(&json!({"id":"b","chat_id":"chat","model":"qwen3.5:9b","messages":[{"role":"user","content":"Build a clock"}]}));
    run(&host, async {
        let stop = async {
            router.0.notified().await;
            for (who, window, status) in [("bob",WINDOW_A,403),("alice",WINDOW_B,403),("alice",WINDOW_A,200)] {
                let answer = native_async(&host,"POST","/api/tasks/chat/chat/stop",Some(who),window,"b").await;
                assert!(answer.starts_with(&format!("HTTP/1.1 {status}")), "{answer}");
            }
            release.send(()).unwrap();
        };
        let (routed, _) = tokio::join!(route_entry(&host, &raw, &auth, None), stop);
        assert_eq!(routed.unwrap_err().kind, "RoutingCancelled");
        assert_eq!(host.routing_values().len(), 1);
        assert!(host.routing_pop(&sibling).unwrap()["cancelled"].is_null());
    });
}

#[test]
fn an_unavailable_model_returns_a_readable_retry_without_starting_work() {
    struct Offline;
    impl RouteModel for Offline {
        fn route_request(&self, _: &Host, _: &mut Value, _: bool, _: Option<&Value>) -> Res<Option<Value>> {
            Err(super::Fail::new("RoutingUnavailable", "The model is unavailable. Try again."))
        }
    }
    let mut services = quiet_services();
    services.route_model = Box::new(Offline);
    let (host, calls) = host_with(&scratch("route-unavailable"), services, Box::new(two_accounts));
    let auth = headers(&[("authorization","Bearer alice"),("x-earendel-window",WINDOW_A)]);
    let body = json!({"id":"offline-router","chat_id":"chat","model":"qwen3.5:9b","messages":[{"role":"user","content":"Build a clock"}]});
    run(&host, async {
        let writer = Writer::buffer();
        super::completion::complete_traced(&host, &writer, "/api/chat/completions", &auth,
            super::view::dumps(&body), &host.new_trace(Some(&body))).await.unwrap();
        let reply = String::from_utf8(writer.written().await).unwrap();
        assert!(reply.starts_with("HTTP/1.1 503"), "{reply}");
        let response: Value = serde_json::from_str(reply.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(response["detail"], "The model is unavailable. Try again.");
    });
    assert!(host.routing_values().is_empty());
    assert!(!paths(&calls).iter().any(|p| p.contains("/completions")));
}

#[test]
fn scoped_stop_during_approved_cloud_routing_revokes_only_that_grant() {
    use crate::cloud_projects::turn;
    const MODEL: &str = "cloud/chatgpt/test";
    const REQUEST: &str = "Build a clock";
    struct CancelDuringRouting;
    impl RouteModel for CancelDuringRouting {
        fn route_request(&self, host: &Host, body: &mut Value, project: bool, _: Option<&Value>) -> Res<Option<Value>> {
            assert!(project);
            assert_eq!(body[crate::chat_agent::CLOUD_KEY], crate::chat_agent::APPROVED_PROJECT);
            assert_eq!(host.cancel_routing_response("chat", "stopped-grant-reply", &json!({"authorization":"Bearer alice"}), &json!(WINDOW_A)), 200);
            Ok(Some(json!({"route":"project"})))
        }
    }
    let dir = scratch("cloud-stop-grant");
    let account = crate::cloud_gate::account_key("alice");
    let project = dir.join(&account).join("clock");
    let grant = |message| turn::issue(&account, message, &project, MODEL, turn::Scope::New, false, REQUEST).unwrap();
    let (active, sibling) = (grant("stopped-grant-reply"), grant("sibling-grant-reply"));
    let mut services = quiet_services();
    services.route_model = Box::new(CancelDuringRouting);
    let (host, calls) = host_with(&dir, services, Box::new(two_accounts));
    let auth = headers(&[("authorization","Bearer alice"),("x-earendel-window",WINDOW_A),
        ("x-earendel-project-grant", &active),("x-earendel-expected-cloud-model",MODEL)]);
    let body = json!({"id":"stopped-grant-reply","chat_id":"chat","model":MODEL,"messages":[{"role":"user","content":REQUEST}]});
    run(&host, async {
        let writer = Writer::buffer();
        super::completion::complete_traced(&host, &writer, "/api/chat/completions", &auth,
            super::view::dumps(&body), &host.new_trace(Some(&body))).await.unwrap();
        let reply = String::from_utf8(writer.written().await).unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"));
        let response: Value = serde_json::from_str(reply.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(response, json!({"chat_id":"chat","status":true,"task_ids":[]}));
    });
    assert!(turn::target(&account, "stopped-grant-reply", MODEL, &active, REQUEST).is_err());
    assert!(turn::target(&account, "sibling-grant-reply", MODEL, &sibling, REQUEST).is_ok());
    assert!(turn::cancel(&account, &sibling));
    assert!(!project.exists());
    assert!(!paths(&calls).iter().any(|p| p.contains("/completions")));
}

#[test]
fn test_the_chat_stop_over_tcp_from_another_window_leaves_the_job() {
    let (host, _calls, stopped) = stop_host("stop-tcp-other");
    let job = Turn::new(
        json!({"chat_id": "a1", "message_id": "m-a1", "auth": {"authorization": "Bearer alice"}, "window_id": WINDOW_A,
               "developer_contract": {"runtime": "python"}, "phase": "strumento", "started_at": monotonic()}),
        true,
    );
    host.active_set("m-a1", job.clone());
    let answer = native(&host, "POST", "/api/tasks/chat/a1/stop", Some("alice"), WINDOW_B);
    assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
    assert!(lock(&stopped).is_empty() && !job.truthy("cancelled"));
}

#[test]
fn test_the_chat_stop_over_tcp_ends_a_chat_answer_without_a_job() {
    // A chat answer (no developer job): its Ferma sends the same request (workspace.rs chat rows).
    let (host, calls, stopped) = stop_host("stop-tcp-chat");
    let turn = Turn::new(json!({"chat_id": "a3", "message_id": "m-a3", "auth": {"authorization": "Bearer alice"}, "window_id": WINDOW_A, "phase": "attesa"}), true);
    host.active_set("m-a3", turn.clone());
    let answer = native(&host, "POST", "/api/tasks/chat/a3/stop", Some("alice"), WINDOW_A);
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(turn.truthy("cancelled"), "the answer's turn is cancelled");
    assert!(lock(&stopped).is_empty(), "no job to stop");
    assert!(paths(&calls).contains(&"/api/tasks/chat/a3/stop".to_string()), "Open WebUI stops its own task: {:?}", paths(&calls));
}

/// The chat page reads each model's levels and each answer's level from the engine through the host
/// (2026-11-29): both routes are read-only passes for the person signed in.
#[test]
fn the_page_reads_the_levels_and_the_applied_level_through_the_host() {
    for route in ["/earendel/reasoning", "/earendel/reasoning/applied"] {
        assert!(super::handle::ENGINE_READS.contains(&route), "{route}");
    }
}

/// Founder, 2026-11-29: no cap on thinking. A reply whose reasoning keeps growing past the turn's
/// limit is not cut: streaming reasoning is progress (reasoning::extend); the answer then comes.
#[test]
fn test_reasoning_that_keeps_streaming_is_not_cut_at_the_limit() {
    let blocks: Vec<&'static str> = (1..=12)
        .map(|n| &*Box::leak(format!("<details type=\"reasoning\" done=\"false\">\n<summary>Thinking…</summary>\n&gt; {}\n</details>", "passo ".repeat(n)).into_boxed_str()))
        .collect();
    let mut frames: Vec<(&'static str, bool)> = blocks.iter().flat_map(|b| std::iter::repeat_n((*b, false), 3)).collect();
    frames.push(("<details type=\"reasoning\" done=\"true\">\n<summary>Thought</summary>\n&gt; fatto\n</details>\nLa risposta è 42.", true));
    let (host, _calls, _dir) = fixture(streamed(frames));
    fast(&host);
    let turn = chat_turn("analysis", 0.3, monotonic());
    let started = monotonic();
    run(&host, async {
        recall(host.clone(), json!({"id": "asst"}), headers(&[("authorization", "Bearer test")]), "chat".into(), "asst".into(), turn.clone(), Task::new()).await.unwrap();
    });
    assert!(monotonic() - started > 0.3, "it ran past the first limit");
    assert_ne!(turn.get("outcome"), json!("scaduta"), "{:?}", turn.get("outcome"));
}

#[test]
fn a_waiting_message_names_the_job_chat_even_while_its_prompt_is_read() {
    use super::handle::{status_line, with_queue};
    let mut live = json!({"kind":"routing","phase":"instradamento","message_id":"m2","elapsed_ms":31000,"reading":{"total":40000,"processed":3000}});
    with_queue(&mut live, &json!({"waiting":[{"turn":"m1","chat":"other","reason":"job_step"},
        {"turn":"m2","chat":"chat-X","reason":"job_step"}]}), Some("another-id"));
    assert!(status_line(&live).contains("chat-X"));
    assert!(!status_line(&live).contains("other"));
}

#[test]
fn routing_wait_distinguishes_the_current_chat_from_another_chat() {
    for (chat, holder, same, other) in [("chat-A", "chat-A", true, false), ("chat-A", "chat-B", false, true)] {
        let turn = json!({"chat_id":chat, "kind":"routing", "phase":"instradamento", "message_id":"response", "english":true});
        let mut live = super::handle::progress_of(&turn, 1.0, None);
        super::handle::with_queue(&mut live, &json!({"waiting":[{"turn":"response","reason":"job_step","chat":holder}]}), Some(chat));
        let line = super::handle::status_line(&live);
        assert!(line.contains(holder));
        assert_eq!(line.contains("this chat"), same, "{line}");
        assert_eq!(line.contains("another chat"), other, "{line}");
    }
}

#[test]
fn plain_chat_tool_reaches_the_compact_status_line_until_its_output_arrives() {
    use super::{handle::progress_of, recall::note_phase, workspace::stack_payload};
    let turn = Turn::new(json!({"kind": "chat", "started_at": 1.0}), true);
    for (name, english, italian) in [
        ("search_web", "Searching the web…", "Cerco in rete…"),
        ("fetch_url", "Reading the page…", "Leggo la pagina…"),
        ("write_file", "Writing the file…", "Scrivo il file…"),
    ] {
        let mut message = json!({"output":[{"type":"function_call","call_id":"a","name":name,"status":"completed"}]});
        note_phase(&turn, Some(&message), "").unwrap();
        let step = || stack_payload(None, &progress_of(&lock(&turn.data), 3.0, None))["step"].clone();
        crate::language::FORCED.with(|f| f.set(Some(true)));
        assert_eq!(step(), english);
        crate::language::FORCED.with(|f| f.set(Some(false)));
        assert_eq!(step(), italian);
        message["output"].as_array_mut().unwrap().push(json!({"type":"function_call_output","call_id":"a","status":"completed"}));
        note_phase(&turn, Some(&message), "").unwrap();
        assert_ne!(step(), italian);
        assert!(turn.get("pending_chat_tool").is_null());
    }
    crate::language::FORCED.with(|f| f.set(None));
}

#[test]
fn plain_chat_request_language_reaches_its_own_page_message() {
    // Founder 2026-12-05: the page's texts follow the app's language (Italian in a test), whatever the request's.
    let (host, _, _) = fixture(|_| ok(200, b"{}"));
    run(&host, async {
        for (request, english) in [("Please search the web for a recipe", false), ("Cerca sul web una ricetta per me", false)] {
            let raw = super::view::dumps(&json!({"id":"asst", "chat_id":"chat", "messages":[{"role":"user","content":request}]}));
            single_forward(&host, &raw, || async {
                let turn = host.active_get("asst").unwrap();
                let live = super::handle::progress_of(&lock(&turn.data), monotonic(), None);
                let stack = super::workspace::stack_payload(None, &live);
                assert_eq!(stack["english"], english);
                assert_eq!(stack["message_id"], "asst");
                ok(200, b"{}")
            }, None, false, None).await.unwrap();
        }
    });
}

#[test]
fn the_first_request_is_saved_listed_and_readable_again_while_its_route_waits() {
    struct Waiting(tokio::sync::Notify, Mutex<std::sync::mpsc::Receiver<()>>);
    impl RouteModel for Arc<Waiting> {
        fn route_request(&self, _: &Host, _: &mut Value, _: bool, _: Option<&Value>) -> Res<Option<Value>> {
            self.0.notify_one();
            let _ = lock(&self.1).recv_timeout(std::time::Duration::from_secs(8));
            Ok(None)
        }
    }
    let dir = scratch("pending-first");
    let (release, wait) = std::sync::mpsc::channel();
    let router = Arc::new(Waiting(tokio::sync::Notify::new(), Mutex::new(wait)));
    let mut services = quiet_services();
    services.route_model = Box::new(router.clone());
    let saved = Arc::new(Mutex::new(Value::Null));
    let store = saved.clone();
    let (host, calls) = host_with(&dir, services, Box::new(move |call| match call.path.as_str() {
        "/api/v1/auths/" => ok(200, br#"{"id":"me"}"#),
        "/api/v1/chats/new" => {
            *lock(&store) = body_json(call);
            ok(200, br#"{"id":"saved-chat"}"#)
        }
        "/api/v1/chats/?page=1&include_folders=true" => {
            let form = lock(&store);
            let rows = if form.is_null() {json!([])} else {json!([{"id":"saved-chat","title":form["chat"]["title"]}])};
            ok(200, &super::view::dumps(&rows))
        }
        "/api/v1/chats/saved-chat" => ok(200, &super::view::dumps(&lock(&store))),
        "/api/v1/chats/other-chat" => ok(200, b"{}"),
        _ => ok(404, b"{}"),
    }));
    let auth = headers(&[("authorization","Bearer t"),("content-type","application/json")]);
    let raw = super::view::dumps(&json!({"model":"qwen3.5:9b","parent_id":null,"id":"reply","session_id":"socket",
        "user_message":{"role":"user","id":"user","parentId":null,"content":"Please build the app with a timer for my team"},
        "messages":[{"role":"user","content":"Please build the app with a timer for my team"}]}));
    host.active_set("other", Turn::new(json!({"chat_id":"other-chat","developer_contract":{"request":"Another job"},
        "pending_forward":true,"message_id":"other","phase":"progetto","auth":auth}), true));
    run(&host, async {
        let inspect = async {
            router.0.notified().await;
            let get = |path: &'static str| {
                let (host, auth, dir) = (host.clone(), auth.clone(), dir.clone());
                async move {
                    let writer = Writer::buffer();
                    super::workspace::handle_in(&host, &dir, "GET", path, &auth, &writer).await.unwrap();
                    let reply = String::from_utf8(writer.written().await).unwrap();
                    serde_json::from_str::<Value>(reply.split_once("\r\n\r\n").unwrap().1).unwrap()
                }
            };
            let rows = get("/earendel/sessions").await;
            let _other = get("/earendel/sessions/other-chat/stack").await;
            let stack = get("/earendel/sessions/saved-chat/stack").await;
            let reread = host.exchange("GET", "/api/v1/chats/saved-chat", &auth, None, 1.0).await.unwrap();
            let chat: Value = serde_json::from_slice(&reread.payload).unwrap();
            let queue = json!({"waiting":[{"turn":"reply","reason":"job_step","chat":"other-chat"}]});
            let targets = super::handle::status_targets_reading(&host, monotonic(), &queue);
            let mut live = super::handle::progress_of(&host.routing_values()[0], monotonic(), None);
            super::handle::with_queue(&mut live, &queue, Some("saved-chat"));
            assert_eq!(live["queued_job_chat"], "other-chat");
            release.send(()).unwrap();
            assert_eq!(rows["sessions"][0]["state"], "working");
            assert_eq!(rows["sessions"][0]["chat_id"], "saved-chat");
            assert_eq!(rows["sessions"][0]["routing_message_id"], "reply");
            assert_eq!(chat["chat"]["history"]["messages"]["user"]["content"], "Please build the app with a timer for my team");
            assert_eq!(chat["chat"]["history"]["currentId"], "reply");
            assert_eq!(stack["active"], true);
            // The app's language (Italian in a test), not the English request's (founder 2026-12-05).
            assert_eq!(stack["step"], "Decido come gestire la richiesta…");
            assert_eq!(stack["message_id"], "reply");
            assert!(targets.iter().any(|(id, t)| id == "reply" && t.as_ref().is_some_and(|(chat, _, line)| chat == "saved-chat" && line.starts_with("Attendo che Arc finisca un passo in un’altra chat…"))));
        };
        let (routed, _) = tokio::join!(route_entry(&host, &raw, &auth, None), inspect);
        assert_eq!(serde_json::from_slice::<Value>(&routed.unwrap()).unwrap()["chat_id"], "saved-chat");
        // A retried new-chat POST must use the same chat.
        release.send(()).unwrap();
        let retry = route_entry(&host, &raw, &auth, None).await.unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&retry).unwrap()["chat_id"], "saved-chat");
        assert_eq!(lock(&calls).iter().filter(|c| c.path == "/api/v1/chats/new").count(), 1);
        // Existing chats post just the new nodes. No completed answer is written back.
        release.send(()).unwrap();
        let follow = super::view::dumps(&json!({"model":"m","chat_id":"saved-chat","parent_id":"reply","id":"next",
            "user_message":{"role":"user","id":"user2","parentId":"reply","content":"Add an export"}}));
        route_entry(&host, &follow, &auth, None).await.unwrap();
        let sent = lock(&calls);
        let patch = sent.iter().find(|c| c.path == "/api/v1/chats/saved-chat" && c.method == "POST").unwrap();
        let history = body_json(patch)["chat"]["history"].clone();
        assert_eq!(history["currentId"], "next");
        assert_eq!(history["messages"]["user2"]["parentId"], "reply");
        assert_eq!(history["messages"]["user2"]["childrenIds"], json!(["next"]));
        assert_eq!(history["messages"].as_object().unwrap().len(), 2);
    });
}

#[test]
fn observed_chat_content_is_active_until_an_actual_terminal_outcome() {
    use super::{handle::progress_of, recall::note_phase, workspace::stack_payload};
    let turn = Turn::new(json!({"kind":"chat","english":true,"started_at":1.0,"phase":"attesa"}), true);
    let status = || stack_payload(None, &progress_of(&lock(&turn.data), 4.0, None));
    let partial = json!({"role":"assistant","content":"Here is", "done":false});
    note_phase(&turn, Some(&partial), "Here is").unwrap();
    assert_eq!(status()["step"], "Writing the answer…");
    assert_eq!(status()["active"], true);
    assert!(!turn.truthy("settled"));
    let tool = json!({"output":[{"type":"function_call","call_id":"c","name":"write_file","status":"completed"}]});
    note_phase(&turn, Some(&tool), "Here is").unwrap();
    assert_eq!(status()["step"], "Writing the file…");
    turn.update(&[("outcome", json!("fallita")), ("phase", json!("fallita")), ("settled", json!(true))]);
    note_phase(&turn, Some(&partial), "Here is").unwrap();
    assert_eq!(turn.str("phase"), "fallita");
}

#[test]
fn observed_chat_content_does_not_hide_a_disconnected_watcher() {
    let reads = std::sync::atomic::AtomicUsize::new(0);
    let (host, _, _) = fixture(move |call| {
        if call.path == "/api/v1/chats/chat" && call.method == "GET" {
            if reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
                return ok(200, &saved_chat("A partial sentence", false));
            }
            return Err(super::Fail::new("OSError", "connection reset"));
        }
        ok(200, b"{}")
    });
    let turn = chat_turn("analysis", 30.0, monotonic());
    run(&host, async {
        let result = recall(host.clone(), json!({"id":"asst"}), headers(&[("authorization","Bearer test")]),
                            "chat".into(), "asst".into(), turn.clone(), Task::new()).await;
        assert!(result.is_err());
        assert_eq!(turn.str("outcome"), "fallita");
        assert_eq!(turn.str("phase"), "fallita");
        assert!(turn.truthy("settled") && turn.truthy("notice"));
    });
}

/// The real support folder under a path whose parent is a file there (`connectors-chat.json`, made at
/// every start): nothing can be created at it, so a missing guard fails with ENOTDIR instead of
/// writing into the founder's data, and a present guard refuses it first with EPERM.
fn under_a_real_file() -> std::path::PathBuf {
    pycompat::isolation::account_home().expect("account home").join("Library/Application Support/Earendel/connectors-chat.json/never")
}

/// 2026-12-08/09: `cargo test` run with the real HOME wrote this crate's own test reasoning («Devo
/// scrivere il programma...», message id `asst`) into the founder's RuntimeDiagnostics/failed-reasoning
/// four times, and could have pruned real files past the newest 30. Under test isolation the real
/// support folder is refused before any file operation.
#[test]
fn failed_reasoning_is_never_kept_in_the_real_support_folder() {
    let refused = super::recall::keep_failed_reasoning(&under_a_real_file(), "asst", "scaduta", "x").unwrap_err();
    assert_eq!(refused.raw_os_error(), Some(libc::EPERM), "{refused}");
}
