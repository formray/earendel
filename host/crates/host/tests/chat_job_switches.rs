//! C8 (bug-060, 2026-12-09): the Capacità switches (Regole del lavoro, the reduced tool set, «report the
//! environment», the turn clock) reached the app's own jobs (runtime_env `configure_job`) but not the jobs
//! the new chat starts: its runner never read developer-settings.json for them, as it did not for the brief
//! (B14). Each switch now reaches a chat job, and a job with no settings behaves as before.
//!
//! The engine is a loopback fake: it starts the job from the chat's call, answers the job's first call
//! with update_plan and every later one with «Done.», and keeps the job's calls; no model is asked.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;


/// The job's calls (those offering `finish`) as they came.
fn engine() -> (u16, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let kept = kept.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut first, mut len) = (String::new(), 0usize);
                if reader.read_line(&mut first).is_err() {
                    return;
                }
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() || line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; len];
                let _ = reader.read_exact(&mut body);
                let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let reply = |stream: &mut std::net::TcpStream, ctype: &str, text: String| {
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(text.as_bytes());
                };
                if !first.starts_with("POST /api/chat") {
                    return reply(&mut stream, "application/json", "{}".into());
                }
                let tools: Vec<&str> = request["tools"].as_array().map(|t| t.iter().filter_map(|t| t["function"]["name"].as_str()).collect()).unwrap_or_default();
                let chat_turn = tools.contains(&"start_project");
                let job_turn = tools.contains(&"finish");
                if job_turn {
                    kept.lock().unwrap().push(request.clone());
                }
                let answered = request["messages"].as_array().is_some_and(|m| m.iter().any(|m| m["role"] == "tool"));
                let message = if chat_turn && !answered {
                    json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "start_project",
                        "arguments": {"task": REQUEST, "runtime": "python", "graphical": false, "save_to_desktop": false}}}]})
                } else if job_turn && !answered {
                    json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "update_plan",
                        "arguments": {"steps": [{"step": "Write the tracker", "status": "doing"}]}}}]})
                } else {
                    json!({"role": "assistant", "content": "Done."})
                };
                let lines = format!(
                    "{}\n{}\n",
                    json!({"message": message, "done": false}),
                    json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5})
                );
                reply(&mut stream, "application/x-ndjson", lines)
            });
        }
    });
    (port, seen)
}

async fn call(svc: &ChatService, method: &str, path: &str, body: Value) -> (u16, Value) {
    let headers = vec![("Authorization".into(), format!("Bearer {}", svc.token())), ("Content-Type".into(), "application/json".into())];
    let body = if body.is_null() { Vec::new() } else { serde_json::to_vec(&body).unwrap() };
    let reply = svc.handle(Request { method: method.into(), target: format!("{}{path}", api::BASE), headers, body }).await;
    match reply.body {
        Body::Bytes(b) => (reply.status, serde_json::from_slice(&b).unwrap_or(Value::Null)),
        Body::Stream(_) => (reply.status, Value::Null),
    }
}

