//! The Open WebUI import on a small database made here: folders (a child before its parent),
//! a pinned and an archived chat, a branch, a message only in `chat_message`, a system message,
//! an error, a stopped answer, a file found and one missing. Then a second run adds nothing.

mod common;

use common::*;
use earendel_chat::import;
use rusqlite::Connection;
use serde_json::{json, Value};

fn source(dir: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let db = dir.join("webui.db");
    let uploads = dir.join("uploads");
    std::fs::create_dir_all(&uploads).unwrap();
    std::fs::write(uploads.join("f1_notes.txt"), b"bread, milk").unwrap();
    let c = Connection::open(&db).unwrap();
    c.execute_batch(
        "CREATE TABLE chat (id TEXT PRIMARY KEY, user_id TEXT, title TEXT, created_at BIGINT, updated_at BIGINT, archived BOOLEAN,
           chat JSON, pinned BOOLEAN, folder_id TEXT);
         CREATE TABLE chat_message (id TEXT PRIMARY KEY, chat_id TEXT, role TEXT, parent_id TEXT, content JSON, model_id TEXT,
           files JSON, done BOOLEAN, error JSON, usage JSON, created_at BIGINT);
         CREATE TABLE folder (id TEXT, parent_id TEXT, user_id TEXT, name TEXT, is_expanded BOOLEAN, created_at BIGINT, updated_at BIGINT);
         CREATE TABLE file (id TEXT PRIMARY KEY, filename TEXT, meta JSON, path TEXT);",
    )
    .unwrap();
    c.execute(
        "INSERT INTO folder VALUES ('child', 'top', 'u', 'Child', 0, 1700000000, 1700000000)",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO folder VALUES ('top', NULL, 'u', 'Top', 1, 1700000000, 1700000001)",
        [],
    )
    .unwrap();
    c.execute("INSERT INTO file VALUES ('f1', 'notes.txt', '{\"content_type\": \"text/plain\"}', '/nowhere/f1_notes.txt')", []).unwrap();
    // A: a question, two answers (a branch; the second is current), a follow-up with a file and a
    // missing one, an answer only in chat_message, and a system message.
    let a = json!({"models": ["qwen3.5:9b"], "tags": ["kept"], "history": {"currentId": "a5", "messages": {
        "a1": {"id": "a1", "parentId": null, "role": "user", "content": "First question", "timestamp": 1700000100},
        "a2": {"id": "a2", "parentId": "a1", "role": "assistant", "content": "First answer", "model": "qwen3.5:9b", "done": true,
               "usage": {"prompt_eval_count": 2, "prompt_cached_count": 8}},
        "a3": {"id": "a3", "parentId": "a1", "role": "assistant", "content": "Second answer", "model": "qwen3.5:9b", "done": true,
               "usage": {"prompt_tokens": 10, "prompt_cached_count": 8, "completion_tokens": 4}},
        "a4": {"id": "a4", "parentId": "a3", "role": "user", "content": "Read this", "timestamp": 1700000200,
               "files": [{"type": "file", "id": "f1", "name": "notes.txt"}, {"type": "file", "id": "gone", "name": "lost.pdf"}]},
        "s1": {"id": "s1", "parentId": null, "role": "system", "content": "You are helpful"}
    }}});
    c.execute(
        "INSERT INTO chat VALUES ('A', 'u', 'Chat A', 1700000100, 1700000300, 0, ?1, 1, 'child')",
        [a.to_string()],
    )
    .unwrap();
    for (id, parent, content, at) in [
        ("A-a2", "A-a1", "First answer", 1700000101),
        ("A-a3", "A-a1", "Second answer", 1700000102),
    ] {
        c.execute(
            "INSERT INTO chat_message VALUES (?1, 'A', 'assistant', ?2, ?3, 'qwen3.5:9b', '[]', 1, NULL, NULL, ?4)",
            rusqlite::params![id, parent, json!(content).to_string(), at],
        )
        .unwrap();
    }
    c.execute(
        "INSERT INTO chat_message VALUES ('A-a5', 'A', 'assistant', 'A-a4', '\"It says bread and milk.\"', 'qwen3.5:9b', '[]', 1, NULL, NULL, 1700000201)",
        [],
    )
    .unwrap();
    // B: archived, an error and a stopped answer, no folder.
    let b = json!({"history": {"currentId": "b3", "messages": {
        "b1": {"id": "b1", "parentId": null, "role": "user", "content": "Go", "timestamp": 1700000400},
        "b2": {"id": "b2", "parentId": "b1", "role": "assistant", "content": "", "error": {"content": "engine down"}, "done": true, "timestamp": 1700000401},
        "b3": {"id": "b3", "parentId": "b1", "role": "assistant", "content": "Half", "done": false, "timestamp": 1700000402}
    }}});
    c.execute(
        "INSERT INTO chat VALUES ('B', 'u', 'Chat B', 1700000400, 1700000402, 1, ?1, 0, NULL)",
        [b.to_string()],
    )
    .unwrap();
    (db, uploads)
}

/// The conversations, archived or not.
async fn all(svc: &earendel_chat::ChatService) -> Vec<Value> {
    let mut out = Vec::new();
    for archived in ["false", "true"] {
        let (_, list) = call(
            svc,
            "GET",
            &format!("/conversations?archived={archived}"),
            Value::Null,
        )
        .await;
        out.extend(list["conversations"].as_array().unwrap().iter().cloned());
    }
    out
}

