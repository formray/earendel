//! The repositories under the person's folders (gap B.5, `GET /workspace/repositories`), found the
//! way today's Settings › Spazio di lavoro finds them (packaging/ArcSettings.swift
//! `WorkspaceSettings.repositories`): each of `EarendelRepoRoots` searched at most 3 folders down,
//! hidden folders, links and the `EarendelRepoExcludes` names (in any case) skipped, a repository's
//! own folders not searched further, by name, at most 200.

mod common;

use common::*;
use serde_json::{json, Value};
use std::path::Path;

fn repo(path: &Path) {
    std::fs::create_dir_all(path.join(".git")).unwrap();
}

fn listed(v: &Value) -> Vec<(String, String)> {
    v["repositories"].as_array().unwrap().iter().map(|r| (r["name"].as_str().unwrap().to_string(), r["path"].as_str().unwrap().to_string())).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_folder_chosen_lists_nothing() {
    let (svc, _) = service("repos-none");
    let (status, v) = call(&svc, "GET", "/workspace/repositories", Value::Null).await;
    assert_eq!((status, v), (200, json!({"roots": [], "repositories": [], "truncated": false})));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_repositories_under_the_chosen_folders_as_todays_settings_find_them() {
    let (svc, _) = service("repos-walk");
    let root = temp_dir("repos-walk-root");
    repo(&root.join("alpha"));
    repo(&root.join("alpha/sub")); // inside a repository: not searched
    repo(&root.join("beta/inner/gamma")); // three folders down
    repo(&root.join("deep/a/b/c")); // four: too deep
    repo(&root.join("node_modules/pkg")); // a standard exclude
    repo(&root.join("Vendor/lib")); // an exclude in another case
    repo(&root.join(".hidden/repo")); // hidden
    std::os::unix::fs::symlink(root.join("alpha"), root.join("link")).unwrap(); // a link
    std::fs::create_dir_all(root.join("worktree")).unwrap();
    std::fs::write(root.join("worktree/.git"), "gitdir: /elsewhere\n").unwrap(); // a worktree's .git is a file
    std::fs::write(root.join("notes.txt"), "a file").unwrap();
    let itself = temp_dir("repos-walk-itself");
    repo(&itself);
    let gone = root.join("gone").to_str().unwrap().to_string();

    let roots = json!([root.to_str().unwrap(), itself.to_str().unwrap(), gone]);
    let (status, _) = call(&svc, "PATCH", "/preferences", json!({"EarendelRepoRoots": roots, "EarendelRepoExcludes": ["vendor", "node_modules"]})).await;
    assert_eq!(status, 200);
    let (status, v) = call(&svc, "GET", "/workspace/repositories", Value::Null).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["roots"], roots, "the folders searched, as saved");
    let at = |p: &Path| p.to_str().unwrap().to_string();
    assert_eq!(
        listed(&v),
        vec![
            ("alpha".to_string(), at(&root.join("alpha"))),
            ("gamma".to_string(), at(&root.join("beta/inner/gamma"))),
            ("worktree".to_string(), at(&root.join("worktree"))),
            (itself.file_name().unwrap().to_str().unwrap().to_string(), at(&itself)),
        ],
        "{v}"
    );
    assert_eq!(v["truncated"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_most_two_hundred_and_the_answer_says_when_there_are_more() {
    let (svc, _) = service("repos-many");
    let exact = temp_dir("repos-exact");
    for i in 0..200 {
        repo(&exact.join(format!("r{i:03}")));
    }
    call(&svc, "PATCH", "/preferences", json!({"EarendelRepoRoots": [exact.to_str().unwrap()]})).await;
    let (_, v) = call(&svc, "GET", "/workspace/repositories", Value::Null).await;
    assert_eq!((v["repositories"].as_array().unwrap().len(), &v["truncated"]), (200, &json!(false)));

    repo(&exact.join("r200"));
    let (_, v) = call(&svc, "GET", "/workspace/repositories", Value::Null).await;
    let names: Vec<String> = listed(&v).into_iter().map(|r| r.0).collect();
    assert_eq!((names.len(), names.last().map(String::as_str), &v["truncated"]), (200, Some("r199"), &json!(true)));
}
