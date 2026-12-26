//! Tests of the action journal (journal.rs) and of review and restore of the last job: the real
//! tool loop's `guarded_call` on a real sandbox workspace in a scratch folder, and child processes
//! killed with SIGKILL for the crash cases.

use crate::developer_job::{ClassAttrs, Host, Job, Kind, Transport};
use crate::developer_jobs::JobsConfig;
use crate::pyshared::Fut;
use crate::job_runner::RustWs;
use crate::jobs_host::{Cancel, Workspace, JR};
use crate::jobs_py::s;
use crate::journal::{self, Journal, Refusal};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

mod builder_restart;
mod queued_resume;

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("earendel-journal-{name}-{}-{}", std::process::id(), journal::new_job_id()));
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir.canonicalize().unwrap())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn python() -> String {
    ["/opt/homebrew/bin/python3", "/usr/bin/python3"].iter().find(|p| Path::new(p).exists()).expect("python3").to_string()
}

fn config() -> earendel_sandbox::HostConfig {
    earendel_sandbox::HostConfig { python: python(), support_dir: None }
}

#[derive(Default)]
struct Flag(AtomicBool);

impl Cancel for Flag {
    fn is_set(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    fn set(&self) {
        self.0.store(true, Ordering::SeqCst)
    }
    fn as_value(&self) -> Value {
        Value::Null
    }
}

struct NoTransport;

impl Transport for NoTransport {
    fn thinking_supported<'a>(&'a self, _model: &'a Value) -> Fut<'a, JR<bool>> {
        Box::pin(async { Ok(false) })
    }
    fn engine_answers<'a>(&'a self, _limit: f64) -> Fut<'a, JR<bool>> {
        Box::pin(async { Ok(true) })
    }
}

fn host<'a>(ws: &'a dyn Workspace, cancel: &'a Flag) -> Host<'a> {
    Host {
        workspace: ws,
        cancel,
        generator: None,
        reviewer: None,
        chat: None,
        notify: None,
        briefer: None,
        progress_observer: None,
        live_sink: None,
        vision: None,
        review_v2_generate: None,
        overrides: HashMap::new(),
        engine_probe: None,
        thinking_supported: None,
        chat_turn_module: None,
        chat_turn_default: None,
        transport: &NoTransport,
        web: None,
        today: None,
        connectors: None,
    }
}

fn write(root: &Path, path: &str, text: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, text).unwrap();
}

fn read(root: &Path, path: &str) -> Option<String> {
    std::fs::read_to_string(root.join(path)).ok()
}

/// One Arc job on the project at `root`: the journal opened as the native host opens it, each
/// call through the tool loop's real `guarded_call`, then the end record. Returns the job id.
fn run_job(root: &Path, calls: &[(&str, Value)]) -> String {
    let ws = RustWs::open(root, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let contract = json!({"request": "Correggi il programma.", "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600});
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), contract.clone(), s("fixture-model"), Value::Null);
    let opened = journal::begin(&ws, json!({"model": "fixture-model", "request": contract["request"], "route": "developer"})).expect("journal");
    let journaled = journal::Journaled::new(&ws, opened.clone());
    let h = host(&journaled, &cancel);
    job.attach_journal(opened.clone());
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    for (turn, (name, arguments)) in calls.iter().enumerate() {
        let (result, _) = crate::bridge::block_on(job.guarded_call(&h, name, arguments, turn as i64 + 1)).unwrap();
        assert!(result["ok"] == json!(true), "{name}: {result}");
    }
    journal::finish_job(&opened, &Ok(json!({"ok": true})), &ws);
    opened.job_id().to_string()
}

fn records(root: &Path, job_id: &str) -> Vec<Value> {
    let read = journal::read(&root.join(journal::DIR).join(format!("{job_id}.jsonl"))).unwrap();
    assert!(!read.torn && read.invalid.is_none(), "{:?} {:?}", read.torn, read.invalid);
    read.records
}

fn sha(text: &str) -> String {
    crate::jobs_py::sha256_hex(text.as_bytes())
}

#[test]
fn every_intent_has_one_result_and_file_hashes_match_the_project() {
    let t = Temp::new("hashes");
    write(&t.0, "main.py", "print(1)\n");
    let job_id = run_job(
        &t.0,
        &[
            ("read_file", json!({"path": "main.py"})),
            ("write_file", json!({"path": "main.py", "content": "print(2)\n"})),
            ("write_file", json!({"path": "util.py", "content": "X = 1\n"})),
            ("apply_edit", json!({"path": "util.py", "old": "X = 1", "new": "X = 2"})),
        ],
    );
    let rows = records(&t.0, &job_id);
    let kinds: Vec<&str> = rows.iter().map(|r| r["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds.first(), Some(&"job_start"));
    assert_eq!(kinds.last(), Some(&"end"));
    let seqs: Vec<u64> = rows.iter().map(|r| r["seq"].as_u64().unwrap()).collect();
    assert_eq!(seqs, (1..=rows.len() as u64).collect::<Vec<_>>(), "seq is gap-free");
    let intents: Vec<&Value> = rows.iter().filter(|r| r["kind"] == "intent").collect();
    assert_eq!(intents.len(), 4);
    for intent in &intents {
        let results = rows.iter().filter(|r| r["kind"] == "result" && r["call_id"] == intent["call_id"]).count();
        assert_eq!(results, 1, "one result for {}", intent["call_id"]);
    }
    // write_file content is never copied into the journal: its hash and size stand for it.
    let write_intent = intents.iter().find(|r| r["tool"] == "write_file").unwrap();
    assert_eq!(write_intent["args"]["content"], json!({"sha256": sha("print(2)\n"), "bytes": 9}));
    assert_eq!(write_intent["effect"], "files");
    assert_eq!(intents[0]["effect"], "none");
    // The last after_sha256 of each path is the delivered file.
    let mut last: HashMap<String, Value> = HashMap::new();
    for row in rows.iter().filter(|r| r["kind"] == "file") {
        last.insert(row["path"].as_str().unwrap().to_string(), row["after_sha256"].clone());
    }
    assert_eq!(last["main.py"], json!(sha(&read(&t.0, "main.py").unwrap())));
    assert_eq!(last["util.py"], json!(sha("X = 2\n")));
    let first_main = rows.iter().find(|r| r["kind"] == "file" && r["path"] == "main.py").unwrap();
    assert_eq!(first_main["before_sha256"], json!(sha("print(1)\n")));
    assert!(journal::open_intents(&rows).is_empty());
}


/// Script only the model's calls. The workspace, tools, journal and bytes read back are real.
#[test]
fn harness_refuses_bad_edits_and_outside_access_then_reopens_after_stop() {
    const BEFORE: &str = "# città\nLIMIT = 3\n";
    const AFTER: &str = "# città\nLIMIT = 7\n";
    let temp = Temp::new("harness-reopen");
    let root = temp.0.join("project");
    std::fs::create_dir(&root).unwrap();
    let file = root.join("main.py");
    let outside = temp.0.join("outside.txt");
    let sentinel = "private sentinel\n";
    std::fs::write(&outside, sentinel).unwrap();

    // Drop every handle at the end of each run, including the tool loop's in-memory state.
    let run = |reopen: bool| {
        let ws = RustWs::open(&root, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
        let cancel = Flag::default();
        let request = if reopen { "Read the limit in main.py." } else { "Create main.py and update its limit." };
        let contract = json!({"request":request,"runtime":"python","role":"development","run_only":reopen,"needs_launch":false,"limit_s":3600});
        let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(),
            contract, s("fixture-model"), Value::Null);
        let opened = journal::begin(&ws, json!({"model":"fixture-model","request":request,"route":"developer"})).unwrap();
        let journaled = journal::Journaled::new(&ws, opened.clone());
        let h = host(&journaled, &cancel);
        job.attach_journal(opened.clone());
        crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(80);
        let call = |turn, name, args: Value| crate::bridge::block_on(job.guarded_call(&h, name, &args, turn)).unwrap();
        if reopen {
            let (read, _) = call(1, "read_file", json!({"path":"main.py"}));
            assert_eq!(read["content"], AFTER, "{read}");
            assert_eq!(read["sha256"], sha(AFTER));
            let (receipt, delivery) = call(2, "finish", json!({"summary":"The limit is 7."}));
            assert_eq!(receipt["ok"], true, "{receipt}");
            let result = delivery.expect("the read-only job must finish");
            assert_eq!(result["ok"], true, "{result}");
            journal::finish_job(&opened, &Ok(result), &ws);
        } else {
            let (created, _) = call(1, "write_file", json!({"path":"main.py","content":BEFORE}));
            assert_eq!(created["ok"], true, "{created}");
            assert_eq!(std::fs::read(&file).unwrap(), BEFORE.as_bytes());
            let (read, _) = call(2, "read_file", json!({"path":"main.py"}));
            assert_eq!(read["content"], BEFORE, "{read}");
            let (miss, _) = call(3, "apply_edit", json!({"path":"main.py","old":"LIMIT = 99","new":"LIMIT = 7"}));
            assert_eq!(miss["reason"], "edit_source_missing", "{miss}");
            assert_eq!(std::fs::read(&file).unwrap(), BEFORE.as_bytes());
            let (denied, _) = call(4, "read_file", json!({"path":"../outside.txt"}));
            assert_eq!(denied["reason"], "file_missing", "{denied}");
            assert!(!denied.to_string().contains(sentinel.trim()));
            let (denied, _) = call(5, "write_file", json!({"path":"../outside.txt","content":"replaced"}));
            assert_eq!(denied["reason"], "unsafe_path", "{denied}");
            assert_eq!(std::fs::read(&outside).unwrap(), sentinel.as_bytes());
            let (edited, _) = call(6, "apply_edit", json!({"path":"main.py","old":"LIMIT = 3","new":"LIMIT = 7"}));
            assert_eq!(edited["ok"], true, "{edited}");
            assert_eq!(std::fs::read(&file).unwrap(), AFTER.as_bytes());
            cancel.set();
            journal::close_dropped(&opened, "cancelled");
        }
        opened.job_id().to_string()
    };

    let first = run(false);
    let stopped = records(&root, &first);
    let second = run(true);
    assert_ne!(first, second);
    assert_eq!(std::fs::read(&file).unwrap(), AFTER.as_bytes());
    assert_eq!(std::fs::read(&outside).unwrap(), sentinel.as_bytes());
    assert_eq!(records(&root, &first), stopped, "reopening must leave the stopped journal intact");
    let reopened = records(&root, &second);
    for (rows, outcome, count) in [(&stopped, "cancelled", 6), (&reopened, "delivered", 2)] {
        assert!(journal::open_intents(rows).is_empty());
        assert_eq!(rows.iter().filter(|r| r["kind"] == "intent").count(), count);
        assert_eq!(rows.iter().filter(|r| r["kind"] == "result").count(), count);
        assert_eq!(rows.iter().filter(|r| r["kind"] == "end").count(), 1);
        assert_eq!(rows.last().unwrap()["outcome"], outcome);
    }
    let results: Vec<_> = stopped.iter().filter(|r| r["kind"] == "result").collect();
    for (row, reason) in results[2..5].iter().zip(["edit_source_missing", "file_missing", "unsafe_path"]) {
        assert_eq!(row["ok"], false);
        assert_eq!(row["reason"], reason);
    }
    let changes: Vec<_> = stopped.iter().filter(|r| r["kind"] == "file").collect();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["after_sha256"], sha(BEFORE));
    assert_eq!(changes[1]["call_id"], results[5]["call_id"]);
    assert_eq!(changes[1]["before_sha256"], sha(BEFORE));
    assert_eq!(changes[1]["after_sha256"], sha(AFTER));
    let baseline = reopened.iter().find(|r| r["kind"] == "baseline").unwrap();
    assert_eq!(baseline["files"]["main.py"], sha(AFTER));
    assert_eq!(reopened.last().unwrap()["manifest"], baseline["files"]);
    assert!(reopened.iter().all(|r| r["kind"] != "file"));
}

#[test]
fn commands_record_cwd_exit_code_and_a_stream_with_the_same_exit() {
    let t = Temp::new("commands");
    write(&t.0, "main.py", "import sys\nprint('ciao')\nsys.exit(3)\n");
    let job_id = run_job(&t.0, &[("write_file", json!({"path": "note.txt", "content": "x\n"}))]);
    // A command run through the journaled workspace, as the tool loop's run_command does.
    let ws = RustWs::open(&t.0, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
    let opened = journal::begin(&ws, json!({"model": "m", "request": "r", "route": "developer"})).unwrap();
    let journaled = journal::Journaled::new(&ws, opened.clone());
    let report = crate::bridge::block_on(journaled.run_command(json!(["python3", "main.py"]), None, json!(30), None)).unwrap();
    assert_eq!(report["exit_code"], json!(3), "{report}");
    journal::finish_job(&opened, &Ok(json!({"ok": false})), &ws);
    let rows = records(&t.0, opened.job_id());
    let command = rows.iter().find(|r| r["kind"] == "command").expect("command record");
    assert_eq!(command["exit_code"], json!(3));
    assert_eq!(command["cwd"], ".");
    assert_eq!(command["argv"], json!(["python3", "main.py"]));
    let stream = std::fs::read_to_string(t.0.join(journal::DIR).join(opened.job_id()).join("streams").join(format!("{}.log", command["stream"]))).unwrap();
    assert!(stream.contains("ciao"), "{stream}");
    assert_eq!(journal::stream_exit(&stream), Some(3));
    assert_ne!(job_id, opened.job_id());
}

#[test]
fn a_background_command_gets_its_own_stream_under_the_call_that_started_it() {
    let t = Temp::new("background");
    write(&t.0, "main.py", "print('ok')\n");
    // About the fenced workspace's leased ports: named strict (2026-11-30).
    let ws = RustWs::open_at(&t.0, &config(), None, earendel_sandbox::exec::Event::new(), "strict").unwrap();
    let opened = journal::begin(&ws, json!({"model": "m", "request": "r", "route": "developer"})).unwrap();
    let journaled = journal::Journaled::new(&ws, opened.clone());
    let first = opened.intent(1, "run_command", &json!({"command": "ls"}));
    crate::bridge::block_on(journaled.run_shell(json!("ls"), Value::Null, json!(30), Value::Null)).unwrap();
    opened.result(&first, &json!({"ok": true}), None, None);
    let start = opened.intent(2, "run_command", &json!({"command": "echo from-background; sleep 30", "background": "true"}));
    let run = journaled.start_shell("echo from-background; sleep 30", 60.0, None).unwrap().expect("background");
    opened.result(&start, &json!({"ok": true}), None, None);
    assert_eq!(run.ports().len(), 3, "a server it starts has its leased ports");
    // Another command beside it, recorded while the background one still runs.
    let other = opened.intent(3, "run_command", &json!({"command": "echo beside"}));
    crate::bridge::block_on(journaled.run_shell(json!("echo beside"), Value::Null, json!(30), Value::Null)).unwrap();
    opened.result(&other, &json!({"ok": true}), None, None);
    // The foreground command can finish before the background shell has even printed.
    let ready = std::time::Instant::now();
    while !run.output_since(0).0.contains("from-background") && ready.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    run.stop();
    let started = std::time::Instant::now();
    while run.finished().is_none() && started.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(run.finished().is_some() && run.finished().is_some(), "recorded once however often it is read");
    journal::finish_job(&opened, &Ok(json!({"ok": true})), &ws);
    let rows = records(&t.0, opened.job_id());
    let commands: Vec<&Value> = rows.iter().filter(|r| r["kind"] == "command").collect();
    assert_eq!(commands.len(), 3, "{commands:?}");
    let background = commands.iter().find(|r| r["background"] == json!(true)).expect("the background command's record");
    assert_eq!((background["call_id"].clone(), background["line"].clone()), (json!(start.call_id), json!("echo from-background; sleep 30")));
    let streams = t.0.join(journal::DIR).join(opened.job_id()).join("streams");
    let stream = std::fs::read_to_string(streams.join(format!("{}.log", background["stream"]))).unwrap();
    assert!(stream.starts_with("$ echo from-background; sleep 30\n") && stream.contains("from-background\n"), "{stream}");
    for row in commands.iter().filter(|r| r["background"] != json!(true)) {
        let own = std::fs::read_to_string(streams.join(format!("{}.log", row["stream"]))).unwrap();
        assert!(own.starts_with(&format!("$ {}\n", row["line"].as_str().unwrap())) && !own.contains("from-background"), "{own}");
    }
}

/// Review of fe04552d: Arc's foreground commands now run as runs the job may hand over
/// (`start_shell_idle`), not through `run_shell`. The journal records them as before: one command record
/// under the call that ran them, not marked background, with its stream and exit code (`command` is
/// `command_of` the current call, which the run captured when it started).
#[test]
fn a_foreground_command_run_to_hand_over_is_journaled_as_a_command() {
    let t = Temp::new("handover");
    write(&t.0, "main.py", "print('ok')\n");
    let ws = RustWs::open(&t.0, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
    let opened = journal::begin(&ws, json!({"model": "m", "request": "r", "route": "developer"})).unwrap();
    let journaled = journal::Journaled::new(&ws, opened.clone());
    let call = opened.intent(1, "run_command", &json!({"command": "python3 main.py && echo made > build/out.txt"}));
    let run = journaled.start_shell_idle("python3 main.py && echo made > build/out.txt", 60.0, None, 300.0).unwrap().expect("a run");
    let started = std::time::Instant::now();
    while run.finished().is_none() && started.elapsed() < std::time::Duration::from_secs(20) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(run.finished().unwrap()["exit_code"], json!(0));
    opened.result(&call, &json!({"ok": true}), None, None);
    journal::finish_job(&opened, &Ok(json!({"ok": true})), &ws);
    let rows = records(&t.0, opened.job_id());
    let commands: Vec<&Value> = rows.iter().filter(|r| r["kind"] == "command").collect();
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert_eq!((commands[0]["call_id"].clone(), commands[0]["background"].clone(), commands[0]["exit_code"].clone()), (json!(call.call_id), json!(false), json!(0)));
    let stream = std::fs::read_to_string(t.0.join(journal::DIR).join(opened.job_id()).join("streams").join(format!("{}.log", commands[0]["stream"]))).unwrap();
    assert!(stream.contains("ok\n") && journal::stream_exit(&stream) == Some(0), "{stream}");
}

/// H-047 (final28r): the person's answer to ask_person never reached the journal, so nobody could
/// tell afterwards what the job was told. The answer (or «left to Arc») is kept, cut short.
#[test]
fn an_ask_person_result_keeps_the_persons_answer() {
    let t = Temp::new("ask-person");
    let opened = Journal::start(&t.0, &journal::new_job_id(), json!({}), &Default::default()).unwrap();
    let chosen = opened.intent(1, "ask_person", &json!({"question": "Verso?", "options": ["C a F", "F a C"]}));
    opened.result(&chosen, &json!({"ok": true, "answer": "F a C"}), None, None);
    let written = opened.intent(2, "ask_person", &json!({"question": "Nome?", "options": ["a", "b"]}));
    opened.result(&written, &json!({"ok": true, "answer": "x".repeat(900), "written": true}), None, None);
    let left = opened.intent(3, "ask_person", &json!({"question": "Separatore?", "options": [";", ","]}));
    opened.result(&left, &json!({"ok": true, "answer": null}), None, None);
    let other = opened.intent(4, "list_files", &json!({}));
    opened.result(&other, &json!({"ok": true, "answer": "not a question"}), None, None);
    let rows = journal::read(opened.path()).unwrap().records;
    let summary = |call: &str| rows.iter().find(|r| r["kind"] == "result" && r["call_id"] == json!(call)).unwrap()["summary"].clone();
    assert_eq!(summary(&chosen.call_id)["answer"], json!("F a C"));
    let long = summary(&written.call_id);
    assert_eq!((long["written"].clone(), long["answer"].as_str().unwrap().chars().count()), (json!(true), 500), "{long}");
    assert!(summary(&left.call_id).get("answer").is_some_and(Value::is_null), "«left to Arc» is recorded as null");
    assert!(summary(&other.call_id).get("answer").is_none(), "only ask_person keeps an answer");
}

/// Prova guidata 2026-11-27: after a Stop the job list still said «Running» and counted, because the
/// Stop drops the job before it writes its `end`. A dropped job's journal is closed as cancelled; a
/// journal that already ended keeps its own end.
#[test]
fn a_dropped_job_s_journal_ends_once_as_cancelled() {
    let t = Temp::new("dropped-end");
    let opened = Journal::start(&t.0, &journal::new_job_id(), json!({}), &Default::default()).unwrap();
    assert!(!opened.ended());
    journal::close_dropped(&opened, "cancelled");
    journal::close_dropped(&opened, "failed");
    let rows = journal::read(opened.path()).unwrap().records;
    let ends: Vec<&Value> = rows.iter().filter(|r| r["kind"] == "end").collect();
    assert_eq!(ends.len(), 1, "{ends:?}");
    assert_eq!(ends[0]["outcome"], json!("cancelled"));
    let delivered = Journal::start(&t.0, &journal::new_job_id(), json!({}), &Default::default()).unwrap();
    delivered.end("delivered", &Value::Null, None);
    journal::close_dropped(&delivered, "cancelled");
    let rows = journal::read(delivered.path()).unwrap().records;
    let ends: Vec<&Value> = rows.iter().filter(|r| r["kind"] == "end").collect();
    assert_eq!((ends.len(), ends[0]["outcome"].clone()), (1, json!("delivered")));
}

#[test]
fn a_torn_last_line_is_ignored_and_never_repaired() {
    let t = Temp::new("torn");
    let opened = Journal::start(&t.0, &journal::new_job_id(), json!({}), &Default::default()).unwrap();
    let call = opened.intent(1, "write_file", &json!({"path": "a.py", "content": "x"}));
    opened.result(&call, &json!({"ok": true}), None, None);
    let path = opened.path().to_path_buf();
    let before = std::fs::read(&path).unwrap();
    let mut torn = before.clone();
    torn.extend_from_slice(b"{\"v\":1,\"seq\":99,\"kind\":\"res");
    std::fs::write(&path, &torn).unwrap();
    let read = journal::read(&path).unwrap();
    assert!(read.torn);
    assert_eq!(read.records.last().unwrap()["kind"], "result");
    assert_eq!(std::fs::read(&path).unwrap(), torn, "the reader never rewrites the file");
    // A line whose checksum does not match ends the valid part.
    let mut forged = before.clone();
    forged.extend_from_slice(b"{\"v\":1,\"seq\":5,\"kind\":\"end\",\"crc\":\"0000000000000000\"}\n");
    std::fs::write(&path, &forged).unwrap();
    let read = journal::read(&path).unwrap();
    assert_eq!(read.invalid, Some(read.records.len() + 1));
}

/// Stand in only for inference. The child reaches the real delegate dispatcher
/// and its restricted tool set before the parent kills the whole test process.
struct WaitingExplorer;

impl crate::jobs_host::Callable for WaitingExplorer {
    fn identity(&self) -> u64 { 8 }
    fn call<'a>(&'a self, args: Vec<Value>, _: serde_json::Map<String, Value>, _: crate::jobs_host::Scope) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            use std::io::Write as _;
            assert!(args[1].to_string().contains("Locate constant"));
            assert!(args[2].to_string().contains("read_file"));
            assert!(!args[2].to_string().contains("write_file"));
            println!("READY explore");
            std::io::stdout().flush().unwrap();
            std::thread::sleep(std::time::Duration::from_secs(60));
            unreachable!()
        })
    }
    fn call_sync(&self, _: Vec<Value>, _: serde_json::Map<String, Value>) -> JR<Value> { unreachable!() }
}