fn text_of(m: &Value) -> String {
    m["parts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["type"] == "text")
        .map(|p| p["text"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn open_webui_chats_come_over_whole_once() {
    let dir = temp_dir("import-src");
    let (db, uploads) = source(&dir);
    let before = std::fs::read(&db).unwrap();
    let (svc, _) = service("import");
    let mut app = Stream::open(&svc, "/stream").await;
    app.next().await.unwrap();

    let dry = import::open_webui(&svc, &db, Some(&uploads), &dir.join("copy-dry"), true).unwrap();
    assert_eq!((dry.chats_imported, dry.messages_imported), (2, 8));
    assert_eq!(all(&svc).await.len(), 0, "a dry run writes nothing");

    let r = import::open_webui(&svc, &db, Some(&uploads), &dir.join("copy-1"), false).unwrap();
    assert_eq!(
        (r.chats_in_source, r.chats_imported, r.folders_imported),
        (2, 2, 2)
    );
    // A: five in the tree, one only in chat_message, one system; B: three. The system message has
    // no place in the tree (kept in the conversation's extra): 9 in the source, 8 imported.
    assert_eq!((r.messages_in_source, r.messages_imported), (9, 8));
    assert_eq!((r.files_referenced, r.files_imported), (2, 1));
    assert_eq!(r.files_missing.len(), 1);
    assert!(r.failed.is_empty());
    assert_eq!(
        std::fs::read(&db).unwrap(),
        before,
        "the source is never written"
    );

    let created = app.until(|f| f.1 == "conversation.created").await;
    assert!(!created.is_empty());

    let (_, folders) = call(&svc, "GET", "/folders", Value::Null).await;
    let folders = folders["folders"].as_array().unwrap().clone();
    let top = folders.iter().find(|f| f["name"] == "Top").unwrap();
    let child = folders.iter().find(|f| f["name"] == "Child").unwrap();
    assert_eq!(
        child["parent_id"], top["id"],
        "a child listed before its parent still finds it"
    );
    assert_eq!(top["expanded"], true);

    let convs = all(&svc).await;
    let a = convs.iter().find(|c| c["title"] == "Chat A").unwrap();
    let b = convs.iter().find(|c| c["title"] == "Chat B").unwrap();
    assert_eq!(
        (
            a["pinned"].clone(),
            a["archived"].clone(),
            a["folder_id"].clone()
        ),
        (json!(true), json!(false), child["id"].clone())
    );
    assert_eq!(
        (b["archived"].clone(), b["created_at"].clone()),
        (json!(true), json!(1_700_000_400_000i64))
    );
    assert_eq!(a["imported_from"]["source"], "open-webui");
    assert_eq!(a["imported_from"]["id"], "A");

    let (_, snap) = call(
        &svc,
        "GET",
        &format!("/conversations/{}", a["id"].as_str().unwrap()),
        Value::Null,
    )
    .await;
    let msgs = snap["messages"].as_array().unwrap().clone();
    assert_eq!(msgs.len(), 5);
    let by_text = |t: &str| msgs.iter().find(|m| text_of(m) == t).unwrap().clone();
    let (q, first, second, read, said) = (
        by_text("First question"),
        by_text("First answer"),
        by_text("Second answer"),
        by_text("Read this"),
        by_text("It says bread and milk."),
    );
    assert_eq!(first["parent_id"], q["id"]);
    assert_eq!(second["parent_id"], q["id"], "the branch is kept");
    assert_eq!(read["parent_id"], second["id"]);
    assert_eq!(
        said["parent_id"], read["id"],
        "a message only in chat_message is imported"
    );
    assert_eq!(
        snap["conversation"]["current_message_id"], said["id"],
        "the current branch is the one shown"
    );
    // A native count excludes the cached prefix. An imported aggregate may already include it.
    assert_eq!(first["usage"]["prompt_tokens"], 2);
    assert_eq!(first["usage"]["cached_tokens"], 8);
    assert_eq!(second["usage"]["prompt_tokens"], 10);
    assert!(second["usage"]["cached_tokens"].is_null());
    assert_eq!(second["usage"]["completion_tokens"], 4);
    assert_eq!(
        first["created_at"],
        json!(1_700_000_101_000i64),
        "the table's time when the history has none"
    );
    assert!(first["created_at"].as_i64() > q["created_at"].as_i64());
    let file = &read["attachments"][0];
    assert_eq!(file["name"], "notes.txt");
    let reply = svc
        .handle(earendel_chat::Request {
            method: "GET".into(),
            target: format!(
                "{}/attachments/{}/content",
                earendel_chat::BASE,
                file["attachment_id"].as_str().unwrap()
            ),
            headers: vec![("Authorization".into(), format!("Bearer {}", svc.token()))],
            body: vec![],
        })
        .await;
    let earendel_chat::Body::Bytes(bytes) = reply.body else {
        panic!("bytes")
    };
    assert_eq!((reply.status, bytes.as_slice()), (200, &b"bread, milk"[..]));
    assert!(
        read["parts"].to_string().contains("lost.pdf"),
        "a missing file is said, not dropped"
    );

    let (_, snap) = call(
        &svc,
        "GET",
        &format!("/conversations/{}", b["id"].as_str().unwrap()),
        Value::Null,
    )
    .await;
    let msgs = snap["messages"].as_array().unwrap().clone();
    let failed = msgs.iter().find(|m| m["status"] == "failed").unwrap();
    assert_eq!(failed["error"], "engine down");
    assert!(msgs
        .iter()
        .any(|m| m["status"] == "stopped" && text_of(m) == "Half"));

    let again = import::open_webui(&svc, &db, Some(&uploads), &dir.join("copy-2"), false).unwrap();
    assert_eq!(
        (
            again.chats_imported,
            again.chats_skipped,
            again.folders_imported
        ),
        (0, 2, 0)
    );
    assert_eq!(all(&svc).await.len(), 2, "a second run adds nothing");
}

/// The Open WebUI chat's per-chat Memoria marker, as the host keeps it: the ids turned off.
struct Markers(std::sync::Mutex<std::collections::BTreeSet<String>>);

impl earendel_chat::PersonMemory for Markers {
    fn write(&self, _: &[earendel_chat::MemoryLine]) -> Vec<String> {
        Vec::new()
    }
    fn follow_language(&self, _: bool) {}
    fn chat_off(&self, chats: &[&str]) -> bool {
        let off = self.0.lock().unwrap();
        chats.iter().any(|c| off.contains(*c))
    }
}

#[tokio::test]
async fn a_chat_turned_off_in_open_webui_comes_over_with_memoria_off() {
    let dir = temp_dir("import-memory-src");
    let (db, uploads) = source(&dir);
    let markers = Markers(std::sync::Mutex::new(["A".to_string()].into_iter().collect()));
    let config = earendel_chat::service::Config { person_memory: Some(std::sync::Arc::new(markers)), ..Default::default() };
    let (svc, _) = service_with("import-memory", config);
    import::open_webui(&svc, &db, Some(&uploads), &dir.join("copy"), false).unwrap();
    let convs = all(&svc).await;
    let memory = |title: &str| convs.iter().find(|c| c["title"] == title).unwrap()["personal_memory"].clone();
    assert_eq!((memory("Chat A"), memory("Chat B")), (json!(false), json!(true)));
}

/// A chat's Controls in the Open WebUI chat (`chat.params`, the prompt in `params.system`) come over
/// as the conversation's own: the engine's names kept, `max_tokens` read as `num_predict`, a stop
/// list written as text split at the commas, and the rest (Open WebUI's own settings) left in `extra`.
#[tokio::test]
async fn a_chats_controls_come_over() {
    let dir = temp_dir("import-controls-src");
    let (db, uploads) = source(&dir);
    let c = Connection::open(&db).unwrap();
    let chat = json!({"params": {"system": "Be brief.", "temperature": 0.3, "max_tokens": 200, "stop": "END,STOP", "top_k": "40",
                                 "num_ctx": 4096, "function_calling": "native", "seed": null},
                      "history": {"currentId": "c1", "messages": {
        "c1": {"id": "c1", "parentId": null, "role": "user", "content": "Hi", "timestamp": 1700000500}}}});
    c.execute("INSERT INTO chat VALUES ('C', 'u', 'Chat C', 1700000500, 1700000500, 0, ?1, 0, NULL)", [chat.to_string()]).unwrap();
    // A chat's top-level `system` is the person's default the page copied when the chat was made
    // (Chat.svelte `system: $settings.system`); loading a chat reads only `params`, so today it is never
    // that chat's prompt. The person's default comes over on its own (tests/controls.rs).
    let old = json!({"system": "Old prompt.", "history": {"currentId": "d1", "messages": {
        "d1": {"id": "d1", "parentId": null, "role": "user", "content": "Hi", "timestamp": 1700000600}}}});
    c.execute("INSERT INTO chat VALUES ('D', 'u', 'Chat D', 1700000600, 1700000600, 0, ?1, 0, NULL)", [old.to_string()]).unwrap();
    drop(c);
    let (svc, _) = service("import-controls");
    import::open_webui(&svc, &db, Some(&uploads), &dir.join("copy"), false).unwrap();
    let convs = all(&svc).await;
    let of = |title: &str| convs.iter().find(|c| c["title"] == title).unwrap().clone();
    let c = of("Chat C");
    assert_eq!(c["system_prompt"], json!("Be brief."));
    assert_eq!(c["params"], json!({"temperature": 0.3, "num_predict": 200, "stop": ["END", "STOP"], "top_k": 40}));
    let d = of("Chat D");
    assert_eq!((d.get("system_prompt"), &d["params"]), (None, &json!({})), "{d}");
    let a = of("Chat A");
    assert_eq!((a.get("system_prompt"), &a["params"]), (None, &json!({})), "no Controls set: none");
}

/// A chat cited with Reference Chats (a `{type: "chat", id}` item in the question's `files`) comes over
/// as the question's reference to the imported conversation, not as a missing file; the answer's
/// `sources` become its sources part, numbered as `get_source_context` numbers them (one number per
/// distinct source id, in order, files included). A chat imported by an earlier run, or after the
/// citing one in the same run, is found; one not in the source keeps its title and no id.
#[tokio::test]
async fn a_cited_chat_comes_over_as_a_reference_and_the_answers_sources() {
    let dir = temp_dir("import-refs-src");
    let (db, uploads) = source(&dir);
    let (svc, _) = service("import-refs");
    import::open_webui(&svc, &db, Some(&uploads), &dir.join("copy-1"), false).unwrap();

    let c = Connection::open(&db).unwrap();
    let r = json!({"history": {"currentId": "r2", "messages": {
        "r1": {"id": "r1", "parentId": null, "role": "user", "content": "Compare them", "timestamp": 1700000700,
               "files": [{"type": "chat", "id": "A", "name": "Chat A", "collection_name": "", "status": "processed"},
                         {"type": "chat", "id": "L", "name": "Chat L", "collection_name": "", "status": "processed"},
                         {"type": "chat", "id": "ZZ", "name": "Gone", "collection_name": "", "status": "processed"}]},
        "r2": {"id": "r2", "parentId": "r1", "role": "assistant", "content": "A says [2], the notes [1].", "done": true,
               "timestamp": 1700000701,
               "sources": [
                   {"source": {"type": "file", "id": "f1", "name": "notes.txt"}, "document": ["bread", "milk"],
                    "metadata": [{"source": "f1", "name": "notes.txt"}, {"source": "f1", "name": "notes.txt"}]},
                   {"source": {"type": "chat", "id": "A", "name": "Chat A"}, "document": ["#### User\nFirst question\n"],
                    "metadata": [{"file_id": "A", "name": "Chat A"}]},
                   {"source": {"type": "chat", "id": "L", "name": "Chat L"}, "document": ["#### User\nLater\n"],
                    "metadata": [{"file_id": "L", "name": "Chat L"}]},
                   {"source": {"type": "chat", "id": "ZZ", "name": "Gone"}, "document": ["#### User\nGone\n"],
                    "metadata": [{"file_id": "ZZ", "name": "Gone"}]}]}
    }}});
    c.execute("INSERT INTO chat VALUES ('R', 'u', 'Chat R', 1700000700, 1700000701, 0, ?1, 0, NULL)", [r.to_string()]).unwrap();
    let l = json!({"history": {"currentId": "l1", "messages": {
        "l1": {"id": "l1", "parentId": null, "role": "user", "content": "Later", "timestamp": 1700000800}}}});
    c.execute("INSERT INTO chat VALUES ('L', 'u', 'Chat L', 1700000800, 1700000800, 0, ?1, 0, NULL)", [l.to_string()]).unwrap();
    drop(c);

    let report = import::open_webui(&svc, &db, Some(&uploads), &dir.join("copy-2"), false).unwrap();
    assert_eq!((report.chats_imported, report.chats_skipped), (2, 2));
    assert!(report.files_missing.is_empty(), "a cited chat is not a missing file: {:?}", report.files_missing);
    assert_eq!(report.files_referenced, 0, "a cited chat is not a file");

    let convs = all(&svc).await;
    let id_of = |title: &str| convs.iter().find(|c| c["title"] == title).unwrap()["id"].clone();
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{}", id_of("Chat R").as_str().unwrap()), Value::Null).await;
    let msgs = snap["messages"].as_array().unwrap().clone();
    let question = msgs.iter().find(|m| m["role"] == "user").unwrap();
    assert_eq!(
        question["references"],
        json!([{"conversation_id": id_of("Chat A")}, {"conversation_id": id_of("Chat L")}]),
        "{question}"
    );
    assert!(question["parts"].as_array().unwrap().iter().all(|p| p["type"] == "text"), "no notice: {question}");
    let answer = msgs.iter().find(|m| m["role"] == "assistant").unwrap();
    assert_eq!(
        answer["parts"][0],
        json!({"type": "sources", "sources": [
            // A file the question did not bring over: its number, name and passages, no attachment (1.45.0).
            {"index": 1, "kind": "file", "title": "notes.txt", "passages": ["bread", "milk"]},
            {"index": 2, "kind": "chat", "conversation_id": id_of("Chat A"), "title": "Chat A", "passages": ["#### User\nFirst question\n"]},
            {"index": 3, "kind": "chat", "conversation_id": id_of("Chat L"), "title": "Chat L", "passages": ["#### User\nLater\n"]},
            {"index": 4, "kind": "chat", "title": "Gone", "passages": ["#### User\nGone\n"]}]}),
        "{answer}"
    );
    assert_eq!(text_of(answer), "A says [2], the notes [1].");
    assert_eq!(answer["status"], "complete");
}

/// One question citing `items` (Open WebUI's `files` list as the composer saved it), imported into
/// a fresh service: the report and the question as `GET /conversations/{id}` gives it.
async fn imported_question(name: &str, items: Value) -> (import::Report, Value, earendel_chat::ChatService) {
    let dir = temp_dir(&format!("import-{name}-src"));
    let (db, uploads) = source(&dir);
    let (svc, _) = service(&format!("import-{name}"));
    // The fixture's own chats first: the report below is Chat Q's alone.
    import::open_webui(&svc, &db, Some(&uploads), &dir.join("copy-1"), false).unwrap();
    let c = Connection::open(&db).unwrap();
    let q = json!({"history": {"currentId": "q2", "messages": {
        "q1": {"id": "q1", "parentId": null, "role": "user", "content": "What do they say?", "timestamp": 1700000900,
               "files": items},
        "q2": {"id": "q2", "parentId": "q1", "role": "assistant", "content": "They agree.", "done": true, "timestamp": 1700000901,
               "files": [{"type": "note", "id": "n-answer", "name": "Not a question's"}]}
    }}});
    c.execute("INSERT INTO chat VALUES ('Q', 'u', 'Chat Q', 1700000900, 1700000901, 0, ?1, 0, NULL)", [q.to_string()]).unwrap();
    drop(c);
    let report = import::open_webui(&svc, &db, Some(&uploads), &dir.join("copy-2"), false).unwrap();
    assert_eq!(report.chats_imported, 1);
    let id = all(&svc).await.into_iter().find(|c| c["title"] == "Chat Q").unwrap()["id"].clone();
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{}", id.as_str().unwrap()), Value::Null).await;
    let msgs = snap["messages"].as_array().unwrap().clone();
    let answer = msgs.iter().find(|m| m["role"] == "assistant").unwrap();
    assert!(answer.get("references").is_none(), "an answer has no references: {answer}");
    assert_eq!(answer["parts"], json!([{"type": "text", "text": "They agree."}]), "no notice on the answer: {answer}");
    (report, msgs.into_iter().find(|m| m["role"] == "user").unwrap(), svc)
}

/// Open WebUI's item came over as a reference by its kind, id and name: not a missing file, no notice.
fn assert_cited(report: &import::Report, question: &Value, expected: Value) {
    assert!(report.files_missing.is_empty(), "not a missing file: {:?}", report.files_missing);
    assert_eq!(report.files_referenced, 0, "not a file");
    assert_eq!(question["references"], expected, "{question}");
    assert_eq!(question["parts"], json!([{"type": "text", "text": "What do they say?"}]), "no notice: {question}");
    assert!(question.get("attachments").map_or(true, |a| a == &json!([])), "{question}");
}

#[tokio::test]
async fn a_cited_note_comes_over_as_a_reference() {
    let (report, q, _) = imported_question("note", json!([
        {"type": "note", "id": "n1", "name": "Shopping", "collection_name": "", "status": "processed"},
        {"type": "note", "id": "n1", "name": "Shopping", "collection_name": "", "status": "processed"}])).await;
    assert_cited(&report, &q, json!([{"kind": "note", "id": "n1", "name": "Shopping"}]));
}

#[tokio::test]
async fn a_cited_folder_comes_over_as_a_reference() {
    let (report, q, _) = imported_question("folder", json!([{"type": "folder", "id": "top", "name": "Top"}])).await;
    assert_cited(&report, &q, json!([{"kind": "folder", "id": "top", "name": "Top"}]));
}

#[tokio::test]
async fn a_cited_collection_comes_over_as_a_reference() {
    let (report, q, _) = imported_question("collection", json!([
        {"type": "collection", "id": "k1", "name": "Manuals", "description": "Device manuals", "status": "processed",
         "data": {"file_ids": ["f1"]}}])).await;
    assert_cited(&report, &q, json!([{"kind": "collection", "id": "k1", "name": "Manuals"}]));
}

#[tokio::test]
async fn a_cited_web_page_comes_over_as_a_reference_by_its_url() {
    let (report, q, _) = imported_question("url", json!([
        {"type": "url", "url": "https://example.org/guide", "name": "Guide", "status": "processed"},
        {"type": "url", "url": "https://example.org/plain"}])).await;
    assert_cited(&report, &q, json!([
        {"kind": "url", "id": "https://example.org/guide", "name": "Guide"},
        {"kind": "url", "id": "https://example.org/plain", "name": "https://example.org/plain"}]));
}

#[tokio::test]
async fn cited_items_and_a_file_come_over_together_in_order() {
    let (report, q, _) = imported_question("mixed", json!([
        {"type": "collection", "id": "k1", "name": "Manuals"},
        {"type": "file", "id": "f1", "name": "notes.txt"},
        {"type": "note", "id": "n1", "name": "Shopping"}])).await;
    assert!(report.files_missing.is_empty(), "{:?}", report.files_missing);
    assert_eq!(report.files_referenced, 1, "the file alone");
    assert_eq!(q["references"], json!([
        {"kind": "collection", "id": "k1", "name": "Manuals"},
        {"kind": "note", "id": "n1", "name": "Shopping"}]), "{q}");
    assert_eq!(q["attachments"].as_array().unwrap().len(), 1, "{q}");
}

/// A web page attached in Open WebUI is saved in the message as `type: "text"` with its text inline
/// and no id (`MessageInput`'s web upload): its text comes over as the question's attachment, with
/// its url. Without text, it is a reference by its url.
#[tokio::test]
async fn an_attached_web_page_comes_over_with_its_text() {
    let page = json!({"type": "text", "name": "Example Domain", "collection_name": "c-web", "status": "uploaded",
        "context": "full", "url": "https://example.org/", "error": "",
        "file": {"data": {"content": "This domain is for BETA-2 examples."},
                 "meta": {"name": "Example Domain", "source": "https://example.org/"}}});
    let empty = json!({"type": "text", "name": "https://example.org/empty", "collection_name": "", "status": "uploading",
        "context": "full", "url": "https://example.org/empty", "error": ""});
    let (report, q, svc) = imported_question("web", json!([page, empty])).await;
    assert!(report.files_missing.is_empty(), "{:?}", report.files_missing);
    assert_eq!((report.files_referenced, report.files_imported), (1, 1), "the page with its text");
    assert_eq!(q["references"], json!([{"kind": "text", "id": "https://example.org/empty", "name": "https://example.org/empty"}]), "{q}");
    assert_eq!(q["parts"], json!([{"type": "text", "text": "What do they say?"}]), "no notice: {q}");
    let id = q["attachments"][0]["attachment_id"].as_str().unwrap();
    let (status, a) = call(&svc, "GET", &format!("/attachments/{id}"), Value::Null).await;
    assert_eq!(status, 200, "{a}");
    assert_eq!((a["name"].as_str(), a["media_type"].as_str(), a["url"].as_str(), a["source"].as_str()),
        (Some("Example Domain"), Some("text/plain"), Some("https://example.org/"), Some("import")), "{a}");
    assert_eq!(a["size"], json!("This domain is for BETA-2 examples.".len()), "{a}");
}

/// The same upload, or the same page, attached to two questions of one chat: each question keeps
/// its own attachment, and the chat comes over.
#[tokio::test]
async fn a_file_attached_twice_in_one_chat_comes_over_on_both_questions() {
    let dir = temp_dir("import-twice-src");
    let (db, uploads) = source(&dir);
    let (svc, _) = service("import-twice");
    import::open_webui(&svc, &db, Some(&uploads), &dir.join("copy-1"), false).unwrap();
    let page = json!({"type": "text", "name": "Page", "url": "https://example.org/", "context": "full",
        "file": {"data": {"content": "Same text"}, "meta": {"name": "Page", "source": "https://example.org/"}}});
    let file = json!({"type": "file", "id": "f1", "name": "notes.txt"});
    let t = json!({"history": {"currentId": "t3", "messages": {
        "t1": {"id": "t1", "parentId": null, "role": "user", "content": "One", "timestamp": 1700001000, "files": [file, page]},
        "t2": {"id": "t2", "parentId": "t1", "role": "assistant", "content": "Ok", "done": true, "timestamp": 1700001001},
        "t3": {"id": "t3", "parentId": "t2", "role": "user", "content": "Two", "timestamp": 1700001002, "files": [file, page]}
    }}});
    let c = Connection::open(&db).unwrap();
    c.execute("INSERT INTO chat VALUES ('T', 'u', 'Chat T', 1700001000, 1700001002, 0, ?1, 0, NULL)", [t.to_string()]).unwrap();
    drop(c);
    let report = import::open_webui(&svc, &db, Some(&uploads), &dir.join("copy-2"), false).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!((report.chats_imported, report.files_imported), (1, 4));
    let id = all(&svc).await.into_iter().find(|c| c["title"] == "Chat T").unwrap()["id"].clone();
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{}", id.as_str().unwrap()), Value::Null).await;
    for q in snap["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "user") {
        assert_eq!(q["attachments"].as_array().unwrap().len(), 2, "{q}");
    }
}

/// b17's own database (the oracle rig's `webui.db`, cases e and i of
/// `docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/`, trimmed to those two chats, no login): an
/// answer's file sources come over with the attachment its question brought and what the model read
/// of each (`sources[].document`, 1.45.0), numbered as b17 numbered them (case i: two tables share
/// `[1]`, codes.txt is `[2]`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answers_file_sources_come_over_with_what_the_model_read() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/b17-cited");
    let dir = temp_dir("import-b17-cited");
    let db = dir.join("webui.db");
    std::fs::copy(fixture.join("webui.db"), &db).unwrap();
    let (svc, _) = service("import-b17-cited");
    let report = import::open_webui(&svc, &db, Some(&fixture.join("uploads")), &dir.join("copy"), false).unwrap();
    assert_eq!(report.chats_imported, 2, "{report:?}");
    assert!(report.files_missing.is_empty(), "{:?}", report.files_missing);

    // What b17 kept: each answer's `sources`, from the same database.
    let c = Connection::open(&db).unwrap();
    let saved = |title: &str| -> Value {
        let chat: String = c.query_row("SELECT chat FROM chat WHERE title = ?1", [title], |r| r.get(0)).unwrap();
        let chat: Value = serde_json::from_str(&chat).unwrap();
        let messages = chat["history"]["messages"].as_object().unwrap();
        messages.values().find(|m| m["role"] == "assistant").unwrap()["sources"].clone()
    };
    let convs = all(&svc).await;
    let answer_and_question = |title: &str| {
        let id = convs.iter().find(|c| c["title"] == title).unwrap()["id"].as_str().unwrap().to_string();
        let svc = &svc;
        async move {
            let (_, snap) = call(svc, "GET", &format!("/conversations/{id}"), Value::Null).await;
            let msgs = snap["messages"].as_array().unwrap().clone();
            (msgs.iter().find(|m| m["role"] == "assistant").unwrap().clone(), msgs.iter().find(|m| m["role"] == "user").unwrap().clone())
        }
    };
    let attachment = |question: &Value, name: &str| question["attachments"].as_array().unwrap().iter().find(|a| a["name"] == name).unwrap()["attachment_id"].clone();

    // Case e: big.txt searched, three passages of one source.
    let (answer, question) = answer_and_question("oracle e").await;
    let b17 = saved("oracle e");
    assert_eq!(
        answer["parts"][0],
        json!({"type": "sources", "sources": [
            {"index": 1, "kind": "file", "attachment_id": attachment(&question, "big.txt"), "title": "big.txt", "passages": b17[0]["document"]}]}),
        "{answer}"
    );
    assert_eq!(b17[0]["document"].as_array().unwrap().len(), 3, "b17 read three passages");

    // Case i: the card of big.csv and small.csv's text share [1] (b17's `N/A`), codes.txt is [2].
    let (answer, question) = answer_and_question("oracle i").await;
    let b17 = saved("oracle i");
    assert_eq!(
        answer["parts"][0],
        json!({"type": "sources", "sources": [
            {"index": 1, "kind": "file", "attachment_id": attachment(&question, "big.csv"), "title": "big.csv", "passages": b17[0]["document"]},
            {"index": 1, "kind": "file", "attachment_id": attachment(&question, "small.csv"), "title": "small.csv", "passages": b17[1]["document"]},
            {"index": 2, "kind": "file", "attachment_id": attachment(&question, "codes.txt"), "title": "codes.txt", "passages": b17[2]["document"]}]}),
        "{answer}"
    );
}

/// R cites L, written after it (Reference Chats), in `source`'s database: A, B, R, L by time.
fn add_cited_later(db: &std::path::Path) {
    let c = Connection::open(db).unwrap();
    let r = json!({"history": {"currentId": "r1", "messages": {
        "r1": {"id": "r1", "parentId": null, "role": "user", "content": "And this?", "timestamp": 1700000700,
               "files": [{"type": "chat", "id": "L", "name": "Chat L", "collection_name": "", "status": "processed"}]}}}});
    c.execute("INSERT INTO chat VALUES ('R', 'u', 'Chat R', 1700000700, 1700000700, 0, ?1, 0, NULL)", [r.to_string()]).unwrap();
    let l = json!({"history": {"currentId": "l1", "messages": {
        "l1": {"id": "l1", "parentId": null, "role": "user", "content": "Later", "timestamp": 1700000800}}}});
    c.execute("INSERT INTO chat VALUES ('L', 'u', 'Chat L', 1700000800, 1700000800, 0, ?1, 0, NULL)", [l.to_string()]).unwrap();
}

/// An import stopped after a chat that cites a later one (the host quit, the Mac slept, rc.2's first
/// start): the next run brings the rest, nothing twice, and the citing question's reference opens
/// the chat it cites.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_import_stopped_midway_finishes_with_its_references_whole() {
    let dir = temp_dir("import-stopped-src");
    let (db, uploads) = source(&dir);
    add_cited_later(&db);
    let (svc, _) = service("import-stopped");
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        import::open_webui_with(&svc, &db, Some(&uploads), &dir.join("copy-1"), false, &mut |r: &import::Report| {
            if r.chats_imported == 3 {
                panic!("the host stops after Chat R");
            }
        })
    }));
    assert!(stopped.is_err(), "the run was stopped");
    assert_eq!(all(&svc).await.len(), 3, "A, B and R are in; L is not");
    // No row names a file that is not there: every attachment of what came over opens.
    let rows: Vec<String> = svc.store().read(|c| {
        let mut q = c.prepare("SELECT id FROM attachments")?;
        let rows = q.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }).unwrap();
    assert!(!rows.is_empty(), "Chat A's file came over");
    for id in rows {
        let (status, _) = call(&svc, "GET", &format!("/attachments/{id}/content"), Value::Null).await;
        assert_eq!(status, 200, "{id}");
    }

    let report = import::open_webui(&svc, &db, Some(&uploads), &dir.join("copy-2"), false).unwrap();
    assert_eq!((report.chats_imported, report.chats_skipped), (1, 3), "{report:?}");
    let convs = all(&svc).await;
    assert_eq!(convs.len(), 4, "nothing twice: {:?}", convs.iter().map(|c| c["title"].clone()).collect::<Vec<_>>());
    let id_of = |title: &str| convs.iter().find(|c| c["title"] == title).unwrap()["id"].clone();
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{}", id_of("Chat R").as_str().unwrap()), Value::Null).await;
    let question = snap["messages"].as_array().unwrap().iter().find(|m| m["role"] == "user").unwrap().clone();
    assert_eq!(question["references"], json!([{"conversation_id": id_of("Chat L")}]), "{question}");
    let (status, _) = call(&svc, "GET", &format!("/conversations/{}", id_of("Chat L").as_str().unwrap()), Value::Null).await;
    assert_eq!(status, 200);
}

