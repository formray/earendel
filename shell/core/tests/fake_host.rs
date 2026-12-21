//! The shell's rules against a fake host on loopback: a real socket, real HTTP, the
//! token file on disk, as the shell meets them.

use earendel_shell_core::http::Endpoint;
use earendel_shell_core::quit;
use earendel_shell_core::readiness::{probe, Readiness, Reason};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// What the fake host saw: (method, path, authorization).
type Seen = Arc<Mutex<Vec<(String, String, String)>>>;

/// A host answering every request with `answer(method, path, bearer)`.
fn fake(answer: impl Fn(&str, &str, &str) -> (u16, String) + Send + 'static) -> (Endpoint, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Seen = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut s = stream.unwrap();
            let mut buf = vec![0u8; 8192];
            let mut raw = Vec::new();
            loop {
                let n = s.read(&mut buf).unwrap();
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_string();
                if let Some(at) = text.find("\r\n\r\n") {
                    let len = text.lines().find_map(|l| l.strip_prefix("Content-Length: ")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                    if raw.len() >= at + 4 + len {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            let text = String::from_utf8_lossy(&raw).to_string();
            let mut first = text.lines().next().unwrap_or("").split_whitespace();
            let (method, path) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
            let bearer = text.lines().find_map(|l| l.strip_prefix("Authorization: Bearer ")).unwrap_or("").trim().to_string();
            log.lock().unwrap().push((method.clone(), path.clone(), bearer.clone()));
            let (status, body) = answer(&method, &path, &bearer);
            let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        }
    });
    (Endpoint { port }, seen)
}

fn support(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("earendel-shell-fake-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("chat")).unwrap();
    dir
}

#[test]
fn attachment_export_asks_for_a_destination_and_only_saves_the_chosen_bytes() {
    use earendel_shell_core::attachment::save;
    use sha2::{Digest, Sha256};
    let dir = support("export");
    let token = "bf".repeat(32);
    std::fs::write(dir.join("chat/session-token"), &token).unwrap();
    let bytes = "PK\x03\x04\0test";
    let (endpoint, seen) = fake(move |method, path, bearer| {
        assert_eq!((method, bearer), ("GET", token.as_str()));
        match path {
            "/earendel/chat/v1/attachments/zip1" => (200, serde_json::json!({
                "id": "zip1", "name": "../../ignored/Progetto 1.zip", "size": bytes.len(),
                "sha256": format!("{:x}", Sha256::digest(bytes)),
            }).to_string()),
            "/earendel/chat/v1/attachments/zip1/content?download=1" => (200, bytes.into()),
            _ => (404, "{}".into()),
        }
    });
    for bad in ["", "../secrets", "x%2fother", "x?query", "x\r\n"] {
        assert!(save(endpoint, &dir, bad, |_| panic!("invalid id")).is_err());
    }
    assert!(seen.lock().unwrap().is_empty());
    assert!(!save(endpoint, &dir, "zip1", |name| {
        assert_eq!(name, "Progetto 1.zip");
        None
    }).unwrap());
    assert_eq!(seen.lock().unwrap().len(), 1, "cancel before requesting the content");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    let dest = dir.join("My copy.zip");
    assert!(save(endpoint, &dir, "zip1", |_| Some(dest.clone())).unwrap());
    assert_eq!(std::fs::read(&dest).unwrap(), bytes.as_bytes());
    let duplicate = save(endpoint, &dir, "zip1", |_| Some(dest.clone()));
    assert_eq!(duplicate.unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(seen.lock().unwrap().iter().filter(|(_, path, _)| path.ends_with("?download=1")).count(), 1, "no second download for a known collision");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn attachment_export_rejects_stale_incomplete_or_refused_content() {
    use earendel_shell_core::attachment::save;
    use sha2::{Digest, Sha256};
    let dir = support("stale");
    std::fs::write(dir.join("chat/session-token"), "fa".repeat(32)).unwrap();
    for (status, size, body) in [(200, 3, "new"), (200, 4, "old"), (403, 3, "old")] {
        let (endpoint, _) = fake(move |_, path, _| {
            if path.ends_with("/doc") {
                (200, serde_json::json!({
                    "id": "doc", "name": "draft.txt", "size": size,
                    "sha256": format!("{:x}", Sha256::digest("old")),
                }).to_string())
            } else {
                (status, body.into())
            }
        });
        assert!(save(endpoint, &dir, "doc", |_| Some(dir.join("copy.txt"))).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

const READY: &str = r#"{"protocol":"1.0.2","host_version":"0.4.0","ready":{"host":true,"engine":true,"models":true},"reasons":[]}"#;

#[test]
fn no_token_file_yet_then_ready_once_the_host_writes_it() {
    let token = "a1".repeat(32);
    let expected = token.clone();
    let (endpoint, seen) = fake(move |_, _, bearer| if bearer == expected { (200, READY.into()) } else { (401, r#"{"error":{"code":"unauthorized"}}"#.into()) });
    let dir = support("token-late");
    assert_eq!(probe(endpoint, &dir), Readiness::NoToken);
    std::fs::write(dir.join("chat/session-token"), &token).unwrap();
    assert!(matches!(probe(endpoint, &dir), Readiness::Ready { .. }));
    // The token goes in the header only, never in the path.
    assert!(seen.lock().unwrap().iter().all(|(_, path, _)| !path.contains(&token)));
}

#[test]
fn a_rotated_token_is_read_again_at_the_next_look() {
    let new = "b2".repeat(32);
    let accepted = new.clone();
    let (endpoint, _) = fake(move |_, _, bearer| if bearer == accepted { (200, READY.into()) } else { (401, "{}".into()) });
    let dir = support("rotated");
    std::fs::write(dir.join("chat/session-token"), "c3".repeat(32)).unwrap();
    assert_eq!(probe(endpoint, &dir), Readiness::Unauthorized);
    std::fs::write(dir.join("chat/session-token"), &new).unwrap();
    assert!(matches!(probe(endpoint, &dir), Readiness::Ready { .. }));
}

#[test]
fn the_engine_reason_reaches_the_screen() {
    let (endpoint, _) = fake(|_, _, _| (200, r#"{"protocol":"1.0.2","ready":{"host":true,"engine":false,"models":false},"reasons":["engine_unreachable"]}"#.into()));
    let dir = support("engine");
    std::fs::write(dir.join("chat/session-token"), "d4".repeat(32)).unwrap();
    assert_eq!(probe(endpoint, &dir), Readiness::Waiting { reasons: vec![Reason::EngineUnreachable], engine: false, models: false });
}

#[test]
fn an_older_host_without_the_chat_protocol() {
    let (endpoint, _) = fake(|_, _, _| (404, "not found".into()));
    let dir = support("old-host");
    std::fs::write(dir.join("chat/session-token"), "e5".repeat(32)).unwrap();
    assert_eq!(probe(endpoint, &dir), Readiness::ChatUnavailable { status: 404 });
}

#[test]
fn quit_stops_each_running_conversation_through_the_contract() {
    let token = "f6".repeat(32);
    let (endpoint, seen) = fake(|method, path, _| match (method, path) {
        ("GET", "/earendel/chat/v1/jobs?running=true") => (
            200,
            r#"{"jobs":[{"id":"j1","conversation_id":"c1","project":"p","status":"running"},{"id":"j2","conversation_id":"c1","project":"p","status":"running"},{"id":"j3","conversation_id":"c2","project":"q","status":"stopping"}]}"#.into(),
        ),
        ("POST", p) if p.ends_with("/stop") => (202, r#"{"stopping":{"message_ids":[],"job_ids":[]}}"#.into()),
        _ => (404, "{}".into()),
    });
    let jobs = quit::running_jobs(endpoint, &token).unwrap();
    assert_eq!(jobs.len(), 3);
    let ids = quit::conversations(&jobs);
    let stopped = quit::stop_conversations(endpoint, &token, &ids);
    assert_eq!(stopped, vec![("c1".to_string(), 202), ("c2".to_string(), 202)]);
    let seen = seen.lock().unwrap();
    let posts: Vec<_> = seen.iter().filter(|(m, _, _)| m == "POST").map(|(_, p, b)| (p.clone(), b == &token)).collect();
    assert_eq!(
        posts,
        vec![("/earendel/chat/v1/conversations/c1/stop".to_string(), true), ("/earendel/chat/v1/conversations/c2/stop".to_string(), true)]
    );
}

#[test]
fn quit_with_the_host_already_gone_has_nothing_to_stop() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    assert_eq!(quit::running_jobs(Endpoint { port }, "x"), Ok(vec![]));
}

// The chat's page (contract 1.1.0 §2.1): the page is served without a token, the session comes from
// a one-time ticket asked with the bearer header, and the web view opens the ticket's address.

use earendel_shell_core::page::{address, Page, TICKET_PATH, UI_PATH};

const TICKET: &str = r#"{"ticket":"t1","path":"/earendel/chat/v1/session/open?ticket=t1","expires_in_ms":60000}"#;

#[test]
fn the_page_opens_through_a_one_time_ticket_asked_with_the_bearer() {
    let token = "d4".repeat(32);
    let expected = token.clone();
    let (endpoint, seen) = fake(move |method, path, bearer| match (method, path) {
        ("GET", UI_PATH) => (200, "<!doctype html>".into()),
        ("POST", TICKET_PATH) if bearer == expected => (200, TICKET.into()),
        _ => (401, "{}".into()),
    });
    let dir = support("ticket");
    std::fs::write(dir.join("chat/session-token"), &token).unwrap();
    assert_eq!(address(endpoint, &dir, None), Page::Open(format!("{}/earendel/chat/v1/session/open?ticket=t1", endpoint.origin())));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.iter().filter(|(m, p, _)| m == "POST" && p == TICKET_PATH).count(), 1);
    assert!(seen.iter().all(|(_, path, _)| !path.contains(&token)));
}

#[test]
fn a_conversation_is_opened_through_the_ticket_and_odd_paths_are_dropped() {
    let (endpoint, _) = fake(|method, path, _| match (method, path) {
        ("GET", UI_PATH) => (200, "<!doctype html>".into()),
        ("POST", TICKET_PATH) => (200, TICKET.into()),
        _ => (404, "{}".into()),
    });
    let dir = support("ticket-to");
    std::fs::write(dir.join("chat/session-token"), "e5".repeat(32)).unwrap();
    let base = format!("{}/earendel/chat/v1/session/open?ticket=t1", endpoint.origin());
    assert_eq!(address(endpoint, &dir, Some("/earendel/chat/c/abc-1")), Page::Open(format!("{base}&to=/earendel/chat/c/abc-1")));
    assert_eq!(address(endpoint, &dir, Some("https://example.com/")), Page::Open(base.clone()));
    assert_eq!(address(endpoint, &dir, Some("/earendel/chat/c/a&ticket=x")), Page::Open(base));
}

#[test]
fn an_older_host_whose_proxy_answers_the_page_but_makes_no_ticket_is_not_the_chat() {
    // Before 1.1.0 the catch-all proxy answered any path with Open WebUI's page.
    let (endpoint, _) = fake(|method, _, _| if method == "GET" { (200, "<title>Open WebUI</title>".into()) } else { (404, "{}".into()) });
    let dir = support("old-proxy");
    std::fs::write(dir.join("chat/session-token"), "f6".repeat(32)).unwrap();
    assert!(matches!(address(endpoint, &dir, None), Page::NotServed { .. }));
}

#[test]
fn a_host_without_a_built_page_asks_for_no_ticket() {
    let (endpoint, seen) = fake(|_, _, _| (404, "{}".into()));
    let dir = support("no-page");
    std::fs::write(dir.join("chat/session-token"), "a7".repeat(32)).unwrap();
    assert!(matches!(address(endpoint, &dir, None), Page::NotServed { .. }));
    assert!(seen.lock().unwrap().iter().all(|(m, _, _)| m == "GET"));
}

#[test]
fn a_ticket_answer_that_is_not_the_open_route_is_refused() {
    let (endpoint, _) = fake(|method, _, _| if method == "GET" { (200, "x".into()) } else { (200, r#"{"path":"https://elsewhere/"}"#.into()) });
    let dir = support("odd-ticket");
    std::fs::write(dir.join("chat/session-token"), "b8".repeat(32)).unwrap();
    assert!(matches!(address(endpoint, &dir, None), Page::NotServed { .. }));
}

#[test]
fn a_host_that_does_not_answer_is_down_not_a_host_without_a_page() {
    // N3.6: a reload after a restart counts a host that is not there as a failed load, while a host
    // that answers without a chat page still gets the placeholder.
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let dir = support("down");
    assert!(matches!(address(Endpoint { port }, &dir, None), Page::Down { .. }));
    let (endpoint, _) = fake(|_, _, _| (404, "{}".into()));
    assert!(matches!(address(endpoint, &dir, None), Page::NotServed { .. }));
}
