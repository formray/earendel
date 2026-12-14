//! What the person does to an answer (contract 1.14.0, 6a's proposals 13–17): continue it, fork the
//! chat at it, write it in their own words, rate it, and hear it read aloud.

mod common;

use common::*;
use earendel_chat::documents::Embedder;
use earendel_chat::service::{Config, Speaker};
use earendel_chat::{api, Body, Request};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

async fn snapshot(svc: &earendel_chat::ChatService, conv: &str) -> Value {
    call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await.1
}

fn message<'a>(snap: &'a Value, id: &str) -> &'a Value {
    snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap()
}

fn text_of(m: &Value) -> String {
    m["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "text").map(|p| p["text"].as_str().unwrap()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn continue_writes_on_in_the_same_answer() {
    let (svc, release) = service("continue");
    let conv = conversation(&svc).await;
    let sent = send(&svc, &conv, "m1", "hi").await;
    let answer = sent["assistant"]["id"].as_str().unwrap().to_string();
    settled(&svc, &conv, &answer).await;

    let (status, v) = call(&svc, "POST", &format!("/messages/{answer}/continue"), Value::Null).await;
    assert_eq!(status, 202, "{v}");
    assert_eq!((v["assistant"]["id"].as_str(), v["assistant"]["status"].as_str()), (Some(answer.as_str()), Some("running")));
    assert!(v.get("user").is_none(), "{v}");
    let done = settled(&svc, &conv, &answer).await;
    assert_eq!(done["status"], "complete");
    assert_eq!(text_of(&done), "You said: hi and more.", "the text goes on in the same part");
    assert_eq!(done["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "thinking").count(), 1);
    assert_eq!(snapshot(&svc, &conv).await["conversation"]["current_message_id"], answer.as_str());

    // Only an answer that has ended, and only the last one of its branch.
    let question = sent["user"]["id"].as_str().unwrap();
    let (status, _) = call(&svc, "POST", &format!("/messages/{question}/continue"), json!({})).await;
    assert_eq!(status, 400, "a question is not continued");
    let later = send(&svc, &conv, "m2", "again").await;
    settled(&svc, &conv, later["assistant"]["id"].as_str().unwrap()).await;
    let (status, _) = call(&svc, "POST", &format!("/messages/{answer}/continue"), json!({})).await;
    assert_eq!(status, 400, "an answer with a question after it is not continued");
    let (status, _) = call(&svc, "POST", "/messages/nope/continue", json!({})).await;
    assert_eq!(status, 404);

    // While another turn runs in the conversation, it waits its turn; twice is refused.
    let conv = conversation(&svc).await;
    let first = send(&svc, &conv, "a1", "hello").await;
    let first_answer = first["assistant"]["id"].as_str().unwrap().to_string();
    settled(&svc, &conv, &first_answer).await;
    let (status, edited) = call(
        &svc,
        "POST",
        &format!("/messages/{}/edit", first["user"]["id"].as_str().unwrap()),
        json!({"client_message_id": "a2", "text": "hello [wait]"}),
    )
    .await;
    assert_eq!(status, 202, "{edited}");
    let (status, v) = call(&svc, "POST", &format!("/messages/{first_answer}/continue"), json!({})).await;
    assert_eq!((status, v["assistant"]["status"].as_str()), (202, Some("queued")), "{v}");
    let (status, v) = call(&svc, "POST", &format!("/messages/{first_answer}/continue"), json!({})).await;
    assert_eq!((status, v["error"]["code"].as_str()), (409, Some("busy")), "{v}");
    let running = edited["assistant"]["id"].as_str().unwrap();
    let (status, _) = call(&svc, "POST", &format!("/messages/{running}/continue"), json!({})).await;
    assert_eq!(status, 409, "an answer being written is not continued");
    release.notify_one();
    let done = settled(&svc, &conv, &first_answer).await;
    assert_eq!(text_of(&done), "You said: hello and more.");
}

/// Two numbers per text: enough for the store to keep a vector for each passage.
struct Counted;

impl Embedder for Counted {
    fn model(&self) -> String {
        "counted".into()
    }
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        Ok(texts.iter().map(|t| vec![t.len() as f32, 1.0]).collect())
    }
}

/// The passages of an attachment and how many of them have a vector.
fn passages(svc: &earendel_chat::ChatService, attachment: &str) -> (Vec<String>, i64) {
    svc.store()
        .read(|c| {
            let mut stmt = c.prepare("SELECT text FROM passages WHERE attachment_id = ?1 ORDER BY id").unwrap();
            let texts = stmt.query_map([attachment], |r| r.get(0)).unwrap().collect::<Result<Vec<String>, _>>().unwrap();
            let vectors = c
                .query_row("SELECT COUNT(*) FROM passage_vectors WHERE rowid IN (SELECT id FROM passages WHERE attachment_id = ?1)", [attachment], |r| r.get(0))
                .unwrap();
            Ok((texts, vectors))
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fork_copies_the_branch_up_to_a_message_and_shares_its_files() {
    let (svc, release) = service_with("fork", Config { embedder: Some(Arc::new(Counted)), ..Config::default() });
    let conv = conversation(&svc).await;
    call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"title": "Plans", "model": "qwen3.8:27b"})).await;
    let headers = vec![
        ("X-Name".to_string(), "notes.txt".to_string()),
        ("Content-Type".to_string(), "text/plain".to_string()),
        ("X-Conversation-Id".to_string(), conv.clone()),
    ];
    let (status, upload) = call_raw(&svc, "POST", "/attachments", b"the notes".to_vec(), headers.clone()).await;
    assert_eq!(status, 201, "{upload}");
    let file = upload["id"].as_str().unwrap().to_string();
    earendel_chat::documents::index(&svc, &file).unwrap();
    let (status, first) = call(
        &svc,
        "POST",
        &format!("/conversations/{conv}/messages"),
        json!({"client_message_id": "m1", "text": "read this [file]", "attachments": [file]}),
    )
    .await;
    assert_eq!(status, 202, "{first}");
    let answer = first["assistant"]["id"].as_str().unwrap().to_string();
    settled(&svc, &conv, &answer).await;
    let second = send(&svc, &conv, "m2", "and then").await;
    settled(&svc, &conv, second["assistant"]["id"].as_str().unwrap()).await;

    let mut app = Stream::open(&svc, "/stream").await;
    app.next().await.unwrap();
    let body = json!({"message_id": answer, "id": "fork-1"});
    let (status, fork) = call(&svc, "POST", &format!("/conversations/{conv}/fork"), body.clone()).await;
    assert_eq!(status, 201, "{fork}");
    assert_eq!((fork["id"].as_str(), fork["title"].as_str(), fork["model"].as_str()), (Some("fork-1"), Some("Plans"), Some("qwen3.8:27b")));
    let created = app.until(|f| f.1 == "conversation.created").await;
    assert_eq!(created.last().unwrap().2["data"]["id"], "fork-1");

    let snap = snapshot(&svc, "fork-1").await;
    let messages = snap["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2, "the branch up to the message, not what came after: {snap}");
    let (q, a) = (&messages[0], &messages[1]);
    assert_eq!((q["role"].as_str(), a["role"].as_str()), (Some("user"), Some("assistant")));
    assert_eq!(a["parent_id"], q["id"]);
    assert!(q.get("parent_id").is_none());
    assert_eq!(snap["conversation"]["current_message_id"], a["id"]);
    assert_ne!(a["id"], answer.as_str(), "new ids");
    assert!(q.get("client_message_id").is_none(), "the source's client ids stay there");
    assert_eq!(text_of(q), "read this [file]");
    assert_eq!(text_of(a), text_of(message(&snapshot(&svc, &conv).await, &answer)));
    assert!(snap["jobs"].as_array().unwrap().is_empty(), "jobs are not copied");

    // Files are new rows over the same bytes: the fork keeps them when the source goes.
    let copy = q["attachments"][0]["attachment_id"].as_str().unwrap().to_string();
    assert_ne!(copy, file);
    let (texts, vectors) = passages(&svc, &copy);
    assert_eq!((texts, vectors), (vec!["the notes".to_string()], 1), "searchable at once, not read or embedded again");
    assert_eq!(passages(&svc, &file).1, 1);
    let made = a["parts"].as_array().unwrap().iter().find(|p| p["type"] == "file").unwrap()["attachment_id"].as_str().unwrap().to_string();
    let (_, made_meta) = call(&svc, "GET", &format!("/attachments/{made}"), Value::Null).await;
    assert_eq!((made_meta["conversation_id"].as_str(), made_meta["name"].as_str()), (Some("fork-1"), Some("note.txt")), "Arc's file too");
    let (status, _) = call(&svc, "DELETE", &format!("/conversations/{conv}"), Value::Null).await;
    assert_eq!(status, 204);
    let (_, meta) = call(&svc, "GET", &format!("/attachments/{copy}"), Value::Null).await;
    assert_eq!((meta["conversation_id"].as_str(), meta["name"].as_str()), (Some("fork-1"), Some("notes.txt")));
    let reply = svc
        .handle(Request {
            method: "GET".into(),
            target: format!("{}/attachments/{copy}/content", api::BASE),
            headers: vec![("Authorization".into(), format!("Bearer {}", svc.token()))],
            body: vec![],
        })
        .await;
    let Body::Bytes(bytes) = reply.body else { panic!() };
    assert_eq!((reply.status, bytes), (200, b"the notes".to_vec()));
    // An edit in the fork may carry the fork's copy.
    let (status, v) = call(
        &svc,
        "POST",
        &format!("/messages/{}/edit", q["id"].as_str().unwrap()),
        json!({"client_message_id": "f1", "text": "read it again", "attachments": [copy]}),
    )
    .await;
    assert_eq!(status, 202, "{v}");
    settled(&svc, "fork-1", v["assistant"]["id"].as_str().unwrap()).await;

    // The same fork asked again is the same conversation; its id for another fork is refused.
    let conv = conversation(&svc).await;
    let other = send(&svc, &conv, "o1", "other").await;
    let other_answer = other["assistant"]["id"].as_str().unwrap().to_string();
    settled(&svc, &conv, &other_answer).await;
    let again = json!({"message_id": other_answer, "id": "fork-2"});
    let (status, f) = call(&svc, "POST", &format!("/conversations/{conv}/fork"), again.clone()).await;
    assert_eq!(status, 201, "{f}");
    let (status, f2) = call(&svc, "POST", &format!("/conversations/{conv}/fork"), again).await;
    assert_eq!((status, f2["id"].as_str()), (200, Some("fork-2")));
    let (status, _) = call(&svc, "POST", &format!("/conversations/{conv}/fork"), json!({"message_id": other["user"]["id"], "id": "fork-2"})).await;
    assert_eq!(status, 409);
    let (status, f3) = call(&svc, "POST", &format!("/conversations/{conv}/fork"), json!({"message_id": other_answer, "title": "Mine"})).await;
    assert_eq!((status, f3["title"].as_str()), (201, Some("Mine")));
    let (status, _) = call(&svc, "POST", &format!("/conversations/{conv}/fork"), json!({"message_id": "nope"})).await;
    assert_eq!(status, 404);
    let (status, _) = call(&svc, "POST", "/conversations/fork-1/fork", json!({"message_id": other_answer})).await;
    assert_eq!(status, 404, "a message of another conversation");

    // Not while the branch is still being written.
    let busy = send(&svc, &conv, "o2", "wait [wait]").await;
    let (status, v) = call(&svc, "POST", &format!("/conversations/{conv}/fork"), json!({"message_id": busy["assistant"]["id"]})).await;
    assert_eq!((status, v["error"]["code"].as_str()), (409, Some("busy")), "{v}");
    release.notify_one();
    settled(&svc, &conv, busy["assistant"]["id"].as_str().unwrap()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answer_the_person_rewrites_is_a_new_sibling() {
    let (svc, release) = service("edit-answer");
    let conv = conversation(&svc).await;
    let sent = send(&svc, &conv, "m1", "hi").await;
    let answer = sent["assistant"]["id"].as_str().unwrap().to_string();
    settled(&svc, &conv, &answer).await;

    let body = json!({"client_message_id": "e1", "text": "A better answer."});
    let (status, v) = call(&svc, "PATCH", &format!("/messages/{answer}"), body.clone()).await;
    assert_eq!(status, 201, "{v}");
    let edited = &v["assistant"];
    assert_ne!(edited["id"], answer.as_str());
    assert_eq!((edited["parent_id"].clone(), edited["role"].as_str(), edited["status"].as_str()), (sent["user"]["id"].clone(), Some("assistant"), Some("complete")));
    assert_eq!(edited["parts"], json!([{"type": "text", "text": "A better answer."}]), "the person's words only");
    let snap = snapshot(&svc, &conv).await;
    assert_eq!(snap["conversation"]["current_message_id"], edited["id"]);
    assert_eq!(message(&snap, &answer)["status"], "complete", "the original stays as a sibling");
    let (status, again) = call(&svc, "PATCH", &format!("/messages/{answer}"), body).await;
    assert_eq!((status, again["assistant"]["id"].clone()), (200, edited["id"].clone()), "the same edit again");

    let question = sent["user"]["id"].as_str().unwrap();
    let (status, _) = call(&svc, "PATCH", &format!("/messages/{question}"), json!({"client_message_id": "e2", "text": "x"})).await;
    assert_eq!(status, 400, "a question is edited with POST /messages/{{id}}/edit");
    let (status, _) = call(&svc, "PATCH", &format!("/messages/{answer}"), json!({"client_message_id": "e3", "text": "  "})).await;
    assert_eq!(status, 400);
    let busy = send(&svc, &conv, "m2", "go [wait]").await;
    let running = busy["assistant"]["id"].as_str().unwrap();
    let (status, _) = call(&svc, "PATCH", &format!("/messages/{running}"), json!({"client_message_id": "e4", "text": "x"})).await;
    assert_eq!(status, 409);
    release.notify_one();
    settled(&svc, &conv, running).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rating_is_kept_on_the_answer() {
    let (svc, release) = service("feedback");
    let conv = conversation(&svc).await;
    let sent = send(&svc, &conv, "m1", "hi").await;
    let answer = sent["assistant"]["id"].as_str().unwrap().to_string();
    settled(&svc, &conv, &answer).await;
    let mut stream = Stream::open(&svc, &format!("/conversations/{conv}/stream")).await;
    stream.next().await.unwrap();

    let path = format!("/messages/{answer}/feedback");
    let (status, m) = call(&svc, "POST", &path, json!({"rating": "good"})).await;
    assert_eq!((status, m["feedback"]["rating"].as_str()), (200, Some("good")), "{m}");
    assert!(m["feedback"]["at"].as_i64().unwrap() > 0);
    assert!(m["feedback"].get("note").is_none());
    let event = stream.until(|f| f.1 == "message.updated").await;
    assert_eq!(event.last().unwrap().2["data"]["feedback"]["rating"], "good");
    let (_, m) = call(&svc, "POST", &path, json!({"rating": "bad", "note": format!("too {}", "long ".repeat(300))})).await;
    assert_eq!(m["feedback"]["rating"], "bad");
    assert_eq!(m["feedback"]["note"].as_str().unwrap().chars().count(), 1001, "1000 and the ellipsis");
    assert_eq!(message(&snapshot(&svc, &conv).await, &answer)["feedback"]["rating"], "bad");

    // It stays when the answer goes on.
    call(&svc, "POST", &format!("/messages/{answer}/continue"), json!({})).await;
    let done = settled(&svc, &conv, &answer).await;
    assert_eq!(done["feedback"]["rating"], "bad", "{done}");

    let (status, m) = call(&svc, "POST", &path, json!({"rating": null})).await;
    assert_eq!(status, 200);
    assert!(m.get("feedback").is_none(), "null takes it away: {m}");
    assert!(message(&snapshot(&svc, &conv).await, &answer).get("feedback").is_none());

    let (status, _) = call(&svc, "POST", &path, json!({"rating": "meh"})).await;
    assert_eq!(status, 400);
    let question = sent["user"]["id"].as_str().unwrap();
    let (status, _) = call(&svc, "POST", &format!("/messages/{question}/feedback"), json!({"rating": "good"})).await;
    assert_eq!(status, 400, "only an answer is rated");
    let busy = send(&svc, &conv, "m2", "go [wait]").await;
    let running = busy["assistant"]["id"].as_str().unwrap();
    let (status, _) = call(&svc, "POST", &format!("/messages/{running}/feedback"), json!({"rating": "good"})).await;
    assert_eq!(status, 409, "not while it is written");
    release.notify_one();
    settled(&svc, &conv, running).await;
}

#[derive(Default)]
struct FakeSpeaker {
    asked: Mutex<Vec<(String, String, f64)>>,
    refuse: Option<(u16, String)>,
}

impl Speaker for FakeSpeaker {
    fn speak(&self, text: &str, voice: &str, speed: f64) -> Result<Vec<u8>, (u16, String)> {
        self.asked.lock().unwrap().push((text.to_string(), voice.to_string(), speed));
        match &self.refuse {
            Some(r) => Err(r.clone()),
            None => Ok(b"RIFF....WAVE".to_vec()),
        }
    }
}

async fn speak(svc: &earendel_chat::ChatService, body: Value) -> earendel_chat::Reply {
    svc.handle(Request {
        method: "POST".into(),
        target: format!("{}/voice/speak", api::BASE),
        headers: vec![
            ("Authorization".into(), format!("Bearer {}", svc.token())),
            ("Content-Type".into(), "application/json".into()),
        ],
        body: serde_json::to_vec(&body).unwrap(),
    })
    .await
}

fn json_of(reply: earendel_chat::Reply) -> (u16, Value) {
    let Body::Bytes(b) = reply.body else { panic!() };
    (reply.status, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn read_aloud_speaks_with_the_persons_voice() {
    let (svc, _) = service("speak-none");
    let (status, v) = json_of(speak(&svc, json!({"text": "Hello"})).await);
    assert_eq!((status, v["error"]["code"].as_str()), (503, Some("voice_unavailable")), "{v}");

    let speaker = Arc::new(FakeSpeaker::default());
    let (svc, _) = service_with("speak", Config { speaker: Some(speaker.clone()), ..Config::default() });
    call(&svc, "PATCH", "/settings", json!({"language": "en"})).await;
    let reply = speak(&svc, json!({"text": "  Hello there.  "})).await;
    assert_eq!(reply.status, 200);
    assert!(reply.headers.iter().any(|(k, v)| k == "Content-Type" && v == "audio/wav"), "{:?}", reply.headers);
    let Body::Bytes(audio) = reply.body else { panic!() };
    assert_eq!(audio, b"RIFF....WAVE");
    call(&svc, "PATCH", "/settings", json!({"language": "it"})).await;
    speak(&svc, json!({"text": "Ciao.", "speed": 1.25})).await;
    call(&svc, "PATCH", "/settings", json!({"voice": {"enabled": true, "voice": "am_michael", "interruption": true}})).await;
    speak(&svc, json!({"text": "Ciao."})).await;
    speak(&svc, json!({"text": "Ciao.", "voice": "if_sara"})).await;
    assert_eq!(
        *speaker.asked.lock().unwrap(),
        [
            ("Hello there.".to_string(), "af_heart".to_string(), 1.0),
            ("Ciao.".to_string(), "if_sara".to_string(), 1.25),
            ("Ciao.".to_string(), "am_michael".to_string(), 1.0),
            ("Ciao.".to_string(), "if_sara".to_string(), 1.0),
        ],
        "the request's voice, else the chosen one, else the language's"
    );

    for bad in [json!({"text": " "}), json!({"text": "x".repeat(4001)}), json!({"text": "Hi", "speed": 3.0}), json!({})] {
        let (status, _) = json_of(speak(&svc, bad.clone()).await);
        assert_eq!(status, 400, "{bad}");
    }
    assert_eq!(speaker.asked.lock().unwrap().len(), 4, "a refused request does not reach the voice");

    let speaker = Arc::new(FakeSpeaker { refuse: Some((502, "Sintesi vocale non riuscita.".into())), ..FakeSpeaker::default() });
    let (svc, _) = service_with("speak-fails", Config { speaker: Some(speaker), ..Config::default() });
    let (status, v) = json_of(speak(&svc, json!({"text": "Hello"})).await);
    assert_eq!((status, v["error"]["code"].as_str(), v["error"]["message"].as_str()), (502, Some("voice_failed"), Some("Sintesi vocale non riuscita.")));
}