/// Open WebUI writing its database while the import reads it (it runs beside the host, and checkpoints
/// its log into the database): the import reads one consistent state of it, every chat of that state
/// whole, never a file copied half before and half after a checkpoint.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_source_written_while_it_is_read_comes_over_consistent() {
    let dir = temp_dir("import-torn-src");
    let (db, uploads) = source(&dir);
    {
        // Enough pages that a copy takes a while; the log on, as Open WebUI keeps it.
        let c = Connection::open(&db).unwrap();
        c.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE ballast (id INTEGER PRIMARY KEY, b BLOB);
            CREATE TABLE written (n INTEGER); INSERT INTO written VALUES (0);").unwrap();
        for i in 0..256 {
            c.execute("INSERT INTO ballast VALUES (?1, zeroblob(65536))", [i]).unwrap();
        }
    }
    let count = |db: &std::path::Path| -> i64 { Connection::open(db).unwrap().query_row("SELECT count(*) FROM chat", [], |r| r.get(0)).unwrap() };
    let before = count(&db);
    let writing = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let writer = {
        let (db, writing) = (db.clone(), writing.clone());
        std::thread::spawn(move || {
            let c = Connection::open(&db).unwrap();
            c.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
            let mut n = 0;
            while writing.load(std::sync::atomic::Ordering::SeqCst) {
                n += 1;
                let chat = json!({"history": {"currentId": "w1", "messages": {
                    "w1": {"id": "w1", "parentId": null, "role": "user", "content": format!("Written meanwhile {n}"), "timestamp": 1700001000 + n}}}});
                // One transaction: the chat, the count of chats written and a page far away.
                let tx = c.unchecked_transaction().unwrap();
                tx.execute("INSERT INTO chat VALUES (?1, 'u', ?2, ?3, ?3, 0, ?4, 0, NULL)", rusqlite::params![format!("W{n}"), format!("Chat W{n}"), 1700001000 + n, chat.to_string()]).unwrap();
                tx.execute("UPDATE written SET n = ?1", [n]).unwrap();
                tx.execute("UPDATE ballast SET b = randomblob(65536) WHERE id = ?1", [n % 256]).unwrap();
                tx.commit().unwrap();
                let _ = c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)");
            }
            n
        })
    };
    std::thread::sleep(std::time::Duration::from_millis(100));
    let (svc, _) = service("import-torn");
    let read = import::open_webui(&svc, &db, Some(&uploads), &dir.join("copy-1"), false);
    writing.store(false, std::sync::atomic::Ordering::SeqCst);
    let written = writer.join().unwrap();
    let report = read.expect("one consistent state of the database is read");
    // What the import read is a state the database was in: whole, and its chats match its count.
    let snapshot = Connection::open(dir.join("copy-1/webui.db")).unwrap();
    let check: String = snapshot.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(check, "ok");
    let (w, n): (i64, i64) = snapshot.query_row("SELECT (SELECT count(*) FROM chat WHERE id LIKE 'W%'), (SELECT n FROM written)", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(w, n, "the chats written and their count, from one state");
    assert!(written > 0);
    let after = count(&db);
    assert!((before as usize..=after as usize).contains(&report.chats_in_source), "{before} <= {} <= {after}", report.chats_in_source);
    assert_eq!((report.chats_imported, report.failed.len()), (report.chats_in_source, 0), "{report:?}");
    let here: i64 = svc.store().read(|c| Ok(c.query_row("SELECT count(*) FROM conversations", [], |r| r.get(0))?)).unwrap();
    assert_eq!(here as usize, report.chats_in_source, "every chat of that state is here (the list pages by 50)");
}

