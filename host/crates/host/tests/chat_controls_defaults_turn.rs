//! The person's default Controls in the turn (Settings › General › System Prompt and Advanced
//! Parameters): a chat without its own reads them, a chat's own win name by name, a blank chat prompt
//! is none; the System Prompt's variables are filled in as today's chat fills them. The three places
//! the turn reads (the system message, the options, the output bound) all take the merged values.
//! The engine is a loopback fake that keeps the requests.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use earendel_host::personal_memory;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Lists `qwen3.5:9b`. A request whose last user message says «[tool]» and has no tool result yet
/// gets a call of a tool no chat has (one more round); every other request gets «Ok.».
fn engine() -> (u16, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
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
            let whole = |stream: &mut std::net::TcpStream, v: Value| {
                let text = v.to_string();
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(text.as_bytes());
            };
            if first.starts_with("GET /api/tags") {
                whole(&mut stream, json!({"models": [{"name": "qwen3.5:9b", "model": "qwen3.5:9b", "details": {"format": "gguf", "family": "qwen"}}]}));
                continue;
            }
            if !first.starts_with("POST /api/chat") {
                whole(&mut stream, json!({}));
                continue;
            }
            let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            kept.lock().unwrap().push(request.clone());
            let messages = request["messages"].as_array().cloned().unwrap_or_default();
            let last_user = messages.iter().rev().find(|m| m["role"] == "user").and_then(|m| m["content"].as_str()).unwrap_or("").to_string();
            let answered = messages.iter().any(|m| m["role"] == "tool");
            let message = if last_user.contains("[tool]") && !answered {
                json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "no_such_tool", "arguments": {}}}]})
            } else {
                json!({"role": "assistant", "content": "Ok."})
            };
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
    for _ in 0..400 {
        let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
        let m = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).cloned().unwrap();
        if !["running", "queued"].contains(&m["status"].as_str().unwrap()) {
            return m;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the turn did not end");
}

