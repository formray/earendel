//! An isolated host (`EARENDEL_SUPPORT_DIR` set, as every 0.6.0 session's debug host and the tests
//! run it) keeps the person's settings in that folder: Arc's settings saved from the Settings page
//! and the Capacità switches land there, and nothing is written into `$HOME`'s
//! `Library/Application Support/Earendel`, which on a person's Mac is their real one.
//!
//! One process, one scratch support folder and a separate scratch HOME, so a write that followed
//! `$HOME` shows as a file under the scratch home.

use earendel_host::task_loop::testing::{host_with, ok, quiet_services, run, Call};
use earendel_host::task_loop::Host;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn open_webui(_call: &Call) -> earendel_host::task_loop::Res<earendel_host::task_loop::http::Exchanged> {
    ok(200, b"[]")
}

/// One request through the host's own connection handler: (status, body).
fn send(host: &Arc<Host>, method: &str, route: &str, headers: &[(&str, String)], body: &str) -> (u16, String) {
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
    let status = reply.lines().next().and_then(|l| l.split(' ').nth(1)).and_then(|s| s.parse().ok()).unwrap_or(0);
    (status, reply.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default())
}

/// Every file under `dir`, relative to it.
fn files(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(path.strip_prefix(dir).unwrap().display().to_string());
            }
        }
    }
    out.sort();
    out
}

#[test]
fn an_isolated_hosts_settings_stay_in_its_support_folder() {
    let dir = std::env::temp_dir().join(format!("earendel-support-isolated-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home) = (dir.join("support"), dir.join("home"));
    for d in [&support, &home] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", dir.join("projects"));
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var("OLLAMA_URL", "http://127.0.0.1:9");
    std::env::remove_var("EARENDEL_TEST_TASK_LOOP_PORT");
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    // Where the settings files resolve.
    assert_eq!(earendel_host::arc_settings::path(), Some(support.join("arc-settings.json")));
    assert_eq!(earendel_host::developer_settings::current_path().ok(), Some(support.join("developer-settings.json")));
    assert_eq!(earendel_host::capabilities::this_mac().settings, support.join("developer-settings.json"));

    let chat = earendel_host::chat_v1::service().expect("the chat opens in the scratch support folder");
    let token = chat.token();
    let (host, _calls) = host_with(&dir, quiet_services(), Box::new(open_webui));
    let shell = vec![
        ("Host", "127.0.0.1:47321".to_string()),
        ("Origin", "tauri://localhost".to_string()),
        ("Sec-Fetch-Site", "cross-site".to_string()),
        ("Authorization", format!("Bearer {token}")),
        ("Content-Type", "application/json".to_string()),
    ];

    // Settings › Arc: a tightening change is saved at once.
    let (status, body) = send(&host, "PATCH", "/earendel/chat/v1/arc-settings", &shell, r#"{"personality":"concisa","terminal_level":"protected"}"#);
    assert_eq!(status, 200, "{body}");
    // Capacità: a switch turned off is written to developer-settings.json.
    let (status, body) = send(&host, "POST", "/earendel/capabilities/delegate", &shell, r#"{"on":false}"#);
    assert_eq!(status, 200, "{body}");
    // And the jobs read the same file the switch wrote.
    assert!(!earendel_host::developer_settings::delegate_at(&earendel_host::developer_settings::current_path().unwrap()));

    let arc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(support.join("arc-settings.json")).expect("arc-settings.json in the support folder")).unwrap();
    assert_eq!((arc["personality"].as_str(), arc["terminal_level"].as_str()), (Some("concisa"), Some("protected")));
    assert!(support.join("developer-settings.json").is_file(), "developer-settings.json in the support folder");

    // Every other folder of the person's data follows the support folder when no variable of its
    // own names it: memory, lessons, connectors (state, key, run ledger), the chat's sandboxes,
    // session search, Open WebUI's data, projects, runtime diagnostics, the web search key.
    for var in ["EARENDEL_PROJECTS_DIR", "EARENDEL_OPENWEBUI_DATA", "EARENDEL_NATIVE_PROJECT_ACCESS", "EARENDEL_CHAT_SANDBOX_DIR", "EARENDEL_SESSION_INDEX", "EARENDEL_WEB_KEY_FILE", "EARENDEL_WEB_SEARCH_KEY", earendel_host::personal_memory::ENV, earendel_host::lessons::ENV] {
        std::env::remove_var(var);
    }
    assert_eq!(earendel_host::personal_memory::dir(), support.join(earendel_host::personal_memory::DIR));
    assert_eq!(earendel_host::lessons::dir(), support.join(earendel_host::lessons::DIR));
    assert_eq!(earendel_host::connectors::support_dir(), support);
    assert_eq!(PathBuf::from(earendel_host::chat_commands::sandboxes_root()), support.join("ChatSandboxes"));
    assert_eq!(earendel_host::chat_server::Config::data_dir(), support.join("open-webui"));
    assert_eq!(earendel_host::developer_sessions::session_dirs(), (support.join("Projects"), support.join("native-project-access")));
    assert_eq!(earendel_host::runtime_diagnostics::default_directory(), support.join("RuntimeDiagnostics"));
    assert_eq!(earendel_host::task_loop::services::projects_dir(), support.join("Projects"));
    assert_eq!(PathBuf::from(earendel_host::mcp::projects_root()), support.join("Projects/mcp"));
    // And what is written there lands there.
    earendel_host::personal_memory::save(&earendel_host::personal_memory::path_for_user("isolated"), &Default::default()).unwrap();
    earendel_host::lessons::save(&earendel_host::lessons::path_for_user("isolated"), &earendel_host::lessons::empty()).unwrap();
    assert!(earendel_host::connectors::local_key().is_some() && support.join("connectors-key").is_file());
    assert!(earendel_host::session_search::local_key().is_some() && support.join("session-search-key").is_file());
    assert!(earendel_host::web_search::local_key().is_some() && support.join("web-search-key").is_file());

    let real: PathBuf = home.join("Library/Application Support/Earendel");
    assert_eq!(files(&real), Vec::<String>::new(), "nothing written under $HOME's support folder");
    let _ = std::fs::remove_dir_all(&dir);
}
