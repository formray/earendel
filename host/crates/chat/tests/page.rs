//! The chat's own page (contract §2.1): the built web chat served from the host's origin, the
//! one-time ticket a bearer call turns into the session cookie, the `Host` check, and the allowed
//! origins following the port the host listens on.

mod common;

use common::*;
use earendel_chat::{api, Body, Config, Reply, Request};
use std::time::Duration;

fn ui_dir(name: &str) -> std::path::PathBuf {
    let dir = temp_dir(&format!("{name}-ui"));
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html><title>Earendel</title>").unwrap();
    std::fs::write(dir.join("assets/app-3f2a.js"), "console.log(1)").unwrap();
    std::fs::write(dir.join("favicon.svg"), "<svg/>").unwrap();
    // Outside the folder: never served.
    std::fs::write(dir.parent().unwrap().join(format!("{name}-secret.txt")), "secret").unwrap();
    dir
}

async fn at(svc: &earendel_chat::ChatService, method: &str, target: &str, headers: Vec<(&str, String)>) -> Reply {
    svc.handle(Request {
        method: method.into(),
        target: target.into(),
        headers: headers.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        body: vec![],
    })
    .await
}

fn header<'a>(reply: &'a Reply, name: &str) -> Option<&'a str> {
    reply.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

fn bytes(reply: &Reply) -> String {
    match &reply.body {
        Body::Bytes(b) => String::from_utf8_lossy(b).into_owned(),
        Body::Stream(_) => panic!("a stream"),
    }
}

