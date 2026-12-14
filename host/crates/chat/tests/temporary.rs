//! A temporary chat (1.39.0), as today's «Temporary chat»: never saved. It lives only in the host's
//! memory: not in the list, the archive or the search, nothing on the app stream, never in the store's
//! folder, and gone when the host restarts. Its turns, stop, regenerate and stream work as a saved
//! chat's, with the person's settings.

mod common;

use common::*;
use earendel_chat::ChatService;
use serde_json::{json, Value};
use std::sync::Arc;

const MARK: &str = "TEMPMARK7731";

async fn listed(svc: &ChatService) -> Vec<Value> {
    let mut out = Vec::new();
    for archived in ["false", "true"] {
        let (_, list) = call(svc, "GET", &format!("/conversations?archived={archived}"), Value::Null).await;
        out.extend(list["conversations"].as_array().unwrap().iter().cloned());
    }
    out
}

/// Every file under `dir` whose bytes contain `needle`.
fn files_with(dir: &std::path::Path, needle: &str) -> Vec<String> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(files_with(&path, needle));
        } else if let Ok(bytes) = std::fs::read(&path) {
            if bytes.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                out.push(path.display().to_string());
            }
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_chat_works_and_is_never_saved() {
    let dir = temp_dir("temporary");
    let release = Arc::new(tokio::sync::Notify::new());
    let open = |dir: &std::path::Path| {
        ChatService::open(dir, Default::default(), Arc::new(Scripted { release: release.clone() })).unwrap()
    };
    let svc = open(&dir);
    let (status, _) = call(&svc, "PATCH", "/settings", json!({"system_prompt": "Be brief."})).await;
    assert_eq!(status, 200);
    let mut app = Stream::open(&svc, "/stream").await;
    app.next().await.unwrap();

    let (status, conv) = call(&svc, "POST", "/conversations", json!({"temporary": true})).await;
    assert_eq!(status, 201, "{conv}");
    let id = conv["id"].as_str().unwrap().to_string();
    assert!(id.starts_with("temporary:"), "{id}");
    assert_eq!(conv["temporary"], true);
    let uuid = id.trim_start_matches("temporary:").to_string();

    // A turn, with the person's settings.
    let v = send(&svc, &id, "c1", &format!("{MARK} [prompt]")).await;
    let answer = v["assistant"]["id"].as_str().unwrap().to_string();
    let m = settled(&svc, &id, &answer).await;
    assert_eq!(m["status"], "complete", "{m}");
    assert_eq!(m["parts"].as_array().unwrap().last().unwrap()["text"], "prompt: Be brief.");
    // Regenerate, addressed by the answer's id alone.
    let (status, r) = call(&svc, "POST", &format!("/messages/{answer}/regenerate"), json!({"client_message_id": "r1"})).await;
    assert_eq!(status, 202, "{r}");
    let again = r["assistant"]["id"].as_str().unwrap().to_string();
    assert_eq!(settled(&svc, &id, &again).await["status"], "complete");
    // Stop, as in a saved chat.
    let w = send(&svc, &id, "c2", "[wait]").await;
    let waiting = w["assistant"]["id"].as_str().unwrap().to_string();
    let (status, _) = call(&svc, "POST", &format!("/conversations/{id}/stop"), json!({})).await;
    assert_eq!(status, 202);
    assert_eq!(settled(&svc, &id, &waiting).await["status"], "stopped");
    // Its own stream replays as a saved chat's.
    let mut own = Stream::open(&svc, &format!("/conversations/{id}/stream?after=0")).await;
    own.until(finished(&waiting)).await;

    // Not in the list, the archive or the search; cannot be archived, pinned or filed.
    assert!(listed(&svc).await.iter().all(|c| c["id"] != id.as_str()));
    let (_, hits) = call(&svc, "GET", &format!("/search?q={MARK}"), Value::Null).await;
    assert_eq!(hits["hits"], json!([]), "{hits}");
    for change in [json!({"archived": true}), json!({"pinned": true}), json!({"folder_id": "x"})] {
        let (status, e) = call(&svc, "PATCH", &format!("/conversations/{id}"), change.clone()).await;
        assert_eq!(status, 400, "{change}: {e}");
    }
    // Nothing about it on the app stream: a saved chat made after it is the next thing there.
    let saved = conversation(&svc).await;
    let frames = app.until(|f| f.1 == "conversation.created" && f.2["data"]["id"] == saved.as_str()).await;
    assert!(frames.iter().all(|f| !f.2.to_string().contains(&uuid)), "{frames:?}");

    // Never in the store's folder, while it lives and after a restart; then gone.
    assert_eq!(files_with(&dir, &uuid), Vec::<String>::new());
    assert_eq!(files_with(&dir, MARK), Vec::<String>::new());
    drop(own);
    drop(app);
    drop(svc);
    let svc = open(&dir);
    let (status, _) = call(&svc, "GET", &format!("/conversations/{id}"), Value::Null).await;
    assert_eq!(status, 404);
    assert_eq!(files_with(&dir, &uuid), Vec::<String>::new());
    assert_eq!(files_with(&dir, MARK), Vec::<String>::new());
}

