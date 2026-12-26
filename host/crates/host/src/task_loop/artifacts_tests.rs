//! The Artifacts page's data: what verified jobs left in their project folders, read from the
//! host's receipts, never from chat text, and never through a link.

use super::artifacts::*;
use super::services::{Sink, Writer};
use super::testing::{host_with, ok, quiet_services, run, scratch};
use super::view::Headers;
use serde_json::{json, Value};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};

fn account(dir: &Path) -> PathBuf {
    let account = dir.join("Projects").join(&pycompat::text::sha256_hex(b"user-1")[..24]);
    std::fs::create_dir_all(account.join(".earendel-jobs")).unwrap();
    account
}

fn receipt(account: &Path, name: &str, value: Value) {
    std::fs::write(account.join(".earendel-jobs").join(format!("{name}.json")), value.to_string()).unwrap();
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// Two delivered projects (one verified, one with reservations), one failed job, and the files
/// a person never asked for: host folders, the browser check's screenshot, build caches, links.
fn fixture(dir: &Path) -> PathBuf {
    let account = account(dir);
    receipt(&account, "a1", json!({"chat_id": "c1", "state": "verified_build", "workspace_slug": "progetto-aaa",
        "labelled_verified": true, "acceptance": {"state": "observed_pass", "reason": null, "checks": 2, "ran": 2},
        "delivered": {"files": ["main.py", "index.html", "note.md", "src/lib.rs", "build/grafico.png", "build/report.pdf",
                                "build/web-check/screenshot.png", "hosts.txt", "gone.txt"], "output": ""}}));
    receipt(&account, "b1", json!({"chat_id": "c2", "state": "verified_build", "workspace_slug": "progetto-bbb", "desktop_saved": true,
        "labelled_verified": false, "acceptance": {"state": "reserved", "reason": "no_contract", "checks": 0, "ran": 0}}));
    receipt(&account, "b1-evidence", json!({"chat_id": "c2", "state": "verified_build", "workspace_slug": "progetto-zzz"}));
    receipt(&account, "f1", json!({"chat_id": "c3", "state": "failed", "workspace_slug": "progetto-fff"}));
    let a = account.join("progetto-aaa");
    write(&a.join("main.py"), b"print('ciao')\n");
    write(&a.join("index.html"), b"<!doctype html><title>Pagina</title><h1>Ciao</h1>");
    write(&a.join("note.md"), b"# Note\n");
    write(&a.join("src/lib.rs"), b"pub fn f() {}\n");
    write(&a.join("build/grafico.png"), b"\x89PNG\r\n\x1a\nxxxx");
    write(&a.join("build/report.pdf"), b"%PDF-1.4\n");
    write(&a.join("build/web-check/screenshot.png"), b"\x89PNG\r\n\x1a\n");
    write(&a.join(".earendel/ARC.md"), b"host notes");
    write(&a.join("target/debug/x"), b"cache");
    write(&a.join("node_modules/m/index.js"), b"cache");
    symlink("/etc/hosts", a.join("hosts.txt")).unwrap();
    symlink("/etc", a.join("etc")).unwrap();
    let b = account.join("progetto-bbb");
    write(&b.join("build/app"), b"\xcf\xfa\xed\xfe binary");
    std::fs::set_permissions(b.join("build/app"), std::fs::Permissions::from_mode(0o755)).unwrap();
    write(&b.join("build/Demo.app/Contents/MacOS/Demo"), b"exe");
    write(&b.join("build/Demo.app/Contents/Info.plist"), b"<plist/>");
    write(&account.join("progetto-fff/main.py"), b"broken\n");
    write(&account.join("progetto-zzz/main.py"), b"evidence only\n");
    account
}

fn by_name<'a>(rows: &'a [Value], name: &str) -> &'a Value {
    rows.iter().find(|r| r["name"] == json!(name)).unwrap_or_else(|| panic!("{name} missing: {rows:?}"))
}

