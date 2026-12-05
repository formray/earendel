//! Workspace overhead on a real project (0.5.0 session 5, docs/0.5.0/s5-workspace-progress.md).
//!
//! Not a gate: it measures, on a copy of the project named by `EARENDEL_OVERHEAD_PROJECT`, what a
//! job pays for its files before any model runs and around each tool call, at the open level:
//! the workspace's opening, the journal's start (baseline and undo copies), one side-effecting
//! call's manifests before and after, a builder's isolated copy, and the undo. It never touches the
//! named project: everything runs on a copy made under `EARENDEL_OVERHEAD_SCRATCH`.
//!
//! cargo test -p earendel-job --release --test workspace_overhead -- --ignored --nocapture

use earendel_job::jobs_host::Workspace as _;
use earendel_job::job_runner::RustWs;
use earendel_job::journal;
use earendel_sandbox::exec::Event;
use earendel_sandbox::HostConfig;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Instant;

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

fn copy_tree(from: &Path, to: &Path) {
    let status = std::process::Command::new("/bin/cp").arg("-R").arg(from).arg(to).status().unwrap();
    assert!(status.success());
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap());
    values[values.len() / 2]
}

#[test]
#[ignore]
fn workspace_overhead_on_a_real_project() {
    let project = PathBuf::from(std::env::var("EARENDEL_OVERHEAD_PROJECT").expect("EARENDEL_OVERHEAD_PROJECT"));
    let scratch = PathBuf::from(std::env::var("EARENDEL_OVERHEAD_SCRATCH").expect("EARENDEL_OVERHEAD_SCRATCH"));
    let edit = std::env::var("EARENDEL_OVERHEAD_EDIT").expect("EARENDEL_OVERHEAD_EDIT: a text file of the project to change");
    let builder = std::env::var("EARENDEL_OVERHEAD_BUILDER").is_ok_and(|v| v == "1");
    let label = std::env::var("EARENDEL_OVERHEAD_LABEL").unwrap_or_else(|_| "run".into());
    let root = scratch.join(format!("overhead-{label}-{}", std::process::id()));
    copy_tree(&project, &root);
    let config = HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let mut report = serde_json::Map::new();

    // A job's start, twice: the first job of a project (no copies yet) and the next one.
    for (round, name) in [(0, "first_job"), (1, "next_job")] {
        let started = Instant::now();
        let ws = RustWs::open_at(&root, &config, None, Event::default(), "open").unwrap();
        let open_ms = ms(started);
        let started = Instant::now();
        let listed = journal::manifest_of(&ws).unwrap();
        let manifest_ms = ms(started);
        let started = Instant::now();
        let journal = journal::begin(&ws, json!({"request": format!("overhead {round}")})).expect("journal");
        let begin_ms = ms(started);

        // One side-effecting call: the manifest before, the write, the manifest after (guarded_calls).
        let mut calls = Vec::new();
        for i in 0..10 {
            let started = Instant::now();
            let before = journal::manifest_of(&ws).unwrap();
            let call = journal.intent(1, "write_file", &json!({"path": edit}));
            let text = format!("{}\n# overhead {round}.{i}\n", ws.read_file(&json!(edit)).unwrap().as_str().unwrap());
            ws.write_file(&json!(edit), &json!(text)).unwrap();
            let after = journal::manifest_of(&ws).unwrap();
            journal.result(&call, &json!({"ok": true}), Some(&before), Some(&after));
            calls.push(ms(started));
        }
        // The same call's bookkeeping alone (two manifests), without the write.
        let mut idle = Vec::new();
        for _ in 0..10 {
            let started = Instant::now();
            let _ = journal::manifest_of(&ws).unwrap();
            let _ = journal::manifest_of(&ws).unwrap();
            idle.push(ms(started));
        }
        // What dispatch does before every tool that is not a web or person tool: list the files
        // and index them by path (tool_loop/dispatch.rs; on 3378e5a6e a linear scan per row, since
        // 0.5.0 a map, as here).
        let mut dispatch = Vec::new();
        for _ in 0..5 {
            let started = Instant::now();
            let rows = ws.list_files().unwrap();
            let mut paths: Vec<(String, serde_json::Value)> = Vec::new();
            let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
            for row in earendel_job::jobs_py::list(&rows) {
                let path = row["path"].as_str().unwrap().to_string();
                match index.get(&path) {
                    Some(&at) => paths[at].1 = row.clone(),
                    None => {
                        index.insert(path.clone(), paths.len());
                        paths.push((path, row.clone()));
                    }
                }
            }
            std::hint::black_box(&paths);
            dispatch.push(ms(started));
        }
        journal::finish_job(&journal, &Ok(json!({"ok": true})), &ws);
        report.insert(name.into(), json!({
            "files": listed.len(), "open_ms": open_ms, "manifest_ms": manifest_ms, "journal_begin_ms": begin_ms,
            "write_call_median_ms": median(calls), "two_manifests_median_ms": median(idle), "dispatch_listing_median_ms": median(dispatch),
        }));
        drop(ws);

        // The undo of that job, as Rivedi o annulla runs it.
        let started = Instant::now();
        let mut sandbox = earendel_sandbox::Workspace::new_at(&root, &config, earendel_sandbox::terminal::Terminal::Open).unwrap();
        let restored = journal::restore(&root, journal.job_id(), &mut sandbox).unwrap();
        report[name]["undo_ms"] = json!(ms(started));
        report[name]["undo_files"] = json!(restored["restored"].as_array().map_or(0, Vec::len));
    }

    // A builder's isolated copy as developer_builder makes it: the listed files cloned into
    // .earendel/parts/<id> (on 3378e5a6e: every source read, then written one by one into a fresh
    // workspace), the copy opened, and its sources' digests taken as the base of the part's changes.
    if builder {
        let ws = RustWs::open_at(&root, &config, None, Event::default(), "open").unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let copy_root = root.join(".earendel/parts/overhead");
        let started = Instant::now();
        let cloned = ws.clone_into(&copy_root).unwrap().expect("a RustWs clones");
        let clone_ms = ms(started);
        let listed = rt.block_on(async {
            let copy = ws.open_fresh(&copy_root).await.unwrap();
            earendel_job::jobs_py::list(&copy.list_files().unwrap()).len()
        });
        report.insert("builder_copy".into(), json!({"files": cloned["files"], "how": cloned["how"], "sources_in_copy": listed, "clone_ms": clone_ms, "ms": ms(started)}));
    }
    println!("OVERHEAD {label} {}", serde_json::Value::Object(report));
    let _ = std::fs::remove_dir_all(&root);
}