/// A client that encodes the id (`encodeURIComponent`: `temporary%3A…`) reaches the same chat, and
/// a file uploaded into it stays out of the store's folder and is gone after a restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_encoded_id_and_an_upload_reach_the_temporary_chat() {
    let dir = temp_dir("temporary-upload");
    let release = Arc::new(tokio::sync::Notify::new());
    let open = |dir: &std::path::Path| {
        ChatService::open(dir, Default::default(), Arc::new(Scripted { release: release.clone() })).unwrap()
    };
    let svc = open(&dir);
    let (_, conv) = call(&svc, "POST", "/conversations", json!({"temporary": true})).await;
    let id = conv["id"].as_str().unwrap().to_string();
    let encoded = id.replace(':', "%3A");
    let (status, snap) = call(&svc, "GET", &format!("/conversations/{encoded}"), Value::Null).await;
    assert_eq!((status, &snap["conversation"]["id"]), (200, &json!(id)));

    let (status, a) = call_raw(
        &svc,
        "POST",
        "/attachments",
        b"FILEMARK4410 bread and milk".to_vec(),
        vec![("X-Name".into(), "list.txt".into()), ("Content-Type".into(), "text/plain".into()), ("X-Conversation-Id".into(), id.clone())],
    )
    .await;
    assert_eq!(status, 201, "{a}");
    let (status, v) = call(
        &svc,
        "POST",
        &format!("/conversations/{encoded}/messages"),
        json!({"client_message_id": "c1", "text": "read it", "attachments": [a["id"]]}),
    )
    .await;
    assert_eq!(status, 202, "{v}");
    settled(&svc, &id, v["assistant"]["id"].as_str().unwrap()).await;
    let (status, _) = call(&svc, "GET", &format!("/attachments/{}/content", a["id"].as_str().unwrap()), Value::Null).await;
    assert_eq!(status, 200);
    assert_eq!(files_with(&dir, "FILEMARK4410"), Vec::<String>::new());
    drop(svc);
    let _svc = open(&dir);
    let scratch = dir.with_file_name(format!("{}-temporary", dir.file_name().unwrap().to_string_lossy()));
    assert_eq!(files_with(&scratch, "FILEMARK4410"), Vec::<String>::new(), "emptied at start");
}

#[tokio::test]
async fn deleting_a_temporary_chat_ends_it() {
    let (svc, _) = service("temporary-delete");
    let (_, conv) = call(&svc, "POST", "/conversations", json!({"temporary": true})).await;
    let id = conv["id"].as_str().unwrap().to_string();
    let v = send(&svc, &id, "c1", "hello").await;
    settled(&svc, &id, v["assistant"]["id"].as_str().unwrap()).await;
    let (status, _) = call(&svc, "DELETE", &format!("/conversations/{id}"), Value::Null).await;
    assert!(status == 200 || status == 204, "{status}");
    let (status, _) = call(&svc, "GET", &format!("/conversations/{id}"), Value::Null).await;
    assert_eq!(status, 404);
}

/// A fork would save what the person chose not to keep: refused, and nothing is saved.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_chat_is_not_forked_into_a_saved_one() {
    let (svc, _) = service("temporary-fork");
    let (_, conv) = call(&svc, "POST", "/conversations", json!({"temporary": true})).await;
    let id = conv["id"].as_str().unwrap().to_string();
    let v = send(&svc, &id, "c1", "hello").await;
    settled(&svc, &id, v["assistant"]["id"].as_str().unwrap()).await;
    let (status, e) = call(&svc, "POST", &format!("/conversations/{id}/fork"), json!({})).await;
    assert_eq!(status, 400, "{e}");
    assert!(listed(&svc).await.is_empty());
}