#[test]
fn verified_jobs_list_their_files_with_kind_size_session_and_the_hosts_label() {
    let dir = scratch("artifacts-list").canonicalize().unwrap();
    let account = fixture(&dir);
    let rows = list(&account);
    let names: Vec<&str> = rows.iter().filter_map(|r| r["name"].as_str()).collect();
    for hidden in ["ARC.md", "screenshot.png", "x", "index.js", "hosts.txt", "Info.plist", "Demo"] {
        assert!(!names.contains(&hidden), "{hidden} listed: {names:?}");
    }
    assert!(rows.iter().all(|r| r["project"] != json!("progetto-fff") && r["project"] != json!("progetto-zzz")), "{rows:?}");

    let kinds: Vec<(&str, &str)> = ["main.py", "index.html", "note.md", "lib.rs", "grafico.png", "report.pdf", "app", "Demo.app"]
        .iter()
        .map(|n| (*n, by_name(&rows, n)["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(kinds, [("main.py", "program"), ("index.html", "web"), ("note.md", "document"), ("lib.rs", "file"),
                       ("grafico.png", "image"), ("report.pdf", "document"), ("app", "program"), ("Demo.app", "program")]);
    let previews: Vec<Value> = ["main.py", "index.html", "grafico.png", "report.pdf", "app", "Demo.app"].iter().map(|n| by_name(&rows, n)["preview"].clone()).collect();
    assert_eq!(previews, [json!("text"), json!("html"), json!("image"), json!("pdf"), Value::Null, Value::Null]);

    let page = by_name(&rows, "index.html");
    assert_eq!(page["size"], json!(49));
    assert_eq!(page["relative"], json!("index.html"));
    assert_eq!(page["chat_id"], json!("c1"));
    assert_eq!(page["project"], json!("progetto-aaa"));
    assert_eq!(page["path"], json!(account.join("progetto-aaa/index.html").to_string_lossy()));
    assert!(page["modified"].as_f64().unwrap() > 0.0);
    assert_eq!(page["verification"]["verified"], json!(true));
    assert_eq!(page["verification"]["label"], json!("Verificato"));
    assert_eq!(by_name(&rows, "grafico.png")["relative"], json!("build/grafico.png"));
    assert_eq!(by_name(&rows, "Demo.app")["size"], json!(11), "a bundle's size is its files'");

    let app = by_name(&rows, "app");
    assert_eq!(app["verification"]["verified"], json!(false));
    assert_eq!(app["verification"]["label"], json!("Con riserve"));
    assert_eq!(app["verification"]["detail"], json!(earendel_job::developer_checker::reservation(&json!({"reason": "no_contract"}))));
    assert_eq!((app["desktop_saved"].clone(), by_name(&rows, "Demo.app")["desktop_saved"].clone()), (json!(false), json!(true)),
               "the host's Desktop copy is of the packaged bundle");
    // Stable ids, unique across projects; nothing else names a file.
    let mut ids: Vec<&str> = rows.iter().filter_map(|r| r["id"].as_str()).collect();
    assert!(ids.iter().all(|id| id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit())));
    assert_eq!(list(&account).iter().map(|r| r["id"].clone()).collect::<Vec<_>>(), rows.iter().map(|r| r["id"].clone()).collect::<Vec<_>>());
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), rows.len());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_project_folder_reached_through_a_link_lists_nothing() {
    let dir = scratch("artifacts-link").canonicalize().unwrap();
    let account = account(&dir);
    let outside = dir.join("outside");
    write(&outside.join("secret.txt"), b"not Arc's");
    symlink(&outside, account.join("progetto-lnk")).unwrap();
    receipt(&account, "l1", json!({"chat_id": "c1", "state": "verified_build", "workspace_slug": "progetto-lnk"}));
    receipt(&account, "l2", json!({"chat_id": "c1", "state": "verified_build", "workspace_slug": "../outside"}));
    assert_eq!(list(&account), Vec::<Value>::new());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn content_and_the_desktop_copy_read_the_listed_file_without_links_and_never_overwrite() {
    let dir = scratch("artifacts-copy").canonicalize().unwrap();
    let account = fixture(&dir);
    let desktop = dir.join("Desktop");
    std::fs::create_dir_all(&desktop).unwrap();
    let rows = list(&account);
    let id = |name: &str| by_name(&rows, name)["id"].as_str().unwrap().to_string();

    let (bytes, kind) = content(&account, &id("index.html")).unwrap();
    assert_eq!((bytes.as_slice(), kind), (&b"<!doctype html><title>Pagina</title><h1>Ciao</h1>"[..], "text/html; charset=utf-8"));
    assert_eq!(content(&account, &id("grafico.png")).unwrap().1, "image/png");
    assert_eq!(content(&account, &id("Demo.app")).err(), Some("not_previewable"));
    assert_eq!(content(&account, "0".repeat(32).as_str()).err(), Some("not_found"));

    // A file swapped for a link after the listing is refused, not followed.
    let note = account.join("progetto-aaa/note.md");
    let note_id = id("note.md");
    std::fs::remove_file(&note).unwrap();
    symlink("/etc/hosts", &note).unwrap();
    assert_eq!(content(&account, &note_id).err(), Some("not_found"));
    assert_eq!(copy_to_desktop(&account, &note_id, &desktop).err(), Some("not_found"));

    let first = copy_to_desktop(&account, &id("main.py"), &desktop).unwrap();
    let second = copy_to_desktop(&account, &id("main.py"), &desktop).unwrap();
    assert_eq!((first.file_name().unwrap(), second.file_name().unwrap()), ("main.py".as_ref(), "main 2.py".as_ref()));
    assert_eq!(std::fs::read(&second).unwrap(), b"print('ciao')\n");
    let bundle = copy_to_desktop(&account, &id("Demo.app"), &desktop).unwrap();
    assert_eq!(std::fs::read(bundle.join("Contents/MacOS/Demo")).unwrap(), b"exe");
    let app = copy_to_desktop(&account, &id("app"), &desktop).unwrap();
    assert_eq!(std::fs::metadata(&app).unwrap().permissions().mode() & 0o111, 0o111, "a program stays executable");

    // A bundle with a link inside is not copied at all.
    symlink("/etc", account.join("progetto-bbb/build/Demo.app/Contents/Resources")).unwrap();
    assert_eq!(copy_to_desktop(&account, &id("Demo.app"), &desktop).err(), Some("unsafe_bundle"));
    assert!(!desktop.join("Demo 2.app").exists(), "nothing half-copied stays on the Desktop");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The native app's request: a local Host, a Bearer login, no Origin, no Sec-Fetch-Site.
fn app_headers() -> Headers {
    [("host".to_string(), json!("127.0.0.1:47321")), ("authorization".to_string(), json!("Bearer t"))].into_iter().collect()
}

fn ask(host: &std::sync::Arc<super::state::Host>, projects: &Path, desktop: &Path, method: &str, route: &str) -> (i64, String, Vec<u8>) {
    let (code, kind, body, _) = ask_with(host, projects, desktop, method, route, &app_headers());
    (code, kind, body)
}

/// `(code, content type, body, head)` for a request with `headers`.
fn ask_with(host: &std::sync::Arc<super::state::Host>, projects: &Path, desktop: &Path, method: &str, route: &str, headers: &Headers) -> (i64, String, Vec<u8>, String) {
    let writer = Writer::buffer();
    run(host, handle_in(host, projects, desktop, method, route, headers, &writer)).unwrap();
    let raw = match &*writer.inner().try_lock().unwrap() {
        Sink::Buffer(bytes) => bytes.clone(),
        _ => unreachable!(),
    };
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let code = head[9..12].parse().unwrap();
    let kind = head.lines().find_map(|l| l.strip_prefix("Content-Type: ")).unwrap_or("").to_string();
    (code, kind, raw[split + 4..].to_vec(), head)
}

#[test]
fn the_routes_serve_the_signed_in_accounts_artifacts_with_chat_titles() {
    let dir = scratch("artifacts-routes").canonicalize().unwrap();
    let signed_in = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let flag = signed_in.clone();
    let (host, _calls) = host_with(&dir, quiet_services(), Box::new(move |call| match call.path.as_str() {
        "/api/v1/auths/" if flag.load(std::sync::atomic::Ordering::SeqCst) => ok(200, br#"{"id": "user-1"}"#),
        "/api/v1/auths/" => ok(401, b"{}"),
        "/api/v1/chats/?page=1&include_folders=true" => ok(200, br#"[{"id": "c1", "title": "Pagina di saluto", "updated_at": 100}]"#),
        "/api/v1/chats/pinned" => ok(200, b"[]"),
        _ => ok(404, b"{}"),
    }));
    fixture(&dir);
    let (projects, desktop) = (dir.join("Projects"), dir.join("Desktop"));
    std::fs::create_dir_all(&desktop).unwrap();
    assert!(is_route(ARTIFACTS) && is_route("/earendel/artifacts/abc/content") && !is_route("/earendel/artifactsx"));

    let (code, _, body) = ask(&host, &projects, &desktop, "GET", ARTIFACTS);
    assert_eq!(code, 200);
    let body: Value = serde_json::from_slice(&body).unwrap();
    let rows = body["artifacts"].as_array().unwrap().clone();
    let page = by_name(&rows, "index.html");
    assert_eq!(page["chat_title"], json!("Pagina di saluto"));
    assert_eq!(by_name(&rows, "app")["chat_title"], Value::Null, "a chat Open WebUI no longer shows keeps its project only");
    let id = page["id"].as_str().unwrap();

    let (code, kind, bytes) = ask(&host, &projects, &desktop, "GET", &format!("/earendel/artifacts/{id}/content"));
    assert_eq!((code, kind.as_str()), (200, "text/html; charset=utf-8"));
    assert!(bytes.starts_with(b"<!doctype html>"));
    let (code, _, body) = ask(&host, &projects, &desktop, "POST", &format!("/earendel/artifacts/{id}/desktop"));
    assert_eq!(code, 200);
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body, json!({"saved": true, "name": "index.html", "path": desktop.join("index.html").to_string_lossy()}));
    assert_eq!(ask(&host, &projects, &desktop, "GET", "/earendel/artifacts/zz/content").0, 404);
    assert_eq!(ask(&host, &projects, &desktop, "GET", &format!("/earendel/artifacts/{id}/other")).0, 404);
    // A legacy Open WebUI login cannot open any private delegation.
    assert_eq!(ask(&host, &projects, &desktop, "POST", &format!("/earendel/artifacts/{id}/delegated/{id}")).0, 403);

    signed_in.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(ask(&host, &projects, &desktop, "GET", ARTIFACTS).0, 403, "only the local account sees its artifacts");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_the_native_app_reaches_the_routes_and_content_never_runs_as_a_page() {
    // A model-written page served on the chat's origin with the chat's cookie would run its
    // scripts as the signed-in person: the routes take a Bearer login from a local program only,
    // and a content reply is a sandboxed download.
    let dir = scratch("artifacts-native").canonicalize().unwrap();
    let (host, _calls) = host_with(&dir, quiet_services(), Box::new(move |call| match call.path.as_str() {
        "/api/v1/auths/" => ok(200, br#"{"id": "user-1"}"#),
        "/api/v1/chats/?page=1&include_folders=true" | "/api/v1/chats/pinned" => ok(200, b"[]"),
        _ => ok(404, b"{}"),
    }));
    let account = fixture(&dir);
    let (projects, desktop) = (dir.join("Projects"), dir.join("Desktop"));
    std::fs::create_dir_all(&desktop).unwrap();
    let id = by_name(&list(&account), "index.html")["id"].as_str().unwrap().to_string();
    let content = format!("/earendel/artifacts/{id}/content");
    let with = |pairs: &[(&str, &str)]| -> Headers { pairs.iter().map(|(k, v)| (k.to_string(), json!(v))).collect() };
    let refused = |headers: Headers, route: &str, method: &str| {
        let (code, _, body, _) = ask_with(&host, &projects, &desktop, method, route, &headers);
        (code, serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null)["reason"].clone())
    };
    let local = ("host", "127.0.0.1:47321");
    for route in [ARTIFACTS, content.as_str()] {
        assert_eq!(refused(with(&[local, ("cookie", "token=t")]), route, "GET"), (403, json!("bearer_required")), "cookie only: {route}");
        assert_eq!(refused(with(&[local, ("authorization", "Bearer t"), ("cookie", "token=t"), ("origin", "http://127.0.0.1:47321")]), route, "GET"),
                   (403, json!("browser_origin")), "a page's request: {route}");
        assert_eq!(refused(with(&[local, ("authorization", "Bearer t"), ("sec-fetch-site", "same-origin")]), route, "GET"),
                   (403, json!("browser_origin")), "a navigation inside the chat: {route}");
        assert_eq!(refused(with(&[("host", "evil.example"), ("authorization", "Bearer t")]), route, "GET"), (403, json!("host")), "{route}");
    }
    assert_eq!(refused(with(&[local, ("cookie", "token=t")]), &format!("/earendel/artifacts/{id}/desktop"), "POST"), (403, json!("bearer_required")));
    assert!(!desktop.join("index.html").exists(), "a refused copy writes nothing");

    // The native preview: Bearer, no Origin, Sec-Fetch-Site none or absent.
    let (code, kind, bytes, head) = ask_with(&host, &projects, &desktop, "GET", &content, &with(&[local, ("authorization", "Bearer t"), ("sec-fetch-site", "none")]));
    assert_eq!((code, kind.as_str()), (200, "text/html; charset=utf-8"));
    assert!(bytes.starts_with(b"<!doctype html>"));
    for line in ["Content-Security-Policy: sandbox; default-src 'none'", "X-Content-Type-Options: nosniff", "Content-Disposition: attachment"] {
        assert!(head.lines().any(|l| l == line), "{line} missing in {head}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Job 10 of the final5 live test as it is on disk (progetto-7421799cfbee): the program, the model's
/// own fixtures in build/test_files, the checker's folders; final6 listed the fixtures as artifacts.
fn job_ten(account: &Path, delivered: Option<Value>) -> PathBuf {
    let mut value = json!({"chat_id": "c10", "state": "verified_build", "workspace_slug": "progetto-7421799cfbee",
                           "labelled_verified": false, "acceptance": {"state": "reserved", "reason": "missing_text", "checks": 1, "ran": 3}});
    if let Some(delivered) = delivered {
        value["delivered"] = delivered;
    }
    receipt(account, "j10", value);
    let p = account.join("progetto-7421799cfbee");
    write(&p.join("contatore_file.py"), b"import csv\n");
    for name in ["test_utf8_2.txt", "test_latin1.txt", "test_utf8.txt"] {
        write(&p.join("build/test_files").join(name), b"Ciao mondo\n");
    }
    std::fs::create_dir_all(p.join("build/checker-in/test_folder")).unwrap();
    write(&p.join("build/checker-run/contatore_file.py"), b"import csv\n");
    write(&p.join("build/checker-run/riepilogo.csv"), b"filename,lines,words\n");
    write(&p.join("build/checker-run/test_folder/file_utf8.txt"), b"Ciao mondo\nBenvenuto");
    write(&p.join("build/riepilogo.csv"), b"filename,lines,words\nfile_utf8.txt,2,3\n");
    p
}

fn names_of(rows: &[Value]) -> Vec<String> {
    let mut names: Vec<String> = rows.iter().filter_map(|r| r["relative"].as_str().map(str::to_string)).collect();
    names.sort();
    names
}

#[test]
fn only_what_a_job_delivered_is_an_artifact_never_its_fixtures_or_the_checkers_copies() {
    let dir = scratch("artifacts-scope").canonicalize().unwrap();
    // A receipt that records the delivery: the ZIP's files and the output the request names.
    let owner = account(&dir);
    let account = owner;
    let project = job_ten(&account, Some(json!({"files": ["contatore_file.py"], "output": "riepilogo.csv"})));
    assert_eq!(names_of(&list(&account)), ["build/riepilogo.csv", "contatore_file.py"]);
    // Where the person's own run wrote it, the declared output is found there too.
    write(&project.join("riepilogo.csv"), b"filename,lines,words\n");
    assert_eq!(names_of(&list(&account)), ["build/riepilogo.csv", "contatore_file.py", "riepilogo.csv"]);
    let _ = std::fs::remove_dir_all(&dir);

    // A receipt from before the delivery was recorded (final5, as on disk): the sources and the
    // built program only, nothing else under build/.
    let dir = scratch("artifacts-scope-old").canonicalize().unwrap();
    let old = self::account(&dir);
    job_ten(&old, None);
    assert_eq!(names_of(&list(&old)), ["contatore_file.py"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_recorded_delivery_still_never_names_a_link_or_a_host_folder() {
    let dir = scratch("artifacts-scope-safe").canonicalize().unwrap();
    let account = fixture(&dir);
    let rows: Vec<Value> = list(&account).into_iter().filter(|r| r["project"] == json!("progetto-aaa")).collect();
    // hosts.txt is a link, the screenshot is the host's browser check, gone.txt no longer exists.
    assert_eq!(names_of(&rows), ["build/grafico.png", "build/report.pdf", "index.html", "main.py", "note.md", "src/lib.rs"]);
    let _ = std::fs::remove_dir_all(&dir);
}


/// The one live preview is global: the tests that start one take turns.
static LIVE: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn live_turn() -> std::sync::MutexGuard<'static, ()> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// One GET to the live preview's server under its secret prefix, the whole answer as text;
/// `None` when nothing listens.
fn live_get(url: &str, path: &str) -> Option<String> {
    use std::io::{Read, Write};
    let rest = url.strip_prefix("http://127.0.0.1:")?;
    let (port, rest) = rest.split_once('/')?;
    let prefix = rest.split('/').next()?;
    let mut stream = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).ok()?;
    stream.write_all(format!("GET /{prefix}{path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").as_bytes()).ok()?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).ok()?;
    Some(String::from_utf8_lossy(&answer).into_owned())
}

#[test]
fn a_delegated_preview_only_serves_the_static_snapshot_at_a_private_address() {
    let _turn = live_turn();
    assert!(start_delegated_live(Default::default()).is_err());
    let url = start_delegated_live(std::collections::BTreeMap::from([
        ("app.js".into(), "42".into()),
        ("about.html".into(), "about".into()),
        ("index.html".into(), "<h1>Hi</h1>".into()),
    ])).unwrap();
    assert!(url.starts_with("http://127.0.0.1:") && url.ends_with("/index.html"), "{url}");
    assert_eq!(url.split('/').nth(3).unwrap().len(), 32);
    assert!(!live_on_its_server());
    assert!(live_get(&url, "/index.html").unwrap().ends_with("<h1>Hi</h1>"));
    assert!(live_get(&url, "/app.js").unwrap().ends_with("42"));
    for path in ["/private.txt", "/../index.html", "/.earendel/credentials"] {
        assert!(live_get(&url, path).unwrap().starts_with("HTTP/1.1 404"));
    }
    stop_live(false);
    assert!(live_get(&url, "/index.html").is_none());
}

#[test]
fn a_live_preview_serves_the_pages_project_as_the_page_asks_and_stops() {
    let _turn = live_turn();
    let dir = scratch("artifacts-live").canonicalize().unwrap();
    let account = fixture(&dir);
    let rows = list(&account);
    let page = by_name(&rows, "index.html")["id"].as_str().unwrap().to_string();
    let note = by_name(&rows, "note.md")["id"].as_str().unwrap().to_string();
    assert_eq!(start_live(&account, &note), Err("not_a_page"));
    assert_eq!(start_live(&account, "0123456789abcdef0123456789abcdef"), Err("not_found"));

    let url = start_live(&account, &page).unwrap();
    assert!(url.starts_with("http://127.0.0.1:") && url.ends_with("/index.html"), "{url}");
    let served = live_get(&url, "/index.html").unwrap();
    assert!(served.starts_with("HTTP/1.1 200") && served.contains("<h1>Ciao</h1>"), "{served}");
    for shown in ["/note.md", "/build/grafico.png", "/main.py"] {
        assert!(live_get(&url, shown).unwrap().starts_with("HTTP/1.1 200"), "{shown}");
    }
    // What the page imports from node_modules is read when asked (a three.js page with an importmap).
    let module = live_get(&url, "/node_modules/m/index.js").unwrap();
    assert!(module.starts_with("HTTP/1.1 200") && module.ends_with("cache"), "{module}");
    // A file written after the start is there too: the server reads the folder, not a copy.
    write(&account.join("progetto-aaa/later.js"), b"late");
    assert!(live_get(&url, "/later.js").unwrap().ends_with("late"));
    // APFS folds case: the host's own areas stay hidden however the page spells them (S2 review, rc.5).
    for refused in ["/hosts.txt", "/etc/hosts", "/../main.py", "/.earendel/ARC.md", "/build/web-check/screenshot.png", "/BUILD/Web-Check/screenshot.png"] {
        assert!(live_get(&url, refused).unwrap().starts_with("HTTP/1.1 404"), "{refused} must not be served");
    }
    // The next page replaces it; stopping closes the port.
    let again = start_live(&account, &page).unwrap();
    assert!(live_get(&url, "/index.html").is_none() || url == again, "the old server stopped");
    stop_live(false);
    assert!(live_get(&again, "/index.html").is_none(), "stopped");
}

#[test]
fn an_existing_html_artifact_is_self_contained_in_preview_download_and_desktop_copy() {
    let _turn = live_turn();
    let dir = scratch("three-artifact").canonicalize().unwrap();
    let account = fixture(&dir);
    let page = account.join("progetto-aaa/index.html");
    let raw = b"<!doctype html><script src='https://cdn.jsdelivr.net/npm/three@0.128.0/build/three.min.js'></script>";
    write(&page, raw);
    let desktop = dir.join("Desktop");
    std::fs::create_dir_all(&desktop).unwrap();
    let id = by_name(&list(&account), "index.html")["id"].as_str().unwrap().to_owned();
    let bytes = content(&account, &id).unwrap().0;
    assert!(bytes.len() > 600_000);
    let live = start_live(&account, &id).unwrap();
    assert!(live_get(&live, "/index.html").unwrap().ends_with(std::str::from_utf8(&bytes).unwrap()), "the live page is the packaged one");
    stop_live(false);
    let copy = copy_to_desktop(&account, &id, &desktop).unwrap();
    assert_eq!(std::fs::read(copy).unwrap(), bytes);
    assert_eq!(std::fs::read(page).unwrap(), raw);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_nested_html_artifact_resolves_the_pinned_library_relative_to_its_project_path() {
    let _turn = live_turn();
    let dir = scratch("nested-three-artifact").canonicalize().unwrap();
    let account = account(&dir);
    let relative = "pages/scene.html";
    receipt(&account, "run", json!({"chat_id": "c1", "state": "verified_build", "workspace_slug": "progetto-aaa",
                                    "delivered": {"files":[relative]}}));
    let path = account.join("progetto-aaa").join(relative);
    let raw = b"<script src='../vendor/three-r128/three.min.js'></script>";
    write(&path, raw);
    let id = artifact_id("progetto-aaa", relative);
    let (bytes, _) = content(&account, &id).unwrap();
    assert!(std::str::from_utf8(&bytes).unwrap().contains("data:text/javascript;base64,"));
    let live = start_live(&account, &id).unwrap();
    assert!(live_get(&live, &format!("/{relative}")).unwrap().ends_with(std::str::from_utf8(&bytes).unwrap()));
    stop_live(false);
    let desktop = dir.join("Desktop");
    std::fs::create_dir(&desktop).unwrap();
    assert_eq!(std::fs::read(copy_to_desktop(&account, &id, &desktop).unwrap()).unwrap(), bytes);
    assert_eq!(std::fs::read(path).unwrap(), raw);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A job of the new chat (v1), as the chat's store keeps it (`earendel_chat::model::Job`).
fn chat_job(id: &str, conversation: &str, dir: &Path, status: &str, finished_ms: i64, changes: &[(&str, &str)]) -> earendel_chat::model::Job {
    let changes: Vec<Value> = changes.iter().map(|(path, change)| json!({"path": path, "change": change, "diff_truncated": false})).collect();
    serde_json::from_value(json!({"id": id, "conversation_id": conversation, "message_id": format!("m-{id}"), "project": "hello",
        "project_dir": dir.to_string_lossy(), "status": status, "started_at": finished_ms - 1000, "finished_at": finished_ms,
        "steps": [], "changes": changes})).unwrap()
}

/// 6d's G4: in 0.6.0 every job is a v1 job, kept in the chat's store with no receipt. Its project
/// folder (inside Projects, often `Projects/chat/<name>-<id>`, outside the account folder) lists
/// what its delivered jobs wrote and the program they built; never a failed job's, a file the job
/// did not write, a folder outside Projects or one reached through a link.
#[test]
fn a_v1_jobs_written_files_are_artifacts_of_its_conversation() {
    let dir = scratch("artifacts-v1").canonicalize().unwrap();
    let account = account(&dir);
    let projects = dir.join("Projects");
    let hello = projects.join("chat/hello-abc123");
    write(&hello.join("hello.py"), b"print('hello')\n");
    write(&hello.join("notes/readme.md"), b"# Hello\n");
    write(&hello.join("extra.py"), b"x = 1\n");
    write(&hello.join("stale.txt"), b"there before, never written by a job\n");
    write(&hello.join("build/app"), b"\xcf\xfa\xed\xfe binary");
    std::fs::set_permissions(hello.join("build/app"), std::fs::Permissions::from_mode(0o755)).unwrap();
    write(&hello.join("build/scratch.txt"), b"the model's own scratch");
    write(&hello.join("build/riepilogo.csv"), b"file,lines\nhello.py,1\n");
    write(&hello.join(".earendel/ARC.md"), b"host notes");
    let failed = projects.join("chat/broken-def456");
    write(&failed.join("a.py"), b"broken\n");
    let outside = dir.join("outside");
    write(&outside.join("secret.py"), b"not Arc's\n");
    let linked = projects.join("chat/linked-0000aa");
    symlink(&outside, &linked).unwrap();
    let jobs = vec![
        chat_job("j1", "conv-1", &hello, "delivered", 2_000_000, &[("hello.py", "added"), ("notes/readme.md", "modified"), ("gone.py", "deleted")]),
        chat_job("j2", "conv-1", &hello, "delivered", 3_000_000, &[("extra.py", "added")]),
        chat_job("j3", "conv-2", &failed, "failed", 4_000_000, &[("a.py", "added")]),
        chat_job("j4", "conv-3", &outside, "delivered", 5_000_000, &[("secret.py", "added")]),
        chat_job("j5", "conv-4", &linked, "delivered", 6_000_000, &[("secret.py", "added")]),
    ];
    // j1 delivered a ZIP holding build/riepilogo.csv, which the chat's record of changes never sees
    // (it skips build/); the ZIP's names are what the job delivered, as a receipt's `delivered`.
    let chat = chat_deliveries(&jobs, &projects, |job| match job.id.as_str() {
        "j1" => (vec!["hello.py".into(), "build/riepilogo.csv".into()], String::new()),
        _ => (Vec::new(), String::new()),
    });
    let scope = Scope { account: &account, chat: &chat };
    let rows = list(scope);
    assert_eq!(names_of(&rows), ["build/app", "build/riepilogo.csv", "extra.py", "hello.py", "notes/readme.md"]);
    let page = by_name(&rows, "hello.py");
    assert_eq!((page["chat_id"].clone(), page["project"].clone()), (json!("conv-1"), json!("hello")));
    assert_eq!(page["project_path"], json!(hello.to_string_lossy()));
    assert_eq!(page["path"], json!(hello.join("hello.py").to_string_lossy()));
    assert_eq!(page["delivered_at"], json!(3000.0), "the project's newest delivery");
    assert_eq!(page["verification"]["verified"], json!(false), "the host never labels a v1 delivery verified");
    assert_eq!(by_name(&rows, "app")["kind"], json!("program"));

    let id = page["id"].as_str().unwrap().to_string();
    assert_eq!(content(scope, &id).unwrap().0, b"print('hello')\n");
    let desktop = dir.join("Desktop");
    std::fs::create_dir_all(&desktop).unwrap();
    assert_eq!(std::fs::read(copy_to_desktop(scope, &id, &desktop).unwrap()).unwrap(), b"print('hello')\n");
    assert_eq!(list(&account), Vec::<Value>::new(), "without the chat's jobs the account lists only its receipts");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A 0.5 project (its receipt) that a v1 job continued (a conversation naming its folder): the
/// newer delivery names the chat, and the files of both are listed under the receipt's ids.
#[test]
fn a_v1_job_continuing_a_receipts_project_adds_its_files_and_names_its_chat() {
    let dir = scratch("artifacts-v1-continued").canonicalize().unwrap();
    let account = account(&dir);
    let project = account.join("progetto-old");
    receipt(&account, "o1", json!({"chat_id": "owui-chat", "state": "verified_build", "workspace_slug": "progetto-old",
        "acceptance": {"state": "facts"}, "delivered": {"files": ["main.py"], "output": ""}}));
    write(&project.join("main.py"), b"print('0.5')\n");
    write(&project.join("added.py"), b"print('0.6')\n");
    let later = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64) + 60_000;
    let jobs = vec![chat_job("j9", "conv-9", &project, "delivered", later, &[("added.py", "added")])];
    let chat = chat_deliveries(&jobs, &dir.join("Projects"), |_| (Vec::new(), String::new()));
    let rows = list(Scope { account: &account, chat: &chat });
    assert_eq!(names_of(&rows), ["added.py", "main.py"]);
    assert!(rows.iter().all(|r| r["chat_id"] == json!("conv-9") && r["project"] == json!("progetto-old")), "{rows:?}");
    assert_eq!(by_name(&rows, "main.py")["id"], json!(artifact_id("progetto-old", "main.py")), "the receipt's ids stay");
    let _ = std::fs::remove_dir_all(&dir);
}

/// rc.5 walk (2026-12-06): a Node server's page in public/ is the delivery's page (runner `open_url`): its id is
/// in the list as a web page, and the live preview serves it, the server's sources not being needed.
#[test]
fn a_page_in_public_beside_its_node_server_opens_in_the_live_preview() {
    let _turn = live_turn();
    let dir = scratch("artifacts-v1-public-page").canonicalize().unwrap();
    let account = account(&dir);
    let projects = dir.join("Projects");
    let fresh = projects.join("chat/contatore-abc123");
    write(&fresh.join("main.js"), b"require('node:http')\n");
    write(&fresh.join("public/index.html"), b"<!doctype html><title>Contatore</title><button>+1</button>");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let jobs = vec![chat_job("j1", "conv-1", &fresh, "delivered", now, &[("main.js", "added"), ("public/index.html", "added")])];
    let chat = chat_deliveries(&jobs, &projects, |_| (Vec::new(), String::new()));
    let scope = || Scope { account: &account, chat: &chat };
    let id = chat_artifact_id(&fresh, "public/index.html");
    assert_eq!(by_name(&list(scope()), "index.html")["id"].as_str(), Some(id.as_str()));
    let url = start_live(scope(), &id).unwrap();
    assert!(url.ends_with("/public/index.html"), "{url}");
    let page = live_get(&url, "/public/index.html").unwrap();
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("<title>Contatore</title>"), "{page}");
    stop_live(false);
    let _ = std::fs::remove_dir_all(&dir);
}

/// One GET to an address on this Mac, the whole answer as text; `None` when nothing answers.
fn plain_get(url: &str, path: &str) -> Option<String> {
    use std::io::{Read, Write};
    let rest = url.strip_prefix("http://")?;
    let host = rest.split('/').next()?;
    let mut stream = std::net::TcpStream::connect_timeout(&host.parse().ok()?, std::time::Duration::from_secs(2)).ok()?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok()?;
    stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes()).ok()?;
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    (!answer.is_empty()).then(|| String::from_utf8_lossy(&answer).into_owned())
}

/// A delivered project of `files` in a new chat project, as the list and the live preview see it.
fn delivered_project(dir: &Path, name: &str, files: &[(&str, &str)]) -> (PathBuf, Vec<Delivery>, PathBuf) {
    let account = account(dir);
    let projects = dir.join("Projects");
    let root = projects.join("chat").join(name);
    for (path, text) in files {
        write(&root.join(path), text.as_bytes());
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let changes: Vec<(&str, &str)> = files.iter().map(|(path, _)| (*path, "added")).collect();
    let jobs = vec![chat_job("j1", "conv-1", &root, "delivered", now, &changes)];
    (account, chat_deliveries(&jobs, &projects, |_| (Vec::new(), String::new())), root)
}

const COUNTER_SERVER: &str = r#"const http = require('node:http');
const fs = require('node:fs');
const path = require('node:path');
let count = 0;
http.createServer((req, res) => {
  if (req.url === '/api/count') {
    count += 1;
    res.writeHead(200, { 'Content-Type': 'application/json' });
    return res.end(JSON.stringify({ count }));
  }
  res.writeHead(200, { 'Content-Type': 'text/html' });
  res.end(fs.readFileSync(path.join(__dirname, 'public', 'index.html')));
}).listen(Number(process.env.PORT || 8080), process.env.HOST || '127.0.0.1');
"#;
const COUNTER_PAGE: &str = "<!doctype html><title>Contatore</title><button id=b>0</button>\n<script>\nb.onclick = () => fetch('/api/count').then(r => r.json()).then(d => b.textContent = d.count);\n</script>\n";

/// Coordinator, rc.5 (Giuseppe's rc.4 game ran its own server on 8123; «Apri» showed nothing): a delivered
/// page that calls its own server's API opens on that server, started for it on a free 127.0.0.1 port
/// with PORT and HOST, one at a time; the stop route (the panel's ✕) ends it.
#[test]
fn a_page_that_calls_its_own_server_opens_on_that_server_started_for_it() {
    let _turn = live_turn();
    let dir = scratch("artifacts-project-server").canonicalize().unwrap();
    let (account, chat, root) = delivered_project(&dir, "contatore-abc123", &[
        ("package.json", r#"{"name": "contatore", "private": true, "scripts": {"start": "node main.js"}}"#),
        ("main.js", COUNTER_SERVER),
        ("public/index.html", COUNTER_PAGE),
    ]);
    let scope = || Scope { account: &account, chat: &chat };
    let url = start_live(scope(), &chat_artifact_id(&root, "public/index.html")).unwrap();
    let port: u16 = url.strip_prefix("http://127.0.0.1:").and_then(|r| r.strip_suffix('/')).and_then(|p| p.parse().ok()).expect(&url);
    assert_ne!(port, 8080, "{url}");
    let api = plain_get(&url, "/api/count").expect("the project's server answers");
    assert!(api.starts_with("HTTP/1.1 200") && api.contains(r#"{"count":1}"#), "{api}");
    assert!(plain_get(&url, "/").is_some_and(|page| page.contains("fetch('/api/count')")));
    stop_live(false);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(plain_get(&url, "/").is_none(), "the stop route ends the project's server");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Rc.5 walk (coordinator, 2026-12-06): a project whose server keeps its page in its own source (main.js,
/// no .html) opens live: the route starts the project's server and opens /.
#[test]
fn a_page_held_in_the_servers_own_source_opens_on_that_server() {
    let _turn = live_turn();
    let dir = scratch("artifacts-project-server-inline").canonicalize().unwrap();
    let (account, chat, root) = delivered_project(&dir, "contatore-inline-abc123", &[
        ("package.json", r#"{"name": "contatore", "private": true, "scripts": {"start": "node main.js", "test": "node --test"}}"#),
        ("main.js", super::project_server::tests::INLINE_NODE),
    ]);
    let url = start_live(Scope { account: &account, chat: &chat }, &chat_artifact_id(&root, "main.js")).unwrap();
    assert!(url.starts_with("http://127.0.0.1:") && url.ends_with('/') && url.matches('/').count() == 3, "the server's own /: {url}");
    assert!(live_on_its_server(), "{url}");
    let page = plain_get(&url, "/").expect("the project's server answers");
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("<!DOCTYPE html>") && page.contains("bottone"), "{page}");
    stop_live(false);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(plain_get(&url, "/").is_none(), "the stop ends the project's server");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Coordinator, rc.5: at the Protected and Ask levels the live route never starts a project's own server
/// outside the fence: a page held in its server's source does not open (its delivery has no open link).
#[test]
fn a_page_held_in_a_servers_source_starts_nothing_at_a_fenced_level() {
    let _turn = live_turn();
    let dir = scratch("artifacts-project-server-fenced").canonicalize().unwrap();
    let (account, chat, root) = delivered_project(&dir, "contatore-fenced-abc123", &[
        ("package.json", r#"{"name": "contatore", "private": true, "scripts": {"start": "node main.js"}}"#),
        ("main.js", super::project_server::tests::INLINE_NODE),
    ]);
    for level in ["protected", "ask"] {
        let started = start_live_at(Scope { account: &account, chat: &chat }, &chat_artifact_id(&root, "main.js"), level == "open");
        assert_eq!(started, Err("server_failed"), "{level}");
        assert!(!live_on_its_server(), "{level}: no project's server runs");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Coordinator, rc.5: a project's server that ignores PORT and listens where it likes still opens, on the
/// port its process group listens on, found while the host waits for it.
#[test]
fn a_server_that_ignores_port_opens_on_the_port_it_listens_on() {
    let _turn = live_turn();
    let dir = scratch("artifacts-project-server-own-port").canonicalize().unwrap();
    let own_port = COUNTER_SERVER.replace("process.env.PORT || 8080", "0");
    assert_ne!(own_port, COUNTER_SERVER);
    let (account, chat, root) = delivered_project(&dir, "porta-abc123", &[("server.js", own_port.as_str()), ("public/index.html", COUNTER_PAGE)]);
    let url = start_live(Scope { account: &account, chat: &chat }, &chat_artifact_id(&root, "public/index.html")).unwrap();
    assert!(live_on_its_server(), "{url}");
    let api = plain_get(&url, "/api/count").expect("the project's server answers on its own port");
    assert!(api.starts_with("HTTP/1.1 200") && api.contains(r#"{"count":1}"#), "{api}");
    stop_live(false);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(plain_get(&url, "/").is_none(), "the stop ends the project's server");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Coordinator, rc.5: a host killed with SIGKILL cannot stop the project's server it started; the next
/// host stops that process group, recorded with its start time, and only when the start time matches.
#[test]
fn the_next_host_stops_a_project_server_a_killed_host_left_and_only_that() {
    let _turn = live_turn();
    let dir = scratch("artifacts-project-server-leftover").canonicalize().unwrap();
    let (_, _, root) = delivered_project(&dir, "avanzo-abc123", &[("main.js", COUNTER_SERVER), ("public/index.html", COUNTER_PAGE)]);
    let record = dir.join("live-server.json");
    let (server, url) = super::project_server::start_recorded(&root, "public/index.html", Some(&record)).expect("the server starts");
    assert!(record.is_file(), "the server's group is recorded");
    // The host dies without stopping it.
    std::mem::forget(server);
    assert!(plain_get(&url, "/api/count").is_some());
    super::project_server::stop_leftover(&record);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(plain_get(&url, "/").is_none(), "the leftover server was stopped");
    assert!(!record.exists(), "the record is removed");

    // A group whose start time does not match (its id reused by another program) is never touched.
    let mut other = earendel_child::command("/bin/sleep");
    other.arg("30");
    std::os::unix::process::CommandExt::process_group(&mut other, 0);
    let mut other = other.spawn().unwrap();
    std::fs::write(&record, format!(r#"{{"pgid": {}, "started_us": 1}}"#, other.id())).unwrap();
    super::project_server::stop_leftover(&record);
    assert!(matches!(other.try_wait(), Ok(None)), "a group that only shares the id keeps running");
    assert!(!record.exists(), "the record is removed");
    let _ = other.kill();
    let _ = other.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A page that calls no server keeps the static preview, its own server beside it or not; a server that
/// never answers on PORT gives way to the static preview within a few seconds.
#[test]
fn a_static_page_or_a_server_that_never_answers_keeps_the_static_preview() {
    let _turn = live_turn();
    let dir = scratch("artifacts-project-server-static").canonicalize().unwrap();
    let static_page = "<!doctype html><title>Contatore</title><button onclick=\"this.textContent++\">0</button>";
    // Listens, not on PORT, and never answers HTTP: «Apri» cannot show it.
    let deaf = "require('node:net').createServer().listen(0, '127.0.0.1');\n";
    for (name, server, page) in [("statica-abc123", COUNTER_SERVER, static_page), ("sorda-abc123", deaf, COUNTER_PAGE)] {
        let (account, chat, root) = delivered_project(&dir.join(name), name, &[("main.js", server), ("public/index.html", page)]);
        let started = std::time::Instant::now();
        let url = start_live(Scope { account: &account, chat: &chat }, &chat_artifact_id(&root, "public/index.html")).unwrap();
        let secret = url.strip_prefix("http://127.0.0.1:").and_then(|r| r.split('/').nth(1)).unwrap_or("");
        assert!(secret.len() == 32 && url.ends_with("/public/index.html"), "{name}: {url}");
        let waited = started.elapsed();
        assert!(waited < std::time::Duration::from_secs(10), "{name}: {waited:?}");
        if name.starts_with("sorda") {
            assert!(waited >= super::project_server::READY, "the deaf server was started and waited for: {waited:?}");
        }
        assert!(live_get(&url, "/public/index.html").is_some_and(|p| p.starts_with("HTTP/1.1 200")), "{name}");
        stop_live(false);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 6a's N7.5: a v1 page job's «Open» names the id the list gives its page, in a new project and in a
/// receipt's project the job continued (the receipt's ids stay).
#[test]
fn a_chat_jobs_page_id_is_the_one_the_list_gives() {
    let _turn = live_turn();
    let dir = scratch("artifacts-v1-page-id").canonicalize().unwrap();
    let account = account(&dir);
    let projects = dir.join("Projects");
    let fresh = projects.join("chat/memory-abc123");
    write(&fresh.join("index.html"), b"<!doctype html><title>x</title>");
    let old = account.join("progetto-old");
    receipt(&account, "o1", json!({"chat_id": "owui", "state": "verified_build", "workspace_slug": "progetto-old",
        "acceptance": {"state": "facts"}, "delivered": {"files": ["main.py"], "output": ""}}));
    write(&old.join("main.py"), b"print(1)\n");
    write(&old.join("page.html"), b"<!doctype html><title>y</title>");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let jobs = vec![
        chat_job("j1", "conv-1", &fresh, "delivered", now, &[("index.html", "added")]),
        chat_job("j2", "conv-2", &old, "delivered", now + 1000, &[("page.html", "added")]),
    ];
    let chat = chat_deliveries(&jobs, &projects, |_| (Vec::new(), String::new()));
    let rows = list(Scope { account: &account, chat: &chat });
    assert_eq!(chat_artifact_id(&fresh, "index.html"), by_name(&rows, "index.html")["id"].as_str().unwrap());
    assert_eq!(chat_artifact_id(&old, "page.html"), by_name(&rows, "page.html")["id"].as_str().unwrap());
    assert_eq!(chat_artifact_id(&old, "page.html"), artifact_id("progetto-old", "page.html"));
    assert!(start_live(Scope { account: &account, chat: &chat }, &chat_artifact_id(&fresh, "index.html")).is_ok());
    stop_live(false);
    let _ = std::fs::remove_dir_all(&dir);
}
