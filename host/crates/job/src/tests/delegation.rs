/// delegate on the native host objects, without the bridge: the bridge's tests cannot see a
/// collaborator call the native host lacks (R1, 2026-10-29). An experiment's subagent changes and
/// creates sources; Arc gets the bounded result and the project as it was.
#[test]
fn delegate_experiment_runs_natively_and_restores_the_sources() {
    let ws = MemWs::with(&[("main.rs", "fn main() { let x = 1; }")]);
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("delegate", json!({"task": "Does the build pass with x = 2?", "kind": "experiment"}))]),
        turn(vec![
            call("apply_edit", json!({"path": "main.rs", "old": "x = 1", "new": "x = 2"})),
            call("write_file", json!({"path": "probe.rs", "content": "fn main() {}"})),
            call("run_check", json!({"profile": "rust_build", "path": "main.rs"})),
        ]),
        turn(vec![call("report", json!({"result": "Yes, rust_build passes with x = 2."}))]),
    ]);
    let reviewer = Script::new(vec![]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs { delegate: true, ..ClassAttrs::default() }, cfg(),
                       contract("rust"), s("fixture-model"), Value::Null);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap();
    let opening = py::list(&seen[1]);
    assert_eq!(opening.len(), 2);
    assert!(opening[1]["content"].as_str().unwrap().contains("Does the build pass with x = 2?"));
    let tables = chat.tools.lock().unwrap();
    let helper_run = py::list(&tables[1]).iter().find(|t| t["function"]["name"] == "run_command").unwrap();
    assert!(helper_run["function"]["description"].as_str().unwrap().contains("PATH"));
    assert!(!helper_run.to_string().contains("build/app"));
    let report = tool_results(&seen[3]).into_iter().filter(|r| py::has(r, "kind")).last().unwrap();
    assert_eq!(report, json!({"ok": true, "result": "Yes, rust_build passes with x = 2.", "kind": "experiment", "turns": 2,
                              "restored": ["main.rs", "probe.rs"]}));
    assert_eq!(*ws.files.lock().unwrap(), BTreeMap::from([("main.rs".to_string(), "fn main() { let x = 1; }".to_string())]));
    assert!(job.history().iter().any(|row| row["phase"] == "delegate" && row["ok"] == json!(true)));
}

/// A real edit made by the operator while a delegated test is running must
/// survive the report. An experiment may not even briefly change the original.
#[test]
fn experiment_is_private_and_preserves_a_concurrent_operator_edit() {
    use crate::job_runner::RustWs;
    use std::{fs, path::PathBuf};
    struct Operator {
        root: PathBuf,
        observed: Mutex<Option<(String, bool)>>,
    }
    impl Drop for Operator {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.root); }
    }
    impl Callable for Operator {
        fn identity(&self) -> u64 { self as *const Self as u64 }
        fn call<'a>(&'a self, args: Vec<Value>, kwargs: Map<String, Value>, _: Scope) -> Fut<'a, JR<Value>> {
            Box::pin(async move { self.call_sync(args, kwargs) })
        }
        fn call_sync(&self, args: Vec<Value>, _: Map<String, Value>) -> JR<Value> {
            let mut observed = self.observed.lock().unwrap();
            if args[0]["checks_completed"] == 1 && observed.is_none() {
                let cue = self.root.join("cue.py");
                *observed = Some((fs::read_to_string(&cue).unwrap(), self.root.join("probe.py").exists()));
                fs::write(cue, "DELAY = 7\n").unwrap();
                fs::write(self.root.join("operator.txt"), "keep this edit").unwrap();
                fs::remove_file(self.root.join("retired.py")).unwrap();
            }
            Ok(Value::Null)
        }
    }
    let operator = Operator {
        root: std::env::temp_dir().canonicalize().unwrap().join(format!("earendel-private-{}", crate::journal::new_job_id())),
        observed: Mutex::new(None),
    };
    let root = &operator.root;
    fs::create_dir(root).unwrap();
    fs::create_dir(root.join("tests")).unwrap();
    fs::write(root.join("cue.py"), "DELAY = 1\n").unwrap();
    fs::write(root.join("retired.py"), "# old cue\n").unwrap();
    fs::write(root.join("tests/test_cue.py"),
        "import unittest, probe\nclass Test(unittest.TestCase):\n def test_delay(self): self.assertEqual(probe.DELAY, 3)\n").unwrap();
    let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"].into_iter().find(|p| Path::new(p).is_file()).unwrap();
    let cfg = earendel_sandbox::HostConfig { python: python.into(), support_dir: None };
    let ws = RustWs::open(root, &cfg, None, earendel_sandbox::exec::Event::new()).unwrap();
    let chat = Script::new(vec![
        turn(vec![call("read_file", json!({"path":"cue.py"}))]),
        turn(vec![call("apply_edit", json!({"path":"cue.py","old":"DELAY = 1","new":"DELAY = 3"})),
            call("write_file", json!({"path":"probe.py","content":"from cue import DELAY\n"})),
            call("run_check", json!({"profile":"python_test","path":"tests"}))]),
        turn(vec![call("report", json!({"result":"Done"}))]),
    ]);
    let cancel = Flag::default();
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    let job = builder_job(1);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    h.progress_observer = Some(&operator);
    let result = block(crate::developer_subagent::delegate(&job, &h, &json!({"kind":"experiment","task":"Try a different delay."}), 1));
    let history = job.history();
    let check = history.iter().find(|r| r["phase"] == "helper_check").unwrap();
    assert_eq!(check["exit_code"], 0, "{check}");
    let during = operator.observed.lock().unwrap().clone().expect("check was run");
    let after = fs::read_to_string(root.join("cue.py")).unwrap();
    eprintln!("Private check exit 0. Parent during check: {:?}, probe visible: {}. Parent after: {:?}, new file present: {}, deletion preserved: {}.",
        during.0.trim(), during.1, after.trim(), root.join("operator.txt").exists(), !root.join("retired.py").exists());
    let result = result.unwrap();
    assert_eq!(after, "DELAY = 7\n");
    assert_eq!(during, ("DELAY = 1\n".into(), false));
    assert_eq!(fs::read_to_string(root.join("operator.txt")).unwrap(), "keep this edit");
    assert!(!root.join("retired.py").exists() && !root.join("probe.py").exists());
    assert_eq!(result["restored"], json!(["cue.py", "probe.py"]));
    assert_eq!(fs::read_dir(root.join(crate::developer_builder::PARTS_DIR)).unwrap().count(), 0);
}

/// Off (the default), delegate is an unknown tool and no subagent turn runs.
#[test]
fn delegate_off_is_refused_as_an_unknown_tool() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let chat = Script::new(vec![turn(vec![call("delegate", json!({"task": "Look around."}))])]);
    let reviewer = Script::new(vec![]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap();
    let refused = tool_results(&seen[1]).pop().unwrap();
    assert_eq!(refused["reason"], json!("unknown_tool"));
    assert!(!py::list(&refused["tools"]).contains(&s("delegate")));
    assert!(!py::has(&refused, "expected"));
    assert!(!job.history().iter().any(|row| row["phase"] == "delegate"));
}

/// Scripted replies like `Script`, except that call number `hang` waits a minute: a model that
/// is still thinking. Records whether that call was dropped.
struct Hang {
    script: Script,
    hang: usize,
    calls: Mutex<usize>,
}

impl Callable for Hang {
    fn identity(&self) -> u64 {
        self as *const Hang as u64
    }
    fn call<'a>(&'a self, args: Vec<Value>, kwargs: Map<String, Value>, scope: Scope) -> Fut<'a, JR<Value>> {
        let n = {
            let mut calls = self.calls.lock().unwrap();
            *calls += 1;
            *calls - 1
        };
        if n != self.hang {
            return self.script.call(args, kwargs, scope);
        }
        Box::pin(async move {
            let _guard = SetOnDrop(self.script.dropped.clone());
            self.script.seen.lock().unwrap().push(args.get(1).cloned().unwrap_or(Value::Null));
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            Ok(py::tuple(vec![turn(vec![call("report", json!({"result": "late"}))]), json!({"eval_count": 1})]))
        })
    }
    fn call_sync(&self, _args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        Ok(Value::Null)
    }
}

