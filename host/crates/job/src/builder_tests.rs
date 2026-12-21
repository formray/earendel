//! Builder subagents (developer_builder.rs) on the real sandbox workspace: each part's copy is a
//! real folder under `.earendel/parts/`, its check really runs Python in the sandbox, and the
//! merged files land in the project. The model is a script; no real model runs.

use crate::developer_job::{ClassAttrs, Host, Job, Kind, Transport};
use crate::developer_jobs::JobsConfig;
use crate::pyshared::Fut;
use crate::job_runner::RustWs;
use crate::jobs_host::{Callable, Cancel, Scope, Workspace, JR};
use crate::jobs_py::{self as py, s};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn python() -> String {
    ["/opt/homebrew/bin/python3", "/usr/bin/python3"].iter().find(|p| Path::new(p).exists()).expect("python3").to_string()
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

fn call(name: &str, arguments: Value) -> Value {
    json!({"function": {"name": name, "arguments": arguments}})
}

fn turn(calls: Vec<Value>) -> Value {
    json!({"content": "", "tool_calls": calls, "done_reason": "stop"})
}

/// Arc's turns in order; each part's turns by the task in its opening, each call 0.2 s.
struct Model {
    arc: Mutex<Vec<Value>>,
    parts: Mutex<Vec<(String, Vec<Value>)>>,
}

impl Callable for Model {
    fn identity(&self) -> u64 {
        self as *const Model as u64
    }
    fn call<'a>(&'a self, args: Vec<Value>, _kwargs: Map<String, Value>, _scope: Scope) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let messages = args.get(1).cloned().unwrap_or(Value::Null).to_string();
            let reply = {
                let mut parts = self.parts.lock().unwrap();
                match parts.iter_mut().find(|(k, _)| messages.contains(&format!("<task>\\n{k}"))) {
                    Some((_, queue)) if !queue.is_empty() => Some(queue.remove(0)),
                    Some(_) => Some(turn(vec![call("report", json!({"result": "done"}))])),
                    None => None,
                }
            };
            let reply = match reply {
                Some(r) => {
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    if let Some(error) = r.get("error").and_then(Value::as_str) {
                        return Err(crate::jobs_host::JobError::value(error));
                    }
                    r
                }
                None => {
                    let mut arc = self.arc.lock().unwrap();
                    if arc.is_empty() { turn(vec![]) } else { arc.remove(0) }
                }
            };
            Ok(py::tuple(vec![reply, json!({"eval_count": 1})]))
        })
    }
    fn call_sync(&self, _args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        Ok(Value::Null)
    }
}

fn host<'a>(ws: &'a dyn Workspace, cancel: &'a Flag, chat: &'a dyn Callable) -> Host<'a> {
    Host {
        workspace: ws,
        cancel,
        generator: None,
        reviewer: None,
        chat: Some(chat),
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

fn part(task: &str, module: &str, function: &str, body: &str, expected: &str) -> (Value, (String, Vec<Value>)) {
    let test = format!("tests/test_{module}.py");
    let source = format!("def {function}(text):\n{body}\n");
    let tests = format!(
        "import unittest\nfrom {module} import {function}\n\nclass T(unittest.TestCase):\n    def test_it(self):\n        self.assertEqual({function}('a b. c d e.'), {expected})\n\nif __name__ == '__main__':\n    unittest.main()\n"
    );
    let delegate = call("delegate", json!({"task": task, "kind": "build", "files": [format!("{module}.py"), test.clone()],
                                          "check": {"profile": "python_test", "path": "tests"}}));
    let script = vec![
        turn(vec![call("write_file", json!({"path": format!("{module}.py"), "content": source})),
                  call("write_file", json!({"path": test, "content": tests}))]),
        turn(vec![call("report", json!({"result": format!("{module}.{function} with its test")}))]),
    ];
    (delegate, (task.to_string(), script))
}

/// The transport is scripted. The draft, edit, Python test and promotion all use the real workspace.
#[test]
fn interrupted_assignment_continues_in_the_same_sandbox_and_runs_python() {
    let root = std::env::temp_dir().join(format!("earendel-handoff-{}", crate::journal::new_job_id()));
    std::fs::create_dir_all(&root).unwrap();
    let root = Temp(root.canonicalize().unwrap());
    let task = "Count the words in a string.";
    let (delegate, (key, mut script)) = part(task, "words", "count_words", "    return 0", "5");
    script.splice(1..1, [
        json!({"error":"local_model_incomplete"}),
        json!({"error":"local_model_truncated"}),
        turn(vec![call("apply_edit", json!({"path":"words.py","old":"return 0","new":"return len(text.split())"}))]),
    ]);
    let model = Model { arc: Mutex::new(vec![]), parts: Mutex::new(vec![(key, script)]) };
    let config = earendel_sandbox::HostConfig { python: python(), support_dir: None };
    let ws = RustWs::open(&root.0, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, &model);
    let contract = json!({"request":task,"runtime":"python","role":"development","needs_launch":false,"limit_s":3600});
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs { delegate: true, ..ClassAttrs::default() },
                       JobsConfig::default(), contract, s("fixture-model"), Value::Null);
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    job.note_start_files(&h).unwrap();
    let part = crate::developer_builder::Part::of(&delegate["function"]["arguments"]).unwrap();
    job.with_state(|st| st.tl.combined_checks = vec![part.check.clone()]);
    let result = crate::bridge::block_on(crate::developer_builder::build(&job, &h, task.into(), part, 1)).unwrap();
    assert_eq!(result["check"]["ok"], true, "{result}");
    assert_eq!(result["merged"], json!(["tests/test_words.py","words.py"]), "{result}");
    assert_eq!(std::fs::read_to_string(root.0.join("words.py")).unwrap(), "def count_words(text):\n    return len(text.split())\n");
    assert!(root.0.join("tests/test_words.py").is_file());
    assert_eq!(job.history().iter().filter(|r| r["phase"] == "builder_handoff").count(), 1);
}

