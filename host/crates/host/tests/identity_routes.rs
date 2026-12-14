//! The chat's session is the host's identity (chat protocol §2.2): the host's own `/earendel/`
//! routes that the new chat's pages use (memory and what jobs learned, routines, artifacts, agents
//! and sessions, capabilities, commands and questions waiting, cloud, connectors, verification,
//! cloud projects) answer a request carrying the chat's cookie from the chat's own page as the local
//! person, without asking Open WebUI who it is; a web page without it, or from another origin, is
//! refused as before; Open WebUI's login keeps working for the native app.
//!
//! One process, one scratch support folder, HOME and memory folder: nothing here touches the real
//! `~/Library/Application Support/Earendel`.

use earendel_host::task_loop::testing::{host_with, ok, quiet_services, run, Call};
use earendel_host::task_loop::Host;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const PAGE: &str = "http://127.0.0.1:47321";

fn scratch() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("earendel-identity-routes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// Open WebUI knows only `Bearer alice`; every call to it is recorded.
fn open_webui(call: &Call) -> earendel_host::task_loop::Res<earendel_host::task_loop::http::Exchanged> {
    let who = call.headers.get("authorization").and_then(Value::as_str).unwrap_or("");
    match (call.path.as_str(), who) {
        ("/api/v1/auths/", "Bearer alice") => ok(200, br#"{"id": "alice", "role": "admin"}"#),
        ("/api/v1/auths/", _) => ok(401, b"{}"),
        _ => ok(200, b"[]"),
    }
}

/// One request through the host's own connection handler: (status, body).
fn send(host: &Arc<Host>, method: &str, route: &str, headers: &[(&str, String)], body: &str) -> (u16, String) {
    let (status, _, body) = send_full(host, method, route, headers, body);
    (status, body)
}

/// The same with the reply's head: (status, head, body).
fn send_full(host: &Arc<Host>, method: &str, route: &str, headers: &[(&str, String)], body: &str) -> (u16, String, String) {
    let mut head = format!("{method} {route} HTTP/1.1\r\n");
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    let reply = run(host, async {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let h = host.clone();
        tokio::task::spawn_local(async move {
            let (stream, _) = listener.accept().await.unwrap();
            earendel_host::task_loop::handle::connection(h, stream).await;
        });
        let mut client = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        client.write_all(head.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        client.read_to_end(&mut out).await.unwrap();
        String::from_utf8_lossy(&out).into_owned()
    });
    // The status line, with or without a reason phrase ("HTTP/1.1 200" is what the host writes).
    let status = reply.lines().next().and_then(|l| l.split(' ').nth(1)).and_then(|s| s.parse().ok()).unwrap_or(0);
    let (head, body) = reply.split_once("\r\n\r\n").map(|(h, b)| (h.to_string(), b.to_string())).unwrap_or_default();
    (status, head, body)
}

/// The native app's request: its own `Host`, a bearer, no browser headers.
fn native(bearer: &str) -> Vec<(&'static str, String)> {
    vec![("Host", "127.0.0.1:47321".to_string()), ("Authorization", bearer.to_string())]
}

fn upstream(calls: &Arc<Mutex<Vec<Call>>>) -> Vec<String> {
    calls.lock().unwrap().iter().map(|c| format!("{} {}", c.method, c.path)).collect()
}

#[test]
fn the_chats_session_is_the_local_person_on_the_hosts_own_routes() {
    let dir = scratch();
    let (support, home, memory) = (dir.join("support"), dir.join("home"), dir.join("memory"));
    for d in [&support, &home, &memory] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", dir.join("projects"));
    std::env::set_var("HOME", &home);
    std::env::set_var(earendel_host::personal_memory::ENV, &memory);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    // No engine (a dead port: no model is asked while another session measures) and the host's own
    // port, which the chat's allowed origins follow.
    std::env::set_var("OLLAMA_URL", "http://127.0.0.1:9");
    std::env::remove_var("EARENDEL_TEST_TASK_LOOP_PORT");
    // The person decided before: never read from a real Open WebUI database.
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    let chat = earendel_host::chat_v1::service().expect("the chat opens in the scratch support folder");
    let token = chat.token();
    assert_eq!(earendel_host::task_loop::identity::local_id(), "test-person");
    let mut services = quiet_services();
    services.sessions = Box::new(earendel_host::task_loop::adapters::NativeSessions {
        python: "/usr/bin/python3".into(),
        support_dir: dir.join("developer-support"),
        runner: dir.join("unused-migrate"),
    });
    let (host, calls) = host_with(&dir, services, Box::new(open_webui));

    let page = |cookie: bool, origin: &str| {
        let mut h = vec![("Host", "127.0.0.1:47321".to_string()), ("Origin", origin.to_string()), ("Sec-Fetch-Site", "same-origin".to_string())];
        if cookie {
            h.push(("Cookie", format!("earendel_chat={token}")));
        }
        h.push(("X-Earendel-Window", "6f1c2a7e-0b1d-4c3e-9a2f-1d2e3f4a5b6c".to_string()));
        h
    };

    // Every route the new pages read: answered, and Open WebUI never asked anything.
    for route in [
        "/earendel/status",
        "/earendel/machine",
        "/earendel/models/catalog",
        "/earendel/reasoning",
        "/earendel/models/heavy",
        "/earendel/clients",
        "/earendel/projects",
        "/earendel/running",
        "/earendel/memory",
        "/earendel/memory/learned",
        "/earendel/routines",
        "/earendel/artifacts",
        "/earendel/agents",
        "/earendel/sessions",
        "/earendel/capabilities",
        "/earendel/commands",
        "/earendel/questions",
        "/earendel/cloud",
        "/earendel/connectors",
        "/earendel/verification",
        "/earendel/cloud/projects",
    ] {
        let (status, body) = send(&host, "GET", route, &page(true, PAGE), "");
        assert!(status != 401 && status != 403 && status != 0, "{route}: {status} {body}");
    }
    // The projects' review answers for the local person (no such project: not a refusal).
    let (status, body) = send(&host, "POST", "/earendel/projects/review", &page(true, PAGE), r#"{"project_id":"nope"}"#);
    assert!(status != 401 && status != 403 && status != 0, "review: {status} {body}");
    // The chat's own conversations are the sessions the pages list, with their titles, and a
    // conversation's turn stack answers for it (and not for an unknown id).
    let made = run(&host, async {
        let reply = chat
            .handle(earendel_chat::Request {
                method: "POST".into(),
                target: format!("{}/conversations", earendel_chat::BASE),
                headers: vec![("Authorization".into(), format!("Bearer {token}")), ("Content-Type".into(), "application/json".into())],
                body: br#"{"title":"Routine check"}"#.to_vec(),
            })
            .await;
        let earendel_chat::api::Body::Bytes(body) = reply.body else { panic!("a conversation, not a stream") };
        (reply.status, serde_json::from_slice::<Value>(&body).unwrap())
    });
    assert_eq!(made.0, 201, "{}", made.1);
    let conversation = made.1["id"].as_str().unwrap().to_string();
    let (status, body) = send(&host, "GET", "/earendel/sessions", &page(true, PAGE), "");
    assert_eq!(status, 200, "{body}");
    let sessions: Value = serde_json::from_str(&body).unwrap();
    let row = sessions["sessions"].as_array().unwrap().iter().find(|r| r["chat_id"] == conversation.as_str()).cloned();
    assert_eq!(row.as_ref().map(|r| r["title"].clone()), Some(json!("Routine check")), "{body}");
    let (status, body) = send(&host, "GET", &format!("/earendel/sessions/{conversation}/stack"), &page(true, PAGE), "");
    assert_eq!(status, 200, "{body}");
    let (status, _) = send(&host, "GET", "/earendel/sessions/0123456789abcdef/stack", &page(true, PAGE), "");
    assert_eq!(status, 404, "not one of the chat's conversations");
    // An artifact's live view is started and stopped for the local person (none here: not found).
    let (status, body) = send(&host, "POST", "/earendel/artifacts/live/stop", &page(true, PAGE), "");
    assert_eq!((status, serde_json::from_str::<Value>(&body).ok()), (200, Some(json!({"stopped": true}))));
    let (status, body) = send(&host, "POST", "/earendel/artifacts/0123456789ab/live", &page(true, PAGE), "");
    assert_eq!(status, 404, "{body}");

    assert_eq!(upstream(&calls), Vec::<String>::new(), "the chat's session needs no Open WebUI at all");

    // The local person's own memory profile is the one written.
    let (status, body) = send(&host, "POST", "/earendel/memory/entries", &page(true, PAGE), r#"{"text":"I work in Turin."}"#);
    assert!(status == 200 || status == 201, "{status} {body}");
    let profile = earendel_host::personal_memory::path_for_user("test-person");
    assert!(std::fs::read_to_string(&profile).unwrap().contains("I work in Turin."), "{}", profile.display());
    // The shell's bearer is the same person.
    let (status, body) = send(&host, "GET", "/earendel/memory", &[("Authorization", format!("Bearer {token}"))], "");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("I work in Turin."), "{body}");

    // Without the session a page is refused as before; with it, another origin is refused too.
    let (status, body) = send(&host, "GET", "/earendel/memory", &page(false, PAGE), "");
    assert_eq!((status, serde_json::from_str::<Value>(&body).ok()), (403, Some(json!({"reason": "browser_origin"}))));
    let (status, _) = send(&host, "GET", "/earendel/memory", &page(true, "http://127.0.0.1:5173"), "");
    assert_eq!(status, 403, "a project's preview on another port carries the cookie: refused");
    let mut rebinding = page(true, PAGE);
    rebinding[0] = ("Host", "evil.example:47321".to_string());
    let (status, _) = send(&host, "GET", "/earendel/memory", &rebinding, "");
    assert_eq!(status, 403, "a DNS-rebinding page");

    // A project's preview on another port loading an image or navigating here sends the cookie
    // with no Origin, as a request another site started: not the person.
    let preview = vec![("Host", "127.0.0.1:47321".to_string()), ("Sec-Fetch-Site", "same-site".to_string()), ("Cookie", format!("earendel_chat={token}"))];
    for route in ["/earendel/memory", "/earendel/artifacts", "/earendel/sessions"] {
        let (status, _) = send(&host, "GET", route, &preview, "");
        assert_eq!(status, 403, "{route}: a same-site request with the cookie");
    }
    // The shell's web view (`tauri://localhost`) is another origin: its requests carry the chat's
    // bearer with `Sec-Fetch-Site: cross-site` (the cookie is not sent across origins). The bearer
    // is not ambient as a cookie is, so it is the person; the browser gets its preflight and the
    // allowed origin on every reply, or it would hide the answer from the page.
    let shell = |bearer: &str| vec![
        ("Host", "127.0.0.1:47321".to_string()),
        ("Origin", "tauri://localhost".to_string()),
        ("Sec-Fetch-Site", "cross-site".to_string()),
        ("Authorization", format!("Bearer {bearer}")),
    ];
    for route in ["/earendel/status", "/earendel/machine", "/earendel/models/catalog", "/earendel/reasoning", "/earendel/cloud",
                  "/earendel/connectors", "/earendel/capabilities", "/earendel/verification", "/earendel/memory", "/earendel/clients"] {
        let (status, head, body) = send_full(&host, "GET", route, &shell(&token), "");
        assert!(status != 401 && status != 403 && status != 0, "{route}: {status} {body}");
        assert!(head.contains("Access-Control-Allow-Origin: tauri://localhost"), "{route}: {head}");
    }
    let (status, _, body) = send_full(&host, "POST", "/earendel/memory/entries", &shell(&token), r#"{"text":"I like trains."}"#);
    assert!(status == 200 || status == 201, "{status} {body}");
    // An admin write the Settings use (no engine here: refused by the engine, not by identity).
    let (status, head, body) = send_full(&host, "POST", "/earendel/models/download/cancel", &shell(&token), r#"{"file":"x.gguf"}"#);
    assert!(status != 401 && status != 403 && status != 0, "{status} {body}");
    assert!(head.contains("Access-Control-Allow-Origin: tauri://localhost"), "{head}");
    let mut preflight = shell(&token);
    preflight.retain(|(k, _)| *k != "Authorization");
    preflight.push(("Access-Control-Request-Method", "PATCH".to_string()));
    preflight.push(("Access-Control-Request-Headers", "authorization, content-type, x-earendel-window".to_string()));
    let (status, head, _) = send_full(&host, "OPTIONS", "/earendel/capabilities/delegate", &preflight, "");
    assert_eq!(status, 204, "{head}");
    for wanted in ["Access-Control-Allow-Origin: tauri://localhost", "PATCH", "Authorization", "X-Earendel-Window"] {
        assert!(head.contains(wanted), "{wanted}: {head}");
    }
    assert!(!head.to_ascii_lowercase().contains("x-earendel-shell-confirm"), "a page never sends the shell's key: {head}");
    // Another origin gets no preflight, and the shell's origin without the bearer is no one.
    let mut elsewhere = preflight.clone();
    elsewhere[1] = ("Origin", "https://evil.example".to_string());
    let (status, head, _) = send_full(&host, "OPTIONS", "/earendel/memory", &elsewhere, "");
    assert!(status != 204 && !head.contains("Access-Control-Allow-Origin"), "{status} {head}");
    let (status, _) = send(&host, "GET", "/earendel/memory", &shell("not-the-token"), "");
    assert_eq!(status, 403, "a wrong bearer from the shell's origin");
    let mut cross_cookie = shell(&token);
    cross_cookie.retain(|(k, _)| *k != "Authorization");
    cross_cookie.push(("Cookie", format!("earendel_chat={token}")));
    let (status, _) = send(&host, "GET", "/earendel/memory", &cross_cookie, "");
    assert_eq!(status, 403, "the cookie from another site is still not the person");

    // Arc's settings for the new Settings page (B.1): read and tightened with the session, from the
    // shell's origin too; the held changes' route answers only the shell's key (none here: 404).
    let (status, head, body) = send_full(&host, "GET", "/earendel/chat/v1/arc-settings", &shell(&token), "");
    assert_eq!(status, 200, "{body}");
    assert!(head.contains("Access-Control-Allow-Origin: tauri://localhost"), "{head}");
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["terminal_level"], "open");
    let mut patching = shell(&token);
    patching.push(("Content-Type", "application/json".to_string()));
    let (status, body) = send(&host, "PATCH", "/earendel/chat/v1/arc-settings", &patching, r#"{"terminal_level":"protected","max_turns":10}"#);
    assert_eq!(status, 400, "a number out of its range is refused, never clamped (1.15.1): {body}");
    let (status, body) = send(&host, "PATCH", "/earendel/chat/v1/arc-settings", &patching, r#"{"terminal_level":"protected","max_turns":30}"#);
    assert_eq!(status, 200, "{body}");
    let saved: Value = serde_json::from_str(&body).unwrap();
    assert_eq!((saved["terminal_level"].clone(), saved["max_turns"].clone()), (json!("protected"), json!(30)));
    let (status, _) = send(&host, "GET", "/earendel/chat/v1/arc-settings", &shell("not-the-token"), "");
    assert_eq!(status, 401, "without the session");
    let (status, _) = send(&host, "GET", "/earendel/chat/v1/settings/pending/abc", &[("X-Earendel-Shell-Confirm", "00".repeat(32))], "");
    assert_eq!(status, 404, "a host the shell gave no key holds nothing");

    // The developer job's settings (B.2): what a job reads, written keeping the file's other keys.
    let (status, head, body) = send_full(&host, "GET", "/earendel/chat/v1/developer-settings", &shell(&token), "");
    assert_eq!(status, 200, "{body}");
    assert!(head.contains("Access-Control-Allow-Origin: tauri://localhost"), "{head}");
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), json!({"engine": "tools", "delegate": true}));
    let (status, body) = send(&host, "PATCH", "/earendel/chat/v1/developer-settings", &patching, r#"{"engine":"goose"}"#);
    assert_eq!(status, 400, "{body}");
    let (status, body) = send(&host, "PATCH", "/earendel/chat/v1/developer-settings", &patching, r#"{"delegate":false}"#);
    assert_eq!((status, serde_json::from_str::<Value>(&body).unwrap()), (200, json!({"engine": "tools", "delegate": false})), "{body}");
    let (status, _) = send(&host, "GET", "/earendel/chat/v1/developer-settings", &shell("not-the-token"), "");
    assert_eq!(status, 401, "without the session");

    // On a host the shell gave no key (the 0.5.x Swift app), a client the local person approved
    // waits for the app's login after a restart, as before: never served with the chat's session.
    let registry = earendel_host::external::registry();
    let (old_id, old_token) = registry.request("Old client", "mcp", 1.0).unwrap();
    assert!(registry.approve_for(&old_id, "test-person", 2.0), "approved before a restart, no login bound since");
    let client = [("Host", "127.0.0.1:47321".to_string()), ("Authorization", format!("Bearer {old_token}"))];
    let (status, body) = send(&host, "GET", "/earendel/clients/self", &client, "");
    assert_eq!((status, serde_json::from_str::<Value>(&body).unwrap()["state"].clone()), (200, json!("app_signed_out")), "{body}");
    let (status, body) = send(&host, "GET", "/earendel/artifacts", &client, "");
    assert_eq!((status, serde_json::from_str::<Value>(&body).unwrap()["reason"].clone()), (503, json!("app_signed_out")), "{body}");
    registry.revoke(&old_id, "test-person");

    // Approving an external client stays the native app's, with its Open WebUI login: the chat's
    // token is never bound as a client's login.
    let (status, _) = send(&host, "POST", "/earendel/clients/approve", &native(&format!("Bearer {token}")), r#"{"client_id":"x"}"#);
    assert_eq!(status, 403, "the chat's bearer cannot approve a client");

    // The native app's Open WebUI login still works, as its own person.
    let (status, body) = send(&host, "GET", "/earendel/memory", &native("Bearer alice"), "");
    assert_eq!(status, 200, "{body}");
    assert!(!body.contains("I work in Turin."), "alice has her own profile: {body}");
    let (status, _) = send(&host, "GET", "/earendel/memory", &native("Bearer nobody"), "");
    assert_eq!(status, 403);
}

/// The projects' routes (review, undo, redo, previews, data) take the chat's session in place of
/// both the Open WebUI login and the native key: the same user and window checks remain.
#[test]
fn the_projects_routes_take_the_chats_session_for_the_native_key() {
    use earendel_host::developer_sessions::ProjectSessions;
    let dir = std::env::temp_dir().join(format!("earendel-identity-projects-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let sessions = ProjectSessions::new(
        &dir.join("Projects"),
        &dir.join("access"),
        earendel_sandbox::HostConfig { python: "/usr/bin/python3".into(), support_dir: None },
        dir.join("unused-migrate"),
    );
    let window = json!("6f1c2a7e-0b1d-4c3e-9a2f-1d2e3f4a5b6c");
    assert!(sessions.authorize_chat(&json!("test-person"), &window).is_ok());
    assert!(sessions.authorize_chat(&json!("test-person"), &json!("not-a-window")).is_err(), "a window id is still required");
    assert!(sessions.authorize_chat(&json!(""), &window).is_err(), "and a person");
    assert!(sessions.authorize(&json!("test-person"), &window, &json!("")).is_err(), "without the chat's session the native key stays required");
    let _ = std::fs::remove_dir_all(&dir);
}