/// The Agenti panel stops one subagent while its model call runs: the call is dropped at once,
/// Arc receives stopped_by_person ("fermato dalla persona") as the delegate result and goes on
/// with its own job; the board shows the subagent stopped and the job still working.
#[test]
fn a_subagent_stopped_from_the_panel_ends_at_once_and_arc_goes_on() {
    let ws = MemWs::with(&[("main.rs", "fn main() {}")]);
    let cancel = Flag::default();
    let chat = Hang {
        script: Script::new(vec![
            turn(vec![call("delegate", json!({"task": "Find where the counter is stored.", "kind": "explore"}))]),
            turn(vec![call("read_file", json!({"path": "main.rs"}))]),
        ]),
        hang: 1,
        calls: Mutex::new(0),
    };
    let reviewer = Script::new(vec![]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs { delegate: true, ..ClassAttrs::default() }, cfg(),
                       contract("rust"), s("fixture-model"), Value::Null);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    let board = job.board();
    board.begin(Some(Path::new("/projects/acct/progetto-1")), Some("c1"), None, "fixture-model", "Implement a counter");
    let stopper = {
        let board = board.clone();
        std::thread::spawn(move || {
            for _ in 0..500 {
                let tree = board.snapshot(monotonic());
                if tree["agents"][0]["status"] == "working" {
                    let id = tree["agents"][0]["id"].as_str().unwrap().to_string();
                    return Some((board.stop(&id), tree));
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            None
        })
    };
    let started = monotonic();
    let _ = block(job.run_tool_loop(&h));
    let (asked, working) = stopper.join().unwrap().expect("the subagent was seen working");
    assert_eq!(asked, crate::agent_board::Stop::Asked);
    assert!(monotonic() - started < 20.0, "the hung model call did not hold the job");
    assert!(chat.script.dropped.load(Ordering::SeqCst), "the subagent's model call was dropped");
    assert_eq!((working["agents"][0]["role_text"].clone(), working["agents"][0]["model"].clone()), (json!("Esplorazione"), json!("fixture-model")));
    assert_eq!(working["agents"][0]["goal"], "Find where the counter is stored.");

    let seen = chat.script.seen.lock().unwrap();
    let delegated = tool_results(&seen[2]).into_iter().filter(|r| py::has(r, "kind")).last().unwrap();
    assert_eq!(delegated.to_string(),
        r#"{"ok":false,"reason":"stopped_by_person","detail":"fermato dalla persona","kind":"explore","turns":1}"#);
    assert!(job.history().iter().any(|row| row["phase"] == "delegate" && row["reason"] == "stopped_by_person"));
    let tree = board.snapshot(monotonic());
    assert_eq!((tree["agents"][0]["status"].clone(), tree["agents"][0]["summary"].clone()), (json!("stopped"), json!("Fermato dalla persona")));
    assert_eq!(tree["last_step"]["text"], "read_file \u{b7} main.rs", "Arc went on with its own calls");
}

/// The live sink of a person who presses Stop on a subagent as soon as the panel lists it.
struct StopWhenListed {
    board: Arc<crate::agent_board::Board>,
    kind: &'static str,
}

impl Callable for StopWhenListed {
    fn identity(&self) -> u64 {
        self as *const StopWhenListed as u64
    }
    fn call<'a>(&'a self, args: Vec<Value>, kwargs: Map<String, Value>, _scope: Scope) -> Fut<'a, JR<Value>> {
        Box::pin(async move { self.call_sync(args, kwargs) })
    }
    fn call_sync(&self, args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        let line = args.get(1).and_then(Value::as_str).unwrap_or("");
        if line.starts_with(&format!("Delego ({})", self.kind)) {
            let tree = self.board.snapshot(monotonic());
            if let Some(row) = tree["agents"].as_array().and_then(|rows| rows.last()) {
                assert_eq!(row["status"], "queued", "listed before its first model call");
                self.board.stop(row["id"].as_str().unwrap());
            }
        }
        Ok(Value::Null)
    }
}

/// Two subagents in one job: the first reports and is listed done with its result, the second is
/// stopped while queued and never talks to the model.
#[test]
fn a_subagent_stopped_while_queued_never_calls_the_model() {
    let ws = MemWs::with(&[("main.rs", "fn main() {}")]);
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("delegate", json!({"task": "List the files.", "kind": "explore"}))]),
        turn(vec![call("report", json!({"result": "One file: main.rs."}))]),
        turn(vec![call("delegate", json!({"task": "Run the build.", "kind": "diagnose"}))]),
        turn(vec![]),
    ]);
    let reviewer = Script::new(vec![]);
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs { delegate: true, ..ClassAttrs::default() }, cfg(),
                       contract("rust"), s("fixture-model"), Value::Null);
    let board = job.board();
    let sink = StopWhenListed { board: board.clone(), kind: "diagnose" };
    let mut h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    h.live_sink = Some(&sink);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let _ = block(job.run_tool_loop(&h));
    let tree = board.snapshot(monotonic());
    let rows: Vec<(String, String)> = tree["agents"].as_array().unwrap().iter()
        .map(|r| (r["status"].as_str().unwrap().into(), r["summary"].as_str().unwrap().into())).collect();
    assert_eq!(rows, vec![("done".into(), "One file: main.rs.".into()), ("stopped".into(), "Fermato dalla persona".into())]);
    let seen = chat.seen.lock().unwrap();
    let opened = |task: &str| seen.iter().any(|m| m.to_string().contains(&format!("<task>\\n{task}\\n</task>")));
    assert!(opened("List the files."), "the first subagent talked to the model");
    assert!(!opened("Run the build."), "the stopped one never did");
    assert!(seen.iter().any(|m| m.to_string().contains("fermato dalla persona")), "Arc read the stop");
}

/// With delegate on (the native host's default since 2026-10-30) Arc is offered the delegate tool
/// from its first turn; off, the tool table is exactly the one without it.
#[test]
fn delegate_on_offers_the_tool_to_arc_and_off_does_not() {
    for on in [true, false] {
        let ws = MemWs::with(&[]);
        let cancel = Flag::default();
        let chat = Script::new(vec![turn(vec![])]);
        let reviewer = Script::new(vec![]);
        let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
        let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs { delegate: on, ..ClassAttrs::default() }, cfg(),
                           contract("python"), s("fixture-model"), Value::Null);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(1);
        let _ = block(job.run_tool_loop(&h));
        let names = tool_names(&chat.tools.lock().unwrap()[0]);
        assert_eq!(names.contains(&"delegate".to_string()), on, "{names:?}");
    }
}

// ---------------------------------------------------------------------------------------------
// Builder subagents (developer_builder.rs): fake models, no real one.

/// The model, as several callers see it at once: Arc's turns in order, and each part's turns by
/// the task its opening carries. Counts how many part calls are in flight together.
#[derive(Default)]
struct Parts {
    arc: Mutex<VecDeque<Value>>,
    parts: Mutex<Vec<(String, VecDeque<Value>)>>,
    /// Seconds each part call takes; `hang` makes that part's calls wait a minute.
    delay: f64,
    hang: Option<String>,
    flight: Mutex<(usize, usize)>,
    dropped: Arc<AtomicBool>,
    observe: Option<Box<dyn Fn(&str) + Send + Sync>>,
}

impl Parts {
    fn new(arc: Vec<Value>, parts: Vec<(&str, Vec<Value>)>) -> Parts {
        Parts {
            arc: Mutex::new(arc.into()),
            parts: Mutex::new(parts.into_iter().map(|(k, v)| (k.to_string(), v.into())).collect()),
            ..Parts::default()
        }
    }
    fn max_in_flight(&self) -> usize {
        self.flight.lock().unwrap().1
    }
}

struct InFlight<'a>(&'a Mutex<(usize, usize)>);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.lock().unwrap().0 -= 1;
    }
}

impl Callable for Parts {
    fn identity(&self) -> u64 {
        self as *const Parts as u64
    }
    fn call<'a>(&'a self, args: Vec<Value>, _kwargs: Map<String, Value>, _scope: Scope) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let messages = args.get(1).cloned().unwrap_or(Value::Null).to_string();
            let key = self.parts.lock().unwrap().iter().map(|(k, _)| k.clone()).find(|k| messages.contains(&format!("<task>\\n{k}")));
            let Some(key) = key else {
                let reply = self.arc.lock().unwrap().pop_front().unwrap_or_else(|| turn(vec![]));
                return Ok(py::tuple(vec![reply, json!({"eval_count": 1})]));
            };
            let _flight = {
                let mut f = self.flight.lock().unwrap();
                f.0 += 1;
                f.1 = f.1.max(f.0);
                InFlight(&self.flight)
            };
            if self.hang.as_deref() == Some(key.as_str()) {
                let _guard = SetOnDrop(self.dropped.clone());
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            }
            if self.delay > 0.0 {
                tokio::time::sleep(std::time::Duration::from_secs_f64(self.delay)).await;
            }
            let reply = {
                let mut parts = self.parts.lock().unwrap();
                parts.iter_mut().find(|(k, _)| *k == key).and_then(|(_, q)| q.pop_front())
            };
            let reply = reply.unwrap_or_else(|| turn(vec![call("report", json!({"result": "done"}))]));
            if let Some(observe) = &self.observe {
                observe(&messages);
            }
            // `{"error": "thinking_budget"}`: the model's call fails as the engine's does.
            if let Some(error) = reply.get("error").and_then(Value::as_str) {
                return Err(JobError::raise("ValueError", error));
            }
            Ok(py::tuple(vec![reply, json!({"eval_count": 1})]))
        })
    }
    fn call_sync(&self, _args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        Ok(Value::Null)
    }
}

/// A project whose Python test check passes as unittest reports it.
fn builder_ws(files: &[(&str, &str)]) -> MemWs {
    let ws = MemWs::with(files);
    ws.results.lock().unwrap().insert("python_test".into(),
        json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": "..\n----------------------------------------------------------------------\nRan 2 tests in 0.001s\n\nOK\n"}));
    ws
}

fn build_call(task: &str, files: &[&str]) -> Value {
    call("delegate", json!({"task": task, "kind": "build", "files": files, "check": {"profile": "python_test", "path": ""}}))
}

fn builder_job(parallel: usize) -> Job {
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs { delegate: true, ..ClassAttrs::default() }, cfg(),
                       contract("python"), s("fixture-model"), Value::Null);
    job.with_state(|st| st.tl.parallel = parallel);
    job
}