const LOCAL: &str = "127.0.0.1:47321";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_page_is_served_from_the_host_without_a_token_and_never_outside_its_folder() {
    let dir = ui_dir("page");
    let (svc, _) = service_with("page", Config { ui_dir: Some(dir), ..Config::default() });
    let host = || vec![("Host", LOCAL.to_string())];

    let index = at(&svc, "GET", "/earendel/chat/", host()).await;
    assert_eq!(index.status, 200);
    assert!(bytes(&index).contains("<title>Earendel</title>"));
    assert_eq!(header(&index, "Content-Type"), Some("text/html; charset=utf-8"));
    assert_eq!(header(&index, "Cache-Control"), Some("no-cache"), "a new build is seen at the next load");
    assert!(header(&index, "Set-Cookie").is_none(), "loading the page never hands out the session");
    assert_eq!(header(&index, "X-Content-Type-Options"), Some("nosniff"));
    assert!(header(&index, "Content-Security-Policy").is_some_and(|v| v.contains("frame-ancestors 'none'")), "no other page frames the chat");

    // A conversation's address is the app's own route: the same page.
    let deep = at(&svc, "GET", "/earendel/chat/c/abc123", host()).await;
    assert_eq!((deep.status, bytes(&deep)), (200, bytes(&index)));

    let script = at(&svc, "GET", "/earendel/chat/assets/app-3f2a.js", host()).await;
    assert_eq!(script.status, 200);
    assert_eq!(header(&script, "Content-Type"), Some("text/javascript; charset=utf-8"));
    assert_eq!(header(&script, "Cache-Control"), Some("public, max-age=31536000, immutable"), "built assets carry their hash");
    assert_eq!(header(&at(&svc, "GET", "/earendel/chat/favicon.svg", host()).await, "Content-Type"), Some("image/svg+xml"));

    assert_eq!(at(&svc, "GET", "/earendel/chat/assets/missing.js", host()).await.status, 404, "a missing file is not the page");
    for escape in ["/earendel/chat/../page-secret.txt", "/earendel/chat/assets/../../page-secret.txt", "/earendel/chat/%2e%2e/page-secret.txt", "/earendel/chat//etc/passwd"] {
        let r = at(&svc, "GET", escape, host()).await;
        assert!(r.status == 404 || r.status == 400, "{escape}: {}", r.status);
        assert!(!bytes(&r).contains("secret"), "{escape}");
    }

    let bare = at(&svc, "GET", "/earendel/chat", host()).await;
    assert_eq!((bare.status, header(&bare, "Location")), (308, Some("/earendel/chat/")));
    assert_eq!(at(&svc, "POST", "/earendel/chat/", host()).await.status, 405);
    assert!(api::is_chat("/earendel/chat/c/abc") && api::is_chat("/earendel/chat"), "the host hands the page to the chat");
    assert!(!api::is_chat("/earendel/chat-files"), "a neighbour route stays the host's");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_built_page_the_chat_says_so() {
    let (svc, _) = service("nopage");
    let r = at(&svc, "GET", "/earendel/chat/", vec![("Host", LOCAL.into())]).await;
    assert_eq!(r.status, 404);
    assert!(bytes(&r).contains("not_found"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bearer_call_makes_a_one_time_ticket_that_the_page_turns_into_the_session_cookie() {
    let (svc, _) = service("ticket");
    let bearer = format!("Bearer {}", svc.token());
    let open = |t: &str| format!("{}/session/open?ticket={t}", api::BASE);

    // Only the bearer mints one: not the cookie (a page in the browser), not nothing.
    assert_eq!(at(&svc, "POST", &format!("{}/session/ticket", api::BASE), vec![]).await.status, 401);
    let cookie = format!("{}={}", api::COOKIE, svc.token());
    assert_eq!(at(&svc, "POST", &format!("{}/session/ticket", api::BASE), vec![("Cookie", cookie)]).await.status, 401);

    let made = at(&svc, "POST", &format!("{}/session/ticket", api::BASE), vec![("Authorization", bearer.clone())]).await;
    assert_eq!(made.status, 200);
    let body: serde_json::Value = serde_json::from_str(&bytes(&made)).unwrap();
    let ticket = body["ticket"].as_str().unwrap().to_string();
    assert!(ticket.len() >= 32 && !ticket.contains(&svc.token()), "the ticket is not the token");
    assert_eq!(body["path"], open(&ticket));
    assert_eq!(body["expires_in_ms"], 60_000);

    // Opened by the page's own address: the cookie, then the page.
    let r = at(&svc, "GET", &open(&ticket), vec![("Host", LOCAL.into())]).await;
    assert_eq!(r.status, 303);
    assert_eq!(header(&r, "Location"), Some("/earendel/chat/"));
    let set = header(&r, "Set-Cookie").unwrap();
    assert!(set.starts_with(&format!("{}={};", api::COOKIE, svc.token())) && set.contains("HttpOnly") && set.contains("SameSite=Strict") && set.ends_with("Path=/earendel/"), "{set}");
    assert_eq!(header(&r, "Cache-Control"), Some("no-store"));
    assert_eq!(header(&r, "Referrer-Policy"), Some("no-referrer"));

    // Once only.
    assert_eq!(at(&svc, "GET", &open(&ticket), vec![("Host", LOCAL.into())]).await.status, 401);
    assert_eq!(at(&svc, "GET", &open("nope"), vec![("Host", LOCAL.into())]).await.status, 401);

    // Where to land: only a page of the chat itself.
    for (to, landing) in [("/earendel/chat/c/abc", "/earendel/chat/c/abc"), ("//evil.example/x", "/earendel/chat/"), ("https://evil.example/", "/earendel/chat/"), ("/earendel/chat-files", "/earendel/chat/"), ("/earendel/chat/../x", "/earendel/chat/")] {
        let made = at(&svc, "POST", &format!("{}/session/ticket", api::BASE), vec![("Authorization", bearer.clone())]).await;
        let t = serde_json::from_str::<serde_json::Value>(&bytes(&made)).unwrap()["ticket"].as_str().unwrap().to_string();
        let r = at(&svc, "GET", &format!("{}&to={}", open(&t), to.replace('/', "%2F").replace(':', "%3A")), vec![("Host", LOCAL.into())]).await;
        assert_eq!(header(&r, "Location"), Some(landing), "{to}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ticket_expires_and_a_page_under_another_host_name_gets_no_session() {
    let (svc, _) = service_with("ticket-host", Config { ticket_ttl: Duration::from_millis(50), ..Config::default() });
    let bearer = format!("Bearer {}", svc.token());
    let mint = || async {
        let made = at(&svc, "POST", &format!("{}/session/ticket", api::BASE), vec![("Authorization", bearer.clone())]).await;
        serde_json::from_str::<serde_json::Value>(&bytes(&made)).unwrap()["ticket"].as_str().unwrap().to_string()
    };
    let open = |t: &str| format!("{}/session/open?ticket={t}", api::BASE);

    let late = mint().await;
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(at(&svc, "GET", &open(&late), vec![("Host", LOCAL.into())]).await.status, 401, "expired");

    // DNS rebinding: a site whose name points at 127.0.0.1 is another host name.
    let t = mint().await;
    let r = at(&svc, "GET", &open(&t), vec![("Host", "evil.example:47321".into())]).await;
    assert_eq!(r.status, 403);
    assert!(header(&r, "Set-Cookie").is_none());
    // The cookie is only honoured under the chat's own host names; the bearer (curl, the shell) anywhere.
    let cookie = format!("{}={}", api::COOKIE, svc.token());
    assert_eq!(at(&svc, "GET", &format!("{}/system", api::BASE), vec![("Host", "evil.example:47321".into()), ("Cookie", cookie.clone())]).await.status, 403);
    assert_eq!(at(&svc, "GET", &format!("{}/system", api::BASE), vec![("Host", LOCAL.into()), ("Cookie", cookie.clone())]).await.status, 200);
    assert_eq!(at(&svc, "GET", &format!("{}/system", api::BASE), vec![("Host", "localhost:47321".into()), ("Cookie", cookie)]).await.status, 200);
    assert_eq!(at(&svc, "GET", &format!("{}/system", api::BASE), vec![("Host", "evil.example:47321".into()), ("Authorization", bearer.clone())]).await.status, 200);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_allowed_origins_and_host_names_follow_the_port_the_host_listens_on() {
    let config = Config::for_port(47391);
    assert_eq!(config.origins, vec!["http://127.0.0.1:47391", "http://localhost:47391", "tauri://localhost"]);
    assert_eq!(Config::default().origins, Config::for_port(47321).origins);
    let (svc, _) = service_with("port", config);
    let bearer = format!("Bearer {}", svc.token());
    let system = format!("{}/system", api::BASE);
    let with_origin = |o: &str| vec![("Authorization", bearer.clone()), ("Origin", o.to_string())];
    assert_eq!(at(&svc, "GET", &system, with_origin("http://127.0.0.1:47391")).await.status, 200, "its own page");
    assert_eq!(at(&svc, "GET", &system, with_origin("http://127.0.0.1:47321")).await.status, 403, "another host's page");
    let cookie = format!("{}={}", api::COOKIE, svc.token());
    assert_eq!(at(&svc, "GET", &system, vec![("Host", "127.0.0.1:47391".into()), ("Cookie", cookie.clone())]).await.status, 200);
    assert_eq!(at(&svc, "GET", &system, vec![("Host", "127.0.0.1:47321".into()), ("Cookie", cookie)]).await.status, 403);
}