#[test]
fn interrupted_delegate_after_sigkill_keeps_external_edits_visible() {
    let dir = Temp::new("kill-explorer");
    write(&dir.0, "main.py", "constant = 15");
    let lines = kill_after("explore", &dir.0, |line| line == "READY explore");
    assert_eq!(lines.last().unwrap(), "READY explore");
    let path = dir.0.join(journal::DIR).join("child-job.jsonl");
    let load = || journal::interrupted_snapshot(&dir.0, std::fs::File::open(&path).unwrap(), "job").unwrap();
    let snapshot = load();
    assert_eq!(snapshot["changed"], json!([]));
    assert_eq!(snapshot["damaged"], false);
    assert_eq!(snapshot["uncertain"], 0);
    assert_eq!(snapshot["interrupted_explorations"], 1);
    write(&dir.0, "main.py", "constant = 37");
    assert_eq!(load()["changed"], json!(["main.py"]));
    assert_eq!(read(&dir.0, "main.py").unwrap(), "constant = 37");
}

/// The child half of the SIGKILL tests: does nothing unless the parent set the variables.
#[test]
#[ignore]
fn kill_child() {
    use std::io::Write as _;
    let (Ok(mode), Ok(root)) = (std::env::var("EARENDEL_JOURNAL_CHILD"), std::env::var("EARENDEL_JOURNAL_ROOT")) else { return };
    let root = PathBuf::from(root);
    if mode.starts_with("builder") {
        builder_restart::run(&root, &mode, None);
        unreachable!();
    }
    if mode == "explore" {
        let ws = RustWs::open(&root, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
        let cancel = Flag::default();
        let mut h = host(&ws, &cancel);
        h.chat = Some(&WaitingExplorer);
        let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs { delegate: true, ..ClassAttrs::default() },
            JobsConfig::default(), json!({"request":"Inspect the code","runtime":"python","role":"development","needs_launch":false,"limit_s":3600}),
            s("fixture-model"), Value::Null);
        let opened = Journal::start(&root, "child-job", json!({"chat_id":"job","request":"Inspect the code"}), &journal::manifest_of(&ws).unwrap()).unwrap();
        job.attach_journal(std::sync::Arc::new(opened));
        crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(80);
        let _ = crate::bridge::block_on(job.guarded_call(&h, "delegate", &json!({"kind":"explore","task":"Locate constant"}), 1)).unwrap();
        unreachable!();
    }
    if mode == "finish" {
        let ws = RustWs::open(&root, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
        let cancel = Flag::default();
        let h = host(&ws, &cancel);
        let request = "Read the constant in main.py";
        let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(),
            JobsConfig::default(), json!({"request":request,"runtime":"python","role":"development","run_only":true,"needs_launch":false,"limit_s":3600}),
            s("fixture-model"), Value::Null);
        let opened = Journal::start(&root, "child-job", json!({"chat_id":"job","request":request}), &journal::manifest_of(&ws).unwrap()).unwrap();
        job.attach_journal(std::sync::Arc::new(opened));
        crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(80);
        let (source, _) = crate::bridge::block_on(job.guarded_call(&h, "read_file", &json!({"path":"main.py"}), 1)).unwrap();
        assert_eq!(source["ok"], true, "{source}");
        let (result, delivery) = crate::bridge::block_on(job.guarded_call(&h, "finish", &json!({"summary":"The constant is 15."}), 2)).unwrap();
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(delivery.unwrap()["ok"], true);
        println!("READY finish");
        std::io::stdout().flush().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(60));
        unreachable!();
    }
    let opened = Journal::start(&root, "child-job", json!({"request": "probe"}), &Default::default()).unwrap();
    let mut out = std::io::stdout();
    match mode.as_str() {
        "intent" => {
            let call = opened.intent(1, "write_file", &json!({"path": "a.py", "content": "x"}));
            writeln!(out, "READY {}", call.call_id).unwrap();
        }
        _ => {
            for n in 1..=200i64 {
                let call = opened.intent(n, "run_command", &json!({"command": "true"}));
                writeln!(out, "ACK {}", opened.last_seq()).unwrap();
                opened.result(&call, &json!({"ok": true, "exit_code": 0}), None, None);
                writeln!(out, "ACK {}", opened.last_seq()).unwrap();
                out.flush().unwrap();
            }
            writeln!(out, "DONE").unwrap();
        }
    }
    out.flush().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(60));
}

/// Start `kill_child` in `mode`, read its lines until `stop` says so, then SIGKILL it.
fn kill_after(mode: &str, root: &Path, mut stop: impl FnMut(&str) -> bool) -> Vec<String> {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "journal_tests::kill_child", "--ignored", "--nocapture", "--test-threads=1"])
        .env("EARENDEL_JOURNAL_CHILD", mode)
        .env("EARENDEL_JOURNAL_ROOT", root)
        .stdout(Stdio::piped())
        .stderr(if mode.starts_with("builder") || mode == "finish" { Stdio::inherit() } else { Stdio::null() })
        .spawn()
        .unwrap();
    let mut lines = Vec::new();
    let reader = BufReader::new(child.stdout.take().unwrap());
    for line in reader.lines() {
        // libtest prints "test journal_tests::kill_child ... " before the child's first line.
        let line = line.unwrap();
        let line = ["READY ", "ACK ", "DONE"].iter().filter_map(|m| line.find(m)).min().map_or(line.clone(), |i| line[i..].to_string());
        let done = stop(&line);
        lines.push(line);
        if done {
            break;
        }
    }
    // SAFETY-free: kill(2) through std is SIGKILL on Unix.
    child.kill().unwrap();
    let status = child.wait().unwrap();
    use std::os::unix::process::ExitStatusExt as _;
    assert_eq!(status.signal(), Some(libc::SIGKILL));
    lines
}

#[test]
fn sigkill_after_applied_finish_before_end_requires_review_without_claiming_delivery() {
    let dir = Temp::new("finish-before-end");
    write(&dir.0, "main.py", "constant = 15");
    let lines = kill_after("finish", &dir.0, |line| line == "READY finish");
    assert_eq!(lines.last().unwrap(), "READY finish");
    let file = std::fs::File::open(dir.0.join(journal::DIR).join("child-job.jsonl")).unwrap();
    let facts = journal::interrupted_snapshot(&dir.0, file, "job").unwrap();
    assert_eq!(facts["delivered"], false);
    assert_eq!(facts["uncertain"], 1);
    assert!(facts.get("resume_guard").is_none());
    assert_eq!(read(&dir.0, "main.py").as_deref(), Some("constant = 15"));
}