fn run_builders(ws: &MemWs, chat: &Parts, job: &Job, turns: i64) {
    let cancel = Flag::default();
    let reviewer = Script::new(vec![]);
    let h = host(ws, &cancel, Some(chat), Some(&reviewer), None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(turns);
    let _ = block(job.run_tool_loop(&h));
}

/// One build part run as the delegate tool runs it; the result is what Arc reads.
fn build_directly(ws: &MemWs, chat: &Parts, task: &str, files: &[&str]) -> Value {
    let cancel = Flag::default();
    let reviewer = Script::new(vec![]);
    let h = host(ws, &cancel, Some(chat), Some(&reviewer), None);
    let job = builder_job(1);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    let part = crate::developer_builder::Part { files: files.iter().map(|f| f.to_string()).collect(), check: json!({"profile": "python_test", "path": ""}) };
    block(crate::developer_builder::build(&job, &h, task.to_string(), part, 1)).unwrap()
}

/// [`build_directly`] for a model served with a 64K context: the builder's conversation is
/// BUILD_CONTEXT_BYTES cut to Arc's 144 KiB view, as before the budgets grew with the context.
fn build_directly_small(ws: &MemWs, chat: &Parts, task: &str, files: &[&str]) -> Value {
    let cancel = Flag::default();
    let reviewer = Script::new(vec![]);
    let h = host(ws, &cancel, Some(chat), Some(&reviewer), None);
    let job = builder_job(1);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    job.with_state(|st| st.tl.cfg.tool_context_bytes = crate::developer_tools::TOOL_CONTEXT_BYTES);
    let part = crate::developer_builder::Part { files: files.iter().map(|f| f.to_string()).collect(), check: json!({"profile": "python_test", "path": ""}) };
    block(crate::developer_builder::build(&job, &h, task.to_string(), part, 1)).unwrap()
}

fn delegate_rows(job: &Job) -> Vec<Value> {
    job.history().into_iter().filter(|r| r["phase"] == "delegate").collect()
}

/// A builder works in its own copy: the project gets the part's file only after the part's check
/// passed in the copy, and the project's own files stay as they were while it works.
#[test]
fn a_builder_works_in_its_own_copy_and_its_part_is_merged_after_its_check() {
    let ws = builder_ws(&[("main.py", "print('hi')\n")]);
    let chat = Parts::new(
        vec![turn(vec![build_call("Write counter.py with count(lines).", &["counter.py"])])],
        vec![("Write counter.py", vec![
            turn(vec![call("write_file", json!({"path": "counter.py", "content": "def count(lines):\n    return len(lines)\n"}))]),
            turn(vec![call("report", json!({"result": "counter.py: count(lines)."}))]),
        ])],
    );
    let job = builder_job(1);
    run_builders(&ws, &chat, &job, 3);
    let log = ws.log.lock().unwrap().clone();
    let in_copy = log.iter().position(|l| l == "copy:write:counter.py").expect("written in the copy");
    let merged = log.iter().position(|l| l == "project:write:counter.py").expect("merged into the project");
    assert!(in_copy < merged, "{log:?}");
    assert!(log.contains(&"copy:write:main.py".to_string()), "the copy starts from the project's files: {log:?}");
    assert_eq!(ws.files.lock().unwrap().get("counter.py").map(String::as_str), Some("def count(lines):\n    return len(lines)\n"));
    let rows = delegate_rows(&job);
    assert_eq!((rows[0]["ok"].clone(), rows[0]["merged"].clone(), rows[0]["check_ok"].clone()), (json!(true), json!(["counter.py"]), json!(true)), "{rows:?}");
    let tree = job.board().snapshot(monotonic());
    assert_eq!(tree["agents"][0]["status"], "done");
    assert!(tree["agents"][0]["summary"].as_str().unwrap().starts_with("Unito: counter.py"), "{tree}");
}

/// A builder may change only its part's files; anything else is refused before it is written.
#[test]
fn a_write_outside_the_part_is_refused_and_never_merged() {
    let ws = builder_ws(&[("main.py", "x = 1\n")]);
    let chat = Parts::new(
        vec![turn(vec![build_call("Write parser.py.", &["parser.py"])])],
        vec![("Write parser.py", vec![
            turn(vec![call("apply_edit", json!({"path": "main.py", "old": "x = 1", "new": "x = 2"})),
                      call("write_file", json!({"path": "parser.py", "content": "def parse(t):\n    return t.split()\n"}))]),
            turn(vec![call("report", json!({"result": "parser.py written."}))]),
        ])],
    );
    let job = builder_job(1);
    run_builders(&ws, &chat, &job, 3);
    assert_eq!(ws.files.lock().unwrap().get("main.py").map(String::as_str), Some("x = 1\n"));
    assert!(ws.files.lock().unwrap().contains_key("parser.py"));
    assert!(!ws.log.lock().unwrap().iter().any(|l| l.ends_with(":write:main.py") && l.starts_with("copy") && false));
    assert_eq!(delegate_rows(&job)[0]["merged"], json!(["parser.py"]));
}

/// A part whose check fails is not merged as passed, and its work is not thrown away either: the
/// files stay in the project and Arc reads where they are and the check's output (revisione
/// 2026-11-29: a slow model's helper wrote for half an hour and every file was deleted).
#[test]
fn a_part_whose_check_fails_leaves_its_files_in_the_project() {
    let ws = builder_ws(&[]);
    ws.results.lock().unwrap().insert("python_test".into(), json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": "AssertionError: 2 != 3"}));
    let chat = Parts::new(
        vec![turn(vec![build_call("Write sums.py.", &["sums.py"])])],
        vec![("Write sums.py", vec![
            turn(vec![call("write_file", json!({"path": "sums.py", "content": "def total(x):\n    return 2\n"}))]),
            turn(vec![call("report", json!({"result": "sums.py done."}))]),
        ])],
    );
    let job = builder_job(1);
    run_builders(&ws, &chat, &job, 3);
    assert_eq!(ws.files.lock().unwrap().get("sums.py").map(String::as_str), Some("def total(x):\n    return 2\n"), "the builder's work is kept");
    let rows = delegate_rows(&job);
    assert_eq!((rows[0]["ok"].clone(), rows[0]["reason"].clone(), rows[0]["check_ok"].clone()), (json!(false), json!("part_check_failed"), json!(false)));
    assert_eq!((rows[0]["kept"].clone(), rows[0].get("merged")), (json!(["sums.py"]), None), "kept, never reported as merged: {rows:?}");
    assert_eq!(job.board().snapshot(monotonic())["agents"][0]["summary"], "Verifica della parte non superata: file lasciati nel progetto");
}

/// What Arc reads for a part that was not merged: where its files are, what the check said and what
/// to do next.
#[test]
fn a_part_that_is_not_merged_tells_arc_where_its_files_are() {
    let ws = builder_ws(&[]);
    ws.results.lock().unwrap().insert("python_test".into(), json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": "AssertionError: 2 != 3"}));
    let chat = Parts::new(vec![], vec![("Write sums.py", vec![
        turn(vec![call("write_file", json!({"path": "sums.py", "content": "def total(x):\n    return 2\n"}))]),
    ])]);
    let result = build_directly(&ws, &chat, "Write sums.py.", &["sums.py"]);
    assert_eq!((result["ok"].clone(), result["reason"].clone(), result["kept"].clone()), (json!(false), json!("part_check_failed"), json!(["sums.py"])), "{result}");
    assert!(result["output"].as_str().unwrap().contains("AssertionError: 2 != 3"), "{result}");
    let detail = result["detail"].as_str().unwrap();
    assert!(detail.contains("in the project") && detail.contains("fix") && detail.contains("check"), "{detail}");
}

/// A part that is not merged and changed a file the project already had: the builder's version is
/// left in the project, and Arc reads which files replaced an earlier version, apart from the new
/// ones (review 2026-11-29: a broken edit over a working file was named as if it were new).
#[test]
fn a_part_not_merged_names_the_files_it_replaced() {
    let ws = builder_ws(&[("sums.py", "def total(x):\n    return sum(x)\n")]);
    ws.results.lock().unwrap().insert("python_test".into(), json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": "AssertionError: 2 != 3"}));
    let chat = Parts::new(vec![], vec![("Edit sums.py", vec![
        turn(vec![call("write_file", json!({"path": "sums.py", "content": "def total(x):\n    return 2\n"})),
                  call("write_file", json!({"path": "tests/test_sums.py", "content": "import sums\n"}))]),
    ])]);
    let result = build_directly(&ws, &chat, "Edit sums.py and test it.", &["sums.py", "tests/"]);
    assert_eq!((result["reason"].clone(), result["kept"].clone(), result["replaced"].clone()),
               (json!("part_check_failed"), json!(["sums.py", "tests/test_sums.py"]), json!(["sums.py"])), "{result}");
    assert_eq!(ws.files.lock().unwrap().get("sums.py").map(String::as_str), Some("def total(x):\n    return 2\n"));
    let detail = result["detail"].as_str().unwrap();
    assert!(detail.contains("sums.py replaced the version the project had before"), "{detail}");
    assert!(!detail.contains("tests/test_sums.py replaced"), "{detail}");
}

/// A builder forced to report by its budget (here the conversation's size) gets no second try:
/// its files stay in the project when the check fails, and are merged when it passes.
#[test]
fn a_builder_out_of_budget_keeps_what_it_wrote() {
    // Under write_file's 128 KB limit; written twice, it fills the conversation of a builder on a
    // model served with a 64K context (build_directly_small).
    let long = format!("X = 1\n# {}\n", "x".repeat(crate::developer_builder::BUILD_CONTEXT_BYTES * 2 / 3));
    let script = || vec![
        turn(vec![call("write_file", json!({"path": "table.py", "content": long.clone()}))]),
        turn(vec![call("write_file", json!({"path": "table.py", "content": long.clone()}))]),
        turn(vec![call("report", json!({"result": "table.py, not finished."}))]),
    ];
    let failing = builder_ws(&[]);
    *failing.pass_when.lock().unwrap() = Some("never written".into());
    let result = build_directly_small(&failing, &Parts::new(vec![], vec![("Write table.py", script())]), "Write table.py.", &["table.py"]);
    assert_eq!((result["reason"].clone(), result["budget_reached"].clone(), result["kept"].clone()), (json!("part_check_failed"), json!("context"), json!(["table.py"])), "{}", result["detail"]);
    assert_eq!(failing.files.lock().unwrap().get("table.py"), Some(&long));
    let passing = builder_ws(&[]);
    let result = build_directly_small(&passing, &Parts::new(vec![], vec![("Write table.py", script())]), "Write table.py.", &["table.py"]);
    assert_eq!((result["ok"].clone(), result["merged"].clone(), result["budget_reached"].clone()), (json!(true), json!(["table.py"]), json!("context")), "{}", result["detail"]);
}

/// A builder that stops without a report (out of budget and still calling tools): the files it wrote
/// stay in the project, and Arc reads what the part's check says of them.
#[test]
fn a_builder_that_never_reports_keeps_what_it_wrote() {
    // Under write_file's 128 KB limit; written twice, it fills the conversation of a builder on a
    // model served with a 64K context (build_directly_small).
    let long = format!("X = 1\n# {}\n", "x".repeat(crate::developer_builder::BUILD_CONTEXT_BYTES * 2 / 3));
    let ws = builder_ws(&[]);
    let chat = Parts::new(vec![], vec![("Write table.py", vec![
        turn(vec![call("write_file", json!({"path": "table.py", "content": long.clone()}))]),
        turn(vec![call("write_file", json!({"path": "table.py", "content": long.clone()}))]),
        turn(vec![call("read_file", json!({"path": "table.py"}))]),
    ])]);
    let result = build_directly_small(&ws, &chat, "Write table.py.", &["table.py"]);
    assert_eq!((result["ok"].clone(), result["reason"].clone(), result["kept"].clone()), (json!(false), json!("subagent_no_report"), json!(["table.py"])), "{}", result["detail"]);
    assert_eq!(result["check"]["ok"], json!(true), "the check ran on what it left: {}", result["check"]);
    assert!(result["detail"].as_str().unwrap().contains("in the project"), "{}", result["detail"]);
    assert_eq!(ws.files.lock().unwrap().get("table.py"), Some(&long));
    assert!(result.get("merged").is_none());
}

/// The Agenti panel's line for a part, in English first and in Italian: a part stopped early with its
/// files kept says so in words, never as a raw reason code.
#[test]
fn the_panel_says_what_became_of_a_part_in_the_persons_language() {
    use crate::developer_builder::part_outcome;
    let kept = json!({"ok": false, "reason": "subagent_no_report", "kept": ["a.py"]});
    let failed = json!({"ok": false, "reason": "part_check_failed", "kept": []});
    let merged = json!({"ok": true, "merged": ["a.py", "tests/test_a.py"]});
    let english = earendel_i18n::in_english(|| [&kept, &failed, &merged].map(part_outcome));
    assert_eq!(english, ["Not finished: files left in the project", "The part's check failed: not merged", "Merged: a.py, tests/test_a.py \u{b7} check passed"]);
    // A conflict or a write outside the part with files kept, and a reason with no words of its own
    // and nothing kept: words, never the raw code (review 2026-11-29).
    let conflict = json!({"ok": false, "reason": "merge_conflict", "kept": ["a.py"], "conflicts": ["b.py"]});
    let outside = json!({"ok": false, "reason": "outside_part", "kept": ["a.py"]});
    let unknown = json!({"ok": false, "reason": "subagent_no_report", "kept": []});
    let english = earendel_i18n::in_english(|| [&conflict, &outside, &unknown].map(part_outcome));
    assert_eq!(english, ["Files left in the project; others in conflict with the project", "Also wrote outside its part: files left in the project", "Not finished: not merged"]);
    let italian = { earendel_i18n::FORCED.with(|f| f.set(Some(false))); let out = part_outcome(&kept); earendel_i18n::FORCED.with(|f| f.set(None)); out };
    assert_eq!(italian, "Non finita: file lasciati nel progetto");
}

/// What goes into the project from a part that is not merged: only its own files, and only those
/// nobody changed in the project meanwhile; a file it deleted stays.
#[test]
fn only_a_parts_own_unchanged_files_are_kept() {
    use crate::developer_builder::{sorted_changes, Part};
    let part = Part { files: vec!["a.py".into(), "tests/".into(), "old.py".into()], check: json!({"command": "python3 a.py"}) };
    let map = |rows: &[(&str, &str)]| rows.iter().map(|(p, c)| (p.to_string(), json!(c))).collect::<BTreeMap<String, Value>>();
    let base = map(&[("a.py", "base"), ("main.py", "main"), ("old.py", "old"), ("tests/test_a.py", "t0")]);
    let copy = map(&[("a.py", "new"), ("main.py", "touched"), ("tests/test_a.py", "t1"), ("tests/test_b.py", "t2")]);
    let project = map(&[("a.py", "base"), ("main.py", "main"), ("old.py", "old"), ("tests/test_a.py", "someone else")]);
    let sorted = sorted_changes(&part, &base, &copy, &project);
    assert_eq!(sorted.clean, vec!["a.py".to_string(), "tests/test_b.py".to_string()]);
    assert_eq!(sorted.outside, vec!["main.py".to_string()]);
    assert_eq!(sorted.conflicts, vec!["tests/test_a.py".to_string()]);
    assert_eq!(sorted.deleted, vec!["old.py".to_string()]);
}

/// Two parts that change the same file: one is merged, the other comes back as a conflict with
/// the path and its own version, and the project keeps the merged one.
#[test]
fn overlapping_parts_merge_once_and_report_the_conflict() {
    let ws = builder_ws(&[("shared.py", "base\n")]);
    // Both parts take their copy before either merges (a model call takes time).
    let mut chat = Parts::new(
        vec![turn(vec![build_call("Part A: edit shared.py.", &["shared.py"]), build_call("Part B: edit shared.py.", &["shared.py"])])],
        vec![
            ("Part A", vec![turn(vec![call("write_file", json!({"path": "shared.py", "content": "from A\n"}))]), turn(vec![call("report", json!({"result": "A"}))])]),
            ("Part B", vec![turn(vec![call("write_file", json!({"path": "shared.py", "content": "from B\n"}))]), turn(vec![call("report", json!({"result": "B"}))])]),
        ],
    );
    chat.delay = 0.05;
    let job = builder_job(2);
    run_builders(&ws, &chat, &job, 3);
    let rows = delegate_rows(&job);
    let merged: Vec<&Value> = rows.iter().filter(|r| r["ok"] == json!(true)).collect();
    let conflicts: Vec<&Value> = rows.iter().filter(|r| r["reason"] == json!("merge_conflict")).collect();
    assert_eq!((merged.len(), conflicts.len()), (1, 1), "{rows:?}");
    assert_eq!(conflicts[0]["conflicts"], json!(["shared.py"]));
    let kept = ws.files.lock().unwrap().get("shared.py").cloned().unwrap();
    assert!(kept == "from A\n" || kept == "from B\n", "{kept}");
}

/// Stop exactly when the private check has returned but the builder has not
/// handed anything back. No race against the subprocess or timer sleeps.
#[test]
fn a_builder_stopped_at_the_private_check_never_promotes_or_keeps_drafts() {
    use crate::agent_board::{Board, Stop, STOPPED_REASON};
    use crate::job_runner::RustWs;
    use std::fs;

    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct StopAfterCheck(Arc<Board>, AtomicBool);
    impl Callable for StopAfterCheck {
        fn identity(&self) -> u64 { self as *const Self as u64 }
        fn call<'a>(&'a self, args: Vec<Value>, kwargs: Map<String, Value>, _: Scope) -> Fut<'a, JR<Value>> {
            Box::pin(async move { self.call_sync(args, kwargs) })
        }
        fn call_sync(&self, args: Vec<Value>, _: Map<String, Value>) -> JR<Value> {
            if args[0]["checks_completed"] == 3 && !self.1.swap(true, Ordering::SeqCst) {
                let tree = self.0.snapshot(monotonic());
                let builder = &tree["agents"][0];
                assert_eq!(builder["last_step"]["tool"], "run_check");
                assert_eq!(self.0.stop(builder["id"].as_str().unwrap()), Stop::Asked);
            }
            Ok(Value::Null)
        }
    }

    let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"].into_iter().find(|p| Path::new(p).is_file()).unwrap();
    for (number, passed) in [(3, true), (4, false)] {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!("earendel-stop-part-{}", crate::journal::new_job_id()));
        fs::create_dir(&root).unwrap();
        let _scratch = Scratch(root.clone());
        fs::create_dir(root.join("tests")).unwrap();
        let before = b"VALUE = 1\n";
        fs::write(root.join("counter.py"), before).unwrap();
        fs::write(root.join("tests/test_counter.py"),
            "import unittest, bridge\nclass Counter(unittest.TestCase):\n def test_value(self): self.assertEqual(bridge.VALUE, 3)\n").unwrap();
        let config = earendel_sandbox::HostConfig { python: python.to_string(), support_dir: None };
        let ws = RustWs::open(&root, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
        let job = builder_job(1);
        let stop = StopAfterCheck(job.board(), AtomicBool::new(false));
        let cancel = Flag::default();
        // Only the choices are scripted. The tools, workspace clone, Python
        // suite and stop request use the same path as a real delegation.
        let chat = Script::new(vec![
            turn(vec![call("read_file", json!({"path":"counter.py"}))]),
            turn(vec![call("apply_edit", json!({"path":"counter.py","old":"VALUE = 1","new":format!("VALUE = {number}")})),
                      call("write_file", json!({"path":"bridge.py","content":"from counter import VALUE\n"}))]),
            json!({"content":"Exposed the counter.","tool_calls":[],"done_reason":"stop"}),
        ]);
        let mut h = host(&ws, &cancel, Some(&chat), None, None);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(5);
        // The parent passes syntax but fails its real tests because bridge.py
        // exists only in the copy. A private pass must not replace that failure.
        let syntax = block(job.run_one_check(&h, &json!({"profile":"python_check","path":""}), 0, "actor")).unwrap();
        assert_eq!(syntax["ok"], true, "{syntax}");
        let parent = block(job.run_one_check(&h, &json!({"profile":"python_test","path":"tests"}), 0, "actor")).unwrap();
        assert_eq!(parent["ok"], false, "{parent}");
        assert_eq!(parent["exit_code"], 1, "{parent}");
        assert!(!job.checks_green(&h).unwrap());
        h.progress_observer = Some(&stop);
        let args = json!({"kind":"build", "task":"Expose the counter.", "files":["counter.py","bridge.py"],
                          "check":{"profile":"python_test","path":"tests"}});
        let result = block(crate::developer_subagent::delegate(&job, &h, &args, 1)).unwrap();
        assert!(stop.1.load(Ordering::SeqCst), "no check reached the stop point: {result}");
        let history = job.history();
        let check = history.iter().find(|r| r["phase"] == "helper_check" && r["origin"] == "helper")
            .unwrap_or_else(|| panic!("missing private check: {history:?}"));
        assert_eq!(check["ok"], passed, "{check}");
        assert_eq!(check["exit_code"], if passed { 0 } else { 1 }, "{check}");
        assert_eq!(history.iter().filter(|r| r["phase"] == "check").count(), 2, "only parent checks: {history:?}");
        assert!(!job.checks_green(&h).unwrap(), "a private check cannot certify the unchanged project");
        assert_eq!(fs::read(root.join("counter.py")).unwrap(), before, "Stop was accepted: {result}");
        assert!(!root.join("bridge.py").exists(), "{result}");
        assert_eq!(fs::read_dir(root.join(crate::developer_builder::PARTS_DIR)).unwrap().count(), 0);
        assert_eq!(result["ok"], false);
        assert_eq!(result["reason"], STOPPED_REASON);
        assert!(result.get("merged").is_none() && result.get("kept").is_none());
        assert_eq!(delegate_rows(&job)[0]["reason"], STOPPED_REASON);
        assert_eq!(job.board().snapshot(monotonic())["agents"][0]["status"], "stopped");
        assert!(!cancel.is_set(), "the stop targeted this child only");
    }
}

/// A part whose check runs after its builder stopped (here a report given as text) sees the project
/// as it is after that check: a part merged meanwhile is a conflict, never overwritten (review
/// 2026-11-29: the changes were taken before the awaited check).
#[test]
fn a_part_checked_late_never_overwrites_a_part_merged_meanwhile() {
    let ws = builder_ws(&[("shared.py", "base\n")]);
    *ws.slow_check_when.lock().unwrap() = Some(("from A".into(), 0.5));
    let mut chat = Parts::new(
        vec![turn(vec![build_call("Part A: edit shared.py.", &["shared.py"]), build_call("Part B: edit shared.py.", &["shared.py"])])],
        vec![
            ("Part A", vec![
                turn(vec![call("write_file", json!({"path": "shared.py", "content": "from A\n"}))]),
                json!({"content": "shared.py is done.", "tool_calls": [], "done_reason": "stop"}),
            ]),
            ("Part B", vec![
                turn(vec![call("write_file", json!({"path": "shared.py", "content": "from B\n"}))]),
                turn(vec![call("read_file", json!({"path": "shared.py"}))]),
                turn(vec![call("report", json!({"result": "B"}))]),
            ]),
        ],
    );
    chat.delay = 0.05;
    let job = builder_job(2);
    run_builders(&ws, &chat, &job, 3);
    let rows = delegate_rows(&job);
    assert_eq!(ws.files.lock().unwrap().get("shared.py").map(String::as_str), Some("from B\n"), "{rows:?}");
    let b = rows.iter().find(|r| r["ok"] == json!(true)).expect("B merged");
    assert_eq!(b["merged"], json!(["shared.py"]), "{rows:?}");
    let a = rows.iter().find(|r| r["ok"] == json!(false)).expect("A not merged");
    assert_eq!((a["reason"].clone(), a["conflicts"].clone()), (json!("merge_conflict"), json!(["shared.py"])), "{rows:?}");
}

/// Parts of one turn run at the same time up to the job's cap, and one at a time with cap 1.
#[test]
fn parts_of_one_turn_run_together_up_to_the_cap() {
    let parts = |n: usize| -> (Vec<Value>, Vec<(String, Vec<Value>)>) {
        let calls = (0..n).map(|i| build_call(&format!("Part {i}: write p{i}.py."), &[&format!("p{i}.py")])).collect();
        let scripts = (0..n)
            .map(|i| (format!("Part {i}"), vec![
                turn(vec![call("write_file", json!({"path": format!("p{i}.py"), "content": format!("N = {i}\n")}))]),
                turn(vec![call("report", json!({"result": format!("p{i}.py")}))]),
            ]))
            .collect();
        (calls, scripts)
    };
    let mut seen = Vec::new();
    for cap in [1, 2, 3] {
        let ws = builder_ws(&[]);
        let (calls, scripts) = parts(3);
        let mut chat = Parts::new(vec![turn(calls)], scripts.iter().map(|(k, v)| (k.as_str(), v.clone())).collect());
        chat.delay = 0.15;
        let job = builder_job(cap);
        let started = monotonic();
        run_builders(&ws, &chat, &job, 3);
        let took = monotonic() - started;
        assert_eq!(ws.files.lock().unwrap().len(), 3, "every part merged (cap {cap})");
        seen.push((cap, chat.max_in_flight(), took));
    }
    assert_eq!(seen.iter().map(|(c, m, _)| (*c, *m)).collect::<Vec<_>>(), vec![(1, 1), (2, 2), (3, 3)], "{seen:?}");
    assert!(seen[2].2 < seen[0].2 * 0.6, "three at once take well under the serial time: {seen:?}");
}

/// The person stops one of two parts working at once: its model call is dropped, it is not merged,
/// and the other part is merged as usual.
#[test]
fn stopping_one_part_leaves_the_other_working_and_merged() {
    let ws = builder_ws(&[]);
    let mut chat = Parts::new(
        vec![turn(vec![build_call("Part slow: write slow.py.", &["slow.py"]), build_call("Part fast: write fast.py.", &["fast.py"])])],
        vec![
            ("Part slow", vec![turn(vec![call("report", json!({"result": "late"}))])]),
            ("Part fast", vec![turn(vec![call("write_file", json!({"path": "fast.py", "content": "OK = 1\n"}))]), turn(vec![call("report", json!({"result": "fast.py"}))])]),
        ],
    );
    chat.hang = Some("Part slow".into());
    chat.delay = 0.3;
    let job = builder_job(2);
    let board = job.board();
    let stopper = std::thread::spawn(move || {
        for _ in 0..1000 {
            let tree = board.snapshot(monotonic());
            let rows = tree["agents"].as_array().cloned().unwrap_or_default();
            let working = rows.iter().filter(|r| r["status"] == "working").count();
            if working == 2 {
                let slow = rows.iter().find(|r| r["goal"].as_str().unwrap().starts_with("Part slow")).unwrap()["id"].as_str().unwrap().to_string();
                return Some((board.stop(&slow), working));
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        None
    });
    let started = monotonic();
    run_builders(&ws, &chat, &job, 3);
    let (asked, together) = stopper.join().unwrap().expect("both parts were seen working at once");
    assert_eq!((asked, together), (crate::agent_board::Stop::Asked, 2));
    assert!(monotonic() - started < 20.0, "the hung part did not hold the job");
    assert!(chat.dropped.load(Ordering::SeqCst), "the stopped part's model call was dropped");
    let files = ws.files.lock().unwrap().clone();
    assert!(files.contains_key("fast.py") && !files.contains_key("slow.py"), "{files:?}");
    let rows = delegate_rows(&job);
    assert!(rows.iter().any(|r| r["reason"] == json!("stopped_by_person")), "{rows:?}");
    assert!(rows.iter().any(|r| r["merged"] == json!(["fast.py"])), "{rows:?}");
}

/// With delegate on, Arc's opening carries the general teamwork rule; off, the opening is unchanged.
#[test]
fn the_teamwork_rule_is_in_the_opening_only_when_arc_may_delegate() {
    for on in [true, false] {
        let ws = builder_ws(&[]);
        let cancel = Flag::default();
        let chat = Script::new(vec![turn(vec![])]);
        let reviewer = Script::new(vec![]);
        let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
        let job = if on { builder_job(1) } else { tool_job(contract("python")) };
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(1);
        let _ = block(job.run_tool_loop(&h));
        let opening = chat.seen.lock().unwrap()[0].to_string();
        assert_eq!(opening.contains("<teamwork>"), on);
    }
}

/// A builder's report whose part check fails goes back to the builder with the check's output; it
/// fixes the part, reports again, and only then is the part merged. Arc never reads the failure.
#[test]
fn a_failed_part_check_goes_back_to_the_builder_which_fixes_its_part() {
    let ws = builder_ws(&[]);
    *ws.pass_when.lock().unwrap() = Some("len(lines)".into());
    let chat = Parts::new(
        vec![turn(vec![build_call("Write counter.py with count(lines).", &["counter.py"])])],
        vec![("Write counter.py", vec![
            turn(vec![call("write_file", json!({"path": "counter.py", "content": "def count(lines):\n    return 0\n"}))]),
            turn(vec![call("report", json!({"result": "counter.py written."}))]),
            turn(vec![call("write_file", json!({"path": "counter.py", "content": "def count(lines):\n    return len(lines)\n"}))]),
            turn(vec![call("report", json!({"result": "counter.py fixed."}))]),
        ])],
    );
    let job = builder_job(1);
    run_builders(&ws, &chat, &job, 3);
    assert_eq!(ws.files.lock().unwrap().get("counter.py").map(String::as_str), Some("def count(lines):\n    return len(lines)\n"));
    let rows = delegate_rows(&job);
    assert_eq!((rows[0]["ok"].clone(), rows[0]["merged"].clone(), rows[0]["check_ok"].clone()), (json!(true), json!(["counter.py"]), json!(true)), "{rows:?}");
    assert!(chat.parts.lock().unwrap()[0].1.is_empty(), "the builder made both reports");
}

/// A part that still fails after the retries comes back to Arc as part_check_failed, never merged as
/// passed; its files are left in the project for Arc to fix.
#[test]
fn a_part_that_keeps_failing_its_check_is_given_up_after_the_retries() {
    let ws = builder_ws(&[]);
    *ws.pass_when.lock().unwrap() = Some("never written".into());
    let report = || turn(vec![call("report", json!({"result": "done"}))]);
    let mut script = vec![turn(vec![call("write_file", json!({"path": "counter.py", "content": "X = 0\n"}))])];
    script.extend((0..=crate::developer_builder::CHECK_RETRIES).map(|_| report()));
    let chat = Parts::new(vec![turn(vec![build_call("Write counter.py.", &["counter.py"])])], vec![("Write counter.py", script)]);
    let job = builder_job(1);
    run_builders(&ws, &chat, &job, 3);
    assert_eq!(ws.files.lock().unwrap().get("counter.py").map(String::as_str), Some("X = 0\n"), "left in the project for Arc to fix");
    let rows = delegate_rows(&job);
    assert_eq!((rows[0]["reason"].clone(), rows[0]["check_ok"].clone(), rows[0]["kept"].clone()), (json!("part_check_failed"), json!(false), json!(["counter.py"])));
    assert!(rows[0].get("merged").is_none(), "never reported as merged: {rows:?}");
    assert!(chat.parts.lock().unwrap()[0].1.is_empty(), "the builder reported once more per retry");
}

/// Live test 2026-10-30, b2: the codice fiscale builder ran out of thinking budget and Arc wrote the
/// part itself, wrongly. A builder stopped on its budget is tried once more on a smaller part: the
/// part's source without its tests, checked by compiling it; the tests are left to Arc.
#[test]
fn a_builder_out_of_thinking_budget_is_retried_once_on_a_smaller_part() {
    let ws = builder_ws(&[]);
    let chat = Parts::new(
        vec![turn(vec![build_call("Write fiscal.py with valid(code).", &["fiscal.py", "tests/test_fiscal.py"])])],
        vec![("Write fiscal.py", vec![
            json!({"error": "thinking_budget"}),
            turn(vec![call("write_file", json!({"path": "fiscal.py", "content": "def valid(code):\n    return len(code) == 16\n"}))]),
            turn(vec![call("report", json!({"result": "fiscal.py: valid(code)."}))]),
        ])],
    );
    let job = builder_job(1);
    run_builders(&ws, &chat, &job, 3);
    let rows = delegate_rows(&job);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0]["reason"], json!("subagent_thinking_budget"), "{rows:?}");
    assert_eq!((rows[1]["ok"].clone(), rows[1]["files"].clone(), rows[1]["merged"].clone(), rows[1]["retry"].clone()),
               (json!(true), json!(["fiscal.py"]), json!(["fiscal.py"]), json!(true)), "{rows:?}");
    assert!(ws.files.lock().unwrap().contains_key("fiscal.py"));
    assert!(chat.parts.lock().unwrap()[0].1.is_empty(), "the second builder used the rest of the script");
}

/// The first builder's drafts of the files left to Arc are in the project: Arc reads that it finishes
/// them, not that it writes them from nothing.
#[test]
fn after_a_smaller_retry_arc_reads_where_the_first_builders_drafts_are() {
    let ws = builder_ws(&[]);
    let chat = Parts::new(vec![], vec![("Write fiscal.py", vec![
        turn(vec![call("write_file", json!({"path": "tests/test_fiscal.py", "content": "import unittest\n"}))]),
        json!({"error": "thinking_budget"}),
        turn(vec![call("write_file", json!({"path": "fiscal.py", "content": "def valid(code):\n    return len(code) == 16\n"}))]),
        turn(vec![call("report", json!({"result": "fiscal.py: valid(code)."}))]),
    ])]);
    let result = build_directly(&ws, &chat, "Write fiscal.py with valid(code).", &["fiscal.py", "tests/test_fiscal.py"]);
    assert_eq!((result["ok"].clone(), result["merged"].clone()), (json!(true), json!(["fiscal.py"])), "{result}");
    let detail = result["detail"].as_str().unwrap();
    assert!(detail.contains("Write tests/test_fiscal.py yourself. The first builder's drafts are in the project (tests/test_fiscal.py)"), "{detail}");
    assert_eq!(ws.files.lock().unwrap().get("tests/test_fiscal.py").map(String::as_str), Some("import unittest\n"));
}

/// A draft of the first builder that took the place of a file the project had: Arc reads so.
#[test]
fn after_a_smaller_retry_arc_reads_which_drafts_replaced_a_file() {
    let ws = builder_ws(&[("tests/test_fiscal.py", "import unittest  # the project's own\n")]);
    let chat = Parts::new(vec![], vec![("Write fiscal.py", vec![
        turn(vec![call("write_file", json!({"path": "tests/test_fiscal.py", "content": "import unittest\n"}))]),
        json!({"error": "thinking_budget"}),
        turn(vec![call("write_file", json!({"path": "fiscal.py", "content": "def valid(code):\n    return len(code) == 16\n"}))]),
        turn(vec![call("report", json!({"result": "fiscal.py: valid(code)."}))]),
    ])]);
    let result = build_directly(&ws, &chat, "Write fiscal.py with valid(code).", &["fiscal.py", "tests/test_fiscal.py"]);
    assert_eq!((result["ok"].clone(), result["merged"].clone(), result["replaced"].clone()), (json!(true), json!(["fiscal.py"]), json!(["tests/test_fiscal.py"])), "{result}");
    let detail = result["detail"].as_str().unwrap();
    assert!(detail.ends_with("finish from them. tests/test_fiscal.py replaced the version the project had before."), "{detail}");
}

/// The smaller part: sources without tests, compiled as the check; nothing smaller than one file.
#[test]
fn the_smaller_part_keeps_the_source_and_leaves_the_tests() {
    use crate::developer_builder::Part;
    let part = Part { files: vec!["fiscal.py".into(), "tests/test_fiscal.py".into()], check: json!({"profile": "python_test", "path": "tests"}) };
    let (smaller, left) = part.smaller().unwrap();
    assert_eq!((smaller.files.clone(), smaller.check.clone(), left), (vec!["fiscal.py".to_string()], json!({"profile": "python_check", "path": "fiscal.py"}), vec!["tests/test_fiscal.py".to_string()]));
    let two = Part { files: vec!["a.py".into(), "b.py".into()], check: json!({"command": "python3 a.py"}) };
    assert_eq!((two.smaller().unwrap().0.files, two.smaller().unwrap().0.check), (vec!["a.py".to_string()], json!({"profile": "python_check", "path": "a.py"})));
    let js = Part { files: vec!["app.js".into(), "app.test.js".into()], check: json!({"command": "node app.test.js"}) };
    assert!(js.smaller().is_none(), "the host compiles only Python sources as a smaller part's check");
    assert!(Part { files: vec!["one.py".into()], check: json!({"profile": "python_test", "path": "tests"}) }.smaller().is_none());
}

/// When the brief found independent pieces, Arc's opening lists them as ready build calls.
#[test]
fn the_pieces_the_brief_found_are_built_by_helpers_the_host_starts() {
    let ws = builder_ws(&[]);
    let cancel = Flag::default();
    let chat = Script::new(vec![turn(vec![])]);
    let reviewer = Script::new(vec![]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let job = builder_job(3);
    block(job.init(&h, Value::Null)).unwrap();
    job.with_state(|st| st.tl.brief = json!({"goal": "Tre strumenti", "requirements": ["a", "b"], "interfaces": [], "constraints": [], "acceptance": [],
        "open_questions": [], "targets": [], "parts": [
            {"goal": "Celsius e Fahrenheit", "files": ["temperature.py", "tests/test_temperature.py"], "check": "python_test on tests"},
            {"goal": "Palindromi", "files": ["palindrome.py", "tests/test_palindrome.py"], "check": ""}]}));
    job.init_tool_loop(2);
    let _ = block(job.run_tool_loop(&h));
    let seen = chat.seen.lock().unwrap().iter().map(|m| m.to_string()).collect::<Vec<_>>();
    let arc = seen.iter().find(|m| m.contains("<parts")).expect("Arc's opening");
    assert!(arc.contains("temperature.py, tests/test_temperature.py") && arc.contains("2. Palindromi") && arc.contains("Subagents build these pieces now"), "{arc}");
    assert_eq!(delegate_rows(&job).len(), 2, "one helper per piece, started by the host");
}

/// A brief of three pieces, each one module with its tests, for the host to start.
fn three_part_brief() -> Value {
    json!({"goal": "Tre strumenti", "requirements": ["a"], "interfaces": [], "constraints": [], "acceptance": [], "open_questions": [], "targets": [],
           "parts": (0..3).map(|i| json!({"goal": format!("Piece {i}: p{i}.py with its tests."), "files": [format!("p{i}.py"), format!("tests/test_p{i}.py")], "check": ""})).collect::<Vec<_>>()})
}

fn piece_scripts(n: usize) -> Vec<(String, Vec<Value>)> {
    (0..n)
        .map(|i| (format!("Piece {i}"), vec![
            turn(vec![call("write_file", json!({"path": format!("p{i}.py"), "content": format!("N = {i}\n")}))]),
            turn(vec![call("report", json!({"result": format!("p{i}.py")}))]),
        ]))
        .collect()
}

fn run_with_brief(ws: &MemWs, chat: &Parts, job: &Job, brief: Value, turns: i64) {
    let cancel = Flag::default();
    let reviewer = Script::new(vec![]);
    let h = host(ws, &cancel, Some(chat), Some(&reviewer), None);
    block(job.init(&h, Value::Null)).unwrap();
    job.with_state(|st| st.tl.brief = brief);
    job.init_tool_loop(turns);
    let _ = block(job.run_tool_loop(&h));
}

/// 2026-11-01 (founder): the orchestrator starts the helpers, the model does not have to choose to.
/// Three pieces: three builders in the first turn, before Arc's first model call; Arc integrates.
#[test]
fn a_brief_with_three_pieces_starts_three_builders_before_arc_speaks() {
    let ws = builder_ws(&[]);
    let scripts = piece_scripts(3);
    let mut chat = Parts::new(vec![turn(vec![])], scripts.iter().map(|(k, v)| (k.as_str(), v.clone())).collect());
    chat.delay = 0.05;
    let job = builder_job(3);
    run_with_brief(&ws, &chat, &job, three_part_brief(), 2);
    let rows = delegate_rows(&job);
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(rows.iter().all(|r| r["ok"] == json!(true) && r["step"] == json!(1)), "all in the host's first turn: {rows:?}");
    for i in 0..3 {
        assert!(ws.files.lock().unwrap().contains_key(&format!("p{i}.py")), "p{i}.py merged");
    }
    assert_eq!(chat.max_in_flight(), 3);
    assert!(chat.arc.lock().unwrap().is_empty(), "Arc spoke after the helpers, in turn 2");
    assert_eq!(job.board().snapshot(monotonic())["agents"].as_array().unwrap().len(), 3, "the Agenti panel lists the three helpers");
}

/// One piece is no split: no builder, Arc builds alone from its first turn.
#[test]
fn a_brief_with_one_piece_starts_no_builder() {
    let ws = builder_ws(&[]);
    let chat = Parts::new(vec![turn(vec![])], vec![]);
    let job = builder_job(3);
    let mut brief = three_part_brief();
    brief["parts"] = json!([brief["parts"][0].clone()]);
    run_with_brief(&ws, &chat, &job, brief, 1);
    assert!(delegate_rows(&job).is_empty());
    assert!(chat.arc.lock().unwrap().is_empty(), "Arc's first turn was a model call");
}

/// With one slot (the Mac's memory taken) the helpers wait in turn: never two at once, all merged.
#[test]
fn with_one_slot_the_host_started_builders_wait_in_turn() {
    let ws = builder_ws(&[]);
    let scripts = piece_scripts(3);
    let mut chat = Parts::new(vec![turn(vec![])], scripts.iter().map(|(k, v)| (k.as_str(), v.clone())).collect());
    chat.delay = 0.05;
    let job = builder_job(1);
    job.with_state(|st| st.tl.memory_limited = true);
    // A large plan: three pieces of three files each.
    let mut large = three_part_brief();
    for (i, part) in large["parts"].as_array_mut().unwrap().iter_mut().enumerate() {
        part["files"].as_array_mut().unwrap().push(json!(format!("p{i}_data.py")));
    }
    run_with_brief(&ws, &chat, &job, large, 2);
    assert_eq!(chat.max_in_flight(), 1);
    assert_eq!(delegate_rows(&job).iter().filter(|r| r["ok"] == json!(true)).count(), 3);
}

/// collaudo-unica, 2026-11-25 (build d3769b0d, one model, one slot): a small stock-keeping project
/// was split into three helpers that ran one after the other (318 + 318 + 716 s), each from an
/// empty context, and the job took 36 minutes. Helpers that cannot run at the same time save no
/// time: with one slot a small plan is built by Arc alone, and Arc is not told to delegate it.
#[test]
fn with_one_slot_a_small_plan_is_built_by_arc_alone() {
    let ws = builder_ws(&[]);
    let cancel = Flag::default();
    let chat = Script::new(vec![turn(vec![])]);
    let reviewer = Script::new(vec![]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let job = builder_job(1);
    block(job.init(&h, Value::Null)).unwrap();
    job.with_state(|st| st.tl.brief = three_part_brief());
    job.init_tool_loop(1);
    let _ = block(job.run_tool_loop(&h));
    assert!(delegate_rows(&job).is_empty(), "no helper for six files on one slot");
    let seen = chat.seen.lock().unwrap().iter().map(|m| m.to_string()).collect::<Vec<_>>();
    assert!(!seen.is_empty(), "Arc's first turn was a model call");
    assert!(seen.iter().all(|m| !m.contains("<parts")), "Arc is not asked to delegate what the host chose not to split: {seen:?}");
}

/// The entry point connects the other pieces, so it is never a helper's piece (the brief is told so;
/// collaudo-unica: «Command-line interface and data persistence», main.py, was the third helper and
/// the slowest). With room for helpers the other pieces still go to them.
#[test]
fn the_piece_that_owns_the_entry_point_is_arcs_own() {
    let mut brief = three_part_brief();
    brief["parts"].as_array_mut().unwrap().push(json!({"goal": "Command line", "files": ["main.py", "tests/test_main.py"], "check": ""}));
    let calls = crate::developer_builder::host_build_calls(&brief, "python", 3).unwrap();
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert!(!Value::Array(calls).to_string().contains("main.py"));
    // Two pieces, one of them the entry point: nothing is left to split.
    let two = json!({"parts": [brief["parts"][0].clone(), brief["parts"][3].clone()]});
    assert!(crate::developer_builder::host_build_calls(&two, "python", 3).is_none());
    assert!(!crate::developer_builder::split_pays(&two, 3));
    for entry in ["src/main.rs", "cli.py", "index.js", "app/__main__.py"] {
        assert!(crate::developer_builder::owns_entry_point(&json!({"files": [entry]})), "{entry}");
    }
    for module in ["maintenance.py", "tests/test_main.py", "indexer.js", "lib/stats.py"] {
        assert!(!crate::developer_builder::owns_entry_point(&json!({"files": [module]})), "{module}");
    }
}

/// A helper whose piece fails its check: not merged, and its result goes back to Arc, who goes on.
#[test]
fn a_failed_host_started_builder_goes_back_to_arc() {
    let ws = builder_ws(&[]);
    ws.results.lock().unwrap().insert("python_test".into(), json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": "AssertionError"}));
    let scripts = piece_scripts(3);
    let chat = Parts::new(vec![turn(vec![])], scripts.iter().map(|(k, v)| (k.as_str(), v.clone())).collect());
    let job = builder_job(3);
    run_with_brief(&ws, &chat, &job, three_part_brief(), 2);
    let rows = delegate_rows(&job);
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r["ok"] == json!(false)), "{rows:?}");
    assert!(chat.arc.lock().unwrap().is_empty(), "Arc took over in turn 2");
}

#[test]
fn autonomous_builders_do_not_overwrite_newer_files_or_existing_sources_on_failure() {
    for changed in [true, false] {
        let ws = builder_ws(&[("part.py", "old\n")]);
        ws.results.lock().unwrap().insert("python_test".into(), json!({"ok":false,"exit_code":1,"stderr":"AssertionError"}));
        let cancel = Flag::default();
        let chat = Parts::new(vec![], vec![("Work", vec![
            turn(vec![call("write_file", json!({"path":"part.py","content":"new\n"}))]),
            json!({"content":"Draft only."}),
        ])]);
        let h = host(&ws, &cancel, Some(&chat), None, None);
        let job = builder_job(1);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(3);
        job.note_start_files(&h).unwrap();
        job.with_state(|st| st.tl.combined_checks = vec![json!({"profile":"python_test","path":""})]);
        if changed {
            ws.files.lock().unwrap().insert("part.py".into(), "edited while queued\n".into());
        }
        let part = crate::developer_builder::Part { files: vec!["part.py".into()], check: json!({"profile":"python_test","path":""}) };
        let result = block(crate::developer_builder::build(&job, &h, "Work".into(), part, 1)).unwrap();
        assert_eq!(result["reason"], if changed { "merge_conflict" } else { "part_check_failed" });
        assert_eq!(ws.files.lock().unwrap()["part.py"], if changed { "edited while queued\n" } else { "old\n" });
        if changed {
            assert_eq!(chat.max_in_flight(), 0);
        } else {
            assert_eq!(result["part_version"]["part.py"], "new\n");
        }
    }
}

fn interrupted_assignment(job: &Job, ws: &MemWs, chat: &Parts, retries: usize) -> Value {
    let cancel = Flag::default();
    let h = host(ws, &cancel, Some(chat), None, None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    job.note_start_files(&h).unwrap();
    let check = json!({"profile":"python_test","path":""});
    job.with_state(|st| {
        st.tl.combined_checks = vec![check.clone()];
        st.tl.cfg.generation_retries = retries;
    });
    let part = crate::developer_builder::Part { files: vec!["part.py".into()], check };
    block(crate::developer_builder::build(job, &h, "Work".into(), part, 1)).unwrap()
}

#[test]
fn interrupted_assignment_hands_private_writes_to_one_fresh_worker() {
    let ws = builder_ws(&[]);
    *ws.pass_when.lock().unwrap() = Some("n = 42".into());
    let mut chat = Parts::new(vec![], vec![("Work", vec![
        turn(vec![call("write_file", json!({"path":"part.py", "content":"n = 1\n"}))]),
        json!({"error":"local_model_incomplete"}),
        json!({"error":"local_model_truncated"}),
        turn(vec![call("apply_edit", json!({"path":"part.py","old":"n = 1","new":"n = 42"}))]),
        turn(vec![call("report", json!({"result":"Finished"}))]),
    ])]);
    let sent = Arc::new(Mutex::new(Vec::new()));
    let capture = sent.clone();
    chat.observe = Some(Box::new(move |messages| capture.lock().unwrap().push(messages.to_string())));
    let job = builder_job(1);
    let result = interrupted_assignment(&job, &ws, &chat, 1);
    assert_eq!(result["merged"], json!(["part.py"]), "{result}");
    assert_eq!(ws.files.lock().unwrap()["part.py"], "n = 42\n");
    assert_eq!(result["turns"], 4, "the spent turns remain charged");
    assert_eq!(job.history().iter().filter(|r| r["phase"] == "builder_handoff").count(), 1);
    assert_eq!(ws.log.lock().unwrap().iter().filter(|l| *l == "project:write:part.py").count(), 1);
    let requests = sent.lock().unwrap();
    assert!(requests[2].contains("n = 1"), "ordinary generation retry retains the conversation");
    assert!(!requests[3].contains("n = 1"), "the replacement gets a fresh context");
    assert!(requests[3].contains("part.py"), "the assignment and private files remain visible");
}

#[test]
fn interrupted_assignment_does_not_restart_over_an_edit_in_the_project() {
    let ws = Arc::new(builder_ws(&[("part.py", "original\n")]));
    let mut chat = Parts::new(vec![], vec![("Work", vec![
        turn(vec![call("write_file", json!({"path":"part.py","content":"private\n"}))]),
        json!({"error":"local_model_incomplete"}),
        json!({"error":"local_model_incomplete"}),
    ])]);
    let project = ws.clone();
    chat.observe = Some(Box::new(move |messages| {
        if messages.contains("private\\n") {
            project.files.lock().unwrap().insert("part.py".into(), "edited\n".into());
        }
    }));
    let job = builder_job(1);
    let result = interrupted_assignment(&job, &ws, &chat, 1);
    assert_eq!(ws.files.lock().unwrap()["part.py"], "edited\n");
    assert_eq!(result["conflicts"], json!(["part.py"]));
    assert!(result.get("check").is_none());
    assert!(!job.history().iter().any(|r| r["phase"] == "builder_handoff"));
}

#[test]
fn interrupted_assignment_never_runs_or_promotes_abandoned_drafts() {
    for (retries, checked, handoffs) in [(0, false, 0), (1, false, 1), (1, true, 0)] {
        let ws = builder_ws(&[]);
        if checked {
            *ws.pass_when.lock().unwrap() = Some("impossible".into());
        }
        let mut replies = vec![turn(vec![call("write_file", json!({"path":"part.py","content":"unfinished\n"}))])];
        if checked {
            replies.push(turn(vec![call("report", json!({"result":"First check"}))]));
        }
        replies.extend(vec![json!({"error":"local_model_incomplete"}); 4]);
        let chat = Parts::new(vec![], vec![("Work", replies)]);
        let job = builder_job(1);
        let result = interrupted_assignment(&job, &ws, &chat, retries);
        assert_eq!(result["reason"], "subagent_local_model_incomplete", "{result}");
        assert!(result.get("check").is_none(), "must not run an implicit check: {result}");
        if !checked {
            assert_eq!(job.board().snapshot(monotonic())["agents"][0]["last_step"]["tool"], "write_file");
        }
        assert!(!ws.files.lock().unwrap().contains_key("part.py"));
        assert_eq!(result["part_version"]["part.py"], "unfinished\n");
        assert_eq!(job.history().iter().filter(|r| r["phase"] == "builder_handoff").count(), handoffs);
    }
}

#[test]
fn interrupted_assignment_requires_an_explicit_report_before_testing_the_draft() {
    let ws = builder_ws(&[]);
    let chat = Parts::new(vec![], vec![("Work", vec![
        turn(vec![call("write_file", json!({"path":"part.py", "content":"private\n"}))]),
        json!({"error":"local_model_incomplete"}),
        json!({"error":"local_model_truncated"}),
        json!({"content":"I could not complete this part."}),
    ])]);
    let job = builder_job(1);
    let result = interrupted_assignment(&job, &ws, &chat, 1);
    assert_eq!(result["reason"], "subagent_no_report", "{result}");
    assert_eq!(result["part_version"]["part.py"], "private\n");
    assert_eq!(job.board().snapshot(monotonic())["agents"][0]["last_step"]["tool"], "write_file");
    assert!(!ws.files.lock().unwrap().contains_key("part.py"));
}

#[test]
fn interrupted_assignment_stop_wins_even_as_a_replacement_reports() {
    let ws = builder_ws(&[]);
    let job = builder_job(1);
    let board = job.board();
    let mut chat = Parts::new(vec![], vec![("Work", vec![
        turn(vec![call("write_file", json!({"path":"part.py", "content":"private\n"}))]),
        json!({"error":"local_model_incomplete"}),
        json!({"error":"local_model_truncated"}),
        turn(vec![call("report", json!({"result":"Finished"}))]),
    ])]);
    let calls = std::sync::atomic::AtomicUsize::new(0);
    chat.observe = Some(Box::new(move |_| {
        if calls.fetch_add(1, Ordering::SeqCst) == 3 {
            let tree = board.snapshot(monotonic());
            assert_eq!(tree["agents"].as_array().unwrap().len(), 1);
            assert_eq!(board.stop(tree["agents"][0]["id"].as_str().unwrap()), crate::agent_board::Stop::Asked);
        }
    }));
    let result = interrupted_assignment(&job, &ws, &chat, 1);
    assert_eq!(result["reason"], "stopped_by_person", "{result}");
    assert!(result.get("check").is_none());
    assert_eq!(job.board().snapshot(monotonic())["agents"][0]["last_step"]["tool"], "write_file");
    assert!(!ws.files.lock().unwrap().contains_key("part.py"));
}

#[test]
fn autonomous_builders_fall_back_to_the_actor_for_a_rejected_plan() {
    let ws = builder_ws(&[]);
    let mut inputs = contract("python");
    inputs["request"] = json!("Create two independent modules and test them.");
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs { delegate: true, ..ClassAttrs::default() }, cfg(),
                       inputs, s("fixture-model"), Value::Null);
    let chat = Parts::new(vec![json!({"content":"not JSON"}),turn(vec![call("write_file",json!({"path":"solo.py","content":"ok = True\n"}))])], vec![]);
    run_builders(&ws, &chat, &job, 2);
    assert!(job.history().iter().any(|row| row["phase"] == "orchestration" && row["reason"] == "invalid_split"));
    assert!(delegate_rows(&job).is_empty());
    assert_eq!(ws.files.lock().unwrap()["solo.py"],"ok = True\n");
}

#[test]
fn delegate_opt_out_closes_the_catalog_gateway_and_direct_execution() {
    use earendel_core::developer_intent::{FOLLOW_LABEL, FOLLOW_LABEL_EN};
    let previous = format!("Non delegare.{FOLLOW_LABEL}Ora usa più agenti.");
    let current = format!("Use agents.{FOLLOW_LABEL_EN}Now do not delegate.");
    for (request, allowed) in [
        ("Correggi i moduli. NON delegare.", false),
        ("Non usare sottoagenti per questa modifica.", false),
        ("Build two independent modules without subagents.", false),
        ("Please don’t delegate.", false),
        ("Only change a single file, no tests. Delegate inspection.", true),
        ("Scrivi «non delegare» nella guida, poi delega la verifica.", true),
        ("Translate 'do not delegate' and \"no agents\".", true),
        ("Keep the label `non delegare`. Use subagents.", true),
        ("Example:\n> Non delegare\nNow delegate.", true),
        ("Costruisci moduli con sottoagenti e non delegareX.", true),
        ("Build a single agent simulator. Delegate the tests.", true),
        (&previous, true),
        (&current, false),
    ] {
        let ws = MemWs::with(&[]);
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let mut terms = contract("python");
        terms["request"] = json!(request);
        let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs { delegate: true, small_toolset: true, shell: true, ..Default::default() }, cfg(),
            terms, s("fixture-model"), Value::Null);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(5);
        let offered = || tool_names(&crate::tool_loop::offered_tools(&job, &h)).contains(&"delegate".into());
        assert_eq!(offered(), allowed, "{request}");
        let found = guarded(&job, &h, "find_tools", json!({"query":"delegate"}), 1);
        assert_eq!(py::list(&found["matches"]).iter().any(|m| m["name"] == "delegate"), allowed, "{request}");
        if allowed {
            job.add_correction("Non delegare.");
            assert!(!offered());
        }
        let args = json!({"kind":"explore","task":"Inspect files."});
        assert_eq!(job.tool_arguments("delegate", &args).unwrap_err().message(), "unknown_tool");
        assert_eq!(guarded(&job, &h, "use_tool", json!({"name":"delegate","arguments":args}), 2)["reason"], "unknown_tool");
        assert_eq!(block(crate::developer_subagent::delegate(&job, &h, &args, 3)).unwrap()["reason"], "delegate_disabled");
        assert_eq!(job.with_state(|st| st.tl.delegations), 0);
    }
}
