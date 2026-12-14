//! Git lanes through the chat's routes (contract §4.9) with a real job in a lane: a job-made
//! project gets a lane (`POST /git/worktree`, the repository made first as Hermes does), a job of the
//! chat works in the lane, its review and undo work there, and the main checkout's own job and undo
//! never touch the lane or `.git`. Its own process: the controller is made once per process.

use earendel_chat::model::Job;
use earendel_chat::{Body, Request};
use earendel_job::job_runner::{run, Out, Outcome, Spec};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;

/// An engine that answers each `/api/chat` with the next scripted message (then «done»).
fn scripted_engine(replies: Vec<Value>) -> u16 {
    use std::io::{BufRead, BufReader, Read};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut replies = replies.into_iter();
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut len) = (String::new(), 0);
            let _ = reader.read_line(&mut first);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; len];
            let _ = reader.read_exact(&mut body);
            let whole = if first.starts_with("POST /api/chat") {
                let message = replies.next().unwrap_or(json!({"role": "assistant", "content": "done"}));
                let streamed = serde_json::from_slice::<Value>(&body).map(|r| r["stream"] != false).unwrap_or(true);
                if streamed {
                    format!("{}\n{}\n", json!({"message": message, "done": false}), json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5}))
                } else {
                    json!({"message": message, "done": true}).to_string()
                }
            } else {
                "{}".to_string()
            };
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{whole}", whole.len());
        }
    });
    port
}

fn call(name: &str, arguments: Value) -> Value {
    json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": name, "arguments": arguments}}]})
}

/// One job of the chat, run by the job runner in `root` with the scripted tool calls.
fn job(root: &Path, conversation: &str, message: &str, id: &str, calls: Vec<Value>) -> Job {
    let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"].into_iter().find(|p| Path::new(p).exists()).unwrap();
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts");
    let port = scripted_engine(calls);
    let mut spec = Spec::from_json(&json!({"request": format!("job {id}"), "task": {"language": "javascript"},
        "model": "fixture", "project": root.to_string_lossy(), "python": python, "scripts_dir": scripts.to_string_lossy(),
        "ollama_url": format!("http://127.0.0.1:{port}"), "review_model": "fixture", "brief": false, "shell": true, "max_turns": 6}))
    .unwrap();
    spec.chat = Some(earendel_host::chat_v1::gate::key(conversation, message, id));
    let outcome = earendel_job::bridge::block_on(run(&spec, &Out::to(Box::new(std::io::sink()))));
    assert!(!matches!(outcome, Outcome::Harness(_) | Outcome::Exception { .. }), "{}", outcome.to_line());
    serde_json::from_value(json!({
        "id": id, "conversation_id": conversation, "message_id": message, "project": "demo",
        "project_dir": root.to_string_lossy(), "status": "delivered", "started_at": 1, "steps": [], "changes": []
    }))
    .unwrap()
}

fn send(chat: &earendel_chat::ChatService, method: &str, route: &str, body: Value) -> (u16, Value) {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let reply = rt.block_on(chat.handle(Request {
        method: method.into(),
        target: format!("{}{route}", earendel_chat::BASE),
        headers: vec![("Authorization".into(), format!("Bearer {}", chat.token()))],
        body: if body.is_null() { Vec::new() } else { body.to_string().into_bytes() },
    }));
    match reply.body {
        Body::Bytes(b) => (reply.status, serde_json::from_slice(&b).unwrap_or(Value::Null)),
        Body::Stream(_) => panic!("a stream"),
    }
}


fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("/Library/Developer/CommandLineTools/usr/bin/git").args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn a_lane_gets_its_own_branch_folder_job_and_undo() {
    if earendel_host::git::binary().is_none() {
        eprintln!("no git on this Mac: skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("earendel-chat-git-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, projects) = (dir.join("support"), dir.join("projects"));
    let root = projects.join("chat/demo");
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("EARENDEL_NATIVE_PROJECT_ACCESS", support.join("native-project-access"));
    std::env::set_var("EARENDEL_SCRIPTS_DIR", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts"));
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var("OLLAMA_URL", "http://127.0.0.1:9");
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    // Arc made the project in a first job (no repository yet, as today).
    let first = job(&root, "conv-1", "msg-a", "job-a", vec![
        call("write_file", json!({"path": "app.js", "content": "export const n = 1;\n"})),
        call("finish", json!({"summary": "Made it."})),
    ]);
    let chat = earendel_host::chat_v1::service().expect("the chat opens in the scratch support folder");
    chat.store().write(|tx| earendel_chat::store::save_job(&tx.tx, &first)).unwrap();

    let (status, st) = send(chat, "GET", "/git/status?project=chat/demo", Value::Null);
    assert_eq!(status, 200, "{st}");
    assert_eq!(st["repo"], false, "no repository before a lane: {st}");

    // The first lane makes the repository; its first commit holds Arc's work (Giuseppe 2026-12-10).
    let (status, lane) = send(chat, "POST", "/git/worktree", json!({"project": "chat/demo", "branch": "try-blue"}));
    assert_eq!(status, 200, "{lane}");
    assert_eq!(lane["project"], "chat/demo/.worktrees/try-blue");
    assert_eq!(lane["branch"], "try-blue");
    let lane_dir = root.join(".worktrees/try-blue");
    assert!(lane_dir.join(".git").is_file());
    assert_eq!(std::fs::read_to_string(lane_dir.join("app.js")).unwrap(), "export const n = 1;\n");
    let (status, st) = send(chat, "GET", "/git/status?project=chat/demo", Value::Null);
    assert_eq!(status, 200);
    assert_eq!((st["repo"].as_bool(), st["lane"].as_bool()), (Some(true), Some(false)), "{st}");
    assert_eq!(st["changed"], 0, "everything is in the first commit, never .earendel or .worktrees: {st}");
    std::fs::write(root.join("README.md"), "# demo\n").unwrap();
    let (_, done) = send(chat, "POST", "/git/commit", json!({"project": "chat/demo", "message": "A readme"}));
    assert!(done["commit"].is_string(), "{done}");
    let (status, lane) = send(chat, "POST", "/git/worktree", json!({"project": "chat/demo", "branch": "try-red", "base": "HEAD"}));
    assert_eq!(status, 200, "{lane}");
    let lane_dir = root.join(".worktrees/try-red");
    assert_eq!(std::fs::read_to_string(lane_dir.join("app.js")).unwrap(), "export const n = 1;\n");
    assert!(lane_dir.join("README.md").is_file());

    // A second chat names the lane and its job works there.
    let lane_job = job(&lane_dir, "conv-2", "msg-b", "job-b", vec![
        call("apply_edit", json!({"path": "app.js", "old": "n = 1", "new": "n = 2"})),
        call("write_file", json!({"path": "red.css", "content": "body{color:red}\n"})),
        call("finish", json!({"summary": "Red."})),
    ]);
    chat.store().write(|tx| earendel_chat::store::save_job(&tx.tx, &lane_job)).unwrap();
    assert_eq!(std::fs::read_to_string(root.join("app.js")).unwrap(), "export const n = 1;\n", "the main checkout is untouched");
    let (_, st) = send(chat, "GET", "/git/status?project=chat/demo/.worktrees/try-red", Value::Null);
    assert_eq!((st["lane"].as_bool(), st["branch"].as_str(), st["main_project"].as_str()), (Some(true), Some("try-red"), Some("chat/demo")), "{st}");
    assert!(st["changed"].as_u64().unwrap() >= 2, "{st}");

    // Review and undo of the lane's job, in the lane.
    let (status, review) = send(chat, "GET", "/jobs/job-b/review", Value::Null);
    assert_eq!(status, 200, "{review}");
    assert_eq!(review["project_id"], "chat/demo/.worktrees/try-red", "{review}");
    let (status, undone) = send(chat, "POST", "/jobs/job-b/undo", json!({}));
    assert_eq!(status, 200, "{undone}");
    assert_eq!(std::fs::read_to_string(lane_dir.join("app.js")).unwrap(), "export const n = 1;\n");
    assert!(!lane_dir.join("red.css").exists());
    assert!(lane_dir.join(".git").is_file(), "undo keeps the lane's .git");
    assert_eq!(git(&lane_dir, &["branch", "--show-current"]), "try-red");

    // A job in the main checkout and its undo never touch the lanes.
    std::fs::write(lane_dir.join("keep.txt"), "lane work\n").unwrap();
    let main_job = job(&root, "conv-1", "msg-c", "job-c", vec![
        call("write_file", json!({"path": "notes.md", "content": "notes\n"})),
        call("finish", json!({"summary": "Notes."})),
    ]);
    chat.store().write(|tx| earendel_chat::store::save_job(&tx.tx, &main_job)).unwrap();
    let (status, review) = send(chat, "GET", "/jobs/job-c/review", Value::Null);
    assert_eq!(status, 200, "{review}");
    let paths: Vec<&str> = review["files"].as_array().unwrap().iter().filter_map(|f| f["path"].as_str()).collect();
    assert!(paths.iter().all(|p| !p.starts_with(".worktrees")), "{paths:?}");
    let (status, undone) = send(chat, "POST", "/jobs/job-c/undo", json!({}));
    assert_eq!(status, 200, "{undone}");
    assert!(!root.join("notes.md").exists());
    assert!(lane_dir.join("keep.txt").is_file() && root.join(".git").is_dir());
    std::fs::remove_file(lane_dir.join("keep.txt")).unwrap();

    // Merging the lane into the project, offline: refused over uncommitted work, then clean.
    std::fs::write(lane_dir.join("red.css"), "body{color:red}\n").unwrap();
    std::fs::write(lane_dir.join("app.js"), "export const n = 3;\n").unwrap();
    let (status, e) = send(chat, "POST", "/git/merge", json!({"project": "chat/demo/.worktrees/try-red"}));
    assert_eq!((status, e["error"]["code"].as_str()), (409, Some("uncommitted")), "{e}");
    let (_, done) = send(chat, "POST", "/git/commit", json!({"project": "chat/demo/.worktrees/try-red", "message": "Red"}));
    assert!(done["commit"].is_string(), "{done}");
    let (status, merged) = send(chat, "POST", "/git/merge", json!({"project": "chat/demo/.worktrees/try-red"}));
    assert_eq!(status, 200, "{merged}");
    assert_eq!(merged["branch"], "main");
    assert_eq!(std::fs::read_to_string(root.join("app.js")).unwrap(), "export const n = 3;\n");
    // A conflicting change is shown, not forced.
    std::fs::write(lane_dir.join("app.js"), "export const n = 4;\n").unwrap();
    send(chat, "POST", "/git/commit", json!({"project": "chat/demo/.worktrees/try-red", "message": "Four"}));
    std::fs::write(root.join("app.js"), "export const n = 5;\n").unwrap();
    send(chat, "POST", "/git/commit", json!({"project": "chat/demo", "message": "Five"}));
    let (status, e) = send(chat, "POST", "/git/merge", json!({"project": "chat/demo/.worktrees/try-red"}));
    assert_eq!((status, e["error"]["code"].as_str()), (409, Some("merge_conflict")), "{e}");
    assert_eq!(e["error"]["paths"], json!(["app.js"]), "{e}");
    assert_eq!(std::fs::read_to_string(root.join("app.js")).unwrap(), "export const n = 5;\n");
    let (status, e) = send(chat, "POST", "/git/merge", json!({"project": "chat/demo"}));
    assert_eq!((status, e["error"]["code"].as_str()), (409, Some("nothing_to_merge_into")), "{e}");
    std::fs::write(lane_dir.join("keep.txt"), "lane work\n").unwrap();

    // Ending the lane, as Hermes offers: a dirty one needs force; its branch stays.
    let (status, e) = send(chat, "POST", "/git/worktree/remove", json!({"project": "chat/demo/.worktrees/try-red"}));
    assert_eq!((status, e["error"]["code"].as_str()), (409, Some("worktree_dirty")), "{e}");
    let (status, _) = send(chat, "POST", "/git/worktree/remove", json!({"project": "chat/demo/.worktrees/try-red", "force": true}));
    assert_eq!(status, 200);
    assert!(!lane_dir.exists());
    assert!(git(&root, &["branch", "--list", "try-red"]).contains("try-red"));
    let (status, e) = send(chat, "POST", "/git/worktree/remove", json!({"project": "chat/demo", "force": true}));
    assert_eq!((status, e["error"]["code"].as_str()), (409, Some("main_worktree")), "{e}");

    // While a job works in the project, no git change.
    let mut running = main_job.clone();
    (running.id, running.status) = ("job-run".into(), serde_json::from_value(json!("running")).unwrap());
    chat.store().write(|tx| earendel_chat::store::save_job(&tx.tx, &running)).unwrap();
    let (status, e) = send(chat, "POST", "/git/commit", json!({"project": "chat/demo", "message": "x"}));
    assert_eq!((status, e["error"]["code"].as_str()), (423, Some("project_busy")), "{e}");

    // An added folder that is a repository is worked on in place, and its job is reviewed and undone
    // in the chat like any other (live walk 2026-12-10: refused as `workspace_refused`).
    let theirs = dir.join("their-app");
    std::fs::create_dir_all(&theirs).unwrap();
    git(&theirs, &["init", "-b", "main"]);
    std::fs::write(theirs.join("calc.js"), "export const add = (a, b) => a + b;\n").unwrap();
    git(&theirs, &["add", "-A"]);
    git(&theirs, &["-c", "user.email=a@b", "-c", "user.name=A", "commit", "-m", "calc"]);
    let person = json!(earendel_host::task_loop::identity::local_id());
    let (sessions, _) = earendel_host::task_loop::app::native_controller();
    let added = sessions.import_selected(&person, &Value::Null, &json!(theirs.to_string_lossy())).unwrap();
    assert_eq!(added["git"]["branch"], "earendel/their-app", "{added}");
    let id = added["project_id"].as_str().unwrap().to_string();
    let folder = std::fs::read_dir(&projects).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).find(|p| p.join(&id).is_dir()).unwrap().join(&id);
    let added_job = job(&folder, "conv-3", "msg-d", "job-d", vec![
        call("write_file", json!({"path": "sub.js", "content": "export const sub = (a, b) => a - b;\n"})),
        call("finish", json!({"summary": "Sub."})),
    ]);
    chat.store().write(|tx| earendel_chat::store::save_job(&tx.tx, &added_job)).unwrap();
    let (status, review) = send(chat, "GET", "/jobs/job-d/review", Value::Null);
    assert_eq!(status, 200, "{review}");
    assert_eq!(review["project_id"], id.as_str());
    let (status, undone) = send(chat, "POST", "/jobs/job-d/undo", json!({}));
    assert_eq!(status, 200, "{undone}");
    assert!(!folder.join("sub.js").exists() && folder.join(".git").is_file());
    assert_eq!(git(&folder, &["branch", "--show-current"]), "earendel/their-app");
    assert_eq!(git(&theirs, &["branch", "--show-current"]), "main");
    assert!(!theirs.join("sub.js").exists());
    let (status, redone) = send(chat, "POST", "/jobs/job-d/redo", json!({}));
    assert_eq!(status, 200, "{redone}");
    assert!(folder.join("sub.js").is_file());

    // A lane of the added project: its branch is Earendel's, its job reviewed and undone there.
    let (status, lane) = send(chat, "POST", "/git/worktree", json!({"project": id, "branch": "try"}));
    assert_eq!(status, 200, "{lane}");
    // Git's ids are paths under the projects folder (what `Conversation.project` names); the review's
    // is the project controller's own (`progetto-<hex>…`).
    let owner = folder.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!((lane["branch"].as_str(), lane["project"].as_str()), (Some("earendel/try"), Some(format!("{owner}/{id}/.worktrees/try").as_str())));
    let added_lane = folder.join(".worktrees/try");
    let lane_job = job(&added_lane, "conv-4", "msg-e", "job-e", vec![
        call("write_file", json!({"path": "mul.js", "content": "export const mul = (a, b) => a * b;\n"})),
        call("finish", json!({"summary": "Mul."})),
    ]);
    chat.store().write(|tx| earendel_chat::store::save_job(&tx.tx, &lane_job)).unwrap();
    let (status, review) = send(chat, "GET", "/jobs/job-e/review", Value::Null);
    assert_eq!(status, 200, "{review}");
    assert_eq!(review["project_id"], format!("{id}/.worktrees/try"));
    let (status, undone) = send(chat, "POST", "/jobs/job-e/undo", json!({}));
    assert_eq!(status, 200, "{undone}");
    assert!(!added_lane.join("mul.js").exists() && added_lane.join(".git").is_file());
    assert!(folder.join("sub.js").is_file(), "the project's own work is untouched");
}