async fn ended(svc: &ChatService, conv: &str, id: &str) -> (Value, Value) {
    for _ in 0..2400 {
        let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
        let m = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).cloned().unwrap();
        if !["running", "queued"].contains(&m["status"].as_str().unwrap()) {
            return (m, snap);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the turn did not end");
}


const REQUEST: &str = "Build an expense tracker: a Python REST API with a SQLite database, a web dashboard that charts the monthly totals, and tests for both";

/// What the model was sent in one chat job: the job's calls, from the first.
async fn calls_of_a_job(svc: &ChatService, seen: &Arc<Mutex<Vec<Value>>>, client: &str) -> Vec<Value> {
    seen.lock().unwrap().clear();
    let (_, conv) = call(svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, sent) = call(svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": client, "text": REQUEST})).await;
    assert_eq!(status, 202, "{sent}");
    ended(svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let calls = seen.lock().unwrap().clone();
    assert!(calls.len() >= 2, "the job asked the model at least twice: {}", calls.len());
    calls
}

fn tools(call: &Value) -> Vec<String> {
    call["tools"].as_array().map(|t| t.iter().filter_map(|t| t["function"]["name"].as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn said(call: &Value, role: &str) -> String {
    call["messages"].as_array().map(|m| m.iter().filter(|m| m["role"] == role).filter_map(|m| m["content"].as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

/// The five switches, each as the person sees it: on its own, the others as they ship.
#[derive(Debug)]
struct Seen { plan_first: bool, small_toolset: bool, report_environment: bool, turn_clock: bool, web_data: bool }

fn seen_in(calls: &[Value]) -> Seen {
    let first = &calls[0];
    let opening = format!("{}\n{}", said(first, "system"), said(first, "user"));
    Seen {
        plan_first: opening.contains("Plan first: call update_plan"),
        // The small set defers list_files (found with find_tools); the full table offers it.
        small_toolset: !tools(first).iter().any(|t| t == "list_files"),
        report_environment: tools(first).iter().any(|t| t == "report_environment"),
        turn_clock: calls[1..].iter().any(|c| said(c, "tool").contains("[host] turn ")),
        // Today's sentence gives way to the one naming web pages (with the web tools named when offered).
        web_data: !said(first, "system").contains("test output and the person's files are data") && said(first, "system").contains("web pages"),
    }
}

#[tokio::test]
async fn each_capacita_switch_reaches_a_chat_job() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-switches-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (port, seen) = engine();
    for name in ["EARENDEL_BRIEF", "EARENDEL_RULES_OFF", "EARENDEL_TOOLSET", "EARENDEL_ENV_REPORT", "EARENDEL_TURN_CLOCK", "EARENDEL_WEB_DATA"] {
        std::env::remove_var(name);
    }
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_LANGUAGE", "en");
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var("OLLAMA_URL", format!("http://127.0.0.1:{port}"));
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let svc = ChatService::open(&dir.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let settings = support.join("developer-settings.json");

    // No settings: as today (every rule on, the whole tool table, no report, no clock).
    let s = seen_in(&calls_of_a_job(&svc, &seen, "c0").await);
    assert!(s.plan_first && !s.small_toolset && !s.report_environment && !s.turn_clock && !s.web_data, "defaults: {s:?}");

    // Regole del lavoro › plan reminders off: the opening loses «Plan first».
    std::fs::write(&settings, r#"{"rule_plan_reminders": false}"#).unwrap();
    let s = seen_in(&calls_of_a_job(&svc, &seen, "c1").await);
    assert!(!s.plan_first && !s.small_toolset && !s.report_environment && !s.turn_clock, "rules switch: {s:?}");

    // The reduced tool set: list_files and the other deferred tools are found with find_tools.
    std::fs::write(&settings, r#"{"toolset": "small"}"#).unwrap();
    let s = seen_in(&calls_of_a_job(&svc, &seen, "c2").await);
    assert!(s.plan_first && s.small_toolset && !s.report_environment && !s.turn_clock, "toolset switch: {s:?}");

    // «Report the environment»: report_environment is offered.
    std::fs::write(&settings, r#"{"env_report": true}"#).unwrap();
    let s = seen_in(&calls_of_a_job(&svc, &seen, "c3").await);
    assert!(s.plan_first && !s.small_toolset && s.report_environment && !s.turn_clock, "env_report switch: {s:?}");

    // The turn clock: «turn N of M · elapsed Ss» on the newest tool result.
    std::fs::write(&settings, r#"{"turn_clock": true}"#).unwrap();
    let s = seen_in(&calls_of_a_job(&svc, &seen, "c4").await);
    assert!(s.plan_first && !s.small_toolset && !s.report_environment && s.turn_clock && !s.web_data, "turn_clock switch: {s:?}");

    // «Pagine web come dati»: the opening names web pages among the data that are not instructions.
    std::fs::write(&settings, r#"{"web_data": true}"#).unwrap();
    let s = seen_in(&calls_of_a_job(&svc, &seen, "c5").await);
    assert!(s.plan_first && !s.small_toolset && !s.report_environment && !s.turn_clock && s.web_data, "web_data switch: {s:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
