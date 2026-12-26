//! 6a (2026-12-06, protocol 1.53.0): the composer's tools menu as 0.5 had it. `GET /tools` lists the
//! file tool, «Connettori» and «Sessioni passate» in the person's language with 0.5's defaults (Arc's
//! pinned rows: the file tool and the sessions server on), and a turn offers the model only the chosen
//! ones. The sessions search runs in the native turn: before, only Open WebUI's MCP client reached it.
//!
//! A loopback engine answers the chat calls; what each call offered is checked.

use earendel_chat::{api, service::DelegationReviewers, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// `/api/chat`: scripted search, proposed review, or a direct answer. Keep each request.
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
                let reply = |stream: &mut std::net::TcpStream, ctype: &str, text: String| {
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(text.as_bytes());
                };
                if !first.starts_with("POST /api/chat") {
                    return reply(&mut stream, "application/json", "{}".into());
                }
                let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                kept.lock().unwrap().push(request.clone());
                let messages = request["messages"].as_array().cloned().unwrap_or_default();
                let asks = messages.iter().any(|m| m["role"] == "user" && m["content"].as_str().is_some_and(|c| c.contains("[cerca]")));
                let answered = messages.iter().any(|m| m["role"] == "tool");
                let review = messages.iter().any(|m| m["role"] == "user" && m["content"].as_str().is_some_and(|c| c.contains("[review]")));
                let message = if review && !answered {
                    json!({"role":"assistant","content":"","tool_calls":[{"function":{"name":"delegate_edit",
                        "arguments":{"task":"Crea un convertitore di date.","reviewer":"claude"}}}]})
                } else if asks && !answered {
                    json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "cerca_sessioni", "arguments": {"query": "treno stazione"}}}]})
                } else {
                    json!({"role": "assistant", "content": "Fatto."})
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

async fn ended(svc: &ChatService, conv: &str, id: &str) -> Value {
    for _ in 0..2400 {
        let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
        let m = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).cloned().unwrap();
        if !["running", "queued"].contains(&m["status"].as_str().unwrap()) {
            return m;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the turn did not end");
}

fn offered(request: &Value) -> Vec<String> {
    request["tools"].as_array().map(|t| t.iter().filter_map(|t| t["function"]["name"].as_str().map(str::to_string)).collect()).unwrap_or_default()
}

#[tokio::test]
async fn a_turn_offers_the_tools_the_menu_chose() {
    let base = std::env::temp_dir().join(format!("earendel-chat-tool-menu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let base = base.canonicalize().unwrap();
    let (support, home, projects) = (base.join("support"), base.join("home"), base.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (port, seen) = engine();
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_LANGUAGE", "it");
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", base.join("no-open-webui"));
    std::env::set_var("OLLAMA_URL", format!("http://127.0.0.1:{port}"));
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();
    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let config = Config {
        tools: Some(Box::new(earendel_host::chat_v1::tool_menu::entries)),
        terminal_level: Some(Box::new(|| "open".into())),
        delegation_reviewers: Box::new(|| Some(DelegationReviewers { claude: true, grok: false })),
        project_folder: Some(Box::new(move |name| earendel_host::chat_v1::runner::named_folder(&projects, "test-person", Some(name)))),
        ..Config::default()
    };
    let svc = ChatService::open(&base.join("chat"), config, Arc::new(runner)).unwrap();

    // The menu, in Italian, with 0.5's defaults.
    let (status, list) = call(&svc, "GET", "/tools", Value::Null).await;
    assert_eq!(status, 200, "{list}");
    let rows: Vec<(String, String, String, bool, bool)> = list["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["id"].as_str().unwrap().into(), t["name"].as_str().unwrap().into(), t["kind"].as_str().unwrap().into(), t["default_on"].as_bool().unwrap(), t["local_only"].as_bool().unwrap()))
        .collect();
    let row = |id: &str, name: &str, kind: &str, on: bool, local: bool| (id.to_string(), name.to_string(), kind.to_string(), on, local);
    assert_eq!(
        rows,
        vec![
            row("write_file", "Scrivi un file", "tool", true, false),
            row("earendel-connettori", "Connettori", "server", false, false),
            row("earendel-sessioni", "Sessioni passate", "server", true, true),
        ]
    );

    // The same list in English, the language Earendel launches in.
    std::env::set_var("EARENDEL_LANGUAGE", "en");
    let (_, list) = call(&svc, "GET", "/tools", Value::Null).await;
    let names: Vec<&str> = list["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Write a file", "Connectors", "Past sessions"]);
    assert_eq!(list["tools"][0]["description"], "Makes a file in the chat, ready to download.");
    std::env::set_var("EARENDEL_LANGUAGE", "it");

    // Inspect the first request to the loopback model, before it chooses any action.
    // A feature of a project must not hide the delegation option. Actual document
    // work and a read-only question must not gain it.
    for (text, delegable) in [
        ("Realizzami un'app per creare etichette e salvarle in PDF.", true),
        ("Prepara un PDF per la mia app.", false),
        ("Rispondi solo in chat. Come funziona la stampa?", false),
    ] {
        let (_, chat) = call(&svc, "POST", "/conversations", json!({})).await;
        let id = chat["id"].as_str().unwrap();
        let before = seen.lock().unwrap().len();
        let (status, sent) = call(&svc, "POST", &format!("/conversations/{id}/messages"),
            json!({"client_message_id": format!("menu-{id}"), "text": text})).await;
        assert_eq!(status, 202, "{sent}");
        ended(&svc, id, sent["assistant"]["id"].as_str().unwrap()).await;
        let request = seen.lock().unwrap()[before].clone();
        assert!(request["messages"].as_array().unwrap().iter().any(|m| m["role"] == "user"
            && m["content"].as_str().is_some_and(|s| s.contains(text))), "missing user request: {text}");
        let tools = offered(&request);
        assert_eq!(tools.iter().any(|t| t == "delegate_edit"), delegable, "{text}: {tools:?}");
        if delegable {
            assert!(tools.iter().any(|t| t == "start_project"), "{text}: {tools:?}");
            let tool = request["tools"].as_array().unwrap().iter().find(|t| t["function"]["name"] == "delegate_edit").unwrap();
            assert_eq!(tool["function"]["parameters"]["properties"]["reviewer"]["enum"], json!(["none", "claude"]));
            assert!(!tool.to_string().to_lowercase().contains("grok"));
        } else if text.starts_with("Prepara") {
            assert!(tools.iter().any(|t| t == "write_file"), "{text}: {tools:?}");
        }
    }

    // The local model can propose a team without the person naming one. Its
    // call cannot start an external agent, create a project or authorize a retry.
    let (_, chat) = call(&svc, "POST", "/conversations", json!({})).await;
    let id = chat["id"].as_str().unwrap();
    let text = "[review] Crea un convertitore di date e fallo controllare da un secondo agente.";
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{id}/messages"),
        json!({"client_message_id": "review", "text": text})).await;
    assert_eq!(status, 202, "{sent}");
    let assignments = || svc.store().conn().query_row(
        "SELECT COUNT(*) FROM external_assignments WHERE conversation_id=?1", [id], |r| r.get::<_, i64>(0)).unwrap();
    let card = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let (_, snap) = call(&svc, "GET", &format!("/conversations/{id}"), Value::Null).await;
            if let Some(card) = snap["approvals"].as_array().unwrap().iter().find(|a| a["reason"] == "delegate_edit") {
                break card.clone();
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }).await.expect("no delegation consent");
    assert_eq!(card["kind"], "cloud_consent");
    assert_eq!(card["status"], "pending");
    let preview = card["text"].as_str().unwrap();
    assert!(preview.starts_with("Codex → Claude Code") && preview.ends_with("Crea un convertitore di date."), "{preview}");
    assert_eq!(assignments(), 0);
    let (status, _) = call(&svc, "POST", &format!("/approvals/{}", card["id"].as_str().unwrap()),
        json!({"answer_id":"decline", "allow":false})).await;
    assert_eq!(status, 200);
    let done = ended(&svc, id, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(done["status"], "complete", "{done}");
    assert_eq!(assignments(), 0);
    assert!(svc.store().conn().query_row("SELECT project IS NULL FROM conversations WHERE id=?1", [id], |r| r.get::<_, bool>(0)).unwrap());

    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let mut n = 0;
    let mut turn = |tools: Value, text: &str| {
        n += 1;
        let mut body = json!({"client_message_id": format!("m{n}"), "text": text});
        if !tools.is_null() {
            body["tools"] = tools;
        }
        body
    };
    let path = format!("/conversations/{conv}/messages");
    let send = async |body: Value| -> (Value, Vec<Value>) {
        let before = seen.lock().unwrap().len();
        let (status, sent) = call(&svc, "POST", &path, body).await;
        assert_eq!(status, 202, "{sent}");
        let answer = ended(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
        assert_eq!(answer["status"], "complete", "{answer}");
        (answer, seen.lock().unwrap()[before..].to_vec())
    };

    // Nothing chosen: the defaults, the file tool and the sessions search (no connector is set up,
    // so Connectors has no tool even when chosen).
    let (_, calls) = send(turn(Value::Null, "Ciao")).await;
    let tools = offered(&calls[0]);
    assert!(tools.contains(&"write_file".into()) && tools.contains(&"cerca_sessioni".into()), "{tools:?}");
    assert!(tools.contains(&"ricorda".into()), "Memoria on: the sessions server's second tool: {tools:?}");

    // None chosen: neither the file tool nor anything of the sessions server.
    let (_, calls) = send(turn(json!({"ids": []}), "Ciao di nuovo")).await;
    let tools = offered(&calls[0]);
    for gone in ["write_file", "cerca_sessioni", "ricorda"] {
        assert!(!tools.contains(&gone.to_string()), "{gone} offered with none chosen: {tools:?}");
    }

    // Past sessions alone, and the model uses it: the search runs in the turn and its text goes back.
    let (answer, calls) = send(turn(json!({"ids": ["earendel-sessioni"]}), "[cerca] dove avevamo parlato del treno?")).await;
    let tools = offered(&calls[0]);
    assert!(tools.contains(&"cerca_sessioni".into()) && !tools.contains(&"write_file".into()), "{tools:?}");
    assert_eq!(calls.len(), 2, "the search, then the answer: {calls:?}");
    let result = calls[1]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").cloned().unwrap();
    assert!(!result["content"].as_str().unwrap().contains("unknown tool"), "the turn ran the search: {result}");
    let part = answer["parts"].as_array().unwrap().iter().find(|p| p["type"] == "tool_call").cloned().unwrap();
    assert_eq!((part["name"].as_str(), part["status"].as_str()), (Some("cerca_sessioni"), Some("ok")), "{part}");
    let _ = std::fs::remove_dir_all(&base);
}
