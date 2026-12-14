//! Another chat as context (contract 1.36.0), as the Open WebUI chat reads a "Reference Chats" item
//! today: the frontend keeps `{type: 'chat', id}` in the user message's `files`, and every later send
//! of that branch passes it again; `get_sources_from_items` reads the chat's current branch as
//! `#### Role\ncontent\n` lines, `get_source_context` wraps it in `<source id name resource-type
//! resource-id>`, and `apply_source_context_to_messages` (with Earendel's `RAG_SYSTEM_CONTEXT=true`)
//! appends `DEFAULT_RAG_TEMPLATE` with that context to the system message after a newline. A chat the
//! person can no longer read is left out and the turn goes on.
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

/// A command that starts a turn (send, edit, regenerate): its reply and the requests its turn made.
async fn turn(svc: &ChatService, seen: &Arc<Mutex<Vec<Value>>>, conv: &str, path: &str, body: Value) -> (Value, Vec<Value>) {
    let before = seen.lock().unwrap().len();
    let (status, sent) = call(svc, "POST", path, body).await;
    assert_eq!(status, 202, "{sent}");
    let answer = ended(svc, conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    (sent, seen.lock().unwrap()[before..].to_vec())
}

fn system(request: &Value) -> String {
    request["messages"][0]["content"].as_str().unwrap_or("").to_string()
}

/// Open WebUI's `DEFAULT_RAG_TEMPLATE` (`config.py`), as the chat sends it when no template is set.
const RAG_TEMPLATE: &str = "### Task:
Respond to the user query using the provided context, incorporating inline citations in the format [id] **only when the <source> tag includes an explicit id attribute** (e.g., <source id=\"1\">).

### Guidelines:
- If you don't know the answer, clearly state that.
- If uncertain, ask the user for clarification.
- Respond in the same language as the user's query.
- If the context is unreadable or of poor quality, inform the user and provide the best possible answer.
- If the answer isn't present in the context but you possess the knowledge, explain this to the user and provide the answer using your own understanding.
- **Only include inline citations using [id] (e.g., [1], [2]) when the <source> tag includes an id attribute.**
- Do not cite if the <source> tag does not contain an id attribute.
- Do not use XML tags in your response.
- Ensure citations are concise and directly related to the information provided.

### Example of Citation:
If the user asks about a specific topic and the information is found in a source with a provided id attribute, the response should include the citation like in the following example:
* \"According to the study, the proposed method increases efficiency by 20% [1].\"

### Output:
Provide a clear and direct response to the user's query, including inline citations in the format [id] only when the <source> tag with id attribute is present in the context.

<context>
{{CONTEXT}}
</context>
";

/// What the system message ends with when the turn reads these chats: (id, title, branch text).
fn suffix(chats: &[(&str, &str, &str)]) -> String {
    let context: String = chats
        .iter()
        .enumerate()
        .map(|(i, (id, title, text))| format!("<source id=\"{}\" name=\"{title}\" resource-type=\"chat\" resource-id=\"{id}\">{text}</source>\n", i + 1))
        .collect();
    format!("\n{}", RAG_TEMPLATE.replace("{{CONTEXT}}", context.trim()))
}

/// The answer's first part when the turn read other chats (1.38.0): what its `[n]` names.
async fn sources(svc: &ChatService, conv: &str, answer: &str) -> Value {
    let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    let m = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == answer).cloned().unwrap();
    let parts = m["parts"].as_array().unwrap();
    let found: Vec<&Value> = parts.iter().filter(|p| p["type"] == "sources").collect();
    assert!(found.len() <= 1, "one sources part at most: {m}");
    match found.first() {
        Some(p) => {
            assert_eq!(&parts[0], *p, "the first part, before the text: {m}");
            p["sources"].clone()
        }
        None => Value::Null,
    }
}

async fn new_chat(svc: &ChatService) -> String {
    let (_, conv) = call(svc, "POST", "/conversations", json!({})).await;
    conv["id"].as_str().unwrap().to_string()
}

async fn title(svc: &ChatService, conv: &str) -> String {
    let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    snap["conversation"]["title"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn another_chat_is_read_as_the_open_webui_chat_reads_it() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-refs-{}", std::process::id()));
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

    // The chat to read: its question edited, so its current branch is the second one.
    let a = new_chat(&svc).await;
    let (first, _) = turn(&svc, &seen, &a, &format!("/conversations/{a}/messages"), json!({"client_message_id": "a1", "text": "The code is ZETA-41."})).await;
    let question = first["user"]["id"].as_str().unwrap();
    turn(&svc, &seen, &a, &format!("/messages/{question}/edit"), json!({"client_message_id": "a2", "text": "The code is OMEGA-7."})).await;
    let a_title = title(&svc, &a).await;
    let a_text = "#### User\nThe code is OMEGA-7.\n\n#### Assistant\nOk.\n";
    let only_a = suffix(&[(&a, &a_title, a_text)]);

    // A send that names it: the user message keeps the reference, the system message ends with it.
    let b = new_chat(&svc).await;
    let refs = json!([{"conversation_id": a}]);
    let (sent, calls) = turn(&svc, &seen, &b, &format!("/conversations/{b}/messages"), json!({"client_message_id": "b1", "text": "What is the code?", "references": refs})).await;
    assert_eq!(sent["user"]["references"], refs, "kept on the message: {sent}");
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{b}"), Value::Null).await;
    let stored = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == sent["user"]["id"]).cloned().unwrap();
    assert_eq!(stored["references"], refs, "and read back: {stored}");
    assert!(system(&calls[0]).ends_with(&only_a), "the chat's current branch, in the template:\n{}", system(&calls[0]));
    assert!(!system(&calls[0]).contains("#### User\nThe code is ZETA-41."), "never the abandoned branch (the title keeps its first words)");
    let only_a_source = json!([{"index": 1, "kind": "chat", "conversation_id": a, "title": a_title}]);
    assert_eq!(sources(&svc, &b, sent["assistant"]["id"].as_str().unwrap()).await, read_as_sent(&only_a_source, &calls[0]), "the [1] of the answer, with what it read");

    // A later message of the same branch, without references: still read, as the frontend sends it again.
    let (later, calls) = turn(&svc, &seen, &b, &format!("/conversations/{b}/messages"), json!({"client_message_id": "b2", "text": "And again?"})).await;
    assert!(system(&calls[0]).ends_with(&only_a), "a later turn of the branch: {}", system(&calls[0]));
    assert!(later["user"].get("references").is_none(), "an empty list is left out: {later}");
    assert_eq!(sources(&svc, &b, later["assistant"]["id"].as_str().unwrap()).await, read_as_sent(&only_a_source, &calls[0]), "a later turn's answer too");

    // Its regenerated answer too.
    let answer = later["assistant"]["id"].as_str().unwrap();
    let (_, calls) = turn(&svc, &seen, &b, &format!("/messages/{answer}/regenerate"), json!({"client_message_id": "b3"})).await;
    assert!(system(&calls[0]).ends_with(&only_a), "a regenerated answer");

    // What the chat says now is read at each turn.
    turn(&svc, &seen, &a, &format!("/conversations/{a}/messages"), json!({"client_message_id": "a3", "text": "Remember it."})).await;
    let grown = format!("{a_text}\n#### User\nRemember it.\n\n#### Assistant\nOk.\n");
    let (_, calls) = turn(&svc, &seen, &b, &format!("/conversations/{b}/messages"), json!({"client_message_id": "b4", "text": "Now?"})).await;
    assert!(system(&calls[0]).ends_with(&suffix(&[(&a, &a_title, &grown)])), "the chat as it is now: {}", system(&calls[0]));

    // A sibling of the referencing question, without the reference: nothing of the other chat.
    let first_b = sent["user"]["id"].as_str().unwrap();
    let (edited, calls) = turn(&svc, &seen, &b, &format!("/messages/{first_b}/edit"), json!({"client_message_id": "b5", "text": "What is the code?"})).await;
    assert_eq!(sources(&svc, &b, edited["assistant"]["id"].as_str().unwrap()).await, Value::Null, "no chat read, no sources part");
    assert!(!system(&calls[0]).contains("<context>"), "a branch without the reference: {}", system(&calls[0]));

    // The same chat twice and a chat deleted since: one source, numbered from 1, and an answer.
    let c = new_chat(&svc).await;
    turn(&svc, &seen, &c, &format!("/conversations/{c}/messages"), json!({"client_message_id": "c1", "text": "Short-lived."})).await;
    let (status, _) = call(&svc, "DELETE", &format!("/conversations/{c}"), Value::Null).await;
    assert!(status < 300, "deleted: {status}");
    let d = new_chat(&svc).await;
    let twice = json!([{"conversation_id": c}, {"conversation_id": a}, {"conversation_id": a}]);
    let (compared, calls) = turn(&svc, &seen, &d, &format!("/conversations/{d}/messages"), json!({"client_message_id": "d1", "text": "Compare.", "references": twice})).await;
    assert_eq!(sources(&svc, &d, compared["assistant"]["id"].as_str().unwrap()).await, read_as_sent(&only_a_source, &calls[0]), "the deleted chat is not a source; A is [1]");
    let head = system(&calls[0]);
    assert!(head.ends_with(&suffix(&[(&a, &a_title, &grown)])), "one source for the chat named twice: {head}");
    assert_eq!(head.matches("resource-type=\"chat\"").count(), 1, "the template's own example aside");

    // Only a chat that is gone: no template at all.
    let e = new_chat(&svc).await;
    let (_, calls) = turn(&svc, &seen, &e, &format!("/conversations/{e}/messages"), json!({"client_message_id": "e1", "text": "Hi.", "references": [{"conversation_id": c}]})).await;
    assert!(!system(&calls[0]).contains("<context>"), "{}", system(&calls[0]));

    // Chats that do not fit the model's window together (qwen3.5:9b: 32K, a prompt of 27,648 bytes):
    // the turn is refused as too long, nothing is sent, and no part of them is cut (known limit).
    let big = "x".repeat(15_000);
    let (f1, f2) = (new_chat(&svc).await, new_chat(&svc).await);
    turn(&svc, &seen, &f1, &format!("/conversations/{f1}/messages"), json!({"client_message_id": "f1", "text": big})).await;
    turn(&svc, &seen, &f2, &format!("/conversations/{f2}/messages"), json!({"client_message_id": "f2", "text": big})).await;
    let g = new_chat(&svc).await;
    let before = seen.lock().unwrap().len();
    let both = json!([{"conversation_id": f1}, {"conversation_id": f2}]);
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{g}/messages"), json!({"client_message_id": "g1", "text": "Compare them.", "references": both})).await;
    assert_eq!(status, 202, "{sent}");
    let answer = ended(&svc, &g, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "failed", "{answer}");
    assert_eq!(answer["error"], json!(earendel_i18n::tr(earendel_chat_tools::context::TOO_LONG)), "{answer}");
    assert_eq!(seen.lock().unwrap().len(), before, "nothing sent to the model");
}

/// `expected` sources with the `passages` of each: the bodies of the `<source id="N">` blocks the
/// model got in `request`'s template, in order (1.45.0: what was read is what the answer keeps).
fn read_as_sent(expected: &Value, request: &Value) -> Value {
    let system = request["messages"][0]["content"].as_str().unwrap_or("");
    let context = match (system.find("<context>\n"), system.rfind("\n</context>")) {
        (Some(start), Some(end)) => &system[start..end],
        _ => "",
    };
    let mut bodies: Vec<(String, String)> = Vec::new();
    let mut rest = context;
    while let Some(at) = rest.find("<source id=\"") {
        let id_end = at + 12 + rest[at + 12..].find('"').unwrap();
        let open_end = at + rest[at..].find('>').unwrap() + 1;
        let close = open_end + rest[open_end..].find("</source>").unwrap();
        bodies.push((rest[at + 12..id_end].to_string(), rest[open_end..close].to_string()));
        rest = &rest[close + "</source>".len()..];
    }
    let mut out = expected.clone();
    for source in out.as_array_mut().unwrap() {
        let n = source["index"].to_string();
        let read: Vec<&String> = bodies.iter().filter(|(id, _)| *id == n).map(|(_, b)| b).collect();
        assert!(!read.is_empty(), "no <source id=\"{n}\"> in the request");
        source["passages"] = serde_json::json!(read);
    }
    out
}