/// A chat that cannot be written (here its file: the chat's file store refuses it) is not done: the
/// run is `failed` with that chat's title and cause, the rest is in, and the next start brings it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chat_that_could_not_be_written_is_shown_and_brought_at_the_next_start() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("import-failed-src");
    let owui = dir.join("open-webui");
    std::fs::create_dir_all(&owui).unwrap();
    let (db, uploads) = source(&owui);
    let c = Connection::open(&db).unwrap();
    c.execute("UPDATE file SET path = ?1 WHERE id = 'f1'", [uploads.join("f1_notes.txt").to_string_lossy()]).unwrap();
    drop(c);
    let (svc, _) = service("import-failed");
    let chat_dir = dir.join("chat");
    std::fs::create_dir_all(&chat_dir).unwrap();
    let files = svc.store().bytes_path("00").parent().unwrap().parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&files).unwrap();
    std::fs::set_permissions(&files, std::fs::Permissions::from_mode(0o500)).unwrap();
    let first = import::open_webui_once(&svc, &chat_dir, &owui).expect("it ran");
    std::fs::set_permissions(&files, std::fs::Permissions::from_mode(0o700)).unwrap();
    let report = first.expect("the source was read");
    let (_, shown) = call(&svc, "GET", "/import", Value::Null).await;
    let status = &shown["import"];
    assert_eq!((&status["state"], &status["chats_imported"], &status["chats_in_source"]), (&json!("failed"), &json!(1), &json!(2)), "{status}");
    assert_eq!(status["failed"].as_array().unwrap().len(), 1, "{status}");
    assert_eq!((&status["failed"][0]["chat_id"], &status["failed"][0]["title"]), (&json!("A"), &json!("Chat A")), "{status}");
    assert!(!status["failed"][0]["reason"].as_str().unwrap().is_empty(), "with its cause: {status}");
    assert_eq!(report.failed.len(), 1);
    assert_eq!(all(&svc).await.len(), 1, "Chat A is not half here");

    let again = import::open_webui_once(&svc, &chat_dir, &owui).expect("failed: the next start runs it again").unwrap();
    assert_eq!((again.chats_imported, again.chats_skipped, again.failed.len()), (1, 1, 0), "{again:?}");
    let (_, shown) = call(&svc, "GET", "/import", Value::Null).await;
    assert_eq!(shown["import"]["state"], "done", "{shown}");
    let convs = all(&svc).await;
    assert_eq!(convs.len(), 2);
    let a = convs.iter().find(|c| c["title"] == "Chat A").unwrap()["id"].as_str().unwrap().to_string();
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{a}"), Value::Null).await;
    let files: Vec<Value> = snap["messages"].as_array().unwrap().iter().flat_map(|m| m["attachments"].as_array().cloned().unwrap_or_default()).collect();
    assert!(!files.is_empty(), "{snap}");
    for f in files {
        let (status, _) = call(&svc, "GET", &format!("/attachments/{}/content", f["attachment_id"].as_str().unwrap()), Value::Null).await;
        assert_eq!(status, 200, "{f}");
    }
}