/// A saved chat never names a temporary one: its question's references and its answer's sources are
/// saved, so the temporary chat's id and title would reach `chat.db`. Refused, nothing written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_saved_chat_cannot_cite_a_temporary_one() {
    let dir = temp_dir("temporary-cited");
    let svc = ChatService::open(&dir, Default::default(), Arc::new(Scripted { release: Arc::new(tokio::sync::Notify::new()) })).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({"temporary": true})).await;
    let id = conv["id"].as_str().unwrap().to_string();
    let v = send(&svc, &id, "t1", &format!("{MARK} first line")).await;
    settled(&svc, &id, v["assistant"]["id"].as_str().unwrap()).await;
    let saved = conversation(&svc).await;
    let (status, e) = call(
        &svc,
        "POST",
        &format!("/conversations/{saved}/messages"),
        json!({"client_message_id": "s1", "text": "what did it say?", "references": [{"conversation_id": id}]}),
    )
    .await;
    assert_eq!(status, 400, "{e}");
    let uuid = id.trim_start_matches("temporary:");
    assert_eq!(files_with(&dir, uuid), Vec::<String>::new());
    assert_eq!(files_with(&dir, MARK), Vec::<String>::new());
}

/// Cards, jobs and Arc's files of a temporary chat, each addressed by its own id, and all of it on the
/// chat's own stream; none of it reaches the store's folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_chats_cards_jobs_and_files_work_by_their_ids() {
    let dir = temp_dir("temporary-ids");
    let svc = ChatService::open(&dir, Default::default(), Arc::new(Scripted { release: Arc::new(tokio::sync::Notify::new()) })).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({"temporary": true})).await;
    let id = conv["id"].as_str().unwrap().to_string();
    let uuid = id.trim_start_matches("temporary:").to_string();
    let mut own = Stream::open(&svc, &format!("/conversations/{id}/stream")).await;

    let asked = send(&svc, &id, "a1", &format!("{MARK} [ask] colour")).await["assistant"]["id"].as_str().unwrap().to_string();
    let card = own.until(|f| f.1 == "approval.requested").await.last().unwrap().2["data"]["id"].as_str().unwrap().to_string();
    let (status, _) = call(&svc, "POST", &format!("/approvals/{card}"), json!({"answer_id": "k1", "choice": 0})).await;
    assert_eq!(status, 200);
    let m = settled(&svc, &id, &asked).await;
    assert!(m["parts"].to_string().contains("You chose option 0."), "{m}");
    let (_, cards) = call(&svc, "GET", &format!("/approvals?conversation={id}&status=all"), Value::Null).await;
    assert_eq!(cards["approvals"][0]["id"], card.as_str());

    let working = send(&svc, &id, "j1", "[job] make a page").await["assistant"]["id"].as_str().unwrap().to_string();
    let started = own.until(|f| f.1 == "job.file_changed").await;
    let job = started.iter().find(|f| f.1 == "job.started").unwrap().2["data"]["id"].as_str().unwrap().to_string();
    let (status, one) = call(&svc, "GET", &format!("/jobs/{job}"), Value::Null).await;
    assert_eq!((status, &one["conversation_id"]), (200, &json!(id)));
    let (_, jobs) = call(&svc, "GET", &format!("/jobs?conversation={id}"), Value::Null).await;
    assert_eq!(jobs["jobs"][0]["id"], job.as_str());
    send(&svc, &id, "j2", "make it blue").await;
    assert_eq!(settled(&svc, &id, &working).await["status"], "complete");

    let made = send(&svc, &id, "f1", "[file] write it").await["assistant"]["id"].as_str().unwrap().to_string();
    let m = settled(&svc, &id, &made).await;
    let file = m["parts"].as_array().unwrap().iter().find(|p| p["type"] == "file").unwrap()["attachment_id"].as_str().unwrap().to_string();
    let (status, a) = call(&svc, "GET", &format!("/attachments/{file}"), Value::Null).await;
    assert_eq!((status, &a["conversation_id"]), (200, &json!(id)));
    let (status, _) = call(&svc, "GET", &format!("/attachments/{file}/content"), Value::Null).await;
    assert_eq!(status, 200);

    assert_eq!(files_with(&dir, &uuid), Vec::<String>::new());
    assert_eq!(files_with(&dir, MARK), Vec::<String>::new());
}