/// The journal's manifest in a loop, to profile one walk (`sample <pid>` while it runs).
#[test]
#[ignore]
fn manifest_loop_for_profiling() {
    let project = PathBuf::from(std::env::var("EARENDEL_OVERHEAD_PROJECT").expect("EARENDEL_OVERHEAD_PROJECT"));
    let config = HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let ws = RustWs::open_at(&project, &config, None, Event::default(), "open").unwrap();
    let rounds: usize = std::env::var("EARENDEL_OVERHEAD_ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(200);
    let started = Instant::now();
    for _ in 0..rounds {
        std::hint::black_box(journal::manifest_of(&ws).unwrap());
    }
    println!("MANIFEST {} ms per walk", ms(started) / rounds as f64);
}

/// The review and the undo of the last job on `EARENDEL_LIVE_PROJECT`, as Rivedi o annulla runs
/// them (developer_sessions `restore_job`: `Workspace::new` on the project, then `restore_files`).
/// For a live job run by `earendel-job-runner` with `"journal": true`.
#[test]
#[ignore]
fn review_and_undo_the_last_job() {
    let root = PathBuf::from(std::env::var("EARENDEL_LIVE_PROJECT").expect("EARENDEL_LIVE_PROJECT"));
    let review = journal::review(&root).unwrap();
    let files: Vec<serde_json::Value> = review["files"].as_array().unwrap().iter().map(|f| json!({"path": f["path"], "op": f["op"], "plus": f["plus"], "minus": f["minus"]})).collect();
    println!("REVIEW {}", json!({"job_id": review["job_id"], "restorable": review["restorable"], "files": files, "changed_outside": review["changed_outside"], "open_intents": review["open_intents"]}));
    let job_id = review["job_id"].as_str().expect("a job to undo").to_string();
    let config = HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let started = Instant::now();
    let mut ws = earendel_sandbox::Workspace::new(&root, &config).unwrap();
    let restored = journal::restore_files(&root, &job_id, &mut ws, false);
    println!("UNDO {} ms {:?}", ms(started), restored.map(|v| v.to_string()).map_err(|e| e.reason().to_string()));
}

/// Every listed source of `EARENDEL_LIVE_PROJECT` read as a job reads it (`read_file`), at the open
/// level: the paths it refuses.
#[test]
#[ignore]
fn read_every_listed_source() {
    let root = PathBuf::from(std::env::var("EARENDEL_LIVE_PROJECT").expect("EARENDEL_LIVE_PROJECT"));
    let config = HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let ws = RustWs::open_at(&root, &config, None, Event::default(), "open").unwrap();
    let rows = ws.list_files().unwrap();
    let mut refused = Vec::new();
    for row in earendel_job::jobs_py::list(&rows) {
        let path = row["path"].clone();
        if let Err(error) = ws.read_file(&path) {
            refused.push(format!("{} {}", path, error.message()));
        }
    }
    println!("REFUSED {} {:?}", refused.len(), &refused[..refused.len().min(10)]);
    println!("EXPORT_ZIP {:?}", ws.export_zip().map(|_| "ok").map_err(|e| e.message().to_string()));
}