#[test]
fn interrupted_snapshot_distinguishes_refused_finish_and_confirmed_delivery() {
    let dir = Temp::new("refused-finish");
    let j = Journal::start(&dir.0, "job", json!({"chat_id":"job","request":"probe"}), &Default::default()).unwrap();
    let load = || journal::interrupted_snapshot(&dir.0, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
    let declined = j.intent(1, "finish", &json!({"summary":"Draft"}));
    j.result(&declined, &json!({"ok":false,"stage":"mandatory_checks"}), None, None);
    assert_eq!(load()["uncertain"], 0);
    assert!(load()["resume_guard"].is_object());
    let applied = j.intent(2, "finish", &json!({"summary":"Done"}));
    j.result(&applied, &json!({"ok":true,"verified":false}), None, None);
    j.end("delivered", &Value::Null, Some(&Default::default()));
    assert_eq!(load()["delivered"], true);
    assert_eq!(load()["uncertain"], 0);
    assert!(load().get("resume_guard").is_none());
}

#[test]
fn sigkill_between_intent_and_result_leaves_the_intent_open() {
    let t = Temp::new("kill-intent");
    let lines = kill_after("intent", &t.0, |line| line.starts_with("READY"));
    let call_id = lines.last().unwrap().trim_start_matches("READY ").to_string();
    let path = t.0.join(journal::DIR).join("child-job.jsonl");
    let read = journal::read(&path).unwrap();
    assert!(!read.torn && read.invalid.is_none());
    assert_eq!(read.records.last().unwrap()["kind"], "intent");
    let open = journal::open_intents(&read.records);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0]["call_id"], json!(call_id));
    let inspected = journal::inspect(&path).unwrap();
    assert_eq!(inspected["open_intents"][0]["call_id"], json!(call_id));
    assert_eq!(inspected["ended"], json!(false));
}

#[test]
fn two_hundred_fsynced_appends_survive_sigkill() {
    let t = Temp::new("kill-appends");
    let mut acked = 0u64;
    // Kill while the child is still appending: after the 300th acknowledged line of 400.
    kill_after("appends", &t.0, |line| {
        if let Some(n) = line.strip_prefix("ACK ") {
            acked = n.parse().unwrap();
        }
        acked >= 300 || line == "DONE"
    });
    let read = journal::read(&t.0.join(journal::DIR).join("child-job.jsonl")).unwrap();
    assert!(read.invalid.is_none());
    let seqs: Vec<u64> = read.records.iter().map(|r| r["seq"].as_u64().unwrap()).collect();
    assert_eq!(seqs, (1..=seqs.len() as u64).collect::<Vec<_>>());
    assert!(seqs.len() as u64 >= acked, "every acknowledged line is there: {} < {acked}", seqs.len());
}

fn restore(root: &Path, job_id: &str) -> Result<Value, Refusal> {
    let mut ws = earendel_sandbox::Workspace::new(root, &config()).unwrap();
    journal::restore(root, job_id, &mut ws)
}

#[test]
fn review_lists_the_last_jobs_files_with_diffs_and_restore_undoes_it() {
    let t = Temp::new("restore-one");
    write(&t.0, "main.py", "a = 1\nb = 2\n");
    write(&t.0, "old.py", "VECCHIO = True\n");
    write(&t.0, "untouched.py", "pass\n");
    let job_id = run_job(
        &t.0,
        &[
            ("apply_edit", json!({"path": "main.py", "old": "b = 2", "new": "b = 3"})),
            ("write_file", json!({"path": "new.py", "content": "NUOVO = 1\n"})),
            ("delete_file", json!({"path": "old.py"})),
        ],
    );
    let review = journal::review(&t.0).unwrap();
    assert_eq!(review["job_id"], json!(job_id));
    assert_eq!(review["restorable"], json!(true), "{review}");
    let files: Vec<(&str, &str)> = review["files"].as_array().unwrap().iter().map(|f| (f["path"].as_str().unwrap(), f["op"].as_str().unwrap())).collect();
    assert_eq!(files, [("main.py", "modified"), ("new.py", "added"), ("old.py", "deleted")]);
    let main = &review["files"][0];
    assert_eq!((main["plus"].clone(), main["minus"].clone()), (json!(1), json!(1)));
    assert!(main["diff"].as_str().unwrap().contains("-b = 2\n+b = 3\n"), "{}", main["diff"]);
    assert_eq!(review["files"][2]["minus"], json!(1));

    let restored = restore(&t.0, &job_id).unwrap();
    assert_eq!(restored["job_id"], json!(job_id));
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("a = 1\nb = 2\n"));
    assert_eq!(read(&t.0, "old.py").as_deref(), Some("VECCHIO = True\n"));
    assert_eq!(read(&t.0, "new.py"), None);
    assert_eq!(read(&t.0, "untouched.py").as_deref(), Some("pass\n"));
    // Restored jobs leave the review; nothing earlier is left to undo.
    let after = journal::review(&t.0).unwrap();
    assert_eq!(after["job_id"], Value::Null);
    assert_eq!(after["files"], json!([]));
    assert!(matches!(restore(&t.0, &job_id), Err(Refusal::NotLastJob)));
    // The restore is recorded beside the journal, which stays as the job left it.
    assert!(t.0.join(journal::DIR).join(format!("{job_id}.restored.json")).is_file());
    assert_eq!(records(&t.0, &job_id).last().unwrap()["kind"], "end");
}

#[test]
fn restore_after_two_jobs_goes_back_one_job_at_a_time() {
    let t = Temp::new("restore-two");
    write(&t.0, "main.py", "v = 0\n");
    let first = run_job(&t.0, &[("write_file", json!({"path": "main.py", "content": "v = 1\n"}))]);
    let second = run_job(
        &t.0,
        &[("write_file", json!({"path": "main.py", "content": "v = 2\n"})), ("write_file", json!({"path": "extra.py", "content": "E = 1\n"}))],
    );
    assert!(second > first, "job ids sort by start");
    assert_eq!(journal::review(&t.0).unwrap()["job_id"], json!(second));
    // Only the last job can be restored.
    assert!(matches!(restore(&t.0, &first), Err(Refusal::NotLastJob)));
    restore(&t.0, &second).unwrap();
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("v = 1\n"));
    assert_eq!(read(&t.0, "extra.py"), None);
    let review = journal::review(&t.0).unwrap();
    assert_eq!(review["job_id"], json!(first));
    assert_eq!(review["files"][0]["path"], "main.py");
    restore(&t.0, &first).unwrap();
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("v = 0\n"));
}

#[test]
fn restore_is_refused_when_a_file_changed_outside_arc() {
    let t = Temp::new("restore-outside");
    write(&t.0, "main.py", "v = 0\n");
    write(&t.0, "other.py", "o = 0\n");
    let job_id = run_job(
        &t.0,
        &[("write_file", json!({"path": "main.py", "content": "v = 1\n"})), ("write_file", json!({"path": "other.py", "content": "o = 1\n"}))],
    );
    // The person edits one of the job's files after the job.
    write(&t.0, "main.py", "v = 1  # mia modifica\n");
    let review = journal::review(&t.0).unwrap();
    assert_eq!(review["restorable"], json!(false));
    assert_eq!(review["changed_outside"], json!(["main.py"]));
    match restore(&t.0, &job_id) {
        Err(Refusal::ChangedOutside(paths)) => assert_eq!(paths, ["main.py"]),
        other => panic!("expected a refusal, got {other:?}"),
    }
    // Nothing was touched: not even the file the person did not edit.
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("v = 1  # mia modifica\n"));
    assert_eq!(read(&t.0, "other.py").as_deref(), Some("o = 1\n"));
    // A file the job never touched may change freely.
    write(&t.0, "main.py", "v = 1\n");
    write(&t.0, "unrelated.py", "u = 1\n");
    restore(&t.0, &job_id).unwrap();
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("v = 0\n"));
    assert_eq!(read(&t.0, "unrelated.py").as_deref(), Some("u = 1\n"));
}

fn sandbox(root: &Path) -> earendel_sandbox::Workspace {
    earendel_sandbox::Workspace::new(root, &config()).unwrap()
}

/// Hermes study, point 6: a file changed outside Arc no longer blocks the whole undo when the
/// person asks to skip it; it stays as it is and is listed.
#[test]
fn undo_can_skip_the_files_changed_outside_arc_and_lists_them() {
    let t = Temp::new("restore-skip");
    write(&t.0, "main.py", "v = 0\n");
    write(&t.0, "other.py", "o = 0\n");
    let job_id = run_job(
        &t.0,
        &[("write_file", json!({"path": "main.py", "content": "v = 1\n"})), ("write_file", json!({"path": "other.py", "content": "o = 1\n"}))],
    );
    write(&t.0, "main.py", "v = 1  # mia modifica\n");
    let review = journal::review(&t.0).unwrap();
    assert_eq!((review["restorable"].clone(), review["restorable_skipping"].clone()), (json!(false), json!(true)), "{review}");
    let restored = journal::restore_files(&t.0, &job_id, &mut sandbox(&t.0), true).unwrap();
    assert_eq!(restored["skipped"], json!(["main.py"]));
    assert_eq!(restored["restored"], json!([{"path": "other.py", "op": "reverted"}]));
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("v = 1  # mia modifica\n"), "the person's edit stays");
    assert_eq!(read(&t.0, "other.py").as_deref(), Some("o = 0\n"));
    // Without the skip it is still refused, touching nothing.
    let t2 = Temp::new("restore-skip-strict");
    write(&t2.0, "main.py", "v = 0\n");
    let only = run_job(&t2.0, &[("write_file", json!({"path": "main.py", "content": "v = 1\n"}))]);
    write(&t2.0, "main.py", "v = 2\n");
    assert!(matches!(journal::restore_files(&t2.0, &only, &mut sandbox(&t2.0), true), Err(Refusal::ChangedOutside(_))), "nothing left to put back");
    assert_eq!(read(&t2.0, "main.py").as_deref(), Some("v = 2\n"));
}

/// The undo keeps what the files were, so it can be redone; a job after the undo blocks the redo.
#[test]
fn an_undo_can_be_redone_until_another_job_runs() {
    let t = Temp::new("redo");
    write(&t.0, "main.py", "v = 0\n");
    write(&t.0, "old.py", "VECCHIO = 1\n");
    let job_id = run_job(
        &t.0,
        &[
            ("write_file", json!({"path": "main.py", "content": "v = 1\n"})),
            ("write_file", json!({"path": "new.py", "content": "N = 1\n"})),
            ("delete_file", json!({"path": "old.py"})),
        ],
    );
    restore(&t.0, &job_id).unwrap();
    let review = journal::review(&t.0).unwrap();
    assert_eq!(review["redo"]["job_id"], json!(job_id), "{review}");
    assert_eq!(review["redo"]["request"], json!("Correggi il programma."));
    assert!(matches!(journal::redo(&t.0, "altro-lavoro", &mut sandbox(&t.0)), Err(Refusal::NothingToRedo)));
    let redone = journal::redo(&t.0, &job_id, &mut sandbox(&t.0)).unwrap();
    assert_eq!(redone["job_id"], json!(job_id));
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("v = 1\n"));
    assert_eq!(read(&t.0, "new.py").as_deref(), Some("N = 1\n"));
    assert_eq!(read(&t.0, "old.py"), None);
    let review = journal::review(&t.0).unwrap();
    assert_eq!((review["job_id"].clone(), review["redo"].clone()), (json!(job_id), Value::Null), "the job is undoable again");
    // Undo again, then a new job: the redo would overwrite it, so it is no longer offered.
    restore(&t.0, &job_id).unwrap();
    run_job(&t.0, &[("write_file", json!({"path": "main.py", "content": "v = 5\n"}))]);
    assert_eq!(journal::review(&t.0).unwrap()["redo"], Value::Null);
    assert!(matches!(journal::redo(&t.0, &job_id, &mut sandbox(&t.0)), Err(Refusal::NewerJob)));
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("v = 5\n"));
}

/// An earlier job is undone with every job after it, newest first; a stale screen undoes nothing.
#[test]
fn an_earlier_job_is_undone_after_the_newer_ones_in_order() {
    let t = Temp::new("restore-through");
    write(&t.0, "main.py", "v = 0\n");
    let first = run_job(&t.0, &[("write_file", json!({"path": "main.py", "content": "v = 1\n"}))]);
    let second = run_job(&t.0, &[("write_file", json!({"path": "main.py", "content": "v = 2\n"}))]);
    let third = run_job(&t.0, &[("write_file", json!({"path": "extra.py", "content": "E = 1\n"}))]);
    let history: Vec<Value> = journal::review(&t.0).unwrap()["history"].as_array().unwrap().iter().map(|j| j["job_id"].clone()).collect();
    assert_eq!(history, [json!(third), json!(second), json!(first)]);
    assert!(matches!(journal::restore_through(&t.0, &first, &second, &mut sandbox(&t.0), false), Err(Refusal::NotLastJob)), "stale screen");
    assert_eq!(read(&t.0, "extra.py").as_deref(), Some("E = 1\n"));
    let result = journal::restore_through(&t.0, &second, &third, &mut sandbox(&t.0), false).unwrap();
    let undone: Vec<Value> = result["undone"].as_array().unwrap().iter().map(|r| r["job_id"].clone()).collect();
    assert_eq!(undone, [json!(third), json!(second)]);
    assert_eq!(result["stopped"], Value::Null);
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("v = 1\n"));
    assert_eq!(read(&t.0, "extra.py"), None);
    assert_eq!(journal::review(&t.0).unwrap()["job_id"], json!(first));
}

/// Old journals go (by count or size), with the blobs nothing names any more; the newest never.
#[test]
fn old_journals_are_pruned_but_never_the_newest() {
    let t = Temp::new("prune");
    write(&t.0, "main.py", "v = 0\n");
    let ids: Vec<String> = (1..=4).map(|i| run_job(&t.0, &[("write_file", json!({"path": "main.py", "content": format!("v = {i}\n")}))])).collect();
    let blobs = |root: &Path| std::fs::read_dir(root.join(".earendel/journal/blobs")).unwrap().count();
    let before = blobs(&t.0);
    let removed = journal::prune(&t.0, 2, journal::KEEP_BYTES).unwrap();
    assert_eq!(removed, ids[..2].to_vec());
    assert!(blobs(&t.0) < before, "the first versions' blobs went with their journals");
    assert_eq!(journal::review(&t.0).unwrap()["job_id"], json!(ids[3]));
    restore(&t.0, &ids[3]).unwrap();
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("v = 3\n"), "what is kept still undoes");
    let removed = journal::prune(&t.0, 0, 0).unwrap();
    assert_eq!(removed, vec![ids[2].clone()]);
    assert!(t.0.join(journal::DIR).join(format!("{}.jsonl", ids[3])).is_file(), "the newest job stays");
    assert!(journal::prune(&t.0, 0, 0).unwrap().is_empty());
}