/// Two parts at once on the real sandbox: each in its own folder, its check run by Python, both
/// merged; the part folders are gone afterwards and the project's own file is untouched.
#[test]
fn two_parts_build_in_real_copies_run_their_checks_and_merge() {
    let root = std::env::temp_dir().join(format!("earendel-builder-{}-{}", std::process::id(), crate::journal::new_job_id()));
    std::fs::create_dir_all(&root).unwrap();
    let root = Temp(root.canonicalize().unwrap());
    std::fs::write(root.0.join("main.py"), "print('main')\n").unwrap();
    let (a, part_a) = part("Part words: count the words.", "words", "count_words", "    return len(text.split())", "5");
    let (b, part_b) = part("Part sentences: count the sentences.", "sentences", "count_sentences", "    return text.count('.')", "2");
    let model = Model { arc: Mutex::new(vec![turn(vec![a, b])]), parts: Mutex::new(vec![part_a, part_b]) };
    let config = earendel_sandbox::HostConfig { python: python(), support_dir: None };
    let ws = RustWs::open(&root.0, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, &model);
    let contract = json!({"request": "Statistiche di un testo.", "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600});
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs { delegate: true, ..ClassAttrs::default() },
                       JobsConfig::default(), contract, s("fixture-model"), Value::Null);
    job.with_state(|st| st.tl.parallel = 2);
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    let _ = crate::bridge::block_on(job.run_tool_loop(&h));
    let rows: Vec<Value> = job.history().into_iter().filter(|r| r["phase"] == "delegate").collect();
    assert_eq!(rows.len(), 2, "{rows:?}");
    for row in &rows {
        assert_eq!((row["ok"].clone(), row["check_ok"].clone()), (json!(true), json!(true)), "{row}");
    }
    let (a0, a1) = (rows[0]["started_at"].as_f64().unwrap(), rows[0]["ended_at"].as_f64().unwrap());
    let (b0, b1) = (rows[1]["started_at"].as_f64().unwrap(), rows[1]["ended_at"].as_f64().unwrap());
    assert!(a0 < b1 && b0 < a1, "the two parts worked at the same time: {rows:?}");
    for file in ["words.py", "tests/test_words.py", "sentences.py", "tests/test_sentences.py"] {
        assert!(root.0.join(file).is_file(), "{file} merged");
    }
    assert_eq!(std::fs::read_to_string(root.0.join("main.py")).unwrap(), "print('main')\n");
    let parts = root.0.join(crate::developer_builder::PARTS_DIR);
    let left: Vec<_> = std::fs::read_dir(&parts).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    assert!(left.is_empty(), "part folders removed: {left:?}");
    let listed: Vec<String> = py::list(&ws.list_files().unwrap()).iter().map(|r| py::str_of(&r["path"])).collect();
    assert!(listed.iter().all(|p| !p.starts_with(".earendel")), "{listed:?}");
}

/// Live test final17: a job on a project that already had main.py (load_books) and test_main.py
/// rewrote main.py as one line; test_main.py then failed on an ImportError and the delivery said
/// "verificato". The tests the project had, which passed before the job, are run again at finish:
/// failing, they go back to Arc and the job is not verified; restored, finish goes on.
#[test]
fn tests_the_project_already_had_must_still_pass_at_finish() {
    let root = std::env::temp_dir().join(format!("earendel-existing-{}-{}", std::process::id(), crate::journal::new_job_id()));
    std::fs::create_dir_all(&root).unwrap();
    let root = Temp(root.canonicalize().unwrap());
    let main = "def load_books(rows):\n    return [r for r in rows if r]\n";
    std::fs::write(root.0.join("main.py"), main).unwrap();
    std::fs::write(root.0.join("test_main.py"), "import unittest\nfrom main import load_books\n\nclass T(unittest.TestCase):\n    def test_it(self):\n        self.assertEqual(load_books(['a', '']), ['a'])\n").unwrap();
    let finish = call("finish", json!({"summary": "Fatto."}));
    let model = Model {
        arc: Mutex::new(vec![
            // The first whole rewrite of a file the project had is refused once (apply_edit); the second goes through.
            turn(vec![call("write_file", json!({"path": "main.py", "content": "print(365)\n"})), call("write_file", json!({"path": "main.py", "content": "print(365)  # giorni\n"})), finish.clone()]),
            turn(vec![call("write_file", json!({"path": "main.py", "content": format!("{main}\nprint(365)\n")})), finish]),
        ]),
        parts: Mutex::new(vec![]),
    };
    let config = earendel_sandbox::HostConfig { python: python(), support_dir: None };
    let ws = RustWs::open(&root.0, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, &model);
    let contract = json!({"request": "Quanti giorni mancano a Natale?", "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600});
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), contract, s("fixture-model"), Value::Null);
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    let _ = crate::bridge::block_on(job.run_tool_loop(&h));
    job.with_state(|st| assert!(st.tl.opening.iter().any(|m| m.to_string().contains("<existing_tests>The project already has tests that pass now: test_main.py")), "Arc is told at the start"));
    let rows: Vec<Value> = job.history().into_iter().filter(|r| r["phase"] == "existing_tests").collect();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!((rows[0]["ok"].clone(), rows[0]["files"].clone()), (json!(true), json!(["test_main.py"])), "measured before the job");
    assert_eq!(rows[1]["ok"], json!(false));
    assert!(rows[1]["output"].as_str().unwrap().contains("load_books"), "the reason reaches Arc: {}", rows[1]);
    // Restored in the second turn: no third existing-tests failure, the finish went on.
    assert!(job.history().iter().any(|r| r["phase"] == "check" && r["origin"] == "finish"), "{:?}", job.history());
}

#[test]
fn existing_tests_are_found_and_timed_from_their_first_run() {
    use crate::tool_loop::{existing_tests_limit, is_existing_test};
    for yes in ["test_main.py", "tests/test_soci.py", "lib/stats_test.py"] {
        assert!(is_existing_test(yes), "{yes}");
    }
    for no in ["main.py", "build/test_x.py", ".earendel/parts/a/test_x.py", "test_data.json", "tests/__pycache__/test_x.py"] {
        assert!(!is_existing_test(no), "{no}");
    }
    assert_eq!(existing_tests_limit(0.4), 20.0);
    assert_eq!(existing_tests_limit(10.0), 40.0);
    assert_eq!(existing_tests_limit(500.0), 300.0);
}


#[test]
fn refused_parts_keep_their_replies_and_accept_a_corrected_assignment() {
    use crate::developer_builder::Part;

    let mut args = json!({"files": [], "check": null});
    let too_many = json!(vec!["a.py"; 21]);
    let cases = [
        (json!([]), r#"{"ok":false,"reason":"part_files_required","detail":"A build part lists the files it may create or change, e.g. [\"parser.py\", \"tests/test_parser.py\"]."}"#),
        (json!(["../a"]), r#"{"ok":false,"reason":"part_path_not_allowed","path":"../a"}"#),
        (json!(["a.py"]), r#"{"ok":false,"reason":"part_check_required","detail":"A build part names the check that proves it: {\"profile\": \"python_test\", \"path\": \"tests\"} or {\"command\": \"python3 main.py sample.txt\"}."}"#),
        (too_many, r#"{"ok":false,"reason":"part_too_large","limit":20}"#),
    ];
    for (files, expected) in cases {
        args["files"] = files;
        assert_eq!(Part::of(&args).unwrap_err().to_string(), expected);
    }
    args["files"] = json!(["a.py"]);
    args["check"] = json!({"command": "python3 a.py"});
    assert!(Part::of(&args).is_ok());
}

/// Live test final17: four parts failed their check on "NO TESTS RAN" or `import pytest`, causes a
/// builder cannot guess from "it failed". The part says to write unittest tests in the check's
/// folder, and a failure on either cause says what to do.
#[test]
fn a_part_check_with_no_tests_or_pytest_says_what_to_write() {
    use crate::developer_builder::{check_detail, Part};
    let part = Part::of(&json!({"files": ["soci.py", "tests/test_soci.py"], "check": {"profile": "python_test", "path": "tests"}})).unwrap();
    let opening = part.opening(false);
    assert!(opening.contains("install_package pytest") && opening.contains("otherwise with unittest") && opening.contains("test_*.py files in tests/"), "{opening}");
    let none = check_detail(&part, "----------------------------------------------------------------------\nRan 0 tests in 0.000s\n\nNO TESTS RAN", false);
    assert!(none.contains("found no tests") && none.contains("tests/"), "{none}");
    let pytest = check_detail(&part, "ModuleNotFoundError: No module named 'pytest'", false);
    assert!(pytest.contains("install_package pytest") && pytest.contains("unittest"), "{pytest}");
    assert!(check_detail(&part, "AssertionError: 2 != 3", false).contains("Fix your part's files"));
    let command = Part::of(&json!({"files": ["a.js"], "check": "node a.js"})).unwrap();
    assert!(!command.opening(false).contains("unittest"), "only for Python test checks");
}

/// Live test final17: a routine's question on a project was answered right ("venerdì") without
/// touching files; finish was refused as not_matched (the checker ran main.py) and the model then
/// rewrote main.py to print the answer. A job that changed nothing is not held to a program's checks.
#[test]
fn a_finish_that_changed_nothing_is_not_held_to_the_checker() {
    let run = |arc: Vec<Value>| {
        let root = std::env::temp_dir().join(format!("earendel-unchanged-{}-{}", std::process::id(), crate::journal::new_job_id()));
        std::fs::create_dir_all(&root).unwrap();
        let root = Temp(root.canonicalize().unwrap());
        std::fs::write(root.0.join("main.py"), "print('statistiche')\n").unwrap();
        let model = Model { arc: Mutex::new(arc), parts: Mutex::new(vec![]) };
        let config = earendel_sandbox::HostConfig { python: python(), support_dir: None };
        let ws = RustWs::open(&root.0, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
        let cancel = Flag::default();
        let h = host(&ws, &cancel, &model);
        let contract = json!({"request": "Che giorno sarà il 25 dicembre 2026? Rispondi senza toccare i file.", "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600});
        let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), contract, s("fixture-model"), Value::Null);
        crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(2);
        // The contract the checker would run: the program must print the answer.
        job.with_state(|st| st.tl.acceptance_contract = json!({"kind": "cli", "command": ["python3", "main.py"], "output": "", "checks": [
            {"given": {"args": [], "stdin": "", "keys": "", "files": []}, "sees": "Il programma dice venerdì.", "shows": ["venerdì"]}]}));
        let _ = crate::bridge::block_on(job.run_tool_loop(&h));
        job.history()
    };
    let finish = call("finish", json!({"summary": "Sarà venerdì."}));
    let unchanged = run(vec![turn(vec![finish.clone()])]);
    assert!(unchanged.iter().any(|r| r["phase"] == "unchanged"), "{unchanged:?}");
    assert!(!unchanged.iter().any(|r| r["phase"] == "checker"), "no checker for a job that changed nothing: {unchanged:?}");
    // Never a success nor verified, and the delivery says no file changed.
    let headline = crate::developer_checker::headline("python_test", &Value::Null, &json!({"state": "no_changes", "reason": "no_changes"})).unwrap();
    assert!(headline.starts_with("Nessuna modifica: non ho cambiato nessun file") && headline.contains("non è stato fatto"), "{headline}");
    assert!(!crate::developer_checker::labelled_verified(&json!({"ok": true, "acceptance": {"state": "no_changes"}})));
    let changed = run(vec![turn(vec![call("write_file", json!({"path": "main.py", "content": "print('altro')\n"})), finish])]);
    // Since 2026-11-25 no checker runs at all: a change is delivered with the facts of its checks.
    assert!(!changed.iter().any(|r| r["phase"] == "checker") && changed.iter().any(|r| r["phase"] == "check" && r["origin"] == "finish"), "{changed:?}");
}





/// A background command on the real sandbox through the job's workspace: its output arrives while
/// it runs, files stay readable and writable (audit 2026-11-29: writes were refused) and one command
/// runs beside it, a check waits its turn, stop ends it.
#[test]
fn a_background_shell_line_leaves_the_workspace_free_and_stops_on_request() {
    use crate::jobs_host::Workspace as _;
    let root = std::env::temp_dir().join(format!("earendel-background-{}-{}", std::process::id(), crate::journal::new_job_id()));
    std::fs::create_dir_all(&root).unwrap();
    let root = Temp(root.canonicalize().unwrap());
    std::fs::write(root.0.join("main.py"), "print('main')\n").unwrap();
    let config = earendel_sandbox::HostConfig { python: python(), support_dir: None };
    let ws = RustWs::open(&root.0, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
    let run = ws.start_shell("echo begin; sleep 30; echo never", 60.0, None).unwrap().expect("background");
    let started = std::time::Instant::now();
    while !run.output_since(0).0.contains("begin") && started.elapsed() < std::time::Duration::from_secs(20) {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(run.output_since(0).0, "begin\n");
    assert_eq!(ws.read_file(&s("main.py")).unwrap(), s("print('main')\n"));
    ws.write_file(&s("main.py"), &s("print('changed')\n")).expect("a write goes through beside it");
    assert_eq!(ws.read_file(&s("main.py")).unwrap(), s("print('changed')\n"));
    let beside = crate::bridge::block_on(ws.run_shell(s("echo now"), Value::Null, json!(10), Value::Null)).unwrap();
    assert_eq!(beside["stdout"], json!("now\n"), "one command runs beside it: {beside}");
    let busy = crate::bridge::block_on(ws.run(s("python_check"), s("main.py"), Value::Null, json!(10))).unwrap();
    assert_eq!(busy["reason"], json!("workspace_busy"), "a check waits its turn: {busy}");
    run.stop();
    let asked = std::time::Instant::now();
    while run.finished().is_none() && asked.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let result = run.finished().expect("ended");
    assert_eq!((result["ok"].clone(), result["cancelled"].clone()), (json!(false), json!(true)), "{result}");
    let after = crate::bridge::block_on(ws.run_shell(s("echo again"), Value::Null, json!(10), Value::Null)).unwrap();
    assert_eq!(after["stdout"], json!("again\n"), "{after}");
}

/// Audit 2026-11-29: in the protected terminal the first background command of a Python project
/// made the project's venv first, on the background twin, and that hidden run published its own
/// leased ports: the model was told ports its server never had. The ports reported are the ones
/// the model's command is given.
#[test]
fn a_background_command_reports_its_own_ports_not_the_venv_setups() {
    use crate::jobs_host::Workspace as _;
    let root = std::env::temp_dir().join(format!("earendel-bg-ports-{}-{}", std::process::id(), crate::journal::new_job_id()));
    std::fs::create_dir_all(&root).unwrap();
    let root = Temp(root.canonicalize().unwrap());
    std::fs::write(root.0.join("main.py"), "print('main')\n").unwrap();
    let config = earendel_sandbox::HostConfig { python: python(), support_dir: None };
    let ws = RustWs::open_at(&root.0, &config, None, earendel_sandbox::exec::Event::new(), "protected").unwrap();
    let run = ws.start_shell("echo \"ports=$EARENDEL_TEST_PORTS\"; sleep 20", 120.0, None).unwrap().expect("background");
    let started = std::time::Instant::now();
    while !run.output_since(0).0.contains("ports=") && started.elapsed() < std::time::Duration::from_secs(90) {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let printed = run.output_since(0).0;
    let own: Vec<u16> = printed.trim().trim_start_matches("ports=").split(',').filter_map(|p| p.trim().parse().ok()).collect();
    run.stop();
    assert!(!own.is_empty(), "{printed}");
    assert_eq!(run.ports(), own, "the reported ports are the command's own: {printed}");
    assert!(root.0.join("build/venv/bin/python").exists(), "the venv was still made first");
}

/// Audit 2026-11-29 (review): the real flow of a fixed-port server: started in the background in the
/// protected terminal, it is served on a leased port and says which; a command beside it reaches it
/// there with curl.
#[test]
fn a_background_server_on_a_fixed_port_is_reached_beside_it_on_the_port_it_names() {
    use crate::jobs_host::Workspace as _;
    let root = std::env::temp_dir().join(format!("earendel-fixed-port-{}-{}", std::process::id(), crate::journal::new_job_id()));
    std::fs::create_dir_all(&root).unwrap();
    let root = Temp(root.canonicalize().unwrap());
    std::fs::write(root.0.join("hello.txt"), "hello\n").unwrap();
    let config = earendel_sandbox::HostConfig { python: python(), support_dir: None };
    let ws = RustWs::open_at(&root.0, &config, None, earendel_sandbox::exec::Event::new(), "protected").unwrap();
    crate::bridge::block_on(ws.prepare_background("python3 -m http.server 8000")).unwrap();
    let run = ws.start_shell("python3 -m http.server 8000", 120.0, None).unwrap().expect("background");
    let served = pycompat::pyre!(r"port 8000 is served on 127\.0\.0\.1:(\d+)");
    let started = std::time::Instant::now();
    let mut port = None;
    while port.is_none() && started.elapsed() < std::time::Duration::from_secs(60) {
        port = served.search(&run.output_since(0).0).and_then(|m| m.group(1).map(str::to_string));
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let port = port.unwrap_or_else(|| panic!("no port named: {}", run.output_since(0).0));
    assert!(run.ports().iter().any(|p| p.to_string() == port), "one of its leased ports: {port} {:?}", run.ports());
    let beside = crate::bridge::block_on(ws.run_shell(s(&format!("curl -s http://127.0.0.1:{port}/hello.txt")), Value::Null, json!(30), Value::Null)).unwrap();
    run.stop();
    assert_eq!(beside["stdout"], json!("hello\n"), "{beside}");
}

/// Review 2026-11-29: in the protected terminal a write onto an existing file too large to keep as
/// a previous version (a 240 KB table a command made) is refused, as it must be, but answered a
/// bare file_too_large, which the model reads as its own content being too large. The refusal has
/// its own reason and says what happened and what to do.
#[test]
fn a_write_onto_a_file_too_large_to_keep_says_why() {
    let root = std::env::temp_dir().join(format!("earendel-too-large-{}-{}", std::process::id(), crate::journal::new_job_id()));
    std::fs::create_dir_all(&root).unwrap();
    let root = Temp(root.canonicalize().unwrap());
    std::fs::write(root.0.join("main.py"), "print('main')\n").unwrap();
    // Past the size a previous version is kept at (MAX_OTHER_HASH_BYTES): a recording, not text.
    let table = vec![0u8; (earendel_sandbox::terminal::MAX_OTHER_HASH_BYTES as usize) + 1];
    std::fs::write(root.0.join("big.csv"), &table).unwrap();
    let config = earendel_sandbox::HostConfig { python: python(), support_dir: None };
    let ws = RustWs::open_at(&root.0, &config, None, earendel_sandbox::exec::Event::new(), "protected").unwrap();
    let plan = json!({"files": [{"path": "big.csv", "content": "a,b\n"}], "edits": [], "checks": [], "finish": false, "summary": ""});
    let apply = crate::developer_jobs::Apply { support: &Value::Null, require_source_change: false, migration_allowed: false, source_readonly: false, tool_loop: true };
    let config = JobsConfig { scripts_dir: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts"), ..JobsConfig::default() };
    let refused = crate::developer_jobs::apply_plan_changes(&ws, &plan, &apply, &config).unwrap_err();
    assert_eq!(refused.message(), "previous_version_too_large", "{refused:?}");
    // The tool loop's write() answers a ValueError with its reason and the detail, not by failing.
    assert!(refused.is("ValueError"), "{refused:?}");
    let detail = refused.attr("plan_error").and_then(Value::as_str).unwrap_or_default().to_string();
    assert!(detail.contains("big.csv") && detail.contains("another path"), "{detail}");
    assert!(std::fs::read(root.0.join("big.csv")).unwrap() == table, "left as it was");
}

/// collaudo-app, build 23 (progetto-3753cb058ab5): the football job delivered index.html and a tkinter
/// main.py, and the follow-up changed main.py while the person opens index.html. The delivery records
/// the file the person opens in ARC.md; in a later job a new program source in another language
/// beside it is written, with a note in the delivery naming the file to open.
#[test]
fn a_follow_up_stays_on_the_file_the_person_opens() {
    let root = std::env::temp_dir().join(format!("earendel-open-{}-{}", std::process::id(), crate::journal::new_job_id()));
    std::fs::create_dir_all(&root).unwrap();
    let root = Temp(root.canonicalize().unwrap());
    std::fs::write(root.0.join("index.html"), "<!DOCTYPE html><canvas></canvas>\n").unwrap();
    let config = earendel_sandbox::HostConfig { python: python(), support_dir: None };
    let ws = RustWs::open(&root.0, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
    let memory = earendel_core::developer_memory::render(&json!({"open": "index.html", "summary": "Un gioco di calcio."}), &[]).unwrap();
    crate::jobs_host::Workspace::write_memory(&ws, &memory).unwrap();
    let parsed = earendel_core::developer_memory::parse(&json!(memory)).unwrap();
    assert_eq!(parsed["open"], json!("index.html"));
    let model = Model { arc: Mutex::new(vec![]), parts: Mutex::new(vec![]) };
    let cancel = Flag::default();
    let h = host(&ws, &cancel, &model);
    let contract = json!({"request": "dopo il primo gol la palla resta nella porta: correggi", "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600, "continues": true});
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), contract, s("fixture-model"), Value::Null);
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    assert_eq!(job.delivered_entry(&h), Some("index.html".to_string()));
    let write = |turn: i64| {
        let arguments = job.tool_arguments("write_file", &json!({"path": "main.py", "content": "import tkinter\n"})).unwrap();
        crate::bridge::block_on(job.call_tool(&h, "write_file", &arguments, turn)).unwrap().0.unwrap()
    };
    // 0.5.0 thin harness: written at once (the refusal came after the file was generated); the
    // delivery names the file to open.
    assert_eq!(write(1)["ok"], json!(true), "written, it stays");
    job.with_state(|st| assert!(st.tl.delivery_notes.iter().any(|n| n.contains("main.py") && n.contains("index.html")), "{:?}", st.tl.delivery_notes));
}

/// collaudo-unica, 2026-11-25: the shell profiles through the job's workspace on the real sandbox, as
/// the finish stage runs them: a sound script and its test pass, a wrong expectation fails.
#[test]
fn shell_checks_run_through_the_job_workspace() {
    let root = std::env::temp_dir().join(format!("earendel-shell-{}-{}", std::process::id(), crate::journal::new_job_id()));
    std::fs::create_dir_all(&root).unwrap();
    let root = Temp(root.canonicalize().unwrap());
    std::fs::write(root.0.join("main.sh"), "#!/bin/bash\nset -eu\nsort -n \"$1\" | tail -1\n").unwrap();
    std::fs::create_dir_all(root.0.join("tests")).unwrap();
    std::fs::write(root.0.join("tests/numeri.txt"), "3\n12\n7\n").unwrap();
    std::fs::write(root.0.join("tests/test_main.sh"), "#!/bin/bash\n[ \"$(bash main.sh tests/numeri.txt)\" = 12 ] || { echo wrong; exit 1; }\necho passed\n").unwrap();
    let config = earendel_sandbox::HostConfig { python: python(), support_dir: None };
    let ws = RustWs::open(&root.0, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
    let checked = crate::bridge::block_on(ws.run(s("shell_check"), s(""), Value::Null, json!(60))).unwrap();
    assert_eq!(checked["ok"], json!(true), "{checked}");
    let tested = crate::bridge::block_on(ws.run(s("shell_test"), s(""), Value::Null, json!(60))).unwrap();
    assert!(tested["ok"] == json!(true) && tested["stdout"].as_str().unwrap().contains("passed"), "{tested}");
    std::fs::write(root.0.join("tests/test_main.sh"), "#!/bin/bash\n[ \"$(bash main.sh tests/numeri.txt)\" = 7 ] || { echo wrong; exit 1; }\n").unwrap();
    let tested = crate::bridge::block_on(ws.run(s("shell_test"), s(""), Value::Null, json!(60))).unwrap();
    assert!(tested["ok"] == json!(false) && tested["stdout"].as_str().unwrap().contains("wrong"), "{tested}");
}

/// Review 2026-11-29 (notebook_edit past one message), on the real sandbox at the protected level: a
/// 3 MiB notebook already in the project is edited, and its previous version is kept, so the undo of
/// the write restores it.
#[test]
fn notebook_edit_changes_a_large_notebook_on_the_real_sandbox() {
    let root = std::env::temp_dir().join(format!("earendel-notebook-{}-{}", std::process::id(), crate::journal::new_job_id()));
    std::fs::create_dir_all(&root).unwrap();
    let root = Temp(root.canonicalize().unwrap());
    let output = "x".repeat(3 * 1024 * 1024);
    let notebook = json!({"cells": [{"cell_type": "code", "execution_count": 1, "metadata": {}, "outputs": [{"output_type": "stream", "name": "stdout", "text": [output]}], "source": ["print(1)"]},
                                    {"cell_type": "markdown", "metadata": {}, "source": ["# Note"]}], "metadata": {}, "nbformat": 4, "nbformat_minor": 4}).to_string();
    std::fs::write(root.0.join("analysis.ipynb"), &notebook).unwrap();
    std::fs::write(root.0.join("main.py"), "print('main')\n").unwrap();
    let config = earendel_sandbox::HostConfig { python: python(), support_dir: None };
    let ws = RustWs::open_at(&root.0, &config, None, earendel_sandbox::exec::Event::new(), "protected").unwrap();
    let model = Model { arc: Mutex::new(vec![]), parts: Mutex::new(vec![]) };
    let cancel = Flag::default();
    let h = host(&ws, &cancel, &model);
    let contract = json!({"request": "Rename the note.", "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600});
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), JobsConfig::default(), contract, s("fixture-model"), Value::Null);
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let arguments = job.tool_arguments("notebook_edit", &json!({"path": "analysis.ipynb", "cell": "2", "mode": "replace", "source": "# Notes"})).unwrap();
    let answer = crate::bridge::block_on(job.call_tool(&h, "notebook_edit", &arguments, 1)).unwrap().0.unwrap();
    assert_eq!(answer["ok"], json!(true), "{answer}");
    let written: Value = serde_json::from_str(&std::fs::read_to_string(root.0.join("analysis.ipynb")).unwrap()).unwrap();
    assert_eq!(written["cells"][1]["source"], json!(["# Notes"]));
    assert_eq!(written["cells"][0]["outputs"][0]["text"][0].as_str().map(str::len), Some(output.len()), "the other cell is kept whole");
    ws.rollback_file(&s("analysis.ipynb")).unwrap();
    assert_eq!(std::fs::read_to_string(root.0.join("analysis.ipynb")).unwrap(), notebook, "the previous version was kept");
}

#[test]
fn open_level_leftovers_builder_gives_usable_python_test_directions() {
    use crate::developer_builder::{check_detail, Part};
    let part = Part::of(&json!({"files":["tests/test_words.py"], "check":{"profile":"python_test","path":"tests"}})).unwrap();
    for text in [part.opening(true), check_detail(&part, "No module named 'pytest'", true)] {
        assert!(text.contains("pip install pytest") && !text.contains("install_package") && !text.contains("build/venv"), "{text}");
    }
}

/// 0.5.0: a builder's copy is a clone of the project's files, not its sources rewritten one by one:
/// at the open level a data file that is no source (bytes that are not text) is in the copy, so the
/// part's check can read it; the merge is unchanged (the part's files only, the project's own files
/// untouched); the history row says the copy was cloned.
#[test]
fn a_builders_copy_is_a_clone_that_holds_the_projects_data_files() {
    let root = std::env::temp_dir().join(format!("earendel-builder-clone-{}-{}", std::process::id(), crate::journal::new_job_id()));
    std::fs::create_dir_all(root.join("data")).unwrap();
    let root = Temp(root.canonicalize().unwrap());
    std::fs::write(root.0.join("main.py"), "print('main')\n").unwrap();
    std::fs::write(root.0.join("data/sample.bin"), [0u8, 0xff, 0xfe, 1]).unwrap();
    let source = "def size(text):\n    return len(open('data/sample.bin', 'rb').read()) + len(text)\n";
    let tests = "import unittest\nfrom sizes import size\n\nclass T(unittest.TestCase):\n    def test_it(self):\n        self.assertEqual(size('ab'), 6)\n\nif __name__ == '__main__':\n    unittest.main()\n";
    let delegate = call("delegate", json!({"task": "Part sizes.", "kind": "build", "files": ["sizes.py", "tests/test_sizes.py"],
                                          "check": {"profile": "python_test", "path": "tests"}}));
    let script = vec![
        turn(vec![call("write_file", json!({"path": "sizes.py", "content": source})), call("write_file", json!({"path": "tests/test_sizes.py", "content": tests}))]),
        turn(vec![call("report", json!({"result": "sizes.size with its test"}))]),
    ];
    let model = Model { arc: Mutex::new(vec![turn(vec![delegate])]), parts: Mutex::new(vec![("Part sizes.".to_string(), script)]) };
    let config = earendel_sandbox::HostConfig { python: python(), support_dir: None };
    let ws = RustWs::open_at(&root.0, &config, None, earendel_sandbox::exec::Event::new(), "open").unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, &model);
    let contract = json!({"request": "Dimensioni.", "runtime": "python", "role": "development", "needs_launch": false, "limit_s": 3600});
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs { delegate: true, ..ClassAttrs::default() },
                       JobsConfig::default(), contract, s("fixture-model"), Value::Null);
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    let _ = crate::bridge::block_on(job.run_tool_loop(&h));
    let rows: Vec<Value> = job.history().into_iter().filter(|r| r["phase"] == "delegate").collect();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!((rows[0]["ok"].clone(), rows[0]["check_ok"].clone()), (json!(true), json!(true)), "{}", rows[0]);
    #[cfg(target_os = "macos")]
    assert_eq!(rows[0]["copy"], json!("cloned"), "{}", rows[0]);
    assert_eq!(rows[0]["merged"], json!(["sizes.py", "tests/test_sizes.py"]), "{}", rows[0]);
    assert_eq!(std::fs::read_to_string(root.0.join("main.py")).unwrap(), "print('main')\n");
    assert_eq!(std::fs::read(root.0.join("data/sample.bin")).unwrap(), vec![0u8, 0xff, 0xfe, 1]);
    assert!(root.0.join("sizes.py").is_file());
}