/// Save Chat (1.41.0), as today's navbar button: the temporary chat becomes a saved one with a new id,
/// its whole tree, files (bytes included), cards and jobs; the temporary one is gone, and the saved
/// one is listed, on the app stream and still there after a restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn saving_a_temporary_chat_keeps_it_whole() {
    let dir = temp_dir("temporary-save");
    let release = Arc::new(tokio::sync::Notify::new());
    let open = |dir: &std::path::Path| {
        ChatService::open(dir, Default::default(), Arc::new(Scripted { release: release.clone() })).unwrap()
    };
    let svc = open(&dir);
    let (_, conv) = call(&svc, "POST", "/conversations", json!({"temporary": true})).await;
    let id = conv["id"].as_str().unwrap().to_string();
    let mut own = Stream::open(&svc, &format!("/conversations/{id}/stream")).await;

    let (status, up) = call_raw(&svc, "POST", "/attachments", b"SAVEMARK5520 eggs".to_vec(),
        vec![("X-Name".into(), "list.txt".into()), ("Content-Type".into(), "text/plain".into()), ("X-Conversation-Id".into(), id.clone())]).await;
    assert_eq!(status, 201, "{up}");
    let (status, v) = call(&svc, "POST", &format!("/conversations/{id}/messages"),
        json!({"client_message_id": "c1", "text": "SAVEMARK5520 read it", "attachments": [up["id"]]})).await;
    assert_eq!(status, 202, "{v}");
    settled(&svc, &id, v["assistant"]["id"].as_str().unwrap()).await;
    let asked = send(&svc, &id, "a1", "[ask] colour").await["assistant"]["id"].as_str().unwrap().to_string();
    let card = own.until(|f| f.1 == "approval.requested").await.last().unwrap().2["data"]["id"].as_str().unwrap().to_string();
    call(&svc, "POST", &format!("/approvals/{card}"), json!({"answer_id": "k1", "choice": 0})).await;
    settled(&svc, &id, &asked).await;
    let working = send(&svc, &id, "j1", "[jobin /tmp/demo] make a page").await["assistant"]["id"].as_str().unwrap().to_string();
    settled(&svc, &id, &working).await;
    let made = send(&svc, &id, "f1", "[file] write it").await["assistant"]["id"].as_str().unwrap().to_string();
    let m = settled(&svc, &id, &made).await;
    let file = m["parts"].as_array().unwrap().iter().find(|p| p["type"] == "file").unwrap()["attachment_id"].as_str().unwrap().to_string();
    let (_, before) = call(&svc, "GET", &format!("/conversations/{id}"), Value::Null).await;
    let (_, jobs_before) = call(&svc, "GET", &format!("/jobs?conversation={id}"), Value::Null).await;
    assert_eq!(jobs_before["jobs"].as_array().unwrap().len(), 1);

    // Only a temporary chat is saved this way; a saved one is 400.
    let (_, plain) = call(&svc, "POST", "/conversations", json!({})).await;
    let (status, _) = call(&svc, "POST", &format!("/conversations/{}/save", plain["id"].as_str().unwrap()), json!({})).await;
    assert_eq!(status, 400);

    let mut app = Stream::open(&svc, "/stream").await;
    let (status, saved) = call(&svc, "POST", &format!("/conversations/{}/save", id.replace(':', "%3A")), json!({})).await;
    assert_eq!(status, 201, "{saved}");
    let new = saved["id"].as_str().unwrap().to_string();
    assert!(!new.starts_with("temporary:") && saved.get("temporary").is_none(), "{saved}");
    assert_eq!(saved["title"], before["conversation"]["title"]);
    let created = app.until(|f| f.1 == "conversation.created").await;
    assert_eq!(created.last().unwrap().2["data"]["id"], new.as_str());
    // The page still reading the temporary chat's stream learns where it went, and the stream ends.
    let moved = own.until(|f| f.1 == "conversation.saved").await;
    let moved = &moved.last().unwrap().2["data"];
    assert_eq!((moved["id"].as_str(), moved["conversation"]["id"].as_str()), (Some(id.as_str()), Some(new.as_str())), "{moved}");
    let end = tokio::time::timeout(std::time::Duration::from_secs(5), own.next()).await;
    assert!(matches!(end, Ok(None)), "the temporary chat's stream ends: {end:?}");
    // Its files' bytes left the scratch folder for the store.
    let scratch = dir.with_file_name(format!("{}-temporary", dir.file_name().unwrap().to_string_lossy()));
    assert_eq!(files_with(&scratch, "SAVEMARK5520"), Vec::<String>::new(), "moved out of the scratch folder");
    assert!(!files_with(&dir, "SAVEMARK5520").is_empty(), "into the store");

    let check = |svc: ChatService, new: String| {
        let (before, card, file, up, jobs_before) = (before.clone(), card.clone(), file.clone(), up["id"].as_str().unwrap().to_string(), jobs_before.clone());
        async move {
            let (status, after) = call(&svc, "GET", &format!("/conversations/{new}"), Value::Null).await;
            assert_eq!(status, 200, "{after}");
            let strip = |msgs: &Value| -> Vec<Value> {
                msgs.as_array().unwrap().iter().map(|m| { let mut m = m.clone(); m["conversation_id"] = Value::Null; m }).collect()
            };
            assert_eq!(strip(&after["messages"]), strip(&before["messages"]), "the same messages, ids included");
            assert_eq!(after["conversation"]["current_message_id"], before["conversation"]["current_message_id"]);
            let (_, cards) = call(&svc, "GET", &format!("/approvals?conversation={new}&status=all"), Value::Null).await;
            assert_eq!(cards["approvals"][0]["id"], card.as_str(), "{cards}");
            let (_, jobs) = call(&svc, "GET", &format!("/jobs?conversation={new}"), Value::Null).await;
            assert_eq!(jobs["jobs"][0]["id"], jobs_before["jobs"][0]["id"], "{jobs}");
            assert_eq!(jobs["jobs"][0]["conversation_id"], new.as_str(), "{jobs}");
            for a in [&file, &up] {
                let (status, row) = call(&svc, "GET", &format!("/attachments/{a}"), Value::Null).await;
                assert_eq!((status, &row["conversation_id"]), (200, &json!(new)), "{row}");
                let (status, _) = call(&svc, "GET", &format!("/attachments/{a}/content"), Value::Null).await;
                assert_eq!(status, 200, "{a}");
            }
            assert!(listed(&svc).await.iter().any(|c| c["id"] == new.as_str()));
            svc
        }
    };
    let svc = check(svc, new.clone()).await;
    let (status, _) = call(&svc, "GET", &format!("/conversations/{id}"), Value::Null).await;
    assert_eq!(status, 404, "the temporary chat is gone");
    let (status, again) = call(&svc, "POST", &format!("/conversations/{id}/save"), json!({})).await;
    assert_eq!(status, 404, "{again}");
    drop(svc);
    let svc = open(&dir);
    let svc = check(svc, new.clone()).await;
    assert!(!files_with(&dir, "SAVEMARK5520").is_empty(), "now on disk");
    drop(svc);
}

/// A temporary chat still answering is not saved: 409, and it stays as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_temporary_chat_still_answering_is_not_saved() {
    let dir = temp_dir("temporary-save-busy");
    let release = Arc::new(tokio::sync::Notify::new());
    let svc = ChatService::open(&dir, Default::default(), Arc::new(Scripted { release: release.clone() })).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({"temporary": true})).await;
    let id = conv["id"].as_str().unwrap().to_string();
    let answer = send(&svc, &id, "w1", "[wait] slowly").await["assistant"]["id"].as_str().unwrap().to_string();
    let (status, busy) = call(&svc, "POST", &format!("/conversations/{id}/save"), json!({})).await;
    assert_eq!(status, 409, "{busy}");
    release.notify_waiters();
    release.notify_one();
    settled(&svc, &id, &answer).await;
    let (status, _) = call(&svc, "POST", &format!("/conversations/{id}/save"), json!({})).await;
    assert_eq!(status, 201);
}
