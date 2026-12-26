//! B14 (bug-060, 2026-12-09): Giuseppe's project job from the new chat (Inkling 2 Mini, rc.16) spent
//! 9 minutes before its first action, in «preparing the request's brief» (133 s) and «comparing the
//! plan with the request» (392 s). The separate brief has been off by default since 0.5.0 (Settings ›
//! Capacità «Brief prima del lavoro», `EARENDEL_BRIEF`), and the app's own jobs honour that switch
//! (runtime_env `configure_job`); the new chat's runner asked every job for it.
//!
//! A job started from the chat runs without the brief unless the switch is on. The engine is a loopback
//! fake that starts the job from the chat's call and answers every job call with «Done.»; no model is asked.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;


/// The chat and project requests in the order received.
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
                kept.lock().unwrap().push(request.clone());
                let answered = request["messages"].as_array().is_some_and(|m| m.iter().any(|m| m["role"] == "tool"));
                let html = request["messages"].as_array().and_then(|ms| ms.iter().rev().find(|m| m["role"] == "user"))
                    // Ignore the host's project history below this turn's text.
                    .and_then(|m| m["content"].as_str()?.lines().next())
                    .is_some_and(|line| line.contains("garden.html"));
                let message = if html && tools.contains(&"write_file") && !answered {
                    json!({"role":"assistant", "content":"", "tool_calls":[{"function":{"name":"write_file",
                        "arguments":{"path":"garden.html","content":"<p>garden</p>"}}}]})
                } else if chat_turn && !answered {
                    // Repeating the same tool call in a single batch must not
                    // start two jobs or materialize the upload twice.
                    let start = json!({"function": {"name": "start_project",
                        "arguments": {"task": REQUEST, "runtime": "python", "graphical": false, "save_to_desktop": false}}});
                    json!({"role": "assistant", "content": "", "tool_calls": [start, start]})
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

/// The job's steps of the conversation's only job, as the chat shows them.
async fn steps_of_a_job(svc: &ChatService, client: &str, web: bool) -> Vec<String> {
    let (_, conv) = call(svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, sent) = call(svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": client, "text": REQUEST, "tools": {"web_search": web}})).await;
    assert_eq!(status, 202, "{sent}");
    let (_, snap) = ended(svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let job = &snap["jobs"].as_array().unwrap()[0];
    job["steps"].as_array().unwrap().iter().filter_map(|s| s["title"].as_str().map(str::to_string)).collect()
}

#[tokio::test]
async fn a_chat_job_runs_without_the_separate_brief_unless_the_switch_is_on() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-brief-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (port, seen) = engine();
    std::env::remove_var("EARENDEL_WEB");
    std::env::remove_var("EARENDEL_BRIEF");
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

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: earendel_host::web_search::shared() };
    let folders = projects.clone();
    let config = Config {
        project_folder: Some(Box::new(move |name| earendel_host::chat_v1::runner::named_folder(&folders, "test-person", Some(name)))),
        ..Config::default()
    };
    let svc = ChatService::open(&dir.join("chat"), config, Arc::new(runner)).unwrap();
    let brief = |steps: &[String]| steps.iter().any(|s| s.contains("brief") || s.contains("comparing the plan"));

    // A project used to acquire global web tools again, even when the chat had
    // suppressed them. Inspect both real menus without performing a web request.
    let check_web_choice = |enabled: bool| {
        let requests = std::mem::take(&mut *seen.lock().unwrap());
        let mut routes = [false; 2];
        for request in &requests {
            let names: Vec<_> = request["tools"].as_array().into_iter().flatten().filter_map(|t| t["function"]["name"].as_str()).collect();
            let (index, search, read) = if names.contains(&"start_project") {
                (0, "search_web", "fetch_url")
            } else if names.contains(&"write_file") && names.contains(&"run_check") {
                (1, "web_search", "read_web_page")
            } else {
                continue;
            };
            routes[index] = true;
            for tool in [search, read] {
                assert_eq!(names.contains(&tool), enabled, "{tool} in {names:?}");
            }
        }
        assert_eq!(routes, [true, true], "need both chat and project menus");
    };
    let off = steps_of_a_job(&svc, "c1", false).await;
    check_web_choice(false);
    assert!(!off.is_empty(), "the job ran");
    assert!(!brief(&off), "no brief by default (off since 0.5.0): {off:?}");

    // The person turns the switch on in Settings › Capacità: the next job has its brief.
    std::fs::write(support.join("developer-settings.json"), r#"{"brief": true}"#).unwrap();
    let on = steps_of_a_job(&svc, "c2", true).await;
    check_web_choice(true);
    assert!(brief(&on), "the switch asks for the brief: {on:?}");
    // Auto can mistake a one-page project for an attachment. The next edit
    // must resolve the original project even if no folder was selected by hand.
    for (first, wanted) in [
        ("Please build a small web project in a single garden.html file.", true),
        ("Crea un progetto web con un solo file garden.html.", true),
        ("Write a standalone file garden.html for my web project.", false),
        ("Crea il file garden.html per il mio progetto web.", false),
    ] {
        let (_, chat) = svc.create_conversation(Default::default()).unwrap();
        let mut root = None;
        for (i, request) in [first, "Add a footer to the existing page."].iter().enumerate() {
            let (code, sent) = call(&svc, "POST", &format!("/conversations/{}/messages", chat.id), json!({
                "client_message_id": format!("{}-{i}", chat.id), "text": request, "tools": {"web_search":false}
            })).await;
            assert_eq!(code, 202, "{sent}");
            let (_, snap) = ended(&svc, &chat.id, sent["assistant"]["id"].as_str().unwrap()).await;
            let jobs = snap["jobs"].as_array().unwrap();
            if !wanted {
                assert!(jobs.is_empty(), "{first}");
                break;
            }
            assert_eq!(jobs.len(), i + 1, "{first}, turn {i}");
            let path = jobs[0]["project_dir"].as_str().unwrap().to_string();
            assert_eq!(root.get_or_insert(path.clone()), &path);
            assert!(jobs.iter().all(|job| job["project_dir"] == path));
        }
    }
    // A normal send lets Arc choose a project. No composer flag. A review
    // must not copy anything, even when the file is attached that turn.
    let (_, native) = svc.create_conversation(Default::default()).unwrap();
    let input = b"date,amount\n2026-03-08,86\n";
    let (_, source) = earendel_chat::attachments::upload(
        &svc, "orders.csv", "text/csv", input, earendel_chat::model::AttachmentSource::Upload, Some(&native.id), None, None,
    ).unwrap();
    let mut active = None;
    for (cmid, text, files, count) in [
        ("chat-1", "Crea una piccola web app usando i dati allegati.", vec![source.id.clone()], 1),
        ("chat-2", "Perché il totale è sbagliato?", vec![], 1),
        ("chat-3", "Add a reset button to the existing app.", vec![], 2),
        ("chat-4", "Leggi il file. Non modificare nulla.", vec![source.id.clone()], 2),
    ] {
        seen.lock().unwrap().clear();
        let (code, sent) = call(&svc, "POST", &format!("/conversations/{}/messages", native.id), json!({
            "client_message_id": cmid, "text": text, "attachments": files, "tools": {"web_search": false}
        })).await;
        assert_eq!(code, 202, "{sent}");
        let (message, snap) = ended(&svc, &native.id, sent["assistant"]["id"].as_str().unwrap()).await;
        assert_eq!(message["status"], "complete", "{cmid}: {message}");
        let requests = std::mem::take(&mut *seen.lock().unwrap());
        let has_start = requests[0]["tools"].as_array().is_some_and(|tools|
            tools.iter().any(|t| t["function"]["name"] == "start_project"));
        assert_eq!(has_start, matches!(cmid, "chat-1" | "chat-3"), "{cmid}");
        let jobs = snap["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), count, "{cmid}");
        let history = svc.project_history(&native.id).unwrap();
        assert_eq!(history.len(), count, "{cmid}: actual finished jobs even without a manual note");
        assert_eq!(requests[0]["messages"].to_string().contains("Private project history"), cmid != "chat-1", "{cmid}");
        let path = std::path::PathBuf::from(jobs[0]["project_dir"].as_str().unwrap());
        assert_eq!(active.get_or_insert(path.clone()), &path);
        assert!(jobs.iter().all(|job| job["project_dir"] == path.to_str().unwrap()));
        let copies: Vec<_> = std::fs::read_dir(&path).unwrap().flatten()
            .filter(|f| f.file_name().to_string_lossy().starts_with("earendel-inputs-")).collect();
        assert_eq!(copies.len(), 1, "{cmid}");
        assert_eq!(std::fs::read(copies[0].path().join("orders.csv")).unwrap(), input);
        if cmid == "chat-1" {
            assert!(requests.iter().skip(1).any(|r| r["messages"].to_string().contains("/orders.csv")));
        }
    }
    // A selected project that disappears cannot be replaced with a fresh
    // folder. The chat needs a visible failure instead of a progress line.
    std::fs::rename(active.unwrap(), dir.join("moved")).unwrap();
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{}/messages", native.id), json!({
        "client_message_id": "chat-moved", "text": "Add a dark theme to the existing app.", "tools": {"web_search": false}
    })).await;
    assert_eq!(status, 202, "{sent}");
    let (message, snap) = ended(&svc, &native.id, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(message["status"], "failed", "{message}");
    assert_eq!(snap["jobs"].as_array().unwrap().len(), 2);
    // An explicit composer action must start the job itself and materialize
    // just this turn's uploads. A model's promise cannot satisfy this action.
    let (_, chat) = svc.create_conversation(Default::default()).unwrap();
    let data = b"part,price\nfixture,39\n";
    let (_, file) = earendel_chat::attachments::upload(
        &svc, "costs.csv", "text/csv", data, earendel_chat::model::AttachmentSource::Upload, Some(&chat.id), None, None,
    ).unwrap();
    let mut previous = None;
    for (cmid, text, files) in [
        ("direct-1", "Build an interactive price list from the attached file.", vec![file.id]),
        ("direct-2", "Add a currency selector to this one.", Vec::new()),
    ] {
        seen.lock().unwrap().clear();
        let (code, sent) = call(&svc, "POST", &format!("/conversations/{}/messages", chat.id), json!({
            "client_message_id": cmid, "text": text, "attachments": files, "tools": {"project_job": true, "web_search": false}
        })).await;
        assert_eq!(code, 202, "{sent}");
        let (_, snap) = ended(&svc, &chat.id, sent["assistant"]["id"].as_str().unwrap()).await;
        let requests = std::mem::take(&mut *seen.lock().unwrap());
        assert!(!requests.is_empty());
        assert!(!requests.iter().any(|r| r["tools"].as_array().is_some_and(|tools|
            tools.iter().any(|t| t["function"]["name"] == "start_project"))), "the user already selected a project job");
        let jobs = snap["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), if previous.is_none() { 1 } else { 2 });
        let path = std::path::PathBuf::from(jobs[0]["project_dir"].as_str().unwrap());
        if let Some(first) = &previous { assert_eq!(first, &path); }
        let copies: Vec<_> = std::fs::read_dir(&path).unwrap().flatten()
            .filter(|f| f.file_name().to_string_lossy().starts_with("earendel-inputs-")).collect();
        assert_eq!(copies.len(), 1);
        assert_eq!(std::fs::read(copies[0].path().join("costs.csv")).unwrap(), data);
        if previous.is_none() {
            assert!(requests.iter().any(|r| r["messages"].to_string().contains("/costs.csv")));
        }
        previous = Some(path);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