/// The import at the first start (§9) as the app sees it: `import.updated` on the app stream while it
/// runs (chats done of chats in the source) and when it ends, the same state from `GET /import` for a
/// window opened later, and a record in the chat's folder. Done: never again. Failed (an unreadable
/// database, or a chat that could not be imported): the cause is shown and the next start tries again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_first_start_import_shows_its_progress_its_count_and_its_failure() {
    let dir = temp_dir("import-once-src");
    let owui = dir.join("open-webui");
    std::fs::create_dir_all(&owui).unwrap();
    let (db, _) = source(&owui);
    add_cited_later(&db);
    let (svc, _) = service("import-once");
    let chat_dir = dir.join("chat");
    std::fs::create_dir_all(&chat_dir).unwrap();
    let (_, before) = call(&svc, "GET", "/import", Value::Null).await;
    assert_eq!(before, json!({"import": null}), "nothing imported, nothing running");

    let mut stream = Stream::open(&svc, "/stream").await;
    let running = {
        let (svc, chat_dir, owui) = (svc.clone(), chat_dir.clone(), owui.clone());
        tokio::task::spawn_blocking(move || import::open_webui_once(&svc, &chat_dir, &owui))
    };
    let frames = stream.until(|f| f.1 == "import.updated" && f.2["data"]["state"] != "running").await;
    let updates: Vec<Value> = frames.into_iter().filter(|f| f.1 == "import.updated").map(|f| f.2["data"].clone()).collect();
    let ran = running.await.unwrap().expect("the import ran").expect("and worked");
    assert_eq!(ran.chats_imported, 4);
    let done = updates.last().unwrap().clone();
    assert_eq!(
        (&done["state"], &done["source"], &done["chats_in_source"], &done["chats_done"], &done["chats_imported"], &done["failed"]),
        (&json!("done"), &json!("open-webui"), &json!(4), &json!(4), &json!(4), &json!([])),
        "{done}"
    );
    let progress: Vec<i64> = updates.iter().filter(|u| u["state"] == "running").map(|u| u["chats_done"].as_i64().unwrap()).collect();
    assert_eq!(progress.first(), Some(&0), "shown as soon as the source is counted: {updates:?}");
    assert!(progress.windows(2).all(|w| w[0] <= w[1]) && progress.contains(&3), "chat by chat: {progress:?}");
    assert!(updates.iter().all(|u| u["chats_in_source"] == 4), "{updates:?}");
    let (_, later) = call(&svc, "GET", "/import", Value::Null).await;
    assert_eq!(later["import"], done, "a window opened later reads the same");
    let record: Value = serde_json::from_slice(&std::fs::read(chat_dir.join(import::ONCE_RECORD)).unwrap()).unwrap();
    assert_eq!(record, done, "kept for the next start");
    assert!(import::open_webui_once(&svc, &chat_dir, &owui).is_none(), "done: never again");
    assert!(!std::fs::read_dir(&chat_dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("import-")), "the private copy is gone");

    // A host started again reads the outcome from the record.
    let (again, _) = service("import-once-again");
    assert!(import::open_webui_once(&again, &chat_dir, &owui).is_none());
    let (_, shown) = call(&again, "GET", "/import", Value::Null).await;
    assert_eq!(shown["import"], done);

    // Unreadable: failed, with the cause; tried again at the next start.
    let broken = dir.join("broken");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join("webui.db"), b"this is not a database").unwrap();
    let (svc, _) = service("import-once-broken");
    let broken_chat = dir.join("broken-chat");
    std::fs::create_dir_all(&broken_chat).unwrap();
    let failed = import::open_webui_once(&svc, &broken_chat, &broken).expect("it ran").expect_err("it failed");
    let (_, shown) = call(&svc, "GET", "/import", Value::Null).await;
    assert_eq!(shown["import"]["state"], "failed", "{shown}");
    assert_eq!(shown["import"]["error"], json!(failed), "the cause, as the import gave it");
    assert!(!failed.is_empty());
    let record: Value = serde_json::from_slice(&std::fs::read(broken_chat.join(import::ONCE_RECORD)).unwrap()).unwrap();
    assert_eq!(record["state"], "failed");
    assert!(import::open_webui_once(&svc, &broken_chat, &broken).is_some(), "failed: tried again");
}

