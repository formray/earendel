//! The host opens a due routine run in Earendel's own chat (progress note «routines runner in the
//! host»), without Open WebUI's hidden page: a conversation on the routine's project holding the
//! run's text, the run started in it. Only with `EARENDEL_ROUTINES_RUNNER=host`; without it the
//! native app keeps claiming as in 0.5.x.
//!
//! One process, one scratch support folder, projects folder and HOME; the engine is a loopback fake
//! that never answers a chat request, so no model is asked.

use earendel_host::routines::http::{host_runs, now, open_in_chat, shared, view};
use earendel_host::routines::service::owner_of;
use earendel_host::task_loop::testing::{host_with, ok, quiet_services};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

fn stalled_engine() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut len) = (String::new(), 0usize);
            if reader.read_line(&mut first).is_err() {
                continue;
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
            if first.starts_with("POST /api/chat") {
                held.push(stream);
                continue;
            }
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
        }
    });
    port
}

#[test]
fn a_due_run_opens_as_a_conversation_of_the_chat_on_its_project() {
    let dir = std::env::temp_dir().join(format!("earendel-routines-open-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var("OLLAMA_URL", format!("http://127.0.0.1:{}", stalled_engine()));
    std::env::remove_var("EARENDEL_TEST_TASK_LOOP_PORT");
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    // The switch: only `host` makes the host the opener.
    std::env::remove_var("EARENDEL_ROUTINES_RUNNER");
    assert!(!host_runs(), "0.5.x: the native app claims");
    std::env::set_var("EARENDEL_ROUTINES_RUNNER", "host");
    assert!(host_runs());

    let owner = owner_of("test-person");
    let project = "progetto-aaaaaaaaaaaa";
    std::fs::create_dir_all(projects.join(&owner).join(project)).unwrap();
    let chat = earendel_host::chat_v1::service().expect("the chat opens in the scratch support folder");
    let (host, _calls) = host_with(&dir, quiet_services(), Box::new(|_| ok(200, b"[]")));

    let svc = shared();
    let t = now();
    let made = svc
        .create(&owner, &json!({"name": "Nightly tests", "request": "run the tests and fix what fails", "project_id": project, "schedule_text": "ogni giorno alle 9"}), t)
        .unwrap();
    let routine = made["routine"]["id"].as_str().unwrap().to_string();
    svc.run_now(&owner, &json!({"id": routine}), t).unwrap();
    svc.tick(&view(&host), t);

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let (conversation, snapshot) = runtime.block_on(async {
        let id = open_in_chat(svc, 0).await.expect("the run opens in the chat");
        let reply = chat
            .handle(earendel_chat::Request {
                method: "GET".into(),
                target: format!("{}/conversations/{id}", earendel_chat::BASE),
                headers: vec![("Authorization".into(), format!("Bearer {}", chat.token()))],
                body: Vec::new(),
            })
            .await;
        let earendel_chat::api::Body::Bytes(body) = reply.body else { panic!("a snapshot") };
        (id, serde_json::from_slice::<Value>(&body).unwrap())
    });
    runtime.shutdown_background();

    let conv = &snapshot["conversation"];
    assert_eq!(conv["title"], "Nightly tests", "{snapshot}");
    assert_eq!(conv["project"], format!("{owner}/{project}"), "{snapshot}");
    let asked = snapshot["messages"].as_array().unwrap().iter().find(|m| m["role"] == "user").cloned().unwrap();
    let text = asked["parts"].to_string();
    assert!(text.contains("run the tests and fix what fails") && text.contains(project), "{asked}");
    let listed = svc.list(&owner).unwrap();
    assert_eq!(listed["running"], routine.as_str(), "{listed}");
    assert_eq!(listed["routines"][0]["last_run"]["session_id"], conversation.as_str(), "{listed}");
    // Claimed once: nothing more to open.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    assert_eq!(runtime.block_on(open_in_chat(svc, 0)), None);
    runtime.shutdown_background();
    let _ = std::fs::remove_dir_all(&dir);
}
