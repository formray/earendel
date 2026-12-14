//! The workspace's Files panel (contract §4.4): the conversation's project folder as a tree, a file
//! read as the editor shows it, its raw bytes with `Range`, and a save that never overwrites a
//! change on disk. Nothing leaves the project folder: no `..`, no absolute path, no link followed.

mod common;

use common::*;
use earendel_chat::{api, Body, ChatService, Request};
use serde_json::{json, Value};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};

/// A project folder with a bit of everything, and a secret beside it.
fn project(name: &str) -> (PathBuf, PathBuf) {
    let top = temp_dir(name).canonicalize().unwrap();
    let dir = top.join("project");
    std::fs::create_dir_all(dir.join("src/nested")).unwrap();
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::create_dir_all(dir.join(".earendel/journal")).unwrap();
    std::fs::write(dir.join("README.md"), "# Demo\n").unwrap();
    std::fs::write(dir.join("src/main.py"), "print('hi')\n").unwrap();
    std::fs::write(dir.join("src/file10.txt"), "ten\n").unwrap();
    std::fs::write(dir.join("src/file9.txt"), "nine\n").unwrap();
    std::fs::write(dir.join("src/nested/Città.md"), "accents\n").unwrap();
    std::fs::write(dir.join("windows.txt"), "one\r\ntwo\r\n").unwrap();
    std::fs::write(dir.join("mixed.txt"), "one\r\ntwo\n").unwrap();
    std::fs::write(dir.join("data.bin"), [0u8, 1, 2, 255]).unwrap();
    std::fs::write(dir.join("photo.png"), b"\x89PNG\r\n\x1a\nnot really a picture").unwrap();
    std::fs::write(dir.join("run.sh"), "echo hi\n").unwrap();
    std::fs::set_permissions(dir.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(dir.join(".DS_Store"), "x").unwrap();
    std::fs::write(top.join("secret.txt"), "outside\n").unwrap();
    std::fs::create_dir_all(top.join("elsewhere")).unwrap();
    std::fs::write(top.join("elsewhere/x.txt"), "outside too\n").unwrap();
    symlink(top.join("secret.txt"), dir.join("link-out.txt")).unwrap();
    symlink(top.join("elsewhere"), dir.join("dir-out")).unwrap();
    (top, dir)
}

/// A service whose conversation has a delivered job in `dir`.
async fn with_project(name: &str, dir: &Path) -> (ChatService, String) {
    let (svc, _release) = service(name);
    let conv = conversation(&svc).await;
    let sent = send(&svc, &conv, "a", &format!("[jobin {}]", dir.display())).await;
    settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    (svc, conv)
}

async fn raw(svc: &ChatService, method: &str, path: &str, body: Vec<u8>, mut headers: Vec<(String, String)>) -> earendel_chat::Reply {
    headers.push(("Authorization".into(), format!("Bearer {}", svc.token())));
    svc.handle(Request { method: method.into(), target: format!("{}{path}", api::BASE), headers, body }).await
}

fn bytes(reply: &earendel_chat::Reply) -> Vec<u8> {
    match &reply.body {
        Body::Bytes(b) => b.clone(),
        Body::Stream(_) => panic!("a stream"),
    }
}

fn header<'a>(reply: &'a earendel_chat::Reply, name: &str) -> Option<&'a str> {
    reply.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

fn code(body: &Value) -> &str {
    body["error"]["code"].as_str().unwrap_or("")
}