/// rc.4 on Giuseppe's own Mac (2026-12-06): «Your chats from Earendel 0.5 could not be read: unable to
/// open database file». Open WebUI keeps its database in WAL mode; with 0.5 quit, nothing holds it open,
/// so neither `webui.db-wal` nor `webui.db-shm` exists, and the snapshot's read-only connection
/// (`mode=ro&readonly_shm=1`) cannot read a WAL database without the shared-memory index it may not
/// create. Every earlier test read a source that a connection had open, or one not in WAL mode. The
/// import reads the closed database, changes none of its bytes, and brings every chat.
#[tokio::test]
async fn a_closed_wal_database_as_0_5_leaves_it_comes_over() {
    let dir = temp_dir("import-closed-wal");
    let (db, uploads) = source(&dir);
    let source_chats: i64 = Connection::open(&db).unwrap().query_row("SELECT count(*) FROM chat", [], |r| r.get(0)).unwrap();
    Connection::open(&db).unwrap().execute_batch("PRAGMA journal_mode = WAL;").unwrap();
    let side = |s: &str| std::path::PathBuf::from(format!("{}{s}", db.display()));
    assert!(!side("-wal").exists() && !side("-shm").exists(), "no connection holds it: as 0.5 leaves it");
    let bytes = std::fs::read(&db).unwrap();

    let (svc, _) = service("import-closed-wal");
    let report = import::open_webui(&svc, &db, Some(&uploads), &dir.join("copy"), false).unwrap();
    assert_eq!(report.chats_imported as i64, source_chats, "{report:?}");
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(all(&svc).await.len() as i64, source_chats);
    assert_eq!(std::fs::read(&db).unwrap(), bytes, "the source's bytes are unchanged");
}
