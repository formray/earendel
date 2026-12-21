//! Attached files as the answer's `[n]` (contract 1.42.0), as b17's chat reads them (recorded in
//! `docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/`, FILES.md): a file whose text fits goes whole,
//! a larger indexed one as the passages its question finds, each in its own `<source>` of the RAG
//! template at the end of the system message, numbered with the chats the branch names, in the order
//! the branch first carries them; a saved chat's question opens with the list of what it carries, then
//! the person's words. A table's card or own text and a file still being indexed are `text` sources
//! (1.43.0, cases f to i), each with its own number where b17 shared one. The engine is a loopback fake
//! that keeps the requests.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use earendel_host::personal_memory;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ORIGINAL: &str = "# Programme\n\n| Place | Count |\n| --- | ---: |\n| Roma | 61 |\n\n**Signed:** A. B., Chair.";
const REVISED: &str = "# Programme\n\n| Place | Count |\n| --- | ---: |\n| Torino | 61 |\n\n**Signed:** A. B., Chair.";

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
            let message = if let Some(cmd) = last_user.strip_prefix("[deliver] ").filter(|_| !answered) {
                let name = cmd.split_whitespace().next().unwrap().replace("%20", " ");
                let content = match name.as_str() {
                    "plan.pdf" | "plan.docx" if cmd.contains("[revise]") => REVISED.into(),
                    "plan.pdf" | "plan.docx" => ORIGINAL.into(),
                    "large.docx" => format!("**Start** {} **End**", "long text ".repeat(2000)),
                    "Private memo.txt" => "PrivateVersion 7741".into(),
                    "sums.xlsx" => "| Category | Amount |\n| --- | --- |\n| Meridian | 531 |".to_string(),
                    "ledger.txt" => format!("LongHeader {} EndMarker", "detail ".repeat(6000)),
                    _ if cmd.contains("[revise]") => "CurrentVersion 8243".into(),
                    _ => "EarlierVersion 4169".into(),
                };
                json!({"role":"assistant", "content":"", "tool_calls":[{"function":{"name":"write_file","arguments":{"path":name,"content":content}}}]})
            } else if last_user.contains("[tool]") && !answered {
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

async fn upload(svc: &ChatService, conv: &str, name: &str, media: &str, bytes: Vec<u8>) -> String {
    let headers = vec![
        ("Authorization".into(), format!("Bearer {}", svc.token())),
        ("X-Name".into(), name.into()),
        ("Content-Type".into(), media.into()),
        ("X-Conversation-Id".into(), conv.into()),
    ];
    let reply = svc.handle(Request { method: "POST".into(), target: format!("{}/attachments", api::BASE), headers, body: bytes }).await;
    let Body::Bytes(b) = reply.body else { panic!("an upload answers with its attachment") };
    let file: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(reply.status, 201, "{file}");
    file["id"].as_str().unwrap().to_string()
}

async fn indexed(svc: &ChatService, id: &str) {
    // The host starts the indexer (chat_v1::open); here the document is indexed at once.
    earendel_chat::documents::index(svc, id).unwrap();
    for _ in 0..400 {
        let (_, a) = call(svc, "GET", &format!("/attachments/{id}"), Value::Null).await;
        if a["text_status"] == "ready" {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the document was not indexed");
}

fn last_user(request: &Value) -> String {
    let messages = request["messages"].as_array().unwrap();
    messages.iter().rev().find(|m| m["role"] == "user").unwrap()["content"].as_str().unwrap().to_string()
}

/// The `<context>` of the system message: what lies between its tags.
fn context(request: &Value) -> String {
    let system = system(request);
    let (Some(start), Some(end)) = (system.find("<context>\n"), system.rfind("\n</context>")) else { return String::new() };
    system[start + "<context>\n".len()..end].to_string()
}

/// The `<source …>body</source>` blocks of a context: (open tag, body).
fn blocks(context: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = context;
    while let Some(start) = rest.find("<source ") {
        let open_end = start + rest[start..].find('>').unwrap() + 1;
        let close = open_end + rest[open_end..].find("</source>").unwrap();
        out.push((rest[start..open_end].to_string(), rest[open_end..close].to_string()));
        rest = &rest[close + "</source>".len()..];
    }
    out
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/oracle-b17").join(name)).unwrap()
}

#[tokio::test]
async fn attached_files_are_read_and_numbered_as_the_open_webui_chat_reads_them() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-file-sources-{}", std::process::id()));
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
    let question = "What does the file say about BETA?";

    // The attachment number belongs to the source, not to the physical PDF page.
    let pdf_chat = new_chat(&svc).await;
    let bytes = include_bytes!("../../documents/tests/fixtures/datasheet.pdf").to_vec();
    let pdf = upload(&svc, &pdf_chat, "sheet.pdf", "application/pdf", bytes).await;
    let (_, calls) = turn(&svc, &seen, &pdf_chat, &format!("/conversations/{pdf_chat}/messages"),
        json!({"client_message_id":"pages","text":"Where does the sheet specify the voltage?", "attachments":[pdf]})).await;
    let sources_pdf = blocks(&context(&calls[0]));
    assert_eq!(sources_pdf.len(), 1);
    let pages: Vec<_> = sources_pdf[0].1.split("--- PDF page ").skip(1).collect();
    assert_eq!(pages.len(), 3, "physical PDF page boundaries were lost");
    assert!(system(&calls[0]).contains("p. N [id]"), "a source id alone cannot identify a PDF page");
    for (page, prefix, content) in [
        (pages[0], "1 ---", "TS-42 temperature sensor"),
        (pages[1], "2 ---", "Supply voltage 2.7 3.3 5.5 V"),
        (pages[2], "3 ---", "SOT-23"),
    ] {
        assert!(page.starts_with(prefix) && page.contains(content), "{page}");
    }

    // Case a: a file that fits goes whole, byte for byte, as `<source id="1">` of the template; the
    // person's message is the files' list of a saved chat (`add_file_context`), their words and the
    // language line, as b17 sent it in a saved chat (engine-14.jsonl; engine-5 in a local one).
    let codes = fixture("codes.txt");
    let a = new_chat(&svc).await;
    let codes_id = upload(&svc, &a, "codes.txt", "text/plain", codes.clone()).await;
    let (sent, calls) = turn(&svc, &seen, &a, &format!("/conversations/{a}/messages"), json!({"client_message_id": "a1", "text": question, "attachments": [codes_id]})).await;
    let whole = format!(
        "\n{}",
        RAG_TEMPLATE.replace(
            "{{CONTEXT}}",
            &format!("<source id=\"1\" name=\"codes.txt\" resource-type=\"file\" resource-id=\"{codes_id}\">{}</source>", String::from_utf8(codes.clone()).unwrap())
        )
    );
    assert!(system(&calls[0]).ends_with(&whole), "the whole file in the template:\n{}", system(&calls[0]));
    let listed = |items: &[String]| format!("<attached_files>\n{}\n</attached_files>\n\n", items.join("\n"));
    let file_tag = |id: &str, name: &str| format!("<file type=\"file\" id=\"{id}\" url=\"{id}\" name=\"{name}\"/>");
    let codes_list = listed(&[file_tag(&codes_id, "codes.txt")]);
    assert_eq!(last_user(&calls[0]), format!("{codes_list}{question}\n\n[Earendel: answer in English.]"), "the files' list and the person's words");
    let codes_source = json!([{"index": 1, "kind": "file", "attachment_id": codes_id, "title": "codes.txt"}]);
    assert_eq!(sources(&svc, &a, sent["assistant"]["id"].as_str().unwrap()).await, read_as_sent(&codes_source, &calls[0]), "the [1] of the answer, with what it read");
    let head = &system(&calls[0])[..system(&calls[0]).find("### Task:").unwrap()];
    assert!(!head.contains("codes.txt"), "the notes never name a file: {head}");

    // A later turn of the branch reads it again, under the same number.
    let (later, calls) = turn(&svc, &seen, &a, &format!("/conversations/{a}/messages"), json!({"client_message_id": "a2", "text": "And ALPHA?"})).await;
    assert!(system(&calls[0]).ends_with(&whole), "a later turn: {}", system(&calls[0]));
    let users: Vec<&str> = calls[0]["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "user").map(|m| m["content"].as_str().unwrap()).collect();
    assert_eq!(users[0], format!("{codes_list}{question}"), "the list stays on the question that carried the file");
    assert!(users[1].starts_with("And ALPHA?") && !users[1].contains("<attached_files>"), "a question without files has none: {}", users[1]);
    assert_eq!(sources(&svc, &a, later["assistant"]["id"].as_str().unwrap()).await, read_as_sent(&codes_source, &calls[0]));

    // Case e: past its share an indexed file is searched: each passage its own `<source>` of the same
    // file and number (engine-10.jsonl), a part of the file, and one source for the answer.
    let big = fixture("big.txt");
    let e = new_chat(&svc).await;
    let big_id = upload(&svc, &e, "big.txt", "text/plain", big.clone()).await;
    indexed(&svc, &big_id).await;
    let (sent, calls) = turn(&svc, &seen, &e, &format!("/conversations/{e}/messages"), json!({"client_message_id": "e1", "text": question, "attachments": [big_id]})).await;
    let found = blocks(&context(&calls[0]));
    assert!(found.len() > 1, "the passages found, each its own block (one block is the first-pages fallback): {}", system(&calls[0]));
    let big_text = String::from_utf8(big.clone()).unwrap();
    for (open, body) in &found {
        assert_eq!(open, &format!("<source id=\"1\" name=\"big.txt\" resource-type=\"file\" resource-id=\"{big_id}\">"));
        assert!(big_text.contains(body.as_str()), "a passage of the file: {body}");
    }
    assert!(found.iter().any(|(_, body)| body.contains("BETA-2")), "the passage the question finds");
    assert!(context(&calls[0]).len() < big.len(), "a part of the file, not all of it");
    assert_eq!(last_user(&calls[0]), format!("{}{question}\n\n[Earendel: answer in English.]", listed(&[file_tag(&big_id, "big.txt")])));
    let big_source = json!([{"index": 1, "kind": "file", "attachment_id": big_id, "title": "big.txt"}]);
    assert_eq!(sources(&svc, &e, sent["assistant"]["id"].as_str().unwrap()).await, read_as_sent(&big_source, &calls[0]));

    // Files and chats share one numbering, in the order the branch first carries them; within one
    // message its files come before the chats it names.
    let other = new_chat(&svc).await;
    turn(&svc, &seen, &other, &format!("/conversations/{other}/messages"), json!({"client_message_id": "o1", "text": "The code is OMEGA-7."})).await;
    let other_title = title(&svc, &other).await;
    let m = new_chat(&svc).await;
    let first = upload(&svc, &m, "codes.txt", "text/plain", codes.clone()).await;
    let second = upload(&svc, &m, "notes.txt", "text/plain", b"The meeting is on Tuesday.".to_vec()).await;
    turn(&svc, &seen, &m, &format!("/conversations/{m}/messages"), json!({"client_message_id": "m1", "text": "Read these.", "attachments": [first], "references": [{"conversation_id": other}]})).await;
    let (sent, calls) = turn(&svc, &seen, &m, &format!("/conversations/{m}/messages"), json!({"client_message_id": "m2", "text": "And this?", "attachments": [second]})).await;
    let tags: Vec<String> = blocks(&context(&calls[0])).into_iter().map(|(open, _)| open).collect();
    assert_eq!(
        tags,
        vec![
            format!("<source id=\"1\" name=\"codes.txt\" resource-type=\"file\" resource-id=\"{first}\">"),
            format!("<source id=\"2\" name=\"{other_title}\" resource-type=\"chat\" resource-id=\"{other}\">"),
            format!("<source id=\"3\" name=\"notes.txt\" resource-type=\"file\" resource-id=\"{second}\">"),
        ]
    );
    let shared = json!([
        {"index": 1, "kind": "file", "attachment_id": first, "title": "codes.txt"},
        {"index": 2, "kind": "chat", "conversation_id": other, "title": other_title},
        {"index": 3, "kind": "file", "attachment_id": second, "title": "notes.txt"},
    ]);
    assert_eq!(sources(&svc, &m, sent["assistant"]["id"].as_str().unwrap()).await, read_as_sent(&shared, &calls[0]));
    for (i, request) in calls.iter().enumerate() {
        let messages = request["messages"].as_array().unwrap();
        for msg in messages.iter().filter(|m| m["role"] == "user") {
            let text = msg["content"].as_str().unwrap();
            assert!(!text.contains("BETA-2") && !text.contains("Tuesday") && !text.contains("[attached file:"), "request {i}: {text}");
        }
    }
    let users: Vec<&str> = calls[0]["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "user").map(|m| m["content"].as_str().unwrap()).collect();
    let chat_tag = format!("<file type=\"chat\" id=\"{other}\" name=\"{other_title}\"/>");
    assert_eq!(users[0], format!("{}Read these.", listed(&[file_tag(&first, "codes.txt"), chat_tag])), "a question's files, then the chats it names");
    assert!(users[1].starts_with(&listed(&[file_tag(&second, "notes.txt")])), "{}", users[1]);

    // A temporary chat is not a saved one: no list (`add_file_context` reads saved chats only).
    let (_, tmp) = call(&svc, "POST", "/conversations", json!({"temporary": true})).await;
    let tmp = tmp["id"].as_str().unwrap().to_string();
    let tmp_file = upload(&svc, &tmp, "codes.txt", "text/plain", codes.clone()).await;
    let (_, calls) = turn(&svc, &seen, &tmp, &format!("/conversations/{tmp}/messages"), json!({"client_message_id": "x1", "text": question, "attachments": [tmp_file]})).await;
    assert_eq!(last_user(&calls[0]), format!("{question}\n\n[Earendel: answer in English.]"), "as engine-5: no list in a chat that is not saved");

    // Case i (engine-19.jsonl): a large table goes as the host's card, a small one as its own text, both
    // b17's `{type: "text"}` items, `resource-type="text"` with no resource-id, beside the text file.
    // b17 gave both tables one shared `[1]`; here each has its own number, on purpose (1.43.0).
    let t = new_chat(&svc).await;
    let (big_csv, small_csv) = (fixture("big.csv"), fixture("small.csv"));
    let big_csv_id = upload(&svc, &t, "big.csv", "text/csv", big_csv.clone()).await;
    let small_csv_id = upload(&svc, &t, "small.csv", "text/csv", small_csv.clone()).await;
    let note = upload(&svc, &t, "codes.txt", "text/plain", codes.clone()).await;
    let (sent, calls) = turn(&svc, &seen, &t, &format!("/conversations/{t}/messages"), json!({"client_message_id": "t1", "text": question, "attachments": [big_csv_id, small_csv_id, note]})).await;
    let found = blocks(&context(&calls[0]));
    let tags: Vec<&str> = found.iter().map(|(open, _)| open.as_str()).collect();
    let codes_tag = format!("<source id=\"3\" name=\"codes.txt\" resource-type=\"file\" resource-id=\"{note}\">");
    assert_eq!(tags, vec!["<source id=\"1\" name=\"big.csv\" resource-type=\"text\">", "<source id=\"2\" name=\"small.csv\" resource-type=\"text\">", codes_tag.as_str()]);
    assert_eq!(found[0].1.as_bytes(), fixture("source-16.txt").as_slice(), "the card, as b17 read it (engine-16.jsonl)");
    assert_eq!(found[1].1.as_bytes(), small_csv.as_slice(), "the small table whole");
    assert_eq!(found[2].1.as_bytes(), codes.as_slice());
    let user = last_user(&calls[0]);
    let list = listed(&[file_tag(&big_csv_id, "big.csv"), file_tag(&small_csv_id, "small.csv"), file_tag(&note, "codes.txt")]);
    let reminder = earendel_i18n::tr(earendel_chat_tools::context::TABLE_REMINDER);
    assert_eq!(user, format!("{list}{question}\n\n[Earendel: answer in English.]{reminder}"), "the list, the words, the language and the table's reminder, as engine-19");
    let three = json!([
        {"index": 1, "kind": "file", "attachment_id": big_csv_id, "title": "big.csv"},
        {"index": 2, "kind": "file", "attachment_id": small_csv_id, "title": "small.csv"},
        {"index": 3, "kind": "file", "attachment_id": note, "title": "codes.txt"},
    ]);
    assert_eq!(sources(&svc, &t, sent["assistant"]["id"].as_str().unwrap()).await, read_as_sent(&three, &calls[0]), "two tables, two numbers, two sources");

    // Case h (engine-18.jsonl): a file past its share whose index is still being built goes as its
    // first pages, cut at the share: 13,824 characters on the 32K model, a `text` item.
    let h = new_chat(&svc).await;
    let pending = upload(&svc, &h, "pending.txt", "text/plain", big.clone()).await;
    let (sent, calls) = turn(&svc, &seen, &h, &format!("/conversations/{h}/messages"), json!({"client_message_id": "h1", "text": question, "attachments": [pending]})).await;
    let found = blocks(&context(&calls[0]));
    assert_eq!(found.len(), 1, "{}", system(&calls[0]));
    assert_eq!(found[0].0, "<source id=\"1\" name=\"pending.txt\" resource-type=\"text\">");
    assert_eq!(found[0].1.as_bytes(), fixture("source-18.txt").as_slice(), "its first pages, as b17 cut them");
    assert_eq!(last_user(&calls[0]), format!("{}{question}\n\n[Earendel: answer in English.]", listed(&[file_tag(&pending, "pending.txt")])));
    let pending_source = json!([{"index": 1, "kind": "file", "attachment_id": pending, "title": "pending.txt"}]);
    assert_eq!(sources(&svc, &h, sent["assistant"]["id"].as_str().unwrap()).await, read_as_sent(&pending_source, &calls[0]));
    // Arc's own files live on the branch as answer parts, never as new uploads.
    let branch = new_chat(&svc).await;
    let path = format!("/conversations/{branch}/messages");
    let ask = |id: &str, text: &str| turn(&svc, &seen, &branch, &path, json!({"client_message_id":id, "text":text}));
    let mut first_question = String::new();
    for (n, name) in ["invoice.docx", "rates.pdf", "memo.txt", "sums.xlsx", "ledger.txt", "Private%20memo.txt"].iter().enumerate() {
        let (sent, _) = ask(&format!("make-{n}"), &format!("[deliver] {name}")).await;
        if n == 0 { first_question = sent["user"]["id"].as_str().unwrap().to_string(); }
        let m = ended(&svc, &branch, sent["assistant"]["id"].as_str().unwrap()).await;
        assert!(m["parts"].as_array().unwrap().iter().any(|p| p["type"] == "file"), "{m}");
    }
    let (_, named) = ask("name-with-space", "Read Private memo.txt.").await;
    assert!(context(&named[0]).contains("PrivateVersion") && !context(&named[0]).contains("EarlierVersion"));
    let (_, unrelated) = ask("unrelated", "What is in old-memo.txt and rates.pdf.backup?").await;
    assert!(context(&unrelated[0]).is_empty());
    let other = new_chat(&svc).await;
    let (_, outside) = turn(&svc, &seen, &other, &format!("/conversations/{other}/messages"),
        json!({"client_message_id":"outside","text":"Read invoice.docx."})).await;
    assert!(context(&outside[0]).is_empty());
    let (_, edit) = ask("revise", "[deliver] invoice.docx [revise]").await;
    assert!(context(&edit[0]).contains("EarlierVersion"), "a named edit must see the file being edited");
    let (sent, calls) = ask("read", "Find the number in `INVOICE.DOCX`.").await;
    let read = blocks(&context(&calls[0]));
    assert_eq!(read.len(), 1, "two cards for a single revision");
    assert!(read[0].1.contains("CurrentVersion") && !read[0].1.contains("EarlierVersion"), "{read:?}");
    let saved = sources(&svc, &branch, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(saved[0]["passages"][0], read[0].1);
    let (_, calls) = ask("many", "Compare rates.pdf with memo.txt.").await;
    assert_eq!(context(&calls[0]).matches("EarlierVersion").count(), 2);
    let (_, calls) = ask("sheet", "Which columns are in sums.xlsx?").await;
    assert!(context(&calls[0]).contains("Category") && context(&calls[0]).contains("Amount"));
    let (_, calls) = ask("long", "Read ledger.txt.").await;
    let excerpt = context(&calls[0]);
    assert!(excerpt.contains("LongHeader") && !excerpt.contains("EndMarker") && excerpt.len() < 15_000);
    let _ = ask("background", &format!("Here are additional project notes. {}", "small detail ".repeat(800))).await;
    let (_, calls) = ask("long-again", "What is the first line of ledger.txt?").await;
    let current = context(&calls[0]);
    assert!(current.contains("LongHeader") && current.len() < excerpt.len());
    assert!(calls[0]["messages"].to_string().contains(&"small detail ".repeat(800)), "keep the user's whole message");
    let (_, calls) = ask("unrelated-again", "What time is it?").await;
    assert!(context(&calls[0]).is_empty(), "previous mentions do not reopen other files");

    let memo = upload(&svc, &branch, "memo.txt", "text/plain", b"EarlierVersion 4169".to_vec()).await;
    let (_, calls) = turn(&svc, &seen, &branch, &path,
        json!({"client_message_id":"same","text":"Read memo.txt.","attachments":[memo]})).await;
    assert_eq!(context(&calls[0]).matches("EarlierVersion").count(), 1, "same upload and delivery");

    // An edit forks at the original user message. The other branch's cards are not in scope.
    let (_, calls) = turn(&svc, &seen, &branch, &format!("/messages/{first_question}/edit"),
        json!({"client_message_id":"forked","text":"What is in invoice.docx?"})).await;
    assert!(context(&calls[0]).is_empty());
    for name in ["plan.pdf", "plan.docx"] {
        let c = new_chat(&svc).await;
        let path = format!("/conversations/{c}/messages");
        let send = |id: &str, text: &str| turn(&svc, &seen, &c, &path, json!({"client_message_id":id,"text":text}));
        send("create", &format!("[deliver] {name}")).await;
        let (_, read) = send("read", &format!("Read {name} without an edit.")).await;
        assert!(context(&read[0]).contains("Roma"));
        assert_eq!(context(&read[0]).contains("--- PDF page 1 ---"), name == "plan.pdf");
        assert_eq!(system(&read[0]).contains("p. N [id]"), name == "plan.pdf");
        assert!(!last_user(&read[0]).contains(ORIGINAL));
        let (_, edit) = send("change", &format!("[deliver] {name} [revise]")).await;
        assert!(last_user(&edit[0]).contains(ORIGINAL), "exact signed table missing for {name}");
        assert!(!system(&edit[0]).contains("Roma"), "do not duplicate the file in the system prompt");
        assert!(!system(&edit[0]).contains("p. N [id]"), "a revision uses the exact original source");
        let (_, again) = send("next", &format!("[deliver] {name} [revise]")).await;
        assert!(last_user(&again[0]).contains(REVISED));
        assert!(!again[0]["messages"].to_string().contains("Roma"));
        let (_, normal) = send("normal", &format!("Read {name}.")).await;
        assert!(context(&normal[0]).contains("Torino"));
        assert!(!normal[0]["messages"].to_string().contains("**Signed:**"));

        // The current bytes have no corresponding write receipt, despite the ID being the same.
        let id = earendel_chat::attachments::latest_written(&svc, &c, name).unwrap().unwrap();
        let (_, bytes) = earendel_chat_tools::write::prepare(name, "# FurtherVersion", None).unwrap();
        earendel_chat::attachments::replace_written(&svc, &id, "", &bytes).unwrap();
        let (_, changed) = send("mismatch", &format!("[deliver] {name} [revise]")).await;
        assert!(context(&changed[0]).contains("FurtherVersion"));
        assert!(!last_user(&changed[0]).contains(REVISED));
    }

    let c = new_chat(&svc).await;
    let path = format!("/conversations/{c}/messages");
    turn(&svc, &seen, &c, &path, json!({"client_message_id":"start","text":"[deliver] large.docx"})).await;
    let (_, large) = turn(&svc, &seen, &c, &path,
        json!({"client_message_id":"next","text":"[deliver] large.docx [revise]"})).await;
    assert!(!last_user(&large[0]).contains("**Start**") && !last_user(&large[0]).contains("**End**"));
    assert!(context(&large[0]).contains("Start"), "large documents keep the bounded text path");
    let _ = std::fs::remove_dir_all(&dir);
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
