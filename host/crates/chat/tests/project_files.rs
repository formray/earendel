//! The `@` picker's list (contract §4.2): the files of the conversation's project folder (its last
//! job's), filtered by what the person typed.

mod common;

use common::*;
use earendel_chat::Config;
use serde_json::Value;
use std::sync::{Arc, Mutex};

fn with_lister(name: &str, asked: Arc<Mutex<Vec<String>>>) -> (earendel_chat::ChatService, Arc<tokio::sync::Notify>) {
    let files: Vec<String> = ["README.md", "src/App.tsx", "src/app.css", "src/main.tsx", "tests/app.test.ts"].iter().map(|s| s.to_string()).collect();
    service_with(
        name,
        Config {
            project_files: Some(Box::new(move |dir: &std::path::Path| {
                asked.lock().unwrap().push(dir.display().to_string());
                Ok((files.clone(), true))
            })),
            ..Config::default()
        },
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_picker_lists_the_last_jobs_folder_filtered_and_capped() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (svc, release) = with_lister("pfiles", asked.clone());
    let conv = conversation(&svc).await;

    // No job yet: no project, nothing to pick, the lister is not asked.
    let (status, none) = call(&svc, "GET", &format!("/conversations/{conv}/project/files"), Value::Null).await;
    assert_eq!(status, 200, "{none}");
    assert_eq!((none["files"].as_array().map(Vec::len), none.get("project_dir")), (Some(0), None));
    assert!(asked.lock().unwrap().is_empty());

    let mut stream = Stream::open(&svc, &format!("/conversations/{conv}/stream")).await;
    send(&svc, &conv, "a", "[jobend] quick").await;
    stream.until(|f| f.1 == "job.finished").await;
    release.notify_one();

    let (status, all) = call(&svc, "GET", &format!("/conversations/{conv}/project/files"), Value::Null).await;
    assert_eq!(status, 200, "{all}");
    assert_eq!(all["project_dir"], "/tmp/demo");
    assert_eq!(all["files"].as_array().unwrap().len(), 5);
    assert_eq!(all["truncated"], true, "the lister's own cut is passed on");
    assert_eq!(asked.lock().unwrap().as_slice(), ["/tmp/demo"]);

    // What the person typed after `@`, any case; the order stays the lister's.
    let (_, app) = call(&svc, "GET", &format!("/conversations/{conv}/project/files?q=APP"), Value::Null).await;
    assert_eq!(app["files"], serde_json::json!(["src/App.tsx", "src/app.css", "tests/app.test.ts"]));
    let (_, two) = call(&svc, "GET", &format!("/conversations/{conv}/project/files?q=app&limit=2"), Value::Null).await;
    assert_eq!(two["files"], serde_json::json!(["src/App.tsx", "src/app.css"]));
    assert_eq!(two["truncated"], true, "cut at the limit");

    let (status, _) = call(&svc, "GET", "/conversations/nope/project/files", Value::Null).await;
    assert_eq!(status, 404);
    let (status, _) = call(&svc, "POST", &format!("/conversations/{conv}/project/files"), Value::Null).await;
    assert_eq!(status, 405);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_lister_the_route_says_so() {
    let (svc, _) = service("pfiles-off");
    let conv = conversation(&svc).await;
    let (status, body) = call(&svc, "GET", &format!("/conversations/{conv}/project/files"), Value::Null).await;
    assert_eq!((status, body["error"]["code"].as_str()), (503, Some("unavailable")));
}

/// 6c's bug: the person picks a project in the composer and Files, the terminal and `@` showed the
/// folder of the conversation's last job. The project the conversation names wins, as it does for the
/// next job (the host resolves it with the runner's own function); one that is not a project any
/// more leaves the last job's folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_panels_show_the_project_the_conversation_names() {
    let chosen = temp_dir("pfiles-chosen");
    std::fs::write(chosen.join("chosen.txt"), "here").unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let folder = chosen.clone();
    let (svc, release) = service_with(
        "pfiles-chip",
        Config {
            project_files: Some(Box::new(move |dir: &std::path::Path| {
                seen.lock().unwrap().push(dir.display().to_string());
                Ok((vec!["chosen.txt".into()], false))
            })),
            project_folder: Some(Box::new(move |named: &str| (named == "progetto-chosen").then(|| ("progetto-chosen".to_string(), folder.clone())))),
            shell: Some("/bin/sh".into()),
            ..Config::default()
        },
    );
    let conv = conversation(&svc).await;
    let mut stream = Stream::open(&svc, &format!("/conversations/{conv}/stream")).await;
    send(&svc, &conv, "a", "[jobend] quick").await;
    stream.until(|f| f.1 == "job.finished").await;
    release.notify_one();

    let (status, _) = call(&svc, "PATCH", &format!("/conversations/{conv}"), serde_json::json!({"project": "progetto-chosen"})).await;
    assert_eq!(status, 200);
    let dir = chosen.to_str().unwrap();

    let (_, files) = call(&svc, "GET", &format!("/conversations/{conv}/project/files"), Value::Null).await;
    assert_eq!(files["project_dir"], dir, "the @ picker lists the chip's project, not the last job's /tmp/demo");
    assert_eq!(asked.lock().unwrap().as_slice(), [dir]);
    let (_, info) = call(&svc, "GET", &format!("/conversations/{conv}/project"), Value::Null).await;
    assert_eq!((info["name"].as_str(), info["dir"].as_str(), info["exists"].as_bool()), (Some("progetto-chosen"), Some(dir), Some(true)), "{info}");
    let (status, tree) = call(&svc, "GET", &format!("/conversations/{conv}/project/tree"), Value::Null).await;
    assert_eq!(status, 200, "{tree}");
    assert!(tree["entries"].as_array().unwrap().iter().any(|e| e["name"] == "chosen.txt"), "Files shows the chip's folder: {tree}");
    let (status, t) = call(&svc, "POST", "/terminals", serde_json::json!({"conversation_id": conv})).await;
    assert_eq!((status, t["cwd"].as_str()), (201, Some(dir)), "the terminal opens there: {t}");
    call(&svc, "DELETE", &format!("/terminals/{}", t["id"].as_str().unwrap()), Value::Null).await;

    // A name that is no project (gone, or never one): the last job's folder, as the next job.
    call(&svc, "PATCH", &format!("/conversations/{conv}"), serde_json::json!({"project": "progetto-gone"})).await;
    let (_, files) = call(&svc, "GET", &format!("/conversations/{conv}/project/files"), Value::Null).await;
    assert_eq!(files["project_dir"], "/tmp/demo");
    let (_, info) = call(&svc, "GET", &format!("/conversations/{conv}/project"), Value::Null).await;
    assert_eq!(info["dir"], "/tmp/demo");

    // Named before any job: the chip's project at once.
    let fresh = conversation(&svc).await;
    call(&svc, "PATCH", &format!("/conversations/{fresh}"), serde_json::json!({"project": "progetto-chosen"})).await;
    let (_, info) = call(&svc, "GET", &format!("/conversations/{fresh}/project"), Value::Null).await;
    assert_eq!((info["dir"].as_str(), info["busy"].as_bool()), (Some(dir), Some(false)), "{info}");
}