fn enc(path: &str) -> String {
    path.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_job_there_is_no_project_folder() {
    let (svc, _) = service("ws-none");
    let conv = conversation(&svc).await;
    let (status, info) = call(&svc, "GET", &format!("/conversations/{conv}/project"), Value::Null).await;
    assert_eq!(status, 200, "{info}");
    assert_eq!((info.get("dir"), info["exists"].as_bool()), (None, Some(false)));
    let (status, body) = call(&svc, "GET", &format!("/conversations/{conv}/project/tree"), Value::Null).await;
    assert_eq!((status, code(&body)), (404, "no_project"));
    let (status, _) = call(&svc, "GET", "/conversations/nope/project", Value::Null).await;
    assert_eq!(status, 404);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_tree_lists_one_level_folders_first_in_natural_order_without_following_links() {
    let (_top, dir) = project("ws-tree");
    let (svc, conv) = with_project("ws-tree", &dir).await;

    let (status, info) = call(&svc, "GET", &format!("/conversations/{conv}/project"), Value::Null).await;
    assert_eq!(status, 200, "{info}");
    assert_eq!((info["name"].as_str(), info["dir"].as_str(), info["exists"].as_bool(), info["busy"].as_bool()), (Some("demo"), dir.to_str(), Some(true), Some(false)));

    let (status, root) = call(&svc, "GET", &format!("/conversations/{conv}/project/tree"), Value::Null).await;
    assert_eq!(status, 200, "{root}");
    let names: Vec<&str> = root["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    // Earendel's, git's and Finder's names are not shown; folders first; links are entries, not folders.
    assert_eq!(names, ["src", "data.bin", "dir-out", "link-out.txt", "mixed.txt", "photo.png", "README.md", "run.sh", "windows.txt"]);
    let entry = |name: &str| root["entries"].as_array().unwrap().iter().find(|e| e["name"] == name).unwrap().clone();
    assert_eq!(entry("src")["kind"], "folder");
    assert_eq!(entry("dir-out")["kind"], "link");
    assert_eq!(entry("link-out.txt")["kind"], "link");
    assert_eq!((entry("README.md")["kind"].as_str(), entry("README.md")["size"].as_i64(), entry("README.md")["path"].as_str()), (Some("file"), Some(7), Some("README.md")));
    assert!(entry("README.md")["modified"].as_i64().unwrap() > 0);
    // «Open» is offered for documents that are read, never for what would run or a link.
    assert_eq!(entry("README.md")["openable"], true);
    assert_eq!(entry("photo.png")["openable"], true);
    assert_eq!(entry("run.sh")["openable"], false);
    assert_eq!(entry("link-out.txt")["openable"], false);
    assert_eq!(root["truncated"], false);

    let (status, src) = call(&svc, "GET", &format!("/conversations/{conv}/project/tree?path=src"), Value::Null).await;
    assert_eq!(status, 200, "{src}");
    let paths: Vec<&str> = src["entries"].as_array().unwrap().iter().map(|e| e["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["src/nested", "src/file9.txt", "src/file10.txt", "src/main.py"], "numbers in names sort as numbers");

    // A link to a folder is never listed through.
    let (status, body) = call(&svc, "GET", &format!("/conversations/{conv}/project/tree?path=dir-out"), Value::Null).await;
    assert_eq!((status, code(&body)), (403, "outside_project"), "{body}");
    let (status, body) = call(&svc, "GET", &format!("/conversations/{conv}/project/tree?path=README.md"), Value::Null).await;
    assert_eq!((status, code(&body)), (400, "not_a_folder"), "{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_filter_finds_paths_in_any_case_and_without_accents() {
    let (_top, dir) = project("ws-filter");
    let (svc, conv) = with_project("ws-filter", &dir).await;
    let (status, found) = call(&svc, "GET", &format!("/conversations/{conv}/project/tree?q=CITTA"), Value::Null).await;
    assert_eq!(status, 200, "{found}");
    let paths: Vec<&str> = found["entries"].as_array().unwrap().iter().map(|e| e["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["src/nested/Città.md"]);
    let (_, txt) = call(&svc, "GET", &format!("/conversations/{conv}/project/tree?q=.txt"), Value::Null).await;
    let paths: Vec<&str> = txt["entries"].as_array().unwrap().iter().map(|e| e["path"].as_str().unwrap()).collect();
    // Nothing inside a linked folder, nothing hidden.
    assert_eq!(paths, ["link-out.txt", "mixed.txt", "windows.txt", "src/file9.txt", "src/file10.txt"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_reads_as_the_editor_shows_it() {
    let (_top, dir) = project("ws-read");
    let (svc, conv) = with_project("ws-read", &dir).await;
    let file = |p: &str| format!("/conversations/{conv}/project/file?path={}", enc(p));

    let (status, readme) = call(&svc, "GET", &file("README.md"), Value::Null).await;
    assert_eq!(status, 200, "{readme}");
    assert_eq!((readme["kind"].as_str(), readme["text"].as_str(), readme["line_ends"].as_str(), readme["size"].as_i64()), (Some("text"), Some("# Demo\n"), Some("lf"), Some(7)));
    assert_eq!((readme["media_type"].as_str(), readme["writable"].as_bool()), (Some("text/markdown; charset=utf-8"), Some(true)));
    assert!(!readme["stamp"].as_str().unwrap().is_empty());

    let (_, windows) = call(&svc, "GET", &file("windows.txt"), Value::Null).await;
    assert_eq!((windows["text"].as_str(), windows["line_ends"].as_str()), (Some("one\ntwo\n"), Some("crlf")), "CRLF shows as LF");
    let (_, mixed) = call(&svc, "GET", &file("mixed.txt"), Value::Null).await;
    assert_eq!((mixed["text"].as_str(), mixed["line_ends"].as_str(), mixed["writable"].as_bool()), (Some("one\r\ntwo\n"), Some("mixed"), Some(false)));
    let (_, binary) = call(&svc, "GET", &file("data.bin"), Value::Null).await;
    assert_eq!((binary["kind"].as_str(), binary.get("text"), binary["writable"].as_bool()), (Some("binary"), None, Some(false)));
    let (_, photo) = call(&svc, "GET", &file("photo.png"), Value::Null).await;
    assert_eq!((photo["kind"].as_str(), photo["media_type"].as_str(), photo.get("text")), (Some("media"), Some("image/png"), None));
    let (_, accented) = call(&svc, "GET", &file("src/nested/Città.md"), Value::Null).await;
    assert_eq!(accented["text"], "accents\n");

    std::fs::write(dir.join("big.txt"), vec![b'a'; 10 * 1024 * 1024 + 1]).unwrap();
    let (_, big) = call(&svc, "GET", &file("big.txt"), Value::Null).await;
    assert_eq!((big["kind"].as_str(), big.get("text"), big["writable"].as_bool()), (Some("too_large"), None, Some(false)));

    let (status, body) = call(&svc, "GET", &file("missing.txt"), Value::Null).await;
    assert_eq!((status, code(&body)), (404, "not_found"));
    let (status, body) = call(&svc, "GET", &file("src"), Value::Null).await;
    assert_eq!((status, code(&body)), (400, "not_a_file"));
}

/// Every way out of the folder a path could take, for every route that takes a path.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_path_leaves_the_project_folder() {
    let (top, dir) = project("ws-escape");
    let (svc, conv) = with_project("ws-escape", &dir).await;
    let secret = top.join("secret.txt");
    let cases: Vec<(String, u16, &str)> = vec![
        ("../secret.txt".into(), 400, "invalid_path"),
        ("src/../../secret.txt".into(), 400, "invalid_path"),
        ("%2e%2e/secret.txt".into(), 400, "invalid_path"),
        (enc(secret.to_str().unwrap()), 400, "invalid_path"),
        ("/etc/hosts".into(), 400, "invalid_path"),
        ("./README.md".into(), 400, "invalid_path"),
        ("src//main.py".into(), 400, "invalid_path"),
        ("src%00/main.py".into(), 400, "invalid_path"),
        ("link-out.txt".into(), 403, "outside_project"),
        ("dir-out/x.txt".into(), 403, "outside_project"),
        (".earendel/journal".into(), 403, "restricted"),
        (".git/config".into(), 403, "restricted"),
    ];
    for (path, status, want) in &cases {
        for route in ["file", "file/content"] {
            let (got, body) = call(&svc, "GET", &format!("/conversations/{conv}/project/{route}?path={path}"), Value::Null).await;
            assert_eq!((got, code(&body)), (*status, *want), "GET {route} {path}: {body}");
        }
        let reply = raw(&svc, "PUT", &format!("/conversations/{conv}/project/file?path={path}"), serde_json::to_vec(&json!({"text": "pwned\n"})).unwrap(), vec![("If-None-Match".into(), "*".into())]).await;
        let body: Value = serde_json::from_slice(&bytes(&reply)).unwrap_or(Value::Null);
        assert_eq!((reply.status, code(&body)), (*status, *want), "PUT {path}: {body}");
    }
    for path in ["..", "dir-out", "/tmp"] {
        let (got, _) = call(&svc, "GET", &format!("/conversations/{conv}/project/tree?path={}", enc(path)), Value::Null).await;
        assert!(got == 400 || got == 403, "tree {path}: {got}");
    }
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "outside\n");
    assert_eq!(std::fs::read_to_string(top.join("elsewhere/x.txt")).unwrap(), "outside too\n");
    assert!(!top.join("elsewhere/pwned").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn raw_content_answers_ranges_sandboxed() {
    let (_top, dir) = project("ws-content");
    let (svc, conv) = with_project("ws-content", &dir).await;
    let path = format!("/conversations/{conv}/project/file/content?path=photo.png");
    let whole = raw(&svc, "GET", &path, vec![], vec![]).await;
    assert_eq!(whole.status, 200);
    assert_eq!(bytes(&whole), std::fs::read(dir.join("photo.png")).unwrap());
    assert_eq!(header(&whole, "Content-Type"), Some("image/png"));
    assert_eq!(header(&whole, "Accept-Ranges"), Some("bytes"));
    assert_eq!(header(&whole, "Content-Security-Policy"), Some("sandbox"));
    assert_eq!(header(&whole, "X-Content-Type-Options"), Some("nosniff"));
    assert!(header(&whole, "ETag").is_some());

    let part = raw(&svc, "GET", &path, vec![], vec![("Range".into(), "bytes=1-3".into())]).await;
    assert_eq!(part.status, 206);
    assert_eq!(bytes(&part), b"PNG");
    let len = std::fs::metadata(dir.join("photo.png")).unwrap().len();
    assert_eq!(header(&part, "Content-Range"), Some(format!("bytes 1-3/{len}").as_str()));
    let tail = raw(&svc, "GET", &path, vec![], vec![("Range".into(), "bytes=-4".into())]).await;
    assert_eq!((tail.status, bytes(&tail)), (206, b"ture".to_vec()));
    let outside = raw(&svc, "GET", &path, vec![], vec![("Range".into(), format!("bytes={len}-"))]).await;
    assert_eq!(outside.status, 416);
    assert_eq!(header(&outside, "Content-Range"), Some(format!("bytes */{len}").as_str()));

    // An open range over a large file is answered in pieces, not read whole.
    let big = vec![7u8; 20 * 1024 * 1024];
    std::fs::write(dir.join("movie.mp4"), &big).unwrap();
    let first = raw(&svc, "GET", &format!("/conversations/{conv}/project/file/content?path=movie.mp4"), vec![], vec![("Range".into(), "bytes=0-".into())]).await;
    assert_eq!(first.status, 206);
    let piece = bytes(&first).len();
    assert!(piece > 0 && piece < big.len(), "{piece}");
    assert_eq!(header(&first, "Content-Range"), Some(format!("bytes 0-{}/{}", piece - 1, big.len()).as_str()));
    assert_eq!(header(&first, "Content-Type"), Some("video/mp4"));
}

/// A save with one precondition header.
async fn put(svc: &ChatService, path: String, text: &str, (name, value): (&str, String)) -> (u16, Value) {
    let body = serde_json::to_vec(&json!({"text": text})).unwrap();
    let reply = raw(svc, "PUT", &path, body, vec![(name.into(), value)]).await;
    (reply.status, serde_json::from_slice(&bytes(&reply)).unwrap_or(Value::Null))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_save_needs_the_stamp_it_read_and_keeps_line_ends_and_permissions() {
    let (_top, dir) = project("ws-save");
    let (svc, conv) = with_project("ws-save", &dir).await;
    let file = |p: &str| format!("/conversations/{conv}/project/file?path={p}");
    std::fs::set_permissions(dir.join("windows.txt"), std::fs::Permissions::from_mode(0o640)).unwrap();
    let (_, read) = call(&svc, "GET", &file("windows.txt"), Value::Null).await;
    let stamp = read["stamp"].as_str().unwrap().to_string();

    // No precondition: refused, so a client cannot overwrite blindly.
    let (status, body) = call(&svc, "PUT", &file("windows.txt"), json!({"text": "x\n"})).await;
    assert_eq!((status, code(&body)), (428, "precondition_required"));

    let (status, saved) = put(&svc, file("windows.txt"), "uno\ndue\ntre\n", ("If-Match", format!("\"{stamp}\""))).await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(std::fs::read(dir.join("windows.txt")).unwrap(), b"uno\r\ndue\r\ntre\r\n", "CRLF written back");
    assert_eq!(std::fs::metadata(dir.join("windows.txt")).unwrap().permissions().mode() & 0o777, 0o640);
    let new_stamp = saved["stamp"].as_str().unwrap().to_string();
    assert_ne!(new_stamp, stamp);

    // The old stamp no longer matches: the file changed since it was read.
    let (status, body) = put(&svc, file("windows.txt"), "lost\n", ("If-Match", stamp.clone())).await;
    assert_eq!((status, code(&body)), (409, "changed_on_disk"), "{body}");
    // A change made on disk by someone else, with the same size.
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(dir.join("windows.txt"), b"UNO\r\nDUE\r\nTRE\r\n").unwrap();
    let (status, body) = put(&svc, file("windows.txt"), "mine\n", ("If-Match", new_stamp)).await;
    assert_eq!((status, code(&body)), (409, "changed_on_disk"), "{body}");
    assert_eq!(std::fs::read(dir.join("windows.txt")).unwrap(), b"UNO\r\nDUE\r\nTRE\r\n");

    let (_, mixed) = call(&svc, "GET", &file("mixed.txt"), Value::Null).await;
    let (status, body) = put(&svc, file("mixed.txt"), "x\n", ("If-Match", mixed["stamp"].as_str().unwrap().to_string())).await;
    assert_eq!((status, code(&body)), (409, "mixed_line_ends"));
    let (_, binary) = call(&svc, "GET", &file("data.bin"), Value::Null).await;
    let (status, body) = put(&svc, file("data.bin"), "x\n", ("If-Match", binary["stamp"].as_str().unwrap().to_string())).await;
    assert_eq!((status, code(&body)), (409, "not_text"));

    // A file deleted under an edit may be saved back; an existing one is never created over.
    std::fs::remove_file(dir.join("README.md")).unwrap();
    let (status, _) = put(&svc, file("README.md"), "# Back\n", ("If-None-Match", "*".into())).await;
    assert_eq!(status, 201);
    assert_eq!(std::fs::read_to_string(dir.join("README.md")).unwrap(), "# Back\n");
    let (status, body) = put(&svc, file("README.md"), "# Again\n", ("If-None-Match", "*".into())).await;
    assert_eq!((status, code(&body)), (409, "exists"));
    // Never a new folder.
    let (status, body) = put(&svc, file("new/notes.md"), "x\n", ("If-None-Match", "*".into())).await;
    assert_eq!((status, code(&body)), (404, "not_found"));
    assert!(!dir.join("new").exists());
    let names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(names.iter().all(|n| !n.starts_with(".earendel-write")), "no temporary left: {names:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_save_waits_while_arc_works_in_the_project() {
    let (_top, dir) = project("ws-busy");
    let (svc, release) = service("ws-busy");
    let conv = conversation(&svc).await;
    let sent = send(&svc, &conv, "a", &format!("[jobin {}] [hold]", dir.display())).await;
    let mut running = false;
    for _ in 0..200 {
        let (_, info) = call(&svc, "GET", &format!("/conversations/{conv}/project"), Value::Null).await;
        if info["busy"] == true {
            running = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(running, "the job never showed as running");
    let (_, read) = call(&svc, "GET", &format!("/conversations/{conv}/project/file?path=README.md"), Value::Null).await;
    assert_eq!(read["writable"], false);
    let reply = raw(&svc, "PUT", &format!("/conversations/{conv}/project/file?path=README.md"), serde_json::to_vec(&json!({"text": "x\n"})).unwrap(), vec![("If-Match".into(), read["stamp"].as_str().unwrap().into())]).await;
    let body: Value = serde_json::from_slice(&bytes(&reply)).unwrap();
    assert_eq!((reply.status, code(&body)), (423, "project_busy"));
    release.notify_one();
    settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(std::fs::read_to_string(dir.join("README.md")).unwrap(), "# Demo\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_web_view_may_save_across_origins() {
    let (svc, _) = common::service_with("ws-cors", earendel_chat::Config { origins: vec!["tauri://localhost".into()], ..earendel_chat::Config::default() });
    let reply = svc
        .handle(Request {
            method: "OPTIONS".into(),
            target: format!("{}/conversations/x/project/file?path=a", api::BASE),
            headers: vec![("Origin".into(), "tauri://localhost".into()), ("Access-Control-Request-Method".into(), "PUT".into())],
            body: vec![],
        })
        .await;
    assert_eq!(reply.status, 204);
    assert!(header(&reply, "Access-Control-Allow-Methods").unwrap().contains("PUT"));
    let allowed = header(&reply, "Access-Control-Allow-Headers").unwrap();
    assert!(allowed.contains("If-Match") && allowed.contains("If-None-Match"), "{allowed}");
    let (_, conv) = {
        let (status, c) = call(&svc, "POST", "/conversations", json!({})).await;
        (status, c["id"].as_str().unwrap().to_string())
    };
    let reply = svc
        .handle(Request {
            method: "GET".into(),
            target: format!("{}/conversations/{conv}/project", api::BASE),
            headers: vec![("Origin".into(), "tauri://localhost".into()), ("Authorization".into(), format!("Bearer {}", svc.token()))],
            body: vec![],
        })
        .await;
    assert!(header(&reply, "Access-Control-Expose-Headers").unwrap().contains("ETag"));
}
