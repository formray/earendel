//! Authentication, attachments, documents search, folders, settings, and one conversation over a
//! real socket (contract §2, §3.3, §3.7, §4.2).

mod common;

use common::*;
use earendel_chat::documents::{self, Embedder};
use earendel_chat::{api, Body, Config, Request};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn raw(
    svc: &earendel_chat::ChatService,
    method: &str,
    path: &str,
    headers: Vec<(&str, String)>,
) -> earendel_chat::Reply {
    svc.handle(Request {
        method: method.into(),
        target: format!("{}{path}", api::BASE),
        headers: headers
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
        body: vec![],
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_token_is_required_and_a_foreign_origin_is_refused() {
    let (svc, _) = service("auth");
    assert_eq!(raw(&svc, "GET", "/system", vec![]).await.status, 401);
    assert_eq!(
        raw(
            &svc,
            "GET",
            "/system",
            vec![("Authorization", "Bearer nope".into())]
        )
        .await
        .status,
        401
    );
    let bearer = format!("Bearer {}", svc.token());
    assert_eq!(
        raw(
            &svc,
            "GET",
            "/system",
            vec![("Authorization", bearer.clone())]
        )
        .await
        .status,
        200
    );
    let evil = raw(
        &svc,
        "GET",
        "/system",
        vec![
            ("Authorization", bearer.clone()),
            ("Origin", "https://example.com".into()),
        ],
    )
    .await;
    assert_eq!(evil.status, 403);
    assert_eq!(
        raw(
            &svc,
            "GET",
            "/system",
            vec![
                ("Authorization", bearer.clone()),
                ("Origin", "tauri://localhost".into())
            ]
        )
        .await
        .status,
        200
    );

    // The cookie, for an EventSource.
    let session = raw(
        &svc,
        "POST",
        "/session",
        vec![("Authorization", bearer.clone())],
    )
    .await;
    assert_eq!(session.status, 204);
    let cookie = session
        .headers
        .iter()
        .find(|(k, _)| k == "Set-Cookie")
        .unwrap()
        .1
        .clone();
    assert!(
        cookie.contains("HttpOnly")
            && cookie.contains("SameSite=Strict")
            && cookie.ends_with("Path=/earendel/")
    );
    let pair = cookie.split(';').next().unwrap().to_string();
    assert_eq!(
        raw(
            &svc,
            "GET",
            "/system",
            vec![("Cookie", format!("other=1; {pair}"))]
        )
        .await
        .status,
        200
    );

    // Rotation refuses the old token at once.
    let old = svc.token();
    assert_eq!(
        raw(
            &svc,
            "POST",
            "/session/rotate",
            vec![("Authorization", bearer)]
        )
        .await
        .status,
        204
    );
    assert_ne!(svc.token(), old);
    assert_eq!(
        raw(
            &svc,
            "GET",
            "/system",
            vec![("Authorization", format!("Bearer {old}"))]
        )
        .await
        .status,
        401
    );
}

#[test]
fn the_token_file_is_private_and_kept_across_starts() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("token");
    let file = dir.join("chat/session-token");
    let first = earendel_chat::token::load_or_create(Some(&file)).unwrap();
    assert_eq!(first.len(), 64);
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        earendel_chat::token::load_or_create(Some(&file)).unwrap(),
        first
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attachment_bytes_come_back_unchanged_whole_and_in_ranges() {
    let (svc, _) = service("files");
    let conv = conversation(&svc).await;
    let csv = "nome;valore\r\nα;3,5\r\n\"quoted; field\";-- '1'\t\r\n"
        .as_bytes()
        .to_vec();
    let headers = vec![
        ("X-Name".to_string(), "misure%20%C3%A0.csv".to_string()),
        ("Content-Type".to_string(), "text/csv".to_string()),
        ("X-Conversation-Id".to_string(), conv.clone()),
        ("X-Client-Request-Id".to_string(), "up-1".to_string()),
    ];
    let (status, a) = call_raw(&svc, "POST", "/attachments", csv.clone(), headers.clone()).await;
    assert_eq!(status, 201, "{a}");
    assert_eq!(a["name"], "misure à.csv");
    assert_eq!(a["size"], csv.len());
    let (status, again) =
        call_raw(&svc, "POST", "/attachments", csv.clone(), headers.clone()).await;
    assert_eq!(
        (status, &again["id"]),
        (200, &a["id"]),
        "a repeated upload is the same attachment"
    );
    let (status, _) = call_raw(&svc, "POST", "/attachments", b"other".to_vec(), headers).await;
    assert_eq!(status, 409);

    let id = a["id"].as_str().unwrap();
    let bearer = format!("Bearer {}", svc.token());
    let whole = raw(
        &svc,
        "GET",
        &format!("/attachments/{id}/content?download=1"),
        vec![("Authorization", bearer.clone())],
    )
    .await;
    assert_eq!(whole.status, 200);
    assert!(whole.headers.iter().any(|(k, v)| k == "Content-Disposition"
        && v.starts_with("attachment;")
        && v.contains("misure%20%C3%A0.csv")));
    let Body::Bytes(bytes) = whole.body else {
        panic!()
    };
    assert_eq!(bytes, csv, "byte for byte");
    let part = raw(
        &svc,
        "GET",
        &format!("/attachments/{id}/content"),
        vec![
            ("Authorization", bearer.clone()),
            ("Range", "bytes=2-5".into()),
        ],
    )
    .await;
    assert_eq!(part.status, 206);
    assert!(part
        .headers
        .iter()
        .any(|(k, v)| k == "Content-Range" && v == &format!("bytes 2-5/{}", csv.len())));
    let Body::Bytes(bytes) = part.body else {
        panic!()
    };
    assert_eq!(bytes, csv[2..=5]);
    let past = raw(
        &svc,
        "GET",
        &format!("/attachments/{id}/content"),
        vec![("Authorization", bearer), ("Range", "bytes=9999-".into())],
    )
    .await;
    assert_eq!(past.status, 416);

    // A question that carries it lists it, and the attachment knows its message.
    let (status, sent) = call(
        &svc,
        "POST",
        &format!("/conversations/{conv}/messages"),
        json!({"client_message_id": "m1", "text": "read this", "attachments": [id]}),
    )
    .await;
    assert_eq!(status, 202);
    assert_eq!(sent["user"]["attachments"][0]["name"], "misure à.csv");
    let (_, meta) = call(&svc, "GET", &format!("/attachments/{id}"), Value::Null).await;
    assert_eq!(meta["message_id"], sent["user"]["id"]);
    let (status, _) = call(
        &svc,
        "POST",
        &format!("/conversations/{conv}/messages"),
        json!({"client_message_id": "m2", "text": "x", "attachments": ["missing"]}),
    )
    .await;
    assert_eq!(status, 404);
}

/// Words hashed into a small vector: passages that share words are near.
struct Bag;

impl Embedder for Bag {
    fn model(&self) -> String {
        "bag-of-words".into()
    }
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        Ok(texts
            .iter()
            .map(|t| {
                let mut v = vec![0f32; 64];
                for w in t
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| w.len() > 2)
                {
                    let h = w
                        .to_lowercase()
                        .bytes()
                        .fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
                    v[(h % 64) as usize] += 1.0;
                }
                let n = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
                v.iter().map(|x| x / n).collect()
            })
            .collect())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn documents_search_finds_passages_by_words_and_by_vectors() {
    let config = Config {
        embedder: Some(Arc::new(Bag)),
        ..Config::default()
    };
    let (svc, _) = service_with("docs", config);
    let conv = conversation(&svc).await;
    let other = conversation(&svc).await;
    let manual = format!("{}\n\nThe pump must be primed before the first start. Open the bleed valve until water flows.\n\n{}", "Intro text. ".repeat(150), "Warranty terms. ".repeat(150));
    let headers = |c: &str, n: &str| {
        vec![
            ("X-Name".to_string(), n.to_string()),
            ("Content-Type".to_string(), "text/plain".to_string()),
            ("X-Conversation-Id".to_string(), c.to_string()),
        ]
    };
    let (_, a) = call_raw(
        &svc,
        "POST",
        "/attachments",
        manual.clone().into_bytes(),
        headers(&conv, "manual.txt"),
    )
    .await;
    let (_, b) = call_raw(
        &svc,
        "POST",
        "/attachments",
        b"The pump in the other chat.".to_vec(),
        headers(&other, "other.txt"),
    )
    .await;
    assert_eq!(a["text_status"], "pending");
    for id in [&a["id"], &b["id"]] {
        assert_eq!(
            documents::index(&svc, id.as_str().unwrap()).unwrap(),
            earendel_chat::model::TextStatus::Ready
        );
    }
    let (_, found) = call(
        &svc,
        "GET",
        &format!("/documents/search?q=prime%20the%20pump&conversation={conv}&limit=3"),
        Value::Null,
    )
    .await;
    let hits = found["hits"].as_array().unwrap();
    assert!(!hits.is_empty(), "{found}");
    assert_eq!(hits[0]["attachment_id"], a["id"]);
    assert!(hits[0]["passage"]
        .as_str()
        .unwrap()
        .contains("must be primed"));
    assert_eq!(hits[0]["match"], "both");
    let (s, e) = (
        hits[0]["start"].as_u64().unwrap() as usize,
        hits[0]["end"].as_u64().unwrap() as usize,
    );
    assert_eq!(
        manual.chars().skip(s).take(e - s).collect::<String>(),
        hits[0]["passage"].as_str().unwrap(),
        "start/end locate the passage"
    );
    assert!(
        hits.iter().all(|h| h["attachment_id"] == a["id"]),
        "only this conversation's documents"
    );
    let (_, everywhere) = call(&svc, "GET", "/documents/search?q=pump", Value::Null).await;
    assert!(everywhere["hits"]
        .as_array()
        .unwrap()
        .iter()
        .any(|h| h["attachment_id"] == b["id"]));

    // An operator in the query is a word, not syntax.
    let (status, _) = call(
        &svc,
        "GET",
        "/documents/search?q=%22pump%20OR%20NEAR(%2A",
        Value::Null,
    )
    .await;
    assert_eq!(status, 200);

    // Deleting the conversation removes its passages and vectors.
    call(
        &svc,
        "DELETE",
        &format!("/conversations/{conv}"),
        Value::Null,
    )
    .await;
    let (_, after) = call(
        &svc,
        "GET",
        "/documents/search?q=primed%20bleed%20valve",
        Value::Null,
    )
    .await;
    assert!(after["hits"]
        .as_array()
        .unwrap()
        .iter()
        .all(|h| h["attachment_id"] != a["id"]));
}

#[test]
fn passages_cover_the_text_and_overlap() {
    let text = "word ".repeat(1000);
    let p = documents::passages(&text);
    assert!(p.len() > 3);
    assert_eq!(p[0].0, 0);
    assert_eq!(p.last().unwrap().1, text.chars().count());
    for w in p.windows(2) {
        assert!(w[1].0 < w[0].1, "overlap");
        assert!(w[1].0 > w[0].0, "progress");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chats_are_found_by_title_and_words_and_listed_newest_first() {
    let (svc, _) = service("search");
    let a = conversation(&svc).await;
    let b = conversation(&svc).await;
    let m = send(&svc, &a, "1", "Tell me about Fourier transforms").await;
    settled(&svc, &a, m["assistant"]["id"].as_str().unwrap()).await;
    let m = send(&svc, &b, "1", "Recipe for focaccia").await;
    settled(&svc, &b, m["assistant"]["id"].as_str().unwrap()).await;
    let (_, found) = call(&svc, "GET", "/search?q=fourier", Value::Null).await;
    let hits = found["hits"].as_array().unwrap();
    assert!(hits
        .iter()
        .any(|h| h["conversation_id"] == a.as_str() && h["message_id"].is_string()));
    assert!(hits.iter().all(|h| h["conversation_id"] != b.as_str()));
    let (_, list) = call(&svc, "GET", "/conversations?limit=1", Value::Null).await;
    assert_eq!(list["conversations"][0]["id"], b.as_str());
    let next = list["next"].as_i64().unwrap();
    let (_, rest) = call(
        &svc,
        "GET",
        &format!("/conversations?limit=1&before={next}"),
        Value::Null,
    )
    .await;
    assert_eq!(rest["conversations"][0]["id"], a.as_str());
    call(
        &svc,
        "PATCH",
        &format!("/conversations/{a}"),
        json!({"archived": true}),
    )
    .await;
    let (_, live) = call(&svc, "GET", "/conversations", Value::Null).await;
    assert_eq!(live["conversations"].as_array().unwrap().len(), 1);
    let (_, archived) = call(&svc, "GET", "/conversations?archived=true", Value::Null).await;
    assert_eq!(archived["conversations"][0]["id"], a.as_str());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn folders_hold_chats_and_deleting_one_frees_them() {
    let (svc, _) = service("folders");
    let (status, f) = call(
        &svc,
        "POST",
        "/folders",
        json!({"id": "work", "name": "Work"}),
    )
    .await;
    assert_eq!((status, f["name"].as_str()), (201, Some("Work")));
    let (status, _) = call(
        &svc,
        "POST",
        "/folders",
        json!({"id": "work", "name": "Work"}),
    )
    .await;
    assert_eq!(status, 200);
    let (_, sub) = call(
        &svc,
        "POST",
        "/folders",
        json!({"name": "Sub", "parent_id": "work"}),
    )
    .await;
    let (status, _) = call(
        &svc,
        "PATCH",
        "/folders/work",
        json!({"parent_id": sub["id"]}),
    )
    .await;
    assert_eq!(status, 400, "no folder inside its own folder");
    let (status, c) = call(
        &svc,
        "POST",
        "/conversations",
        json!({"id": "c1", "title": "Plan", "folder_id": "work"}),
    )
    .await;
    assert_eq!((status, c["folder_id"].as_str()), (201, Some("work")));
    let (_, inside) = call(&svc, "GET", "/conversations?folder=work", Value::Null).await;
    assert_eq!(inside["conversations"].as_array().unwrap().len(), 1);
    assert_eq!(
        call(&svc, "DELETE", "/folders/work", Value::Null).await.0,
        204
    );
    let (_, snap) = call(&svc, "GET", "/conversations/c1", Value::Null).await;
    assert!(snap["conversation"].get("folder_id").is_none());
    let (_, folders) = call(&svc, "GET", "/folders", Value::Null).await;
    assert_eq!(
        folders["folders"][0]["parent_id"],
        Value::Null,
        "its folders move up"
    );
    let (status, _) = call(
        &svc,
        "POST",
        "/conversations",
        json!({"id": "c1", "title": "Other"}),
    )
    .await;
    assert_eq!(status, 409);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_change_in_part_and_are_checked() {
    let (svc, _) = service("settings");
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(
        (s["language"].as_str(), s["tool_calls"].as_str()),
        (Some("en"), Some("technical"))
    );
    let (status, s) = call(
        &svc,
        "PATCH",
        "/settings",
        json!({"language": "it", "reasoning_default": "low"}),
    )
    .await;
    assert_eq!(
        (
            status,
            s["language"].as_str(),
            s["reasoning_default"].as_str()
        ),
        (200, Some("it"), Some("low"))
    );
    let (_, s) = call(
        &svc,
        "PATCH",
        "/settings",
        json!({"reasoning_default": null}),
    )
    .await;
    assert!(s.get("reasoning_default").is_none());
    assert_eq!(s["language"], "it");
    assert_eq!(
        call(&svc, "PATCH", "/settings", json!({"language": "fr"}))
            .await
            .0,
        400
    );
    assert_eq!(
        call(
            &svc,
            "PATCH",
            "/settings",
            json!({"avatar": "javascript:alert(1)"})
        )
        .await
        .0,
        400
    );
    // A key the host does not know (a misspelling, a field from another version) is refused with
    // nothing saved, as `PATCH /preferences` does, rather than answered 200 and dropped (6a, 2026-12-04).
    let (status, refused) = call(&svc, "PATCH", "/settings", json!({"language": "en", "languag": "en"})).await;
    assert_eq!((status, refused["error"]["code"].as_str()), (400, Some("invalid")), "{refused}");
    assert!(refused["error"]["message"].as_str().unwrap_or("").contains("languag"), "names the key: {refused}");
    let (_, s) = call(&svc, "GET", "/settings", Value::Null).await;
    assert_eq!(s["language"], "it", "nothing of the change saved");
    // What GET gives, sent back whole, is still taken.
    let (status, back) = call(&svc, "PATCH", "/settings", s.clone()).await;
    assert_eq!((status, &back), (200, &s));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_over_a_real_socket_with_its_stream() {
    let (svc, _) = service("socket");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(earendel_chat::http::serve(listener, svc.clone()));
    let token = svc.token();
    let request = |method: &str, path: &str, body: &str| {
        format!(
            "{method} {}{path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            api::BASE,
            body.len()
        )
    };
    let exchange = |req: String| async move {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    };
    let created = exchange(request("POST", "/conversations", r#"{"id":"sock"}"#)).await;
    assert!(created.starts_with("HTTP/1.1 201"), "{created}");

    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    stream
        .write_all(request("GET", "/conversations/sock/stream?after=0", "").as_bytes())
        .await
        .unwrap();
    let sent = exchange(request(
        "POST",
        "/conversations/sock/messages",
        r#"{"client_message_id":"m1","text":"over TCP"}"#,
    ))
    .await;
    assert!(sent.starts_with("HTTP/1.1 202"), "{sent}");
    let mut seen = String::new();
    let mut buf = [0u8; 4096];
    while !seen.contains("event: turn.finished") {
        let n = tokio::time::timeout(std::time::Duration::from_secs(10), stream.read(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert!(n > 0, "stream closed early: {seen}");
        seen.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    assert!(seen.starts_with("HTTP/1.1 200"));
    assert!(seen.contains("Content-Type: text/event-stream"));
    assert!(seen.contains("event: hello\ndata: "));
    assert!(
        seen.contains("id: 1\nevent: message.created"),
        "the conversation's stream starts with its first change"
    );
    assert!(seen.contains("You said: "));
    let unknown = exchange(request("GET", "/nowhere", "")).await;
    assert!(unknown.starts_with("HTTP/1.1 404"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_shells_origin_gets_its_preflight_and_cors_headers() {
    let (svc, _) = service("cors");
    let pre = raw(
        &svc,
        "OPTIONS",
        "/conversations",
        vec![
            ("Origin", "tauri://localhost".into()),
            ("Access-Control-Request-Method", "POST".into()),
        ],
    )
    .await;
    assert_eq!(pre.status, 204, "no token on a preflight");
    let has = |r: &earendel_chat::Reply, k: &str, v: &str| {
        r.headers.iter().any(|(a, b)| a == k && b.contains(v))
    };
    assert!(has(
        &pre,
        "Access-Control-Allow-Origin",
        "tauri://localhost"
    ));
    assert!(has(&pre, "Access-Control-Allow-Headers", "Authorization"));
    let evil = raw(
        &svc,
        "OPTIONS",
        "/conversations",
        vec![("Origin", "https://example.com".into())],
    )
    .await;
    assert_eq!(evil.status, 403);
    assert!(!has(&evil, "Access-Control-Allow-Origin", ""));
    let get = raw(
        &svc,
        "GET",
        "/system",
        vec![
            ("Origin", "tauri://localhost".into()),
            ("Authorization", format!("Bearer {}", svc.token())),
        ],
    )
    .await;
    assert_eq!(get.status, 200);
    assert!(has(
        &get,
        "Access-Control-Allow-Origin",
        "tauri://localhost"
    ));
    let nobody = raw(&svc, "OPTIONS", "/system", vec![]).await;
    assert_eq!(nobody.status, 403, "a preflight names its origin");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stored_page_is_served_sandboxed() {
    let (svc, _) = service("csp");
    let headers = vec![
        ("X-Name".to_string(), "page.html".to_string()),
        ("Content-Type".to_string(), "text/html".to_string()),
    ];
    let (_, a) = call_raw(
        &svc,
        "POST",
        "/attachments",
        b"<script>fetch('/x')</script>".to_vec(),
        headers,
    )
    .await;
    let r = raw(
        &svc,
        "GET",
        &format!("/attachments/{}/content", a["id"].as_str().unwrap()),
        vec![("Authorization", format!("Bearer {}", svc.token()))],
    )
    .await;
    assert!(r
        .headers
        .iter()
        .any(|(k, v)| k == "Content-Security-Policy" && v == "sandbox"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversations_own_passages_are_found_by_meaning_when_other_chats_hold_nearer_ones() {
    let config = Config {
        embedder: Some(Arc::new(Bag)),
        ..Config::default()
    };
    let (svc, _) = service_with("scoped", config);
    let mine = conversation(&svc).await;
    let headers = |c: &str, n: &str| {
        vec![
            ("X-Name".to_string(), n.to_string()),
            ("Content-Type".to_string(), "text/plain".to_string()),
            ("X-Conversation-Id".to_string(), c.to_string()),
        ]
    };
    // The same datasheet in many other chats: hundreds of passages nearer to the query.
    let sheet = "Voltage regulator datasheet maximum input voltage thermal shutdown. ".repeat(120);
    for i in 0..30 {
        let other = conversation(&svc).await;
        let (_, a) = call_raw(
            &svc,
            "POST",
            "/attachments",
            sheet.clone().into_bytes(),
            headers(&other, &format!("sheet{i}.txt")),
        )
        .await;
        documents::index(&svc, a["id"].as_str().unwrap()).unwrap();
    }
    let (_, a) = call_raw(
        &svc,
        "POST",
        "/attachments",
        b"Notes about the regulator board layout and copper pour.".to_vec(),
        headers(&mine, "notes.txt"),
    )
    .await;
    documents::index(&svc, a["id"].as_str().unwrap()).unwrap();
    let (_, found) = call(
        &svc,
        "GET",
        &format!("/documents/search?q=voltage%20maximum%20thermal&conversation={mine}"),
        Value::Null,
    )
    .await;
    let hits = found["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1, "{found}");
    assert_eq!(
        (hits[0]["attachment_id"].clone(), hits[0]["match"].as_str()),
        (a["id"].clone(), Some("vector"))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_arc_wrote_is_replaced_in_place_and_an_upload_never_is() {
    use earendel_chat::attachments;
    use earendel_chat::model::AttachmentSource;
    let (svc, _) = service("replace-written");
    let conv = conversation(&svc).await;
    let first = attachments::put(&svc, "invoice.txt", "text/plain", b"Total 240", AttachmentSource::Arc, Some(&conv), None, None, None, None).unwrap();
    let upload = attachments::put(&svc, "invoice.txt", "text/plain", b"mine", AttachmentSource::Upload, Some(&conv), None, None, None, None).unwrap();
    assert_eq!(attachments::latest_written(&svc, &conv, "invoice.txt").unwrap().as_deref(), Some(first.id.as_str()), "never the person's upload");
    assert_eq!(attachments::latest_written(&svc, &conv, "other.txt").unwrap(), None);
    let content = |id: String| {
        let svc = svc.clone();
        async move {
            let reply = svc
                .handle(Request {
                    method: "GET".into(),
                    target: format!("{}/attachments/{id}/content", api::BASE),
                    headers: vec![("Authorization".into(), format!("Bearer {}", svc.token()))],
                    body: vec![],
                })
                .await;
            let header = |name: &str| reply.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()).unwrap_or_default();
            let (cache, etag) = (header("Cache-Control"), header("ETag"));
            match reply.body {
                Body::Bytes(b) => (b, cache, etag),
                Body::Stream(_) => panic!("bytes expected"),
            }
        }
    };
    let (before, cache, etag_before) = content(first.id.clone()).await;
    assert_eq!(before, b"Total 240");
    assert!(cache.contains("no-cache"), "a file Arc may write again is revalidated: {cache}");
    let mut stream = Stream::open(&svc, &format!("/conversations/{conv}/stream?after=0")).await;
    let replaced = attachments::replace_written(&svc, &first.id, "text/plain", b"Total 292.80").unwrap();
    assert_eq!((replaced.id.as_str(), replaced.size), (first.id.as_str(), 12));
    let (after, _, etag_after) = content(first.id.clone()).await;
    assert_eq!(after, b"Total 292.80", "the same id opens the latest");
    assert_ne!(etag_before, etag_after);
    let frames = stream.until(|f| f.1 == "attachment.updated").await;
    assert_eq!(frames.last().unwrap().2["data"]["size"], 12);
    assert!(attachments::replace_written(&svc, &upload.id, "text/plain", b"x").is_err(), "a person's upload is never replaced");
    let (mine, cache, _) = content(upload.id.clone()).await;
    assert_eq!(mine, b"mine");
    assert!(cache.contains("immutable"));
    // A revalidation with the current ETag gets 304 and no bytes; with the old one, the new bytes.
    let revalidate = |etag: String| {
        let svc = svc.clone();
        let id = first.id.clone();
        async move {
            let reply = svc
                .handle(Request {
                    method: "GET".into(),
                    target: format!("{}/attachments/{id}/content", api::BASE),
                    headers: vec![("Authorization".into(), format!("Bearer {}", svc.token())), ("If-None-Match".into(), etag)],
                    body: vec![],
                })
                .await;
            let len = match reply.body {
                Body::Bytes(b) => b.len(),
                Body::Stream(_) => panic!("bytes expected"),
            };
            (reply.status, len)
        }
    };
    assert_eq!(revalidate(etag_after.clone()).await, (304, 0));
    assert_eq!(revalidate(etag_before).await, (200, 12));
}

async fn chunk(rx: &mut tokio::sync::mpsc::Receiver<Vec<u8>>, within: std::time::Duration) -> Option<String> {
    tokio::time::timeout(within, rx.recv()).await.ok().flatten().map(|c| String::from_utf8(c).unwrap())
}

/// 6a, WebKit: a page's fetch reader holds the last chunk until another write arrives (a Stop's
/// `turn.finished` reached the page 6.5 s late, with the next event; the sidebar kept spinning). So
/// soon after an event a comment follows, and an idle stream gets one every 2 s: never a 15 s hold.
/// Both streams: the app's and a conversation's.
#[tokio::test]
async fn an_event_is_followed_by_a_comment_soon_and_an_idle_stream_by_one_every_two_seconds() {
    use std::time::{Duration, Instant};
    let (svc, _) = service("keep-alive-release");
    let conv = conversation(&svc).await;
    for path in ["/stream".to_string(), format!("/conversations/{conv}/stream")] {
        let mut s = Stream::open(&svc, &path).await;
        let hello = chunk(&mut s.0, Duration::from_secs(2)).await.expect("hello");
        assert!(hello.contains("event: hello"), "{hello}");
        let at = Instant::now();
        let release = chunk(&mut s.0, Duration::from_secs(1)).await.expect("a comment soon after the event");
        assert!(release.starts_with(':'), "{path}: {release}");
        assert!(at.elapsed() < Duration::from_millis(600), "{path}: after {:?}", at.elapsed());
        let mut last = Instant::now();
        for _ in 0..2 {
            let ping = chunk(&mut s.0, Duration::from_millis(2600)).await.expect("a comment while idle");
            assert!(ping.starts_with(':'), "{path}: {ping}");
            assert!(last.elapsed() <= Duration::from_millis(2500), "{path}: {:?}", last.elapsed());
            last = Instant::now();
        }
    }
}

/// 6a: a model id the host does not know is refused where a client names one (create, PATCH, send,
/// regenerate, continue) with `400 invalid`, so the page can say the choice was not saved; `null`
/// clears the choice; a host that lends no check takes any id.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unknown_model_is_refused_where_a_client_names_one() {
    let config = Config {
        known_model: Some(Box::new(|m: &str| ["qwen3.5:9b", "qwen3.8:27b"].contains(&m))),
        ..Config::default()
    };
    let (svc, _) = service_with("known-model", config);
    let (status, body) = call(&svc, "POST", "/conversations", json!({"model": "no-such-model"})).await;
    assert_eq!((status, body["error"]["code"].clone()), (400, json!("invalid")), "{body}");
    assert!(body["error"]["message"].as_str().unwrap().contains("no-such-model"), "{body}");
    let (status, conv) = call(&svc, "POST", "/conversations", json!({"model": "qwen3.8:27b"})).await;
    assert_eq!(status, 201, "{conv}");
    let id = conv["id"].as_str().unwrap().to_string();
    let (status, body) = call(&svc, "PATCH", &format!("/conversations/{id}"), json!({"model": "cloud/anthropic/x"})).await;
    assert_eq!(status, 400, "{body}");
    let (_, saved) = call(&svc, "GET", &format!("/conversations/{id}"), Value::Null).await;
    assert_eq!(saved["conversation"]["model"], json!("qwen3.8:27b"), "nothing saved: {saved}");
    assert_eq!(call(&svc, "PATCH", &format!("/conversations/{id}"), json!({"model": "qwen3.5:9b"})).await.0, 200);
    assert_eq!(call(&svc, "PATCH", &format!("/conversations/{id}"), json!({"model": null})).await.0, 200);
    let (status, body) = call(&svc, "POST", &format!("/conversations/{id}/messages"), json!({"client_message_id": "k1", "text": "hi", "model": "nope"})).await;
    assert_eq!(status, 400, "{body}");
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{id}/messages"), json!({"client_message_id": "k2", "text": "hi"})).await;
    assert_eq!(status, 202, "{sent}");
    let answer = sent["assistant"]["id"].as_str().unwrap().to_string();
    for _ in 0..200 {
        let (_, snap) = call(&svc, "GET", &format!("/conversations/{id}"), Value::Null).await;
        if snap["messages"].as_array().unwrap().iter().any(|m| m["id"] == json!(answer) && !["running", "queued"].contains(&m["status"].as_str().unwrap())) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(call(&svc, "POST", &format!("/messages/{answer}/regenerate"), json!({"client_message_id": "k3", "model": "nope"})).await.0, 400);
    assert_eq!(call(&svc, "POST", &format!("/messages/{answer}/continue"), json!({"model": "nope"})).await.0, 400);

    let (open, _) = service("any-model");
    assert_eq!(call(&open, "POST", "/conversations", json!({"model": "anything"})).await.0, 201, "no check lent: any id");
}