#[test]
fn a_job_without_a_journal_runs_unchanged() {
    // No journal attached (the bridge and the differentials): guarded_call writes nothing under
    // .earendel/journal.
    let t = Temp::new("off");
    let ws = RustWs::open(&t.0, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel);
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), json!({"request": "r", "runtime": "python"}), s("m"), Value::Null);
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let (result, _) = crate::bridge::block_on(job.guarded_call(&h, "write_file", &json!({"path": "a.py", "content": "x\n"}), 1)).unwrap();
    assert_eq!(result["ok"], json!(true));
    assert!(!t.0.join(journal::DIR).exists());
}

/// Measurement probe (design §5: fsync per side-effecting call below 5 ms on the internal SSD):
/// `cargo test -p earendel-job journal_tests::fsync_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn fsync_cost() {
    let t = Temp::new("fsync-cost");
    let opened = Journal::start(&t.0, &journal::new_job_id(), json!({}), &Default::default()).unwrap();
    let mut costs = Vec::new();
    for n in 1..=200 {
        let started = std::time::Instant::now();
        let call = opened.intent(n, "write_file", &json!({"path": "a.py", "content": "x"}));
        opened.result(&call, &json!({"ok": true}), None, None);
        costs.push(started.elapsed().as_secs_f64() * 1000.0 / 2.0);
    }
    costs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!("fsynced append ms: median {:.3}, p95 {:.3}, max {:.3}", costs[100], costs[190], costs[199]);
}

/// 2026-10-30 live test: one request left two journals 30 ms apart (same request_sha256), because
/// the host builds the job twice — once to validate the request, once to run it — and the journal
/// opened at construction. It now opens when the job runs, once.
#[test]
fn a_job_built_twice_and_run_once_writes_one_journal() {
    let t = Temp::new("built-twice");
    let root = t.0.as_path();
    write(root, "main.py", "print('ciao')\n");
    let ws = RustWs::open(root, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
    let contract = json!({"request": "Fai un gioco.", "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600});
    let fields = json!({"model": "m", "request": contract["request"], "route": "developer"});
    let build = || {
        let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), contract.clone(), s("m"), Value::Null);
        job.defer_journal(fields.clone());
        job
    };
    let _validated = build();
    let run = build();
    run.open_journal(&ws);
    run.open_journal(&ws);
    let journals: Vec<_> = std::fs::read_dir(root.join(journal::DIR)).unwrap().filter_map(Result::ok).filter(|e| e.path().extension().is_some_and(|x| x == "jsonl")).collect();
    assert_eq!(journals.len(), 1, "{journals:?}");
    assert!(run.journal().is_some());
}

/// 2026-11-30: `job_start` names the job's chat, so the app's side panel can list one chat's jobs
/// (its Background activity is the open chat's); a job without a chat writes none.
#[test]
fn job_start_names_the_chat() {
    let t = Temp::new("chat-id");
    let root = t.0.as_path();
    let ws = RustWs::open(root, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
    let contract = json!({"request": "Fai un gioco.", "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600});
    for chat in ["0dbed5f6-8bca-43c0-83af-ae69dade3410", ""] {
        let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), contract.clone(), s("m"), Value::Null);
        job.with_state(|st| st.tl.chat_id = chat.into());
        job.defer_journal(json!({"model": "m", "request": contract["request"], "route": "developer"}));
        job.open_journal(&ws);
        let read = journal::read(job.journal().unwrap().path()).unwrap();
        let start = read.records.iter().find(|r| r["kind"] == "job_start").unwrap();
        if chat.is_empty() { assert!(start.get("chat_id").is_none(), "{start}") } else { assert_eq!(start["chat_id"], json!(chat), "{start}") }
    }
}

/// 2026-11-01: the brief, its pieces and the parts note are in the journal as soon as the brief is
/// ready, before any helper or Arc's first tool call, not only at the end of the job.
#[test]
fn the_plan_is_journaled_before_the_first_call() {
    let t = Temp::new("plan");
    let opened = Journal::start(&t.0, &journal::new_job_id(), json!({}), &Default::default()).unwrap();
    let brief = json!({"goal": "Tre strumenti", "parts": [{"goal": "A", "files": ["a.py", "tests/test_a.py"], "check": ""}, {"goal": "B", "files": ["b.py", "tests/test_b.py"], "check": ""}]});
    opened.plan(&brief, crate::developer_builder::parts_note_for(&brief, true).as_deref(), true);
    let call = opened.intent(1, "delegate", &json!({"kind": "build", "task": "A", "files": ["a.py"]}));
    opened.result(&call, &json!({"ok": true}), None, None);
    let read = journal::read(opened.path()).unwrap();
    let kinds: Vec<&str> = read.records.iter().map(|r| r["kind"].as_str().unwrap()).collect();
    let plan = kinds.iter().position(|k| *k == "plan").expect("a plan record");
    assert!(plan < kinds.iter().position(|k| *k == "intent").unwrap(), "{kinds:?}");
    let row = &read.records[plan];
    assert_eq!(row["goal"], "Tre strumenti");
    assert_eq!(row["parts"].as_array().unwrap().len(), 2);
    assert_eq!(row["host_builds"], true);
    assert!(row["parts_note"].as_str().unwrap().contains("Subagents build these pieces now"));
    assert!(read.invalid.is_none() && !read.torn);
}

/// The live view's events, in order.
#[derive(Default)]
struct Sink(std::sync::Mutex<Vec<(String, Value)>>);

impl crate::jobs_host::Callable for Sink {
    fn identity(&self) -> u64 {
        7
    }
    fn call<'a>(&'a self, args: Vec<Value>, kwargs: serde_json::Map<String, Value>, _scope: crate::jobs_host::Scope) -> Fut<'a, JR<Value>> {
        Box::pin(async move { self.call_sync(args, kwargs) })
    }
    fn call_sync(&self, args: Vec<Value>, _kwargs: serde_json::Map<String, Value>) -> JR<Value> {
        self.0.lock().unwrap().push((args[0].as_str().unwrap_or("").to_string(), args[1].clone()));
        Ok(Value::Null)
    }
}

/// Hermes study 2026-11-01, point 2: each change's step carries its diff, and that diff is the one
/// between the journal's own copies of the file before and after the call.
#[test]
fn each_changing_call_sends_the_diff_between_its_blobs() {
    let tmp = Temp::new("call-diff");
    let root = &tmp.0;
    write(root, "main.py", "a = 1\nb = 2\nprint(a + b)\n");
    let ws = RustWs::open(root, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let sink = Sink::default();
    let mut h = host(&ws, &cancel);
    h.live_sink = Some(&sink);
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), json!({"request": "x", "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600}), s("fixture-model"), Value::Null);
    let opened = journal::begin(&ws, json!({"request": "x"})).expect("journal");
    job.attach_journal(opened.clone());
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let calls = [
        ("apply_edit", json!({"path": "main.py", "old": "b = 2\n", "new": "b = 20\nc = 3\n"})),
        ("read_file", json!({"path": "main.py"})),
        ("write_file", json!({"path": "nuovo.py", "content": "x = 1\n"})),
        ("apply_edit", json!({"path": "main.py", "old": "c = 3\n", "new": ""})),
    ];
    for (turn, (name, arguments)) in calls.iter().enumerate() {
        let (result, _) = crate::bridge::block_on(job.guarded_call(&h, name, arguments, turn as i64 + 1)).unwrap();
        assert_eq!(result["ok"], json!(true), "{name}: {result}");
    }
    let events = sink.0.lock().unwrap().clone();
    let rows: Vec<&Value> = events.iter().filter(|(k, _)| k == "call").map(|(_, v)| v).collect();
    let diffs: Vec<&Value> = events.iter().filter(|(k, _)| k == "diff").map(|(_, v)| v).collect();
    assert_eq!((rows.len(), diffs.len()), (4, 3), "the read changes nothing: {events:?}");
    // Each diff names its row, and comes right after it.
    for (i, (kind, value)) in events.iter().enumerate().filter(|(_, (k, _))| k == "diff") {
        assert_eq!(kind, "diff");
        assert_eq!(events[i - 1].1["call_id"], value["call_id"]);
    }
    // The diff is the one between the blobs the journal keeps: before and after of every call.
    let records = journal::read(opened.path()).unwrap().records;
    let blobs = root.join(journal::DIR).join("blobs");
    for diff in &diffs {
        let call_id = diff["call_id"].as_str().unwrap().split(':').nth(1).unwrap().to_string();
        let files = diff["files"].as_array().unwrap();
        let recorded: Vec<&Value> = records.iter().filter(|r| r["kind"] == "file" && r["call_id"] == json!(call_id)).collect();
        assert_eq!(files.len(), recorded.len());
        for (file, record) in files.iter().zip(recorded) {
            let text = |sha: &Value| sha.as_str().map(|d| std::fs::read_to_string(blobs.join(d)).expect("blob kept")).unwrap_or_default();
            let (a, b) = (text(&record["before_sha256"]), text(&record["after_sha256"]));
            let lines = |t: &str| t.split_inclusive('\n').map(str::to_string).collect::<Vec<_>>();
            let path = file["path"].as_str().unwrap();
            let options = pycompat::difflib::UnifiedOptions { fromfile: &format!("a/{path}"), tofile: &format!("b/{path}"), ..Default::default() };
            let expected: String = pycompat::difflib::unified_diff(&lines(&a), &lines(&b), &options).concat();
            assert_eq!(file["diff"], json!(expected), "{call_id} {path}");
        }
    }
    assert_eq!(diffs[0]["files"][0]["diff"], json!("--- a/main.py\n+++ b/main.py\n@@ -1,3 +1,4 @@\n a = 1\n-b = 2\n+b = 20\n+c = 3\n print(a + b)\n"));
    assert_eq!((diffs[0]["files"][0]["plus"].clone(), diffs[0]["files"][0]["minus"].clone()), (json!(2), json!(1)));
    assert_eq!((diffs[1]["files"][0]["path"].clone(), diffs[1]["files"][0]["op"].clone(), diffs[1]["files"][0]["plus"].clone()), (json!("nuovo.py"), json!("added"), json!(1)));
    assert_eq!(diffs[2]["files"][0]["diff"], json!("--- a/main.py\n+++ b/main.py\n@@ -1,4 +1,3 @@\n a = 1\n b = 20\n-c = 3\n print(a + b)\n"));
}

/// Defect 5 (lavori-veloci, 2026-11-24): the reuse of the prompt cache between a job's model calls
/// was visible only in llama-server's log. Each model turn is journaled with the prompt tokens it
/// read, those reused from the cache, and its output; an engine that does not report the reuse
/// leaves it null, never 0.
#[test]
fn each_model_turn_is_journaled_with_its_reused_prompt_tokens() {
    let t = Temp::new("model-calls");
    let opened = Journal::start(&t.0, &journal::new_job_id(), json!({}), &Default::default()).unwrap();
    opened.model_call(1, "actor", &json!({"prompt_eval_count": 7567, "prompt_eval_duration": 67_058_000_000_i64, "eval_count": 35, "eval_duration": 1_697_000_000}));
    opened.model_call(2, "actor", &json!({"prompt_eval_count": 87, "prompt_cached_count": 7480, "prompt_eval_duration": 900_000_000, "eval_count": 1322, "eval_duration": 60_000_000_000_i64}));
    let read = journal::read(opened.path()).unwrap();
    let rows: Vec<&Value> = read.records.iter().filter(|r| r["kind"] == "model").collect();
    assert_eq!(rows.len(), 2, "{:?}", read.records);
    assert_eq!((rows[0]["turn"].clone(), rows[0]["role"].clone()), (json!(1), json!("actor")));
    assert_eq!(rows[0]["prompt_tokens"], json!(7567));
    assert_eq!(rows[0]["cached_tokens"], Value::Null, "not reported is not zero");
    assert_eq!(rows[0]["prompt_s"], json!(67.06));
    assert_eq!((rows[1]["prompt_tokens"].clone(), rows[1]["cached_tokens"].clone(), rows[1]["output_tokens"].clone()), (json!(87), json!(7480), json!(1322)));
    assert!(read.invalid.is_none() && !read.torn);
}

/// tempi-lavori (2026-11-24): 18 jobs, 32 min of finishes refused with `reason: null` in the journal,
/// 23 in a row in the turbine job; the refusal's stage was dropped. Every refused result keeps its
/// stage and its reason.
#[test]
fn a_refused_finish_keeps_its_stage_and_reason_in_the_journal() {
    let t = Temp::new("refusals");
    let opened = Journal::start(&t.0, &journal::new_job_id(), json!({}), &Default::default()).unwrap();
    let call = opened.intent(3, "finish", &json!({"summary": "done"}));
    opened.result(&call, &json!({"ok": false, "verified": false, "stage": "checker", "reason": "target_not_found"}), None, None);
    let call = opened.intent(4, "finish", &json!({"summary": "done"}));
    opened.result(&call, &json!({"ok": false, "verified": false, "stage": "mandatory_checks", "checks": []}), None, None);
    let read = journal::read(opened.path()).unwrap();
    let rows: Vec<&Value> = read.records.iter().filter(|r| r["kind"] == "result").collect();
    assert_eq!((rows[0]["stage"].clone(), rows[0]["reason"].clone()), (json!("checker"), json!("target_not_found")), "{:?}", rows[0]);
    assert_eq!((rows[1]["stage"].clone(), rows[1]["reason"].clone()), (json!("mandatory_checks"), json!("mandatory_checks")), "{:?}", rows[1]);
}

/// collaudo-app, build 8: the checker's input files were deleted after its run and the review's verdict
/// was in no journal record, so nobody could see why a correct CSV program was refused or a verified
/// page went out «con riserve». The contract (with the files it gives), the rework decisions and the
/// review's outcome are journaled.
#[test]
fn the_contract_the_rework_decisions_and_the_review_outcome_are_journaled() {
    let t = Temp::new("visible");
    let opened = Journal::start(&t.0, &journal::new_job_id(), json!({}), &Default::default()).unwrap();
    let contract = json!({"kind": "cli", "checks": [{"given": {"files": [{"name": "spese.csv", "text": "data,categoria,importo\n"}]}}]});
    for row in [json!({"phase": "contract", "ok": true, "contract": contract, "model": "qwen3.6:35b-coding"}),
                json!({"phase": "rework_declined", "stage": "checker", "why": "not_actionable"}),
                json!({"phase": "review_skipped", "reason": "observed_pass"}),
                json!({"phase": "review_insufficient", "step": 3})] {
        opened.check(None, &row);
    }
    let read = journal::read(opened.path()).unwrap();
    let stages: Vec<String> = read.records.iter().filter(|r| r["kind"] == "check").map(|r| r["stage"].as_str().unwrap_or("").to_string()).collect();
    assert_eq!(stages, ["contract", "rework_declined", "review_skipped", "review_insufficient"]);
    assert!(read.records.iter().any(|r| r["evidence"].to_string().contains("data,categoria,importo")));
}



/// collaudo-app, build 12: the model's node:test file started its server and never closed it; every test
/// passed and `node --test` then hung until the 120 s timeout, four times (now --test-force-exit). The model read «timed out»
/// as a failing server and rewrote working code for 25 minutes. Node's runner ends once the tests end.
#[test]
fn node_tests_that_leave_a_server_open_still_finish() {
    if earendel_sandbox::workspace::which("node").is_none() {
        eprintln!("SKIPPED: node unavailable");
        return;
    }
    let temp = Temp::new("node-open-server");
    let root = temp.0.join("project");
    write(&root, "main.js", "module.exports = (a, b) => a + b;\n");
    write(&root, "somma.test.js", "const test = require('node:test');\nconst assert = require('node:assert');\nconst http = require('http');\nconst somma = require('./main.js');\nhttp.createServer((q, r) => r.end('ok')).listen(Number((process.env.EARENDEL_TEST_PORTS || '0').split(',')[0]), '127.0.0.1');\ntest('somma', () => assert.strictEqual(somma(3, 4), 7));\n");
    let cancel = earendel_sandbox::exec::Event::new();
    let ws = RustWs::open(&root, &config(), None, cancel.clone()).unwrap();
    let started = std::time::Instant::now();
    let result = crate::bridge::block_on(ws.run(s("node_test"), s("somma.test.js"), Value::Null, json!(60))).unwrap();
    if result["reason"] == "node_test_requires_isolation_none" {
        eprintln!("SKIPPED: node test isolation unsupported");
        return;
    }
    assert_eq!(result["ok"], json!(true), "{result}");
    assert!(started.elapsed().as_secs() < 30, "finished when the tests did: {:?}", started.elapsed());
}

/// Founder decision 2026-11-26: in the protected terminal a command may write anywhere in the
/// project, and «Review or undo» keeps working by comparing the project before and after each
/// command: what a command created or changed (a picture too) is among the job's changes like
/// a file written with write_file, and the undo takes it away.
#[test]
fn files_a_command_wrote_are_in_the_review_and_are_undone() {
    let t = Temp::new("command-files");
    write(&t.0, "main.py", "print('v1')\n");
    std::fs::write(t.0.join("logo.png"), [0x89u8, b'P', b'N', b'G', 0, 1]).unwrap();
    let ws = RustWs::open_at(&t.0, &config(), None, earendel_sandbox::exec::Event::new(), "protected").unwrap();
    assert_eq!(Workspace::terminal(&ws), "protected");
    let cancel = Flag::default();
    let contract = json!({"request": "Fai un grafico.", "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600});
    let attrs = ClassAttrs { shell: true, ..ClassAttrs::default() };
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, attrs, JobsConfig::default(), contract.clone(), s("fixture-model"), Value::Null);
    let opened = journal::begin(&ws, json!({"model": "fixture-model", "request": contract["request"], "route": "developer"})).expect("journal");
    // As the app runs a job: every process the workspace starts is recorded in the journal.
    let journaled = journal::Journaled::new(&ws, opened.clone());
    let h = host(&journaled, &cancel);
    job.attach_journal(opened.clone());
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let line = "printf '\\211PNG\\000\\377' > chart.png && echo '{\"n\": 1}' > state.json && echo \"print('v2')\" >> main.py && printf '\\211PNG\\000\\002' > logo.png";
    let (result, _) = crate::bridge::block_on(job.guarded_call(&h, "run_command", &json!({"command": line}), 1)).unwrap();
    assert_eq!(result["ok"], json!(true), "{result}");
    journal::finish_job(&opened, &Ok(json!({"ok": true})), &ws);
    let job_id = opened.job_id().to_string();
    let rows = records(&t.0, &job_id);
    assert_eq!(rows.iter().find(|r| r["kind"] == "command").expect("command")["backend"], "protected");
    let changed: Vec<(String, String)> = rows.iter().filter(|r| r["kind"] == "file").map(|r| (r["path"].as_str().unwrap().to_string(), r["op"].as_str().unwrap().to_string())).collect();
    assert_eq!(changed, [("chart.png", "create"), ("logo.png", "modify"), ("main.py", "modify"), ("state.json", "create")].map(|(p, o)| (p.to_string(), o.to_string())));

    let review = journal::review(&t.0).unwrap();
    let files: Vec<(&str, &str)> = review["files"].as_array().unwrap().iter().map(|f| (f["path"].as_str().unwrap(), f["op"].as_str().unwrap())).collect();
    assert_eq!(files, [("chart.png", "added"), ("logo.png", "modified"), ("main.py", "modified"), ("state.json", "added")]);
    assert_eq!(review["restorable"], json!(true), "{review}");
    assert!(review["files"][2]["diff"].as_str().unwrap().contains("+print('v2')"), "a text file has its diff: {}", review["files"][2]);
    assert_eq!(review["files"][0]["diff"], json!(""), "a picture has none");

    // The undo, by the host's own workspace on the project (as the app opens it).
    drop(ws);
    let restored = restore(&t.0, &job_id).unwrap();
    assert_eq!(restored["restored"].as_array().unwrap().len(), 4, "{restored}");
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("print('v1')\n"));
    assert_eq!(std::fs::read(t.0.join("logo.png")).unwrap(), [0x89u8, b'P', b'N', b'G', 0, 1], "the picture is back byte for byte");
    assert!(!t.0.join("chart.png").exists() && !t.0.join("state.json").exists());
}

/// Each model turn names the model and the level it thought at, as the engine applied them
/// (the done frame's `earendel_reasoning`, 2026-11-29).
#[test]
fn each_model_turn_names_the_model_and_the_level_that_ran() {
    let t = Temp::new("model-levels");
    let opened = Journal::start(&t.0, &journal::new_job_id(), json!({}), &Default::default()).unwrap();
    opened.model_call(1, "actor", &json!({"eval_count": 3, "earendel_reasoning": {"model": "Qwen3.6 35B-A3B", "level": "acceso", "tokens": null, "effort": null}}));
    let read = journal::read(opened.path()).unwrap();
    let row = read.records.iter().find(|r| r["kind"] == "model").unwrap();
    assert_eq!((row["model"].clone(), row["reasoning"].clone()), (json!("Qwen3.6 35B-A3B"), json!("acceso")), "{row}");
    assert!(read.invalid.is_none() && !read.torn);
}

/// Audit 2026-11-29: files may now change while a background command runs. A write made then is
/// journaled (and undone) as its own path only, never with a file the program rewrote meanwhile.
#[test]
fn a_write_beside_a_background_command_is_journaled_as_its_own_file_only() {
    let t = Temp::new("write-beside-background");
    write(&t.0, "main.py", "print('ok')\n");
    let ws = RustWs::open_at(&t.0, &config(), None, earendel_sandbox::exec::Event::new(), "protected").unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel);
    let contract = json!({"request": "Correggi il programma.", "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600});
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), contract.clone(), s("fixture-model"), Value::Null);
    let opened = journal::begin(&ws, json!({"model": "fixture-model", "request": contract["request"], "route": "developer"})).expect("journal");
    job.attach_journal(opened.clone());
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let call = |name: &str, arguments: Value, turn: i64| crate::bridge::block_on(job.guarded_call(&h, name, &arguments, turn)).unwrap().0;
    let started = call("run_command", json!({"command": "while :; do echo $RANDOM > out.txt; done", "background": "true"}), 1);
    assert!(started["id"].is_number(), "{started}");
    let begun = std::time::Instant::now();
    while !t.0.join("out.txt").exists() && begun.elapsed() < std::time::Duration::from_secs(30) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let written = call("write_file", json!({"path": "main.py", "content": "print('changed')\n"}), 2);
    assert_eq!(written["ok"], json!(true), "a write goes through beside the background command: {written}");
    job.stop_background(&h);
    journal::finish_job(&opened, &Ok(json!({"ok": true})), &ws);
    let rows = records(&t.0, opened.job_id());
    let write_call = rows.iter().find(|r| r["kind"] == "intent" && r["tool"] == "write_file").expect("write intent")["call_id"].clone();
    let files: Vec<Value> = rows.iter().filter(|r| r["kind"] == "file" && r["call_id"] == write_call).map(|r| r["path"].clone()).collect();
    assert_eq!(files, [json!("main.py")], "{rows:?}");
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("print('changed')\n"));
}

