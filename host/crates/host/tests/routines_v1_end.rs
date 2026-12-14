//! How a conversation of Earendel's own chat ended, as the routines read a run's end: nothing while
//! the answer works, «answered» once an answer with no job is complete. The engine is a loopback
//! fake that answers every chat request with one short message; no model is asked.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::Duration;

fn answering_engine() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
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
            if !first.starts_with("POST /api/chat") {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
                continue;
            }
            let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let message = json!({"role": "assistant", "content": "All tests pass."});
            if request["stream"] == false {
                let whole = json!({"message": message, "done": true}).to_string();
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", whole.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(whole.as_bytes());
                continue;
            }
            let lines = format!(
                "{}\n{}\n",
                json!({"message": message, "done": false}),
                json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5})
            );
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", lines.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(lines.as_bytes());
        }
    });
    port
}

#[test]
fn an_answer_with_no_job_ends_the_conversation_as_answered() {
    let dir = std::env::temp_dir().join(format!("earendel-routines-end-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home) = (dir.join("support"), dir.join("home"));
    for d in [&support, &home] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", dir.join("projects"));
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var("OLLAMA_URL", format!("http://127.0.0.1:{}", answering_engine()));
    std::env::remove_var("EARENDEL_TEST_TASK_LOOP_PORT");

    let chat = earendel_host::chat_v1::service().expect("the chat opens in the scratch support folder");
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let (id, ended, status) = runtime.block_on(async {
        let call = |method: &str, path: String, body: Value| earendel_chat::Request {
            method: method.into(),
            target: format!("{}{path}", earendel_chat::BASE),
            headers: vec![("Authorization".into(), format!("Bearer {}", chat.token())), ("Content-Type".into(), "application/json".into())],
            body: if body.is_null() { Vec::new() } else { serde_json::to_vec(&body).unwrap() },
        };
        let bytes = |reply: earendel_chat::Reply| match reply.body {
            earendel_chat::api::Body::Bytes(b) => serde_json::from_slice::<Value>(&b).unwrap(),
            earendel_chat::api::Body::Stream(_) => Value::Null,
        };
        let made = bytes(chat.handle(call("POST", "/conversations".into(), json!({"title": "Routine"}))).await);
        let id = made["id"].as_str().unwrap().to_string();
        assert_eq!(earendel_host::chat_v1::conversation_end(&id), None, "no answer yet");
        let sent = chat.handle(call("POST", format!("/conversations/{id}/messages"), json!({"client_message_id": "e1", "text": "Do the tests pass?"}))).await;
        assert_eq!(sent.status, 202);
        let mut status = String::new();
        for _ in 0..200 {
            let snapshot = bytes(chat.handle(call("GET", format!("/conversations/{id}"), Value::Null)).await);
            let answer = snapshot["messages"].as_array().unwrap().iter().find(|m| m["role"] == "assistant").cloned().unwrap_or(Value::Null);
            status = answer["status"].as_str().unwrap_or("").to_string();
            if !["", "queued", "running"].contains(&status.as_str()) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        (id.clone(), earendel_host::chat_v1::conversation_end(&id), status)
    });
    runtime.shutdown_background();
    assert_eq!(status, "complete");
    assert_eq!(ended, Some("answered"), "{id}");
    assert!(earendel_host::chat_v1::working_conversations().is_empty());

    // The same answer with a job: its end is the job's, read from the job's row by the answer's id
    // (the path that recorded every delivered run as failed until ba314c30c).
    let answer: String = chat
        .store()
        .read(|c| Ok(c.query_row("SELECT id FROM messages WHERE conversation_id = ?1 AND role = 'assistant'", [&id], |r| r.get(0))?))
        .unwrap();
    for (job_status, word) in [("running", None), ("delivered", Some("delivered")), ("stopped", Some("cancelled")), ("failed", Some("failed"))] {
        let job: earendel_chat::model::Job = serde_json::from_value(json!({
            "id": "job-of-the-run", "conversation_id": id, "message_id": answer, "project": "demo", "project_dir": "/tmp/demo",
            "status": job_status, "started_at": 1, "steps": [], "changes": []
        }))
        .unwrap();
        chat.store().write(|tx| earendel_chat::store::save_job(&tx.tx, &job)).unwrap();
        assert_eq!(earendel_host::chat_v1::conversation_end(&id), word, "a {job_status} job");
        assert_eq!(earendel_host::chat_v1::working_conversations().contains(&id), job_status == "running");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