/// The requests one sent message made.
async fn send(svc: &ChatService, seen: &Arc<Mutex<Vec<Value>>>, conv: &str, cmid: &str, text: &str) -> Vec<Value> {
    let before = seen.lock().unwrap().len();
    let (status, sent) = call(svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": cmid, "text": text})).await;
    assert_eq!(status, 202, "{sent}");
    let answer = ended(svc, conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    seen.lock().unwrap()[before..].to_vec()
}

fn system(request: &Value) -> String {
    request["messages"][0]["content"].as_str().unwrap_or("").to_string()
}

#[tokio::test]
async fn the_persons_defaults_reach_a_chat_and_its_own_win() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-controls-defaults-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects, memory) = (dir.join("support"), dir.join("home"), dir.join("projects"), dir.join("memory"));
    for d in [&support, &home, &projects, &memory] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (port, seen) = engine();
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::set_var(personal_memory::ENV, &memory);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let config = Config { person_memory: Some(Arc::new(earendel_host::chat_v1::onboarding::HostMemory)), ..Config::default() };
    let svc = ChatService::open(&dir.join("chat"), config, Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let head = system(&send(&svc, &seen, &conv, "m1", "Ciao").await[0]);

    // Defaults set only in Settings, with variables.
    let (status, s) = call(
        &svc,
        "PATCH",
        "/settings",
        json!({"person": {"name": "Giulia"}, "system_prompt": "Chiamami {{USER_NAME}}; oggi è {{CURRENT_WEEKDAY}} {{CURRENT_DATE}} (ctl-91).",
               "params": {"temperature": 0.3, "top_k": 5, "num_predict": 222}}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    let (_, fresh) = call(&svc, "POST", "/conversations", json!({})).await;
    let fresh = fresh["id"].as_str().unwrap().to_string();
    let set = send(&svc, &seen, &fresh, "f1", "Ciao").await;
    let first = system(&set[0]);
    // The person's prompt comes after a line saying it wins over Arc's defaults, in the app's language.
    let lead = earendel_host::chat_v1::context::OWN_PROMPT_LEAD.into_iter().find(|l| first.contains(l)).unwrap_or_else(|| panic!("the lead line: {first}"));
    let prompt = first.strip_prefix(&format!("{head}\n\n{lead}\n")).unwrap_or_else(|| panic!("the head, a blank line, the lead, the prompt: {first}"));
    assert!(prompt.starts_with("Chiamami Giulia; oggi è ") && prompt.ends_with(" (ctl-91)."), "{prompt}");
    assert!(!prompt.contains("{{"), "every variable filled in: {prompt}");
    let weekday = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"].iter().find(|d| prompt.contains(*d));
    assert!(weekday.is_some(), "the weekday in English, as today's page writes it: {prompt}");
    let options = &set[0]["options"];
    assert_eq!((&options["temperature"], &options["top_k"], &options["num_predict"]), (&json!(0.3), &json!(5), &json!(222)), "{options}");

    // The chat's own win name by name; the rest stays the person's.
    call(&svc, "PATCH", &format!("/conversations/{fresh}"), json!({"system_prompt": "Solo questa chat (ctl-92).", "params": {"temperature": 0.9, "num_predict": 111}})).await;
    let own = send(&svc, &seen, &fresh, "f2", "Ciao").await;
    assert_eq!(system(&own[0]), format!("{head}\n\n{lead}\nSolo questa chat (ctl-92)."));
    let options = &own[0]["options"];
    assert_eq!((&options["temperature"], &options["top_k"], &options["num_predict"]), (&json!(0.9), &json!(5), &json!(111)), "{options}");

    // A blank chat prompt is none: the person's again.
    call(&svc, "PATCH", &format!("/conversations/{fresh}"), json!({"system_prompt": "  ", "params": {}})).await;
    let back = send(&svc, &seen, &fresh, "f3", "Ciao").await;
    assert_eq!(system(&back[0]), first);
    assert_eq!(back[0]["options"], set[0]["options"]);

    // The chat's variable values and the person's (1.34.0), with a definition's default for the
    // one the chat left empty, as today's middleware renders them.
    call(&svc, "PATCH", "/settings", json!({"variables": {"sede": "Roma"}})).await;
    call(
        &svc,
        "PATCH",
        &format!("/conversations/{fresh}"),
        json!({"system_prompt": "Tono {{chat.variables.tono|select:options=[\"breve\",\"lungo\"]:default=\"breve\"}}, firma {{chat.variables.firma}} da {{user.variables.sede}} (ctl-93).",
               "variables": {"firma": "{{USER_NAME}}"}}),
    )
    .await;
    let filled = send(&svc, &seen, &fresh, "f4", "Ciao").await;
    assert_eq!(system(&filled[0]), format!("{head}\n\n{lead}\nTono breve, firma Giulia da Roma (ctl-93)."));
    call(&svc, "PATCH", &format!("/conversations/{fresh}"), json!({"variables": {"tono": "lungo", "firma": "Ada"}})).await;
    let chosen = send(&svc, &seen, &fresh, "f5", "Ciao").await;
    assert_eq!(system(&chosen[0]), format!("{head}\n\n{lead}\nTono lungo, firma Ada da Roma (ctl-93)."));

    // The person's profile (1.34.0), as today's Settings › Account fills these; an unset one is
    // «Unknown» or «None», as today.
    call(&svc, "PATCH", &format!("/conversations/{fresh}"), json!({"system_prompt": "{{USER_EMAIL}} | {{USER_BIO}} | {{USER_GENDER}} | {{USER_BIRTH_DATE}} | {{USER_AGE}} (ctl-94).", "variables": {}})).await;
    let unset = send(&svc, &seen, &fresh, "f6", "Ciao").await;
    assert_eq!(system(&unset[0]), format!("{head}\n\n{lead}\nUnknown | None | None | None | None (ctl-94)."));
    let (status, s) = call(
        &svc,
        "PATCH",
        "/settings",
        json!({"person": {"name": "Giulia", "email": "g@example.org", "bio": "Scrivo romanzi.", "gender": "donna", "birth_date": "2000-01-01"}}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    let profile = send(&svc, &seen, &fresh, "f7", "Ciao").await;
    let text = system(&profile[0]);
    let rendered = text.rsplit('\n').next().unwrap();
    let age: i64 = rendered.split(" | ").nth(4).unwrap().trim_end_matches(" (ctl-94).").parse().unwrap();
    let this_year = earendel_chat::controls::Now::from_local_seconds(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64).year;
    assert!(age == this_year - 2000 || age == this_year - 2001, "{rendered}");
    assert_eq!(rendered, format!("g@example.org | Scrivo romanzi. | donna | 2000-01-01 | {age} (ctl-94)."));
}