/// Chat stages original workbooks in the project. Its workspace lists these separately from sources.
#[test]
fn read_file_of_a_staged_workbook_returns_a_card_and_a_queryable_path() {
    std::env::set_var("EARENDEL_TABLES_CACHE", std::env::temp_dir().join(format!("earendel-job-tables-{}", std::process::id())));
    let t = Temp::new("staged-workbook");
    let outside = Temp::new("outside-workbook");
    let folder = "earendel-inputs-0123456789abcdef0123456789abcdef";
    let path = format!("{folder}/Readings 2.XLSX");
    let csv = format!("{folder}/latin.csv");
    let book = include_bytes!("../../documents/tests/fixtures/misure.xlsx");
    std::fs::create_dir(t.0.join(folder)).unwrap();
    std::fs::write(t.0.join(&path), book).unwrap();
    std::fs::write(t.0.join(&csv), b"Site,Amount\nCaf\xe9,5\nDepot,3\n").unwrap();
    std::fs::write(t.0.join("other.xlsx"), book).unwrap();
    std::fs::create_dir(t.0.join("earendel-inputs-short")).unwrap();
    std::fs::write(t.0.join("earendel-inputs-short/copy.xlsx"), book).unwrap();
    std::fs::write(outside.0.join("private.xlsx"), book).unwrap();
    std::os::unix::fs::symlink(outside.0.join("private.xlsx"), t.0.join(folder).join("link.xlsx")).unwrap();
    let ws = RustWs::open_at(&t.0, &config(), None, earendel_sandbox::exec::Event::new(), "protected").unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel);
    let contract = json!({"request":"Inspect the attached data.", "runtime":"python", "role":"development", "needs_launch":false, "limit_s":3600});
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), contract, s("fixture-model"), Value::Null);
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let call = |name, args: Value, step| crate::bridge::block_on(job.guarded_call(&h, name, &args, step)).unwrap().0;
    assert!(ws.list_other_files().unwrap().as_array().unwrap().iter().any(|r| r["path"] == path));
    let card = call("read_file", json!({"path":path}), 1);
    let query = call("query_table", json!({"path":path,"sql":"SELECT COUNT(*) FROM misure WHERE Temperatura < 0"}), 2);
    assert_eq!(card["ok"], true, "{card} {query}");
    assert!(card["card"].as_str().is_some_and(|c| c.contains("Temperatura") && c.contains("Taratura")), "{card}");
    assert_eq!(card["path"], path);
    assert!(card["detail"].as_str().is_some_and(|d| d.contains("query_table") && d.contains(&path)), "{card}");
    assert!(!card.to_string().contains("head -c"), "{card}");
    let sheets = card["worksheets"].as_array().expect("a small workbook includes the full rows");
    assert_eq!(sheets.len(), 2);
    let readings = sheets.iter().find(|s| s["sheet"] == "Misure").unwrap();
    assert_eq!(readings["columns"], json!(["Data", "Sensore", "Temperatura"]));
    assert!(readings["rows"].as_array().unwrap().iter().any(|r| r[0] == "2026-10-30" && r[2].as_str().unwrap_or("").starts_with("-3.25")), "{readings}");
    assert_eq!(query["rows"], json!([["1"]]), "{query}");
    let explicit = call("query_table", json!({"path":path}), 3);
    assert_eq!(explicit["card"], card["card"]);
    assert!(explicit.get("worksheets").is_none());
    let sample = call("read_file", json!({"path":csv}), 4);
    assert_eq!(sample["ok"], true, "{sample}");
    assert!(sample.get("worksheets").is_none());
    assert!(sample["detail"].as_str().is_some_and(|d| d.contains("sample") && d.contains("every relevant") && d.contains(&csv)), "{sample}");
    let unrelated = call("read_file", json!({"path":"other.xlsx"}), 5);
    assert_eq!(unrelated["reason"], "not_a_source");
    assert!(!unrelated.to_string().contains("head -c"));
    for (i, denied) in [
        "other.xlsx".to_owned(), format!("{folder}/../other.xlsx"), format!("{folder}/link.xlsx"),
        format!("{folder}/unknown.xlsx"), t.0.join(&path).display().to_string(), "earendel-inputs-short/copy.xlsx".into(),
    ].into_iter().enumerate() {
        let response = call("query_table", json!({"path":denied}), 6 + i as i64);
        assert_eq!(response["reason"], "file_missing", "{denied}: {response}");
    }
}

/// Audit 2026-11-29: a file the project holds that is no source (not text, or past the size of one)
/// answered `file_missing` with the listing, as if it did not exist. read_file says it exists and
/// how to read it in parts.
#[test]
fn read_file_of_a_file_listed_apart_says_it_exists_and_how_to_read_it() {
    let t = Temp::new("not-a-source");
    write(&t.0, "main.py", "print('ok')\n");
    std::fs::write(t.0.join("trace.log"), "line\n".repeat(earendel_sandbox::terminal::TOLERANT_MAX_FILE_BYTES / 5 + 1)).unwrap();
    let ws = RustWs::open_at(&t.0, &config(), None, earendel_sandbox::exec::Event::new(), "protected").unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel);
    let contract = json!({"request": "Leggi il log.", "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600});
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), contract, s("fixture-model"), Value::Null);
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let (answer, _) = crate::bridge::block_on(job.guarded_call(&h, "read_file", &json!({"path": "trace.log"}), 1)).unwrap();
    assert_eq!(answer.to_string(),
        r#"{"ok":false,"reason":"not_a_source","path":"trace.log","detail":"trace.log exists (8388610 bytes) but is not a source read_file shows: it is not UTF-8 text, or larger than 8 MiB. Read parts of it with run_command: head -c 2000, sed -n '1,80p', grep -n 'word'."}"#);
    assert!(answer["detail"].as_str().is_some_and(|d| d.contains("trace.log exists") && d.contains("sed -n")), "{answer}");
    let (missing, _) = crate::bridge::block_on(job.guarded_call(&h, "read_file", &json!({"path": "nothing.txt"}), 2)).unwrap();
    assert_eq!(missing["reason"], json!("file_missing"), "{missing}");
}

