//! The answer's last step in the new chat, as the Open WebUI chat's outlet does it today
//! (`context_budget.py` 1435-1500, ported as `earendel_chat_tools::outlet`): a figure about an attached
//! table that no query gave gets the note; a question naming a connector the chat cannot use gets the
//! connector's sentence; a calculation the calculator verified replaces the model's figure; and a
//! «ricorda che …» answer that claims the memory was kept says it was proposed, with the pending line.
//! The tool calls stay in the answer. The engine is a loopback fake with scripted replies.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// An engine that answers each `/api/chat` with the next scripted message, and keeps the requests.
fn fake_engine(replies: Vec<Value>) -> (u16, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        let mut replies = replies.into_iter();
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut len = 0;
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            if !first.starts_with("POST /api/chat") {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
                continue;
            }
            let request: Value = serde_json::from_slice(&body).unwrap();
            let streamed = request["stream"] != false;
            kept.lock().unwrap().push(request);
            let message = replies.next().unwrap_or(json!({"role": "assistant", "content": "done"}));
            if !streamed {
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
    (port, seen)
}

async fn call(svc: &ChatService, method: &str, path: &str, body: Vec<u8>, mut headers: Vec<(String, String)>) -> (u16, Value) {
    headers.push(("Authorization".into(), format!("Bearer {}", svc.token())));
    let reply = svc.handle(Request { method: method.into(), target: format!("{}{path}", api::BASE), headers, body }).await;
    match reply.body {
        Body::Bytes(b) => (reply.status, serde_json::from_slice(&b).unwrap_or(Value::Null)),
        Body::Stream(_) => (reply.status, Value::Null),
    }
}

async fn settled(svc: &ChatService, conv: &str, id: &str) -> Value {
    for _ in 0..600 {
        let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), vec![], vec![]).await;
        let m = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).cloned().unwrap();
        if !["running", "queued"].contains(&m["status"].as_str().unwrap()) {
            return m;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the turn did not end");
}

fn tool_call(name: &str, arguments: Value) -> Value {
    json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": name, "arguments": arguments}}]})
}


fn text_of(answer: &Value) -> String {
    answer["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "text").map(|p| p["text"].as_str().unwrap_or("").to_string()).collect()
}

#[tokio::test]
async fn the_answers_last_step_is_todays() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-outlet-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (home, support, memory) = (root.join("home"), root.join("support"), root.join("memory"));
    let earendel = home.join("Library/Application Support/Earendel");
    for d in [&home, &support, &memory, &earendel, &support.join("chat")] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PERSONAL_MEMORY", &memory);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", root.join("no-open-webui"));
    std::env::set_var("EARENDEL_TABLES_CACHE", root.join("tables"));
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();
    // What the host publishes for the chat about the connectors it cannot use (connectors.rs `chat_state`).
    let how = "Il connettore GitHub è acceso ma non collegato: collegalo in Impostazioni › Connessioni › Connettori.";
    // In the host's support folder (`EARENDEL_SUPPORT_DIR`): an isolated host reads its own, never
    // the account's Application Support (452ac2496).
    std::fs::write(support.join("connectors-chat.json"), json!({"connectors": [{"id": "github", "words": ["github"], "how": how, "how_en": how}]}).to_string()).unwrap();

    let invented = "Alfa ha pagato 1.200,55 € e Beta 79,50 €: in tutto 9.999,00 €.";
    let (port, _seen) = fake_engine(vec![
        tool_call("query_table", json!({"sql": "SELECT Cliente, sum(Importo) FROM t GROUP BY 1 ORDER BY 1"})),
        json!({"role": "assistant", "content": invented}),
        json!({"role": "assistant", "content": "Non lo so."}),
        json!({"role": "assistant", "content": "Fa 50."}),
        json!({"role": "assistant", "content": "Ho salvato in memoria che bevi il tè verde."}),
    ]);
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let config = Config { person_memory: Some(Arc::new(earendel_host::chat_v1::onboarding::HostMemory)), ..Config::default() };
    let svc = ChatService::open(&root.join("chat"), config, Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", b"{}".to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let csv = "Cliente;Importo\nAlfa;1.200,50\nBeta;79,50\nAlfa;0,05\n".as_bytes().to_vec();
    let headers = vec![("X-Name".to_string(), "fatture.csv".to_string()), ("Content-Type".to_string(), "text/csv".to_string()), ("X-Conversation-Id".to_string(), conv.clone())];
    let (status, file) = call(&svc, "POST", "/attachments", csv, headers).await;
    assert_eq!(status, 201, "{file}");
    let send = |cmid: &'static str, text: &'static str, attachments: Value| {
        let svc = svc.clone();
        let conv = conv.clone();
        async move {
            let body = json!({"client_message_id": cmid, "text": text, "attachments": attachments});
            let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
            assert_eq!(status, 202, "{sent}");
            settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await
        }
    };

    // A figure no query gave: the model's text stays, the note follows; the query's call stays.
    let answer = send("t1", "Quanto ha pagato ogni cliente, e in tutto?", json!([file["id"]])).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let text = text_of(&answer);
    assert!(text.starts_with(invented), "{text}");
    assert!(text.contains("vanno verificate") && text.contains("9.999,00"), "the note names the invented figure: {text}");
    assert!(!text.contains("1.200,55,") && !text.ends_with(invented), "{text}");
    assert!(answer["parts"].as_array().unwrap().iter().any(|p| p["type"] == "tool_call" && p["name"] == "query_table"), "{answer}");

    // A connector the chat cannot use, named in the question.
    let answer = send("t2", "Quali issue sono aperte su GitHub?", json!([])).await;
    assert_eq!(text_of(&answer), format!("Non lo so.\n\n_{how}_"));

    // A calculation the calculator verified replaces the model's figure (in a chat without a table:
    // with one, every turn answers from the table, as today's `is_table_turn`).
    let (_, other) = call(&svc, "POST", "/conversations", b"{}".to_vec(), vec![]).await;
    let other = other["id"].as_str().unwrap().to_string();
    let ask = |cmid: &'static str, text: &'static str| {
        let svc = svc.clone();
        let conv = other.clone();
        async move {
            let body = json!({"client_message_id": cmid, "text": text});
            let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
            assert_eq!(status, 202, "{sent}");
            settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await
        }
    };
    let answer = ask("t3", "Quanto fa 18 più 30?").await;
    let text = text_of(&answer);
    assert!(text.contains("48") && !text.contains("Fa 50"), "{text}");

    // «Ricorda che …» only proposes: a claim that it was kept becomes what happened, and the pending line.
    let answer = ask("t4", "Ricorda che bevo il tè verde").await;
    assert_eq!(text_of(&answer), "L'ho proposto: confermalo nella pagina Memoria.\n\n_Ricordo in attesa di conferma nella pagina Memoria._");
    let _ = std::fs::remove_dir_all(&root);
}