/// Live test 2026-11-30, jobs c9, c9c, 25c, 26, 26c: every first finish of a picture job was refused
/// `media_file_required` although a command had written the GIF or PNG turns earlier, and the job spent
/// one more round (38-233 s) running the script again. The real workspace lists a picture apart from the
/// sources (`list_other_files`); finish looks there too. A picture already there at the start and left
/// as it was does not count as made, and in a change it is the one named unchanged.
#[test]
fn a_picture_a_command_wrote_counts_at_finish_in_the_real_workspace() {
    let asked = "Make an animated GIF of a bouncing ball.\n\nThe person's next request:\nMake the ball green.";
    let job_on = |root: &Path| {
        let contract = json!({"request": asked, "continues": true, "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600});
        (RustWs::open(root, &config(), None, earendel_sandbox::exec::Event::new()).unwrap(),
         Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), contract, s("fixture-model"), Value::Null))
    };
    let cancel = Flag::default();
    // A command writes the GIF (binary, so not a source) before the first finish.
    let t = Temp::new("media-made");
    write(&t.0, "make_ball.py", "print('ball')\n");
    std::fs::write(t.0.join("old.png"), b"\x89PNG\r\n\x1a\n\x00\x00old").unwrap();
    let (ws, job) = job_on(&t.0);
    let h = host(&ws, &cancel);
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    job.note_start_files(&h).unwrap();
    std::fs::write(t.0.join("ball.gif"), b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\xff\xff").unwrap();
    assert_eq!(job.unchanged_media(&h).unwrap(), vec!["old.png".to_string()]);
    let (first, _) = crate::bridge::block_on(job.finish(&h, &s("Done: ball.gif."), 1)).unwrap();
    assert!(first.as_ref().is_none_or(|r| r["reason"] != json!("media_file_required")), "{first:?}");
    // Only the old picture, as it was: nothing was made.
    let t = Temp::new("media-none");
    write(&t.0, "make_ball.py", "print('ball')\n");
    std::fs::write(t.0.join("old.png"), b"\x89PNG\r\n\x1a\n\x00\x00old").unwrap();
    let (ws, job) = job_on(&t.0);
    let h = host(&ws, &cancel);
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    job.note_start_files(&h).unwrap();
    let (refused, _) = crate::bridge::block_on(job.finish(&h, &s("Done."), 1)).unwrap();
    assert_eq!(refused.expect("nothing made")["reason"], json!("media_file_required"));
}

/// The chat's workspace lists a job's commands from its journal, by the chat key its `job_start`
/// names, and reads a command's saved output without following a link.
#[test]
fn a_chats_commands_and_their_output_come_from_its_journals() {
    let tmp = Temp::new("chat-commands");
    let root = &tmp.0;
    let key = "earendel-chat:c1:m1:j1";
    let empty = journal::Manifest::new();
    assert!(journal::chat_commands(root, key).unwrap().is_empty(), "no journal folder yet");

    let other = Journal::start(root, "20261204T100000000Z-aaaa", json!({"chat_id": "earendel-chat:c1:m0:j0"}), &empty).unwrap();
    let call = other.intent(1, "run_shell", &json!({"command": "echo other"}));
    other.command(json!({"line": "echo other"}).as_object().unwrap().clone(), "", &json!({"exit_code": 0, "ok": true, "stdout": "other\n"}), "2026-12-04T10:00:00.000Z");
    other.result(&call, &json!({"ok": true}), None, None);

    let mine = Journal::start(root, "20261204T100001000Z-bbbb", json!({"chat_id": key}), &empty).unwrap();
    let test = mine.intent(1, "run_shell", &json!({"command": "npm test"}));
    mine.command(json!({"line": "npm test"}).as_object().unwrap().clone(), "web", &json!({"exit_code": 1, "ok": false, "stdout": "1 failed\n", "stderr": "boom\n"}), "2026-12-04T10:00:01.250Z");
    mine.result(&test, &json!({"ok": false}), None, None);
    let check = mine.intent(2, "run_check", &json!({"profile": "python_test", "path": "tests"}));
    mine.command(json!({"profile": "python_test", "path": "tests"}).as_object().unwrap().clone(), "", &json!({"exit_code": 0, "ok": true, "timed_out": true}), "2026-12-04T10:00:02.000Z");
    mine.result(&check, &json!({"ok": true}), None, None);
    mine.intent(3, "run_command", &json!({"command": ["python3", "main.py"]}));

    let commands = journal::chat_commands(root, key).unwrap();
    let shown: Vec<(&str, Option<i64>, bool, Option<u64>)> = commands.iter().map(|c| (c.line.as_str(), c.exit_code, c.running, c.stream)).collect();
    assert_eq!(shown, [("npm test", Some(1), false, Some(1)), ("", Some(0), false, Some(2)), ("python3 main.py", None, true, None)]);
    let first = &commands[0];
    assert_eq!((first.job_id.as_str(), first.call_id.as_str(), first.cwd.as_deref()), ("20261204T100001000Z-bbbb", "1.1", Some("web")));
    assert_eq!(first.started_ms, journal::parse_timestamp("2026-12-04T10:00:01.250Z"));
    assert_eq!(first.started_ms, Some(1_796_378_401_250));
    assert!(first.ended_ms.is_some(), "the journal records when it ended");
    assert_eq!((commands[1].profile.as_deref(), commands[1].path.as_deref(), commands[1].timed_out), (Some("python_test"), Some("tests"), true));

    let output = journal::command_output(root, "20261204T100001000Z-bbbb", 1).unwrap();
    assert_eq!(String::from_utf8(output).unwrap(), "$ npm test\n1 failed\n[stderr]\nboom\n[exit 1]\n");
    assert_eq!(journal::command_output(root, "20261204T100001000Z-bbbb", 9).unwrap_err().kind(), std::io::ErrorKind::NotFound);
    assert!(journal::command_output(root, "../etc", 1).is_err());
    // A saved output swapped for a link is not followed.
    let log = root.join(journal::DIR).join("20261204T100001000Z-bbbb/streams/2.log");
    std::fs::remove_file(&log).unwrap();
    std::fs::write(root.join("secret.txt"), "secret\n").unwrap();
    std::os::unix::fs::symlink(root.join("secret.txt"), &log).unwrap();
    assert!(journal::command_output(root, "20261204T100001000Z-bbbb", 2).is_err());

    // Once the job ended, a command left without a result is no longer running.
    mine.end("cancelled", &Value::Null, None);
    let commands = journal::chat_commands(root, key).unwrap();
    assert_eq!(commands.len(), 2);
}

#[test]
fn journal_times_read_back_to_the_millisecond() {
    for ms in [0u128, 1_796_378_401_250, 951_782_400_000, 4_102_444_799_999] {
        let text = journal::timestamp(ms);
        assert_eq!(journal::parse_timestamp(&text), Some(ms as i64), "{text}");
    }
    assert_eq!(journal::parse_timestamp("2026-12-04 10:00:00.000Z"), None);
    assert_eq!(journal::parse_timestamp("2026-13-04T10:00:00.000Z"), None);
}

/// 2026-12-03 (0.5.0 measurement): bench jobs ran without a journal, so their tool calls, file writes
/// and model turns could not be timed and a declared archive was not exported as in the app. The
/// runner now opens one as the app does, named as the bench's.
#[test]
fn the_bench_runner_opens_the_journal_as_the_app_does() {
    let t = Temp::new("bench-journal");
    let root = t.0.as_path();
    write(root, "main.py", "print('ciao')\n");
    let ws = RustWs::open(root, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
    let contract = json!({"request": "Fai un gioco.", "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600});
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), contract.clone(), s("m"), Value::Null);
    crate::job_runner::open_bench_journal(&job, "ToolLoopJobReviewV2", "m", "python", "Fai un gioco.", &ws);
    let journal = job.journal().expect("the bench job has a journal");
    crate::journal::finish_job(&journal, &Ok(json!({"ok": true})), &ws);
    let read = journal::read(journal.path()).unwrap();
    let start = read.records.iter().find(|r| r["kind"] == "job_start").unwrap();
    assert_eq!(start["source"], json!("bench"), "{start}");
    assert_eq!(start["model"], json!("m"), "{start}");
    assert!(read.records.iter().any(|r| r["kind"] == "end" && r["outcome"] == "delivered"), "{:?}", read.records);
}

fn blobs(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root.join(journal::BLOBS)).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}

fn snapshot_of(root: &Path, job_id: &str) -> PathBuf {
    root.join(journal::SNAPSHOTS).join(job_id)
}

/// Waits for the background removal of a snapshot that `end` starts.
fn gone(path: &Path) -> bool {
    (0..100).any(|_| {
        let gone = !path.exists();
        if !gone {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        gone
    })
}

/// 0.5.0 session 5: a job's start clones the project folder (one `clonefile`, 74 ms on Django's
/// 6,823 files, where copying every file into the blob store took 1.8 s); only the files the job
/// changes get blobs of their earlier version, made from that snapshot. The review and the undo are
/// as before, and the snapshot goes when the job ends.
#[test]
fn a_job_starts_from_a_cloned_snapshot_and_keeps_blobs_only_for_what_it_changed() {
    let t = Temp::new("snapshot");
    write(&t.0, "main.py", "a = 1\n");
    write(&t.0, "lib/util.py", "def f():\n    return 1\n");
    std::fs::write(t.0.join("data.bin"), [0u8, 1, 2, 255]).unwrap();
    write(&t.0, "node_modules/dep/index.js", "module.exports = 1\n");
    let job_id = run_job(&t.0, &[("apply_edit", json!({"path": "main.py", "old": "a = 1", "new": "a = 2"}))]);
    let rows = records(&t.0, &job_id);
    let baseline = rows.iter().find(|r| r["kind"] == "baseline").unwrap();
    assert_eq!(baseline["snapshot"], json!(format!("{}/{job_id}", journal::SNAPSHOTS)), "APFS: the start is a clone: {baseline}");
    assert!(baseline["files"]["lib/util.py"].is_string() && baseline["files"]["data.bin"].is_string(), "the baseline still names every file: {baseline}");
    assert!(rows.last().unwrap().get("unsaved").is_none(), "{:?}", rows.last());
    // Blobs: main.py before and after; not the files the job did not touch.
    assert_eq!(blobs(&t.0), {
        let mut v = vec![sha("a = 1\n"), sha("a = 2\n")];
        v.sort();
        v
    });
    assert!(gone(&snapshot_of(&t.0, &job_id)), "the snapshot is removed once the job ended with its blobs");

    let review = journal::review(&t.0).unwrap();
    assert_eq!(review["restorable"], json!(true), "{review}");
    assert!(review["files"][0]["diff"].as_str().unwrap().contains("-a = 1\n+a = 2\n"), "{review}");
    restore(&t.0, &job_id).unwrap();
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("a = 1\n"));
    assert_eq!(std::fs::read(t.0.join("data.bin")).unwrap(), [0u8, 1, 2, 255]);
}

/// A file a command changed and no call recorded (the end's manifest finds it): its earlier version
/// is saved from the snapshot at the end, so the undo puts it back.
#[test]
fn a_file_changed_outside_the_calls_is_saved_from_the_snapshot_at_the_end() {
    let t = Temp::new("snapshot-outside");
    write(&t.0, "main.py", "print('v1')\n");
    write(&t.0, "notes.txt", "uno\n");
    let ws = RustWs::open(&t.0, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
    let opened = journal::begin(&ws, json!({"request": "x"})).expect("journal");
    write(&t.0, "notes.txt", "due\n");
    journal::finish_job(&opened, &Ok(json!({"ok": true})), &ws);
    drop(ws);
    let job_id = opened.job_id().to_string();
    assert!(records(&t.0, &job_id).last().unwrap().get("unsaved").is_none());
    assert!(blobs(&t.0).contains(&sha("uno\n")), "{:?}", blobs(&t.0));
    assert!(gone(&snapshot_of(&t.0, &job_id)));
    let review = journal::review(&t.0).unwrap();
    assert_eq!(review["files"][0]["path"], json!("notes.txt"), "{review}");
    restore(&t.0, &job_id).unwrap();
    assert_eq!(read(&t.0, "notes.txt").as_deref(), Some("uno\n"));
}

/// A job stopped before its end (the host killed): no blob exists yet for what it changed outside
/// its calls, and the review and the undo read the earlier version from its snapshot, which retention
/// keeps as long as the journal. When the snapshot no longer holds those bytes the undo is refused, never wrong.
#[test]
fn a_job_stopped_before_its_end_is_undone_from_its_snapshot() {
    let t = Temp::new("snapshot-crash");
    write(&t.0, "main.py", "a = 1\n");
    let job_id = {
        let ws = RustWs::open(&t.0, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
        let opened = journal::begin(&ws, json!({"request": "x"})).expect("journal");
        let before = journal::manifest_of(&ws).unwrap();
        let call = opened.intent(1, "run_command", &json!({"command": "edit"}));
        write(&t.0, "main.py", "a = 2\n");
        let after = journal::manifest_of(&ws).unwrap();
        opened.result(&call, &json!({"ok": true}), Some(&before), Some(&after));
        opened.job_id().to_string()
    };
    // The call made the earlier version's blob; take it away to read from the snapshot alone.
    std::fs::remove_file(t.0.join(journal::BLOBS).join(sha("a = 1\n"))).unwrap();
    assert!(records(&t.0, &job_id).iter().all(|r| r["kind"] != "end"));
    journal::prune(&t.0, journal::KEEP_JOBS, journal::KEEP_BYTES).unwrap();
    assert!(snapshot_of(&t.0, &job_id).is_dir(), "a job without an end keeps its snapshot");
    let review = journal::review(&t.0).unwrap();
    assert_eq!(review["restorable"], json!(true), "{review}");

    std::fs::write(snapshot_of(&t.0, &job_id).join("main.py"), "something else\n").unwrap();
    assert!(matches!(restore(&t.0, &job_id), Err(Refusal::SnapshotMissing(_))));
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("a = 2\n"));

    std::fs::write(snapshot_of(&t.0, &job_id).join("main.py"), "a = 1\n").unwrap();
    restore(&t.0, &job_id).unwrap();
    assert_eq!(read(&t.0, "main.py").as_deref(), Some("a = 1\n"));
}

/// When the end cannot save an earlier version (the snapshot's copy no longer matches the baseline),
/// the end names it as `unsaved` and the snapshot stays with the journal; retention removes the
/// snapshot of a job that ended with everything saved, and one whose journal is gone.
#[test]
fn an_unsaved_earlier_version_is_named_and_its_snapshot_kept() {
    let t = Temp::new("snapshot-unsaved");
    write(&t.0, "main.py", "a = 1\n");
    let ws = RustWs::open(&t.0, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
    let opened = journal::begin(&ws, json!({"request": "x"})).expect("journal");
    let job_id = opened.job_id().to_string();
    std::fs::write(snapshot_of(&t.0, &job_id).join("main.py"), "changed in the snapshot\n").unwrap();
    write(&t.0, "main.py", "a = 2\n");
    journal::finish_job(&opened, &Ok(json!({"ok": true})), &ws);
    drop(ws);
    assert_eq!(records(&t.0, &job_id).last().unwrap()["unsaved"], json!(["main.py"]));
    journal::prune(&t.0, journal::KEEP_JOBS, journal::KEEP_BYTES).unwrap();
    assert!(snapshot_of(&t.0, &job_id).is_dir());
    assert!(matches!(restore(&t.0, &job_id), Err(Refusal::SnapshotMissing(_))));

    // Leftovers: the snapshot of a job that ended cleanly, and one with no journal.
    let clean = run_job(&t.0, &[("write_file", json!({"path": "b.py", "content": "b = 1\n"}))]);
    assert!(gone(&snapshot_of(&t.0, &clean)));
    std::fs::create_dir_all(snapshot_of(&t.0, &clean)).unwrap();
    let orphan = journal::new_job_id();
    std::fs::create_dir_all(snapshot_of(&t.0, &orphan)).unwrap();
    journal::prune(&t.0, journal::KEEP_JOBS, journal::KEEP_BYTES).unwrap();
    assert!(!snapshot_of(&t.0, &clean).exists() && !snapshot_of(&t.0, &orphan).exists());
    assert!(snapshot_of(&t.0, &job_id).is_dir());
}

/// A Stop drops the job during a command: its end has no manifest, and the file the command changed
/// was never recorded. Its earlier version stays recoverable: the snapshot is kept with the journal.
#[test]
fn a_stopped_job_keeps_its_snapshot_with_the_journal() {
    let t = Temp::new("snapshot-stop");
    write(&t.0, "main.py", "a = 1\n");
    let ws = RustWs::open(&t.0, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
    let opened = journal::begin(&ws, json!({"request": "x"})).expect("journal");
    let job_id = opened.job_id().to_string();
    let _call = opened.intent(1, "run_command", &json!({"command": "edit"}));
    write(&t.0, "main.py", "a = 2\n");
    journal::close_dropped(&opened, "cancelled");
    drop(ws);
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(std::fs::read_to_string(snapshot_of(&t.0, &job_id).join("main.py")).ok().as_deref(), Some("a = 1\n"));
    journal::prune(&t.0, journal::KEEP_JOBS, journal::KEEP_BYTES).unwrap();
    assert!(snapshot_of(&t.0, &job_id).is_dir(), "retention keeps it while the journal is kept");
}

/// The fenced levels keep the per-file undo copies: no folder clone under the host's folder.
#[test]
fn a_fenced_level_job_copies_its_listed_files_instead_of_cloning_the_folder() {
    let t = Temp::new("snapshot-fenced");
    write(&t.0, "main.py", "a = 1\n");
    let ws = RustWs::open_at(&t.0, &config(), None, earendel_sandbox::exec::Event::new(), "protected").unwrap();
    let opened = journal::begin(&ws, json!({"request": "x"})).expect("journal");
    let job_id = opened.job_id().to_string();
    assert!(!snapshot_of(&t.0, &job_id).exists());
    assert!(blobs(&t.0).contains(&sha("a = 1\n")));
    let rows = records(&t.0, &job_id);
    assert!(rows.iter().find(|r| r["kind"] == "baseline").unwrap().get("snapshot").is_none());
}

#[test]
fn repeated_resume_requires_exact_inherited_names_and_the_admitted_baseline() {
    let dir = Temp::new("recover-lineage");
    let root = &dir.0;
    write(root, "first.py", "original");
    let before = journal::Manifest::from([("first.py".to_owned(), sha("original"))]);
    let project = journal::project_digest(before.clone());
    let load = |id: &str, baseline: &journal::Manifest, names: Value| {
        let fields = json!({"chat_id":id,"request":"make modules",
            "resume_input":{"project":project,"additions":names}});
        let j = Journal::start(root, id, fields, baseline).unwrap();
        journal::interrupted_delivery(root, std::fs::File::open(j.path()).unwrap(), id)
    };
    for (id, names) in [("missing", json!(["missing.py"])), ("duplicate", json!(["first.py","first.py"])),
        ("bad", json!([false])), ("escape", json!(["../first.py"]))] {
        assert!(load(id, &before, names).is_none(), "{id}");
    }
    // A user edit during admission must not become the next restart's approved input.
    write(root, "first.py", "external");
    let changed = journal::Manifest::from([("first.py".to_owned(), sha("external"))]);
    let (facts, prior) = load("drift", &changed, json!(["first.py"])).unwrap();
    assert_eq!(facts["damaged"], true);
    assert!(facts.get("resume_guard").is_none() && prior.is_empty());
    let (facts, prior) = load("late", &before, json!(["first.py"])).unwrap();
    assert_eq!(facts["changed"], json!(["first.py"]));
    assert!(facts.get("resume_guard").is_none() && prior.is_empty());
    assert_eq!(read(root, "first.py").as_deref(), Some("external"));
}

#[test]
fn repeated_resume_does_not_adopt_an_untracked_edit_from_a_failed_attempt() {
    let dir = Temp::new("recover-end-drift");
    let root = &dir.0;
    write(root, "first.py", "original");
    let before = journal::Manifest::from([("first.py".to_owned(), sha("original"))]);
    let fields = json!({"chat_id":"job","request":"make modules",
        "resume_input":{"project":journal::project_digest(before.clone()),"additions":["first.py"]}});
    let j = Journal::start(root, "stopped", fields, &before).unwrap();
    write(root, "first.py", "external");
    let now = journal::Manifest::from([("first.py".to_owned(), sha("external"))]);
    j.end("failed", &Value::Null, Some(&now));
    let (facts, prior) = journal::interrupted_delivery(root, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
    assert_eq!(facts["damaged"], true);
    assert!(facts.get("resume_guard").is_none() && prior.is_empty());
}

#[test]
fn interrupted_snapshot_detects_drift_and_remembers_checks_without_reading_output() {
    let dir = Temp::new("recover");
    let root = &dir.0;
    let j = Journal::start(root, "first", json!({"chat_id":"specific-job","request":"original"}), &Default::default()).unwrap();
    let write = j.intent(1, "write_file", &json!({"path":"entry.py"}));
    std::fs::write(root.join("entry.py"), "one").unwrap();
    let saved = [("entry.py".to_owned(), sha("one"))].into_iter().collect();
    j.result(&write, &json!({"ok":true}), Some(&Default::default()), Some(&saved));
    let check = j.intent(2, "run_check", &json!({"profile":"python_test","path":"tests"}));
    j.result(&check, &json!({"ok":false,"output":"secret output","exit_code":1}), None, None);
    let load = |id| journal::interrupted_snapshot(root, std::fs::File::open(j.path()).unwrap(), id);
    assert!(load("different-job").is_none());
    let snap = load("specific-job").unwrap();
    assert_eq!(snap["last_check"]["ok"], false);
    assert_eq!(snap["last_check"]["profile"], "python_test");
    assert_eq!(snap["last_check"]["exit_code"], 1);
    assert_eq!(snap["uncertain"], 0);
    assert_eq!(snap["changed"], json!([]));
    assert!(!snap.to_string().contains("secret output"));
    std::fs::write(root.join("entry.py"), "external").unwrap();
    assert_eq!(load("specific-job").unwrap()["changed"], json!(["entry.py"]));
    assert_eq!(std::fs::read_to_string(root.join("entry.py")).unwrap(), "external");
    std::fs::remove_file(root.join("entry.py")).unwrap();
    assert_eq!(load("specific-job").unwrap()["changed"], json!(["entry.py"]));
    std::os::unix::fs::symlink("/etc/hosts", root.join("entry.py")).unwrap();
    assert_eq!(load("specific-job").unwrap()["unreadable"], json!(["entry.py"]));
    j.intent(3, "run_command", &json!({"command":"never repeat this"}));
    assert_eq!(load("specific-job").unwrap()["uncertain"], 1);
}

#[test]
fn interrupted_snapshot_distinguishes_previous_and_superseded_checks() {
    let dir = Temp::new("recover-check-target");
    let root = &dir.0;
    let j = Journal::start(root, "job", json!({"chat_id":"job","request":"probe"}), &Default::default()).unwrap();
    let load = || journal::interrupted_snapshot(root, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
    let check = |turn, target| {
        let call = j.intent(turn, "run_check", &json!({"profile":"python_test","on":target}));
        j.result(&call, &json!({"ok":true,"exit_code":0}), None, None);
    };
    check(1, "previous");
    assert_eq!(load()["last_check"]["on"], "previous");
    check(2, "current");
    assert_ne!(load()["last_check"]["on"], "previous");
    let write = j.intent(3, "write_file", &json!({"path":"entry.py"}));
    std::fs::write(root.join("entry.py"), "two").unwrap();
    let saved = [("entry.py".to_owned(), sha("two"))].into_iter().collect();
    j.result(&write, &json!({"ok":true}), Some(&Default::default()), Some(&saved));
    let snapshot = load();
    assert_eq!(snapshot["last_check"]["files_changed_since"], true);
    assert_eq!(snapshot["last_check"]["ok"], true);
    assert!(snapshot["resume_guard"].is_object());
    check(4, "current");
    assert_ne!(load()["last_check"]["files_changed_since"], true);
    // A background command can first appear in the final inventory.
    std::fs::write(root.join("entry.py"), "three").unwrap();
    let updated = [("entry.py".to_owned(), sha("three"))].into_iter().collect();
    j.end("failed", &Value::Null, Some(&updated));
    assert_eq!(load()["last_check"]["files_changed_since"], true);
}

#[test]
fn reusable_check_requires_a_successful_current_run_not_just_exit_zero() {
    let dir = Temp::new("reusable");
    let j = Journal::start(&dir.0, "job", json!({"chat_id":"job"}), &Default::default()).unwrap();
    for (n, (tool, target, result)) in [
        ("run_check", "current", true), ("run_check", "previous", true),
        ("run_check", "current", false), ("run_command", "current", true)
    ].into_iter().enumerate() {
        let a = json!({"profile":"node_check","path":"main.js","on":target});
        let call = j.intent(n as i64+1, tool, &a);
        j.command(a.as_object().unwrap().clone(), "", &json!({"ok":true,"exit_code":0}), "2026-12-04T10:00:02.000Z");
        j.result(&call, &json!({"ok":result}), None, None);
    }
    let list = journal::chat_commands(&dir.0, "job").unwrap();
    assert_eq!(list.iter().map(|r| r.check_passed).collect::<Vec<_>>(), vec![true, false, false, false]);
}

#[test]
fn interrupted_snapshot_honours_a_durable_delivery_and_the_final_manifest() {
    let dir = Temp::new("durable-end");
    let digest = sha("original with personal paths");
    let j = Journal::start(&dir.0, "job", json!({"chat_id":"job","request":"redacted","chat_request_sha256":digest}), &Default::default()).unwrap();
    let load = || journal::interrupted_snapshot(&dir.0, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
    assert_eq!(load()["request_sha256"], digest);
    assert_eq!(load()["delivered"], false);
    std::fs::write(dir.0.join("main.py"),"changed outside the job").unwrap();
    j.end("delivered",&Value::Null,Some(&[("main.py".to_owned(),sha("delivery"))].into_iter().collect()));
    let record = load();
    assert_eq!(record["delivered"], true);
    assert_eq!(record["changed"], json!(["main.py"]));
    assert!(!record.to_string().contains("personal paths"));
}

#[test]
fn reusable_check_replays_the_same_profile_on_a_real_project_regression() {
    let dir = Temp::new("replay-change");
    let source = dir.0.join("main.py");
    std::fs::write(&source, "def value(): return 42\n").unwrap();
    let id = run_job(&dir.0, &[("run_check", json!({"profile":"python_check","path":"main.py"}))]);
    let cmds = journal::commands_of(&id, &records(&dir.0, &id));
    let learned = cmds.iter().find(|r| r.check_passed).unwrap_or_else(|| panic!("expected successful check, got {cmds:?}"));
    let (profile,path) = (learned.profile.as_deref().unwrap(), learned.path.as_deref().unwrap());
    assert_eq!((profile,path),("python_check","main.py"));
    let mut ws = earendel_sandbox::Workspace::new(&dir.0, &config()).unwrap();
    std::fs::write(&source, "def value(: return 42\n").unwrap();
    let bad = ws.run(profile,path,None,30.).unwrap();
    assert!(!bad.ok && bad.exit_code.is_some_and(|code| code != 0),"{bad:?}");
    assert!(bad.stderr.contains("SyntaxError") || bad.stdout.contains("SyntaxError"), "{bad:?}");
    std::fs::write(&source, "def value(): return 43\n").unwrap();
    assert!(ws.run(profile,path,None,30.).unwrap().ok);
}

#[test]
fn interrupted_snapshot_rechecks_the_baseline_before_any_write_and_a_worktree_pointer_after_stop() {
    let dir = Temp::new("recover-lane");
    let root = &dir.0;
    let pointer = "gitdir: /private/test/opaque-reference\n";
    std::fs::write(root.join(".git"),pointer).unwrap();
    std::fs::write(root.join("main.py"),"initial").unwrap();
    let files = [(".git".to_owned(),sha(pointer)),("main.py".to_owned(),sha("initial"))].into_iter().collect();
    let j = Journal::start(root, "first", json!({"chat_id":"job","request":"original"}), &files).unwrap();
    let load = || journal::interrupted_snapshot(root, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
    std::fs::write(root.join("main.py"),"changed").unwrap();
    assert_eq!(load()["changed"],json!(["main.py"]));
    j.end("failed",&Value::Null,Some(&files));
    let state = load();
    assert_eq!(state["unreadable"],json!([]));
    assert_eq!(state["paths"],json!(["main.py"]));
    assert!(!state.to_string().contains("opaque-reference"));
    std::fs::write(root.join(".git"),"unexpected pointer").unwrap();
    assert_eq!(load()["changed"],json!([".git","main.py"]));
    std::fs::remove_file(root.join(".git")).unwrap();
    std::os::unix::fs::symlink("main.py",root.join(".git")).unwrap();
    assert_eq!(load()["unreadable"],json!([".git"]));
}

#[test]
fn interrupted_snapshot_detects_unrecorded_sources_and_data_against_the_real_inventory() {
    let dir = Temp::new("recover-additions");
    let root = &dir.0;
    write(root, "main.py", "print(42)\n");
    write(root, ".gitignore", "build/\n");
    let ws = RustWs::open_at(root, &config(), None, earendel_sandbox::exec::Event::new(), "open").unwrap();
    let baseline = journal::manifest_of(&ws).unwrap();
    let j = Journal::start(root, "job", json!({"chat_id":"job","request":"original"}), &baseline).unwrap();
    let load = || journal::interrupted_snapshot(root, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
    for path in [
        "ARC.md", ".earendel/tmp.py", ".earendel-tmp/cache", "build/output.js", "venv/bin/tool",
        ".git/logs/HEAD", ".worktrees/a/source.py", "src/__pycache__/import.pyc", "src/node_modules/tool/a.js",
        "target/debug/tool", ".pytest_cache/state", ".venv/settings",
    ] {
        write(root, path, "ignored");
    }
    write(root, &earendel_sandbox::offline_html::managed_paths()[0], "library");
    let outside = Temp::new("recover-outside");
    write(&outside.0, "external.py", "not in the project");
    std::os::unix::fs::symlink(&outside.0, root.join("linked-dir")).unwrap();
    std::os::unix::fs::symlink(outside.0.join("external.py"), root.join("linked-file")).unwrap();
    assert_eq!(journal::manifest_of(&ws).unwrap(), baseline);
    let unchanged = load();
    assert_eq!(unchanged["changed"], json!([]));
    assert_eq!(unchanged["unreadable"], json!([]));
    assert_eq!(unchanged["damaged"], false);
    assert_eq!(unchanged["uncertain"], 0);

    // A command finished but its after-listing was lost. There is no outstanding intent.
    let call = j.intent(1, "run_command", &json!({"command":"generate"}));
    write(root, "src/new.py", "inserted");
    std::fs::write(root.join("image.bin"), [0xff, 0x00, 0x02]).unwrap();
    j.result(&call, &json!({"ok":true}), Some(&baseline), None);
    let current = journal::manifest_of(&ws).unwrap();
    let added: Vec<_> = current.keys().filter(|name| !baseline.contains_key(*name)).collect();
    assert_eq!(added, vec!["image.bin", "src/new.py"]);
    assert_eq!(load()["changed"], json!(added));
    // A durable final inventory makes both files legitimate.
    j.end("failed", &Value::Null, Some(&current));
    assert_eq!(load()["changed"], json!([]));
    write(root, "src/later.py", "outside change");
    assert_eq!(load()["changed"], json!(["src/later.py"]));
}

#[test]
fn interrupted_snapshot_requires_a_complete_baseline_but_not_an_end_record() {
    let dir = Temp::new("recover-baseline");
    let j = Journal::start(&dir.0, "job", json!({"chat_id":"job","request":"original"}), &Default::default()).unwrap();
    let load = || journal::interrupted_snapshot(&dir.0, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
    assert_eq!(load()["damaged"], false);
    let lines = std::fs::read_to_string(j.path()).unwrap();
    let prefix = lines.split_inclusive('\n').take(2).collect::<String>();
    assert!(prefix.contains("request") && !prefix.contains("baseline"));
    std::fs::write(j.path(), prefix).unwrap();
    assert_eq!(load()["damaged"], true);
}

#[test]
fn interrupted_snapshot_does_not_expose_unsafe_or_internal_names_from_new_files() {
    let dir = Temp::new("recover-names");
    let j = Journal::start(&dir.0, "job", json!({"chat_id":"job","request":"original"}), &Default::default()).unwrap();
    let load = || journal::interrupted_snapshot(&dir.0, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
    write(&dir.0, ".DS_Store", "finder");
    write(&dir.0, ".env", "private");
    write(&dir.0, "credentials.json", "private");
    assert_eq!(load()["changed"], json!([]));
    write(&dir.0, "unsafe\nname.py", "project");
    let observed = load();
    assert_ne!(observed["changed"], json!([]));
    assert!(!observed.to_string().contains("unsafe"));
    assert!(!observed.to_string().contains("private"));
}

#[test]
fn interrupted_snapshot_allows_finder_metadata_already_in_an_open_project() {
    let dir = Temp::new("recover-finder");
    let root = &dir.0;
    write(root, "docs/.DS_Store", "finder state");
    write(root, "docs/guide.md", "public");
    let ws = RustWs::open_at(root, &config(), None, earendel_sandbox::exec::Event::new(), "open").unwrap();
    let baseline = journal::manifest_of(&ws).unwrap();
    let j = Journal::start(root, "job", json!({"chat_id":"job","request":"original"}), &baseline).unwrap();
    write(root, "docs/.DS_Store", "updated finder state");
    let record = journal::interrupted_snapshot(root, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
    assert_eq!(record["unreadable"], json!([]));
    assert_eq!(record["changed"], json!([]));
    assert_eq!(record["paths"], json!(["docs/guide.md"]));
}

#[test]
fn interrupted_snapshot_never_claims_an_unidentified_record() {
    let dir = Temp::new("recover-unidentified");
    write(&dir.0, "torn", "{");
    let record = std::fs::File::open(dir.0.join("torn")).unwrap();
    assert!(journal::interrupted_snapshot(&dir.0, record, "job").is_none());
}

#[test]
fn interrupted_delegate_releases_only_read_only_exploration_without_replaying_its_task() {
    let dir = Temp::new("recover-delegate");
    let root = &dir.0;
    write(root, "lib.rs", "original");
    let baseline = [("lib.rs".to_owned(), sha("original"))].into_iter().collect();
    let j = Journal::start(root, "job", json!({"chat_id":"job","request":"original"}), &baseline).unwrap();
    let load = || journal::interrupted_snapshot(root, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
    let explore = j.intent(1, "delegate", &json!({"kind":"explore","task":"untrusted child instruction"}));
    let interrupted = load();
    assert_eq!(interrupted["uncertain"], 0);
    assert_eq!(interrupted["interrupted_explorations"], 1);
    assert!(!interrupted.to_string().contains("untrusted child instruction"));
    write(root, "lib.rs", "external edit");
    write(root, "notes.md", "external addition");
    assert_eq!(load()["changed"], json!(["lib.rs","notes.md"]));
    assert_eq!(std::fs::read_to_string(root.join("lib.rs")).unwrap(), "external edit");
    for kind in ["diagnose", "experiment", "build", "unknown", ""] {
        let other = j.intent(1, "delegate", &json!({"kind":kind,"task":"untrusted"}));
        assert_eq!(load()["uncertain"], 1, "{kind}");
        j.result(&other, &json!({"ok":false}), None, None);
    }
    j.result(&explore, &json!({"ok":false}), None, None);
    assert!(load().get("interrupted_explorations").is_none());
}

#[test]
fn interrupted_delegate_never_adopts_an_external_edit_during_exploration() {
    let dir = Temp::new("recover-race");
    let root = &dir.0;
    write(root, "lib.rs", "original");
    let before = [("lib.rs".to_owned(), sha("original"))].into_iter().collect();
    let j = Journal::start(root, "job", json!({"chat_id":"job","request":"original"}), &before).unwrap();
    let explore = j.intent(1, "delegate", &json!({"kind":"explore","task":"Read the source"}));
    write(root, "lib.rs", "external edit");
    let after = [("lib.rs".to_owned(), sha("external edit"))].into_iter().collect();
    j.result(&explore, &json!({"ok":true}), Some(&before), Some(&after));
    let snap = journal::interrupted_snapshot(root, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
    assert_eq!(snap["damaged"], true);
    assert_eq!(read(root, "lib.rs").unwrap(), "external edit");
}

#[test]
fn isolated_experiment_excludes_external_changes_from_diff_restart_and_undo() {
    for (receipt, scanned_before, scanned_after) in [
        (json!({"ok":true,"result":"done"}), true, true),
        (json!({"ok":false,"reason":"stopped_by_person"}), true, true),
        (json!({"ok":false,"reason":"error:ValueError"}), true, true),
        (json!({"ok":true,"kind":"build","merged":["operator.txt","removed.txt","notes.txt"]}), true, true),
        (json!({"ok":true}), true, false),
        (json!({"ok":false}), false, true),
    ] {
        let t = Temp::new("experiment-external");
        let root = &t.0;
        write(root, "notes.txt", "original");
        write(root, "removed.txt", "delete me");
        write(root, "shared.txt", "original");
        let ws = RustWs::open(root, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
        let j = journal::begin(&ws, json!({"chat_id":"job","request":"experiment"})).unwrap();
        let parent_write = |turn, path: &str, text: &str| {
            let before = journal::manifest_of(&ws).unwrap();
            let action = j.intent(turn, "write_file", &json!({"path":path,"content":text}));
            ws.write_file(&s(path), &s(text)).unwrap();
            let after = journal::manifest_of(&ws).unwrap();
            assert_eq!(j.result(&action, &json!({"ok":true}), Some(&before), Some(&after)).len(), 1);
        };
        parent_write(1, "before.py", "pass\n");
        parent_write(2, "shared.txt", "parent initial");
        let before = journal::manifest_of(&ws).unwrap();
        let call = j.intent(3, "delegate", &json!({"kind":"experiment","task":"Try it privately"}));
        write(root, "operator.txt", "operator addition");
        write(root, "notes.txt", "operator edit");
        write(root, "shared.txt", "operator version");
        std::fs::remove_file(root.join("removed.txt")).unwrap();
        let after = journal::manifest_of(&ws).unwrap();
        let live = j.result(&call, &receipt, scanned_before.then_some(&before), scanned_after.then_some(&after));
        let interrupted = journal::interrupted_snapshot(root, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
        parent_write(4, "after.py", "pass\n");
        // Even a later edit by the parent cannot safely restore shared.txt to
        // the job baseline, which predates the independent edit.
        parent_write(5, "shared.txt", "operator version plus parent edit");
        journal::finish_job(&j, &Ok(json!({"ok":true})), &ws);
        drop(ws);
        let review = journal::review(root).unwrap();
        restore(root, j.job_id()).unwrap();
        assert_eq!(read(root, "notes.txt").as_deref(), Some("operator edit"), "{receipt}");
        assert_eq!(read(root, "operator.txt").as_deref(), Some("operator addition"));
        assert_eq!(read(root, "shared.txt").as_deref(), Some("operator version plus parent edit"));
        assert!(!root.join("removed.txt").exists());
        assert!(!root.join("before.py").exists() && !root.join("after.py").exists());
        assert!(live.is_empty(), "external edits appeared under delegate");
        assert_eq!(interrupted["damaged"], true);
        assert!(interrupted.get("resume_guard").is_none());
        let paths: Vec<_> = review["files"].as_array().unwrap().iter().map(|row| row["path"].as_str().unwrap()).collect();
        assert_eq!(paths, ["after.py", "before.py"]);
    }
}

#[test]
fn builder_receipt_excludes_concurrent_work_from_live_diff_review_and_undo() {
    for receipt in [json!({"ok":true,"merged":["part.py"]}), json!({"ok":false,"kept":["part.py"],"conflicts":["notes.txt"]})] {
        let t = Temp::new("builder-external");
        write(&t.0, "notes.txt", "old");
        let ws = RustWs::open(&t.0, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
        let opened = journal::begin(&ws, json!({"request":"build"})).unwrap();
        let before = journal::manifest_of(&ws).unwrap();
        let call = opened.intent(1, "delegate", &json!({"kind":"build"}));
        write(&t.0, "notes.txt", "operator edit");
        write(&t.0, "operator.txt", "outside");
        write(&t.0, "part.py", "print(1)");
        let after = journal::manifest_of(&ws).unwrap();
        let live = opened.result(&call, &receipt, Some(&before), Some(&after));
        journal::finish_job(&opened, &Ok(json!({"ok":true})), &ws);
        drop(ws);
        let review = journal::review(&t.0).unwrap();
        restore(&t.0, opened.job_id()).unwrap();
        assert_eq!(read(&t.0, "operator.txt").as_deref(), Some("outside"));
        assert_eq!(read(&t.0, "notes.txt").as_deref(), Some("operator edit"));
        assert!(read(&t.0, "part.py").is_none());
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].path, "part.py");
        assert_eq!(review["files"].as_array().unwrap().len(), 1);
    }
}

#[test]
fn overlapping_builders_keep_each_others_confirmed_changes_undoable() {
    let t = Temp::new("builder-overlap");
    let ws = RustWs::open(&t.0, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
    let j = journal::begin(&ws, json!({"request":"build"})).unwrap();
    let start = journal::manifest_of(&ws).unwrap();
    let a = j.intent(1, "delegate", &json!({"kind":"build"}));
    let b = j.intent(1, "delegate", &json!({"kind":"build"}));
    for (call, name) in [(a, "one.py"), (b, "two.py")] {
        write(&t.0, name, "pass");
        let after = journal::manifest_of(&ws).unwrap();
        let live = j.result(&call, &json!({"ok":true,"merged":[name]}), Some(&start), Some(&after));
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].path, name);
    }
    journal::finish_job(&j, &Ok(json!({"ok":true})), &ws);
    drop(ws);
    restore(&t.0, j.job_id()).unwrap();
    assert!(read(&t.0, "one.py").is_none());
    assert!(read(&t.0, "two.py").is_none());
}

#[test]
fn interrupted_data_helper_tracks_the_exact_seed_without_trusting_other_edits() {
    for (runtime, name) in [("python", "leggi_dati.py"), ("node", "leggi_dati.js")] {
        let dir = Temp::new("recover-helper");
        let root = &dir.0;
        let scripts = Temp::new("helper-source");
        let content = "fixture = 27\n";
        write(&scripts.0, &format!("developer-support/{name}"), content);
        let ws = RustWs::open_at(root, &config(), None, earendel_sandbox::exec::Event::new(), "open").unwrap();
        let cancel = Flag::default();
        let cfg = JobsConfig { scripts_dir: scripts.0.clone(), ..Default::default() };
        let request = "Read a CSV table and summarize each column.";
        let contract = json!({"request":request, "runtime":runtime, "role":"development", "needs_launch":false,"limit_s":3600});
        let job = Job::new(Kind { tool_loop:true, review_v2:false }, ClassAttrs::default(), cfg, contract, s("fixture-model"), Value::Null);
        let opened = journal::begin(&ws, json!({"chat_id":"job","request":request})).unwrap();
        let journaled = journal::Journaled::new(&ws, opened.clone());
        let h = host(&journaled, &cancel);
        job.attach_journal(opened.clone());
        crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(80);
        job.seed_data_helper(&h).unwrap();
        let load = || journal::interrupted_snapshot(root, std::fs::File::open(opened.path()).unwrap(), "job").unwrap();
        assert_eq!(read(root, name).as_deref(), Some(content), "{runtime}");
        let snapshot = load();
        assert_eq!(snapshot["changed"], json!([]), "{runtime}");
        assert_eq!(snapshot["uncertain"], 0);
        assert_eq!(snapshot["damaged"], false);
        write(root, "unrelated.py", "external");
        assert_eq!(load()["changed"], json!(["unrelated.py"]));
        std::fs::remove_file(root.join("unrelated.py")).unwrap();
        write(root, name, "external");
        assert!(!job.remove_data_helper(&h, name), "edited source belongs to the person");
        assert_eq!(read(root, name).as_deref(), Some("external"));
        assert_eq!(load()["changed"], json!([name]));
        write(root, name, content);
        assert!(job.remove_data_helper(&h, name));
        assert_eq!(load()["changed"], json!([]));
        write(root, name, "external addition");
        assert_eq!(load()["changed"], json!([name]));
        assert!(!job.remove_data_helper(&h, name));
        assert_eq!(read(root, name).as_deref(), Some("external addition"));
    }
}

#[test]
fn interrupted_data_helper_never_overwrites_a_racing_file_or_recreates_a_removed_source() {
    let dir = Temp::new("recover-race");
    let root = &dir.0;
    let name = "leggi_dati.py";
    let j = Journal::start(root, "race", json!({"chat_id":"job"}), &Default::default()).unwrap();
    let load = |j: &Journal| journal::interrupted_snapshot(root, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
    // Arrived between the empty project check and the attempted seed.
    write(root, name, "my version");
    assert!(j.seed_data_helper(name, "bundle").is_err());
    assert_eq!(read(root, name).as_deref(), Some("my version"));
    assert_eq!(load(&j)["changed"], json!([name]));
    let baseline = journal::Manifest::from([(name.into(), crate::jobs_py::sha256_hex(b"my version"))]);
    let j = Journal::start(root, "removed", json!({"chat_id":"job"}), &baseline).unwrap();
    std::fs::remove_file(root.join(name)).unwrap();
    assert!(j.seed_data_helper(name, "bundle").is_err());
    assert!(!root.join(name).exists());
    assert_eq!(load(&j)["changed"], json!([name]));
    let j = Journal::start(root, "seed", json!({"chat_id":"job"}), &Default::default()).unwrap();
    j.seed_data_helper(name, "bundle").unwrap();
    std::fs::remove_file(root.join(name)).unwrap();
    assert_eq!(load(&j)["changed"], json!([name]));
}
