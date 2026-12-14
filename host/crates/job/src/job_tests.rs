//! Rust tests of the developer job on in-memory host objects. Most behaviour is proven by the
//! unchanged Python tests through the bridge (tests/rust_port/jobs/run_tests.py) and the replay
//! differential; the tests here cover what those cannot drive: Python tests that patch module
//! internals or set private attributes (tests/rust_port/jobs/mapping.tsv), and the Rust-only
//! paths (the tokio deadline around a Rust generator).

use crate::developer_job::{ClassAttrs, Host, Job, Kind, Transport};
use crate::developer_jobs::{self as dj, JobsConfig};
use crate::pyshared::Fut;
use crate::jobs_host::{monotonic, Callable, Cancel, JobError, Scope, Workspace, JR};
use crate::jobs_py::{self as py, get, s};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[test]
fn nested_job_state_access_reports_both_sites_and_recovers() {
    use std::{panic::AssertUnwindSafe, sync::mpsc, time::Duration};

    // A broken guard must fail the test, even when it would wait on the mutex forever.
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let job = tool_job(contract("python"));
        let other = tool_job(contract("rust"));
        let first = line!() + 2;
        let panic = std::panic::catch_unwind(AssertUnwindSafe(|| {
            job.with_state(|_| other.with_state(|_| {
                job.with_state(|_| ());
            }));
        })).unwrap_err();
        let message = panic.downcast_ref::<String>().unwrap();
        for line in [first, first + 1] {
            assert!(message.contains(&format!("{}:{line}:", file!())), "{message}");
        }
        job.with_state(|_| ());
        send.send(()).unwrap();
    });
    receive.recv_timeout(Duration::from_secs(5)).expect("nested job state access hung or failed");
}

const PASSING: &str = "running 1 test\ntest t ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored";

#[derive(Default)]
struct MemWs {
    files: Mutex<BTreeMap<String, String>>,
    runs: Mutex<Vec<(String, String)>>,
    exports: Mutex<usize>,
    zip_exports: bool,
    results: Mutex<HashMap<String, Value>>,
    prerequisites: Mutex<Value>,
    /// The copied data's receipt, for the migration tests (None: no data store).
    data: Mutex<Option<Value>>,
    discarded: Mutex<Vec<Value>>,
    /// What observe_app answers; None: the workspace has no observe_app.
    observed: Mutex<Option<Value>>,
    /// The workspace offers the `diagnose` profile (the Rust sandbox does, Python's does not).
    diagnose: AtomicBool,
    /// An imported project's recipe; None: the project has none.
    recipe: Mutex<Option<Value>>,
    /// What check_web answers; None: the workspace has no browser.
    web: Mutex<Option<Value>>,
    root_unavailable: bool,
    /// Builder copies (open_fresh): this workspace's name and the writes of every copy, in order.
    name: String,
    /// A check passes only when some file holds this text (a builder fixing its part); None: fixed results.
    pass_when: Mutex<Option<String>>,
    /// The check takes this many seconds when some file holds this text (one part's slow check).
    slow_check_when: Mutex<Option<(String, f64)>>,
    log: Arc<Mutex<Vec<String>>>,
    /// Files under build/ as read_output_bytes reads them (view_image).
    outputs: Mutex<BTreeMap<String, Vec<u8>>>,
    /// Inject an I/O failure for a listed source or for writing a generated output.
    unreadable_source: Mutex<Option<String>>,
    output_write_error: Mutex<Option<String>>,
    /// What start_shell hands out (None: background unavailable), and the lines it was given.
    background: Mutex<Option<Arc<FakeRun>>>,
    /// What run_shell returns (None: not here), and the lines it ran.
    shell: Mutex<Option<Value>>,
    shells: Mutex<Vec<String>>,
    started: Mutex<Vec<String>>,
    /// The terminal level (empty: strict, as every fake before the levels), and the lines run open.
    level: Mutex<String>,
    opened: Mutex<Vec<String>>,
    /// Foreground commands may move to the background (`developer_tools::HANDOVER`).
    handover: AtomicBool,
    /// The timeout of each start_shell (None) or start_shell_idle (Some(idle)) and of each run_shell.
    start_limits: Mutex<Vec<(f64, Option<f64>)>>,
    shell_timeouts: Mutex<Vec<f64>>,
    /// What stage_migration answers (None: not here).
    stage: Mutex<Option<Value>>,
    /// install_package waits for a message on this before it answers (a slow npm install).
    install_wait: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    /// What commands() answers (None: not here).
    commands: Mutex<Option<Value>>,
}

/// A background command the test drives: what it printed so far, its result once ended.
#[derive(Default)]
struct FakeRun {
    printed: Mutex<String>,
    /// When not empty, the raw bytes printed instead of `printed`, read as the sandbox's `Live` reads
    /// them: the text is decoded lossily, the offsets count bytes.
    raw: Mutex<Vec<u8>>,
    result: Mutex<Option<Value>>,
    stopped: AtomicBool,
    /// `lift_idle_stop` was called.
    lifted: AtomicBool,
    ports: Vec<u16>,
    /// `finished` answers None this many times first (a run that ends while it is asked).
    unfinished_reads: std::sync::atomic::AtomicUsize,
}

impl crate::jobs_host::Background for FakeRun {
    fn output_since(&self, from: usize) -> (String, usize, usize) {
        let (bytes, next, missed) = self.bytes_since(from);
        (String::from_utf8_lossy(&bytes).into_owned(), next, missed)
    }
    fn bytes_since(&self, from: usize) -> (Vec<u8>, usize, usize) {
        let raw = self.raw.lock().unwrap();
        let printed = self.printed.lock().unwrap();
        let all: &[u8] = if raw.is_empty() { printed.as_bytes() } else { &raw };
        (all[from.min(all.len())..].to_vec(), all.len(), 0)
    }
    fn finished(&self) -> Option<Value> {
        if self.unfinished_reads.load(Ordering::SeqCst) > 0 {
            self.unfinished_reads.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        self.result.lock().unwrap().clone()
    }
    fn ports(&self) -> Vec<u16> {
        self.ports.clone()
    }
    fn lift_idle_stop(&self) {
        self.lifted.store(true, Ordering::SeqCst);
    }
    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let mut result = self.result.lock().unwrap();
        if result.is_none() {
            *result = Some(json!({"ok": false, "cancelled": true, "exit_code": -9}));
        }
    }
}

impl MemWs {
    fn with(files: &[(&str, &str)]) -> MemWs {
        let ws = MemWs { name: "project".into(), ..MemWs::default() };
        for (p, t) in files {
            ws.files.lock().unwrap().insert(p.to_string(), t.to_string());
        }
        *ws.prerequisites.lock().unwrap() = json!({"tools": {}, "scope": "unit fixture"});
        ws
    }
}

fn not_here<T>(name: &str) -> JR<T> {
    Err(JobError::raise("AttributeError", format!("'MemWs' object has no attribute '{name}'")))
}

impl Workspace for MemWs {
    fn has(&self, name: &str) -> bool {
        (name == "observe_app" && self.observed.lock().unwrap().is_some())
            || (name == "diagnose" && self.diagnose.load(Ordering::SeqCst))
            || (name == "check_web" && self.web.lock().unwrap().is_some())
            || name == "delete_file"
            || (name == crate::developer_tools::HANDOVER && self.handover.load(Ordering::SeqCst))
            || (name == "commands" && self.commands.lock().unwrap().is_some())
    }
    fn root(&self) -> JR<Option<String>> {
        Ok((!self.root_unavailable).then(|| "/owned-fixture/project".into()))
    }
    fn list_files(&self) -> JR<Value> {
        let files = self.files.lock().unwrap();
        Ok(Value::Array(
            files
                .iter()
                .map(|(p, t)| json!({"path": p, "bytes": t.len(), "sha256": py::sha256_hex(t.as_bytes())}))
                .collect(),
        ))
    }
    fn read_file(&self, path: &Value) -> JR<Value> {
        if self.unreadable_source.lock().unwrap().as_deref().is_some_and(|p| path.as_str() == Some(p)) {
            return Err(JobError::raise("OSError", "source unavailable"));
        }
        let files = self.files.lock().unwrap();
        files.get(&py::str_of(path)).map(|t| s(t)).ok_or_else(|| JobError::raise("KeyError", py::repr(path)))
    }
    fn write_file(&self, path: &Value, text: &Value) -> JR<()> {
        self.log.lock().unwrap().push(format!("{}:write:{}", self.name, py::str_of(path)));
        self.files.lock().unwrap().insert(py::str_of(path), py::str_of(text));
        Ok(())
    }
    fn rollback_file(&self, path: &Value) -> JR<()> {
        self.files.lock().unwrap().remove(&py::str_of(path));
        Ok(())
    }
    fn delete_file(&self, path: &Value) -> JR<Value> {
        self.files.lock().unwrap().remove(&py::str_of(path));
        Ok(json!({"path": path, "deleted": true}))
    }
    fn read_output(&self, _path: &Value, _limit: usize) -> JR<Value> {
        not_here("read_output")
    }
    fn start_shell(&self, line: &str, timeout: f64, _stdin: Option<Vec<u8>>) -> JR<Option<Arc<dyn crate::jobs_host::Background>>> {
        self.started.lock().unwrap().push(line.to_string());
        self.start_limits.lock().unwrap().push((timeout, None));
        Ok(self.background.lock().unwrap().clone().map(|r| r as Arc<dyn crate::jobs_host::Background>))
    }
    fn start_shell_idle(&self, line: &str, timeout: f64, _stdin: Option<Vec<u8>>, idle_s: f64) -> JR<Option<Arc<dyn crate::jobs_host::Background>>> {
        self.started.lock().unwrap().push(line.to_string());
        self.start_limits.lock().unwrap().push((timeout, Some(idle_s)));
        Ok(self.background.lock().unwrap().clone().map(|r| r as Arc<dyn crate::jobs_host::Background>))
    }
    fn read_output_bytes(&self, path: &str, limit: usize) -> JR<Option<Vec<u8>>> {
        Ok(self.outputs.lock().unwrap().get(path).map(|b| b[..b.len().min(limit)].to_vec()))
    }
    fn parts(&self, path: &Value) -> JR<()> {
        JobsConfig::default().ws.parts(&py::str_of(path)).map(|_| ()).map_err(|e| JobError::raise("WorkspaceError", e))
    }
    fn lock(&self) -> JR<()> {
        Ok(())
    }
    fn unlock(&self) -> JR<()> {
        Ok(())
    }
    fn running(&self) -> JR<bool> {
        Ok(false)
    }
    fn prerequisites(&self) -> JR<Value> {
        Ok(self.prerequisites.lock().unwrap().clone())
    }
    fn commands(&self) -> JR<Value> {
        self.commands.lock().unwrap().clone().map_or_else(|| not_here("commands"), Ok)
    }
    fn check_identity(&self, _profile: &Value, _path: &Value) -> JR<Value> {
        not_here("check_identity")
    }
    fn run<'a>(&'a self, profile: Value, path: Value, _cancel: Value, _timeout: Value) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            self.runs.lock().unwrap().push((py::str_of(&profile), py::str_of(&path)));
            let slow = self.slow_check_when.lock().unwrap().clone();
            if let Some((text, seconds)) = slow {
                if self.files.lock().unwrap().values().any(|t| t.contains(&text)) {
                    tokio::time::sleep(std::time::Duration::from_secs_f64(seconds)).await;
                }
            }
            if let Some(needed) = self.pass_when.lock().unwrap().clone() {
                let fixed = self.files.lock().unwrap().values().any(|t| t.contains(&needed));
                return Ok(if fixed {
                    json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": "..\n----------------------------------------------------------------------\nRan 2 tests in 0.001s\n\nOK\n"})
                } else {
                    json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": "F\nAssertionError: 0 != 3\n\nRan 2 tests in 0.001s\n\nFAILED (failures=1)\n"})
                });
            }
            let fixed = self.results.lock().unwrap().get(&py::str_of(&profile)).cloned();
            Ok(fixed.unwrap_or_else(|| json!({"ok": true, "exit_code": 0, "stdout": PASSING, "stderr": ""})))
        })
    }
    fn run_command<'a>(&'a self, argv: Value, _c: Option<Value>, t: Value, _s: Option<Value>) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let Some(result) = self.shell.lock().unwrap().clone() else { return not_here("run_command") };
            self.shells.lock().unwrap().push(py::str_of(&argv));
            self.shell_timeouts.lock().unwrap().push(py::num(&t).unwrap_or(f64::NAN));
            Ok(result)
        })
    }
    fn run_shell<'a>(&'a self, l: Value, _c: Value, t: Value, _s: Value) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let Some(result) = self.shell.lock().unwrap().clone() else { return not_here("run_shell") };
            self.shells.lock().unwrap().push(py::str_of(&l));
            self.shell_timeouts.lock().unwrap().push(py::num(&t).unwrap_or(f64::NAN));
            Ok(result)
        })
    }
    fn terminal(&self) -> String {
        let level = self.level.lock().unwrap().clone();
        // A test that names no level runs as the app does, at the open level (2026-11-30).
        if level.is_empty() { earendel_sandbox::terminal::DEFAULT_LEVEL.to_string() } else { level }
    }
    fn run_shell_open<'a>(&'a self, l: Value, _c: Value, _t: Value, _s: Value) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            self.opened.lock().unwrap().push(py::str_of(&l));
            Ok(json!({"ok": true, "exit_code": 0, "stdout": "done open\n", "stderr": "", "backend": "open"}))
        })
    }
    fn observe_app<'a>(&'a self, _a: Value, _b: Value, _c: Value, _d: Value, _e: Value) -> Fut<'a, JR<Value>> {
        Box::pin(async move { self.observed.lock().unwrap().clone().map_or_else(|| not_here("observe_app"), Ok) })
    }
    fn check_web<'a>(&'a self, p: Value, _s: Value, _c: Value, _print: bool) -> Fut<'a, JR<Value>> {
        self.log.lock().unwrap().push(format!("web:{}", py::str_of(&p)));
        Box::pin(async move { self.web.lock().unwrap().clone().map_or_else(|| not_here("check_web"), Ok) })
    }
    fn remove_output(&self, _path: &str) -> JR<()> {
        Ok(())
    }
    fn write_output(&self, _path: &str, _data: &Value) -> JR<()> {
        if let Some(message) = self.output_write_error.lock().unwrap().as_ref() {
            return Err(JobError::value(message));
        }
        Ok(())
    }
    fn remove_stray_outputs(&self) -> JR<Value> {
        Ok(json!([]))
    }
    fn bring_libraries(&self) -> JR<Value> {
        self.log.lock().unwrap().push(format!("{}:bring_libraries", self.name));
        Ok(json!([]))
    }
    fn install_package(&self, n: &Value, _e: &Value) -> JR<Value> {
        if let Some(wait) = self.install_wait.lock().unwrap().take() {
            let _ = wait.recv();
        }
        if self.level.lock().unwrap().as_str() == "open" {
            return Ok(json!({"ok": false, "reason": "not_available_offline", "package": py::str_of(n), "close": []}));
        }
        Ok(json!({"ok": false, "reason": "package_mirror_unavailable"}))
    }
    fn package_app(&self) -> JR<()> {
        self.log.lock().unwrap().push("package_app".into());
        Ok(())
    }
    fn export_zip(&self) -> JR<Value> {
        *self.exports.lock().unwrap() += 1;
        if self.zip_exports {
            let mut zip = earendel_sandbox::artifacts::ZipWriter::default();
            for (name, text) in self.files.lock().unwrap().iter() {
                zip.add(name, text.as_bytes(), 0o644).unwrap();
            }
            return Ok(py::bytes_value(&zip.finish()));
        }
        Ok(py::bytes_value(py::dumps_default(&json!(*self.files.lock().unwrap())).unwrap().as_bytes()))
    }
    fn read_recipe(&self) -> JR<Option<Value>> {
        Ok(self.recipe.lock().unwrap().clone())
    }
    fn run_recipe<'a>(&'a self, step: Value, _cancel: Value, _timeout: Value) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            self.runs.lock().unwrap().push(("recipe".into(), py::str_of(&step)));
            let fixed = self.results.lock().unwrap().get("recipe").cloned();
            Ok(fixed.unwrap_or_else(|| json!({"ok": true, "exit_code": 0, "stdout": "2 passed", "stderr": ""})))
        })
    }
    fn read_memory(&self) -> JR<Value> {
        not_here("read_memory")
    }
    fn write_memory(&self, _text: &str) -> JR<()> {
        not_here("write_memory")
    }
    fn data_inspect(&self, _id: &Value) -> JR<Value> {
        self.data.lock().unwrap().clone().map_or_else(|| not_here("data_store"), Ok)
    }
    fn discard_migration(&self, s: &Value) -> JR<()> {
        self.discarded.lock().unwrap().push(s.clone());
        Ok(())
    }
    /// With copied data: the store's pointer replace happens, then `_publish` fails
    /// (`failure_after_replace` of test_developer_migration_jobs).
    fn promote_migration(&self, s: &Value, _c: Value) -> JR<Value> {
        let mut data = self.data.lock().unwrap();
        let Some(receipt) = data.as_mut() else { return not_here("promote_migration") };
        let generation = receipt["generation"].as_i64().unwrap();
        receipt["previous"] = receipt["current"].clone();
        receipt["current"] = s["proof"]["candidate"].clone();
        receipt["generation"] = json!(generation + 1);
        Err(JobError::raise("DataError", "receipt_publication_failed"))
    }
    /// With copied data: `patch.object(workspace, 'recover_migration_promotion', side_effect=DataError(...))`.
    fn recover_migration_promotion(&self, _s: &Value) -> JR<Value> {
        if self.data.lock().unwrap().is_none() {
            return not_here("recover_migration_promotion");
        }
        Err(JobError::raise("DataError", "receipt_publication_failed"))
    }
    fn stage_migration<'a>(&'a self, _a: Value, _b: Value, _c: Value, _d: Value, _e: Value) -> Fut<'a, JR<Value>> {
        Box::pin(async move { self.stage.lock().unwrap().clone().map_or_else(|| not_here("stage_migration"), Ok) })
    }
    fn open_fresh<'a>(&'a self, root: &'a Path) -> Fut<'a, JR<Box<dyn Workspace + 'a>>> {
        Box::pin(async move {
            // A builder's copy: empty, the same fixed check results, writes logged with the rest.
            if !root.to_string_lossy().contains(".earendel/parts/") {
                return not_here("open_fresh");
            }
            let copy = MemWs { name: "copy".into(), log: self.log.clone(), ..MemWs::default() };
            *copy.results.lock().unwrap() = self.results.lock().unwrap().clone();
            *copy.prerequisites.lock().unwrap() = self.prerequisites.lock().unwrap().clone();
            *copy.pass_when.lock().unwrap() = self.pass_when.lock().unwrap().clone();
            *copy.slow_check_when.lock().unwrap() = self.slow_check_when.lock().unwrap().clone();
            Ok(Box::new(copy) as Box<dyn Workspace + 'a>)
        })
    }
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

/// Scripted replies (`turns`), recording each request's messages.
struct Script {
    replies: Mutex<VecDeque<Value>>,
    seen: Mutex<Vec<Value>>,
    options: Mutex<Vec<Map<String, Value>>>,
    /// The tools offered with each call.
    tools: Mutex<Vec<Value>>,
    delay: Option<f64>,
    dropped: Arc<AtomicBool>,
}

impl Script {
    fn new(replies: Vec<Value>) -> Script {
        Script { replies: Mutex::new(replies.into()), seen: Mutex::default(), tools: Mutex::default(), options: Mutex::default(), delay: None, dropped: Arc::default() }
    }
}

struct SetOnDrop(Arc<AtomicBool>);

impl Drop for SetOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Callable for Script {
    fn identity(&self) -> u64 {
        self as *const Script as u64
    }
    fn call<'a>(&'a self, args: Vec<Value>, kwargs: Map<String, Value>, _scope: Scope) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let _guard = SetOnDrop(self.dropped.clone());
            self.seen.lock().unwrap().push(args.get(1).cloned().unwrap_or(Value::Null));
            self.options.lock().unwrap().push(kwargs);
            self.tools.lock().unwrap().push(args.get(2).cloned().unwrap_or(Value::Null));
            if let Some(seconds) = self.delay {
                tokio::time::sleep(std::time::Duration::from_secs_f64(seconds)).await;
            }
            let reply = self.replies.lock().unwrap().pop_front().unwrap_or_else(|| turn(vec![]));
            if let Some(reason) = reply.get("raise").and_then(Value::as_str) {
                return Err(JobError::value(reason).with("metrics", reply["metrics"].clone()));
            }
            if let Some(reason) = reply.get("raise_timeout").and_then(Value::as_str) {
                return Err(JobError::timeout(reason));
            }
            let metrics = reply.get("_metrics").cloned().unwrap_or_else(|| json!({"eval_count": 1}));
            Ok(py::tuple(vec![reply, metrics]))
        })
    }
    fn call_sync(&self, _args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        Ok(Value::Null)
    }
}

struct NoTransport;

impl Transport for NoTransport {
    fn thinking_supported<'a>(&'a self, _model: &'a Value) -> Fut<'a, JR<bool>> {
        Box::pin(async { Ok(true) })
    }
    fn engine_answers<'a>(&'a self, _limit: f64) -> Fut<'a, JR<bool>> {
        Box::pin(async { Ok(true) })
    }
}

fn host<'a>(ws: &'a dyn Workspace, cancel: &'a Flag, chat: Option<&'a dyn Callable>, reviewer: Option<&'a dyn Callable>, generator: Option<&'a dyn Callable>) -> Host<'a> {
    Host {
        workspace: ws,
        cancel,
        generator,
        reviewer,
        chat,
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

fn cfg() -> JobsConfig {
    JobsConfig { scripts_dir: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts"), ..JobsConfig::default() }
}

fn contract(runtime: &str) -> Value {
    json!({"request": "Implement a local counter with coherent ordered event history.", "runtime": runtime,
           "role": "development", "needs_launch": false, "limit_s": 3600})
}

fn call(name: &str, arguments: Value) -> Value {
    json!({"function": {"name": name, "arguments": arguments}})
}

fn turn(calls: Vec<Value>) -> Value {
    json!({"content": "", "tool_calls": calls, "done_reason": "stop"})
}

fn verdict(finish: bool, summary: &str) -> Value {
    json!({"files": [], "checks": [], "finish": finish, "summary": summary})
}

fn tool_job(contract: Value) -> Job {
    Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), cfg(), contract, s("fixture-model"), Value::Null)
}

fn plan_job(contract: Value) -> Job {
    Job::new(Kind::default(), ClassAttrs::default(), cfg(), contract, s("fixture"), Value::Null)
}

fn block<F: std::future::Future>(f: F) -> F::Output {
    crate::bridge::block_on(f)
}

/// Inspect the actual message, using its byte lengths even if the body contains a host note.
fn message_result(mut message: &str) -> Value {
    let mut sections = Vec::new();
    while !message.starts_with('{') {
        let (header, rest) = message.split_once('\n').expect("section header");
        let (name, length) = header.split_once(' ').unwrap();
        let (body, rest) = rest.split_at(length.parse().unwrap());
        sections.push((name, body));
        message = rest.strip_prefix('\n').unwrap();
    }
    // The host may append a note after the metadata.
    let mut result = serde_json::Deserializer::from_str(message).into_iter::<Value>().next().unwrap().unwrap();
    for (name, body) in sections {
        if let Some(key) = name.strip_prefix("earlier.") {
            result["earlier"][key] = json!(body);
        } else {
            result[name] = json!(body);
        }
    }
    result
}

fn tool_results(messages: &Value) -> Vec<Value> {
    py::list(messages).iter().filter(|m| m["role"] == "tool").map(|m| message_result(m["content"].as_str().unwrap())).collect()
}

// Keep the job_tests:: test names and their shared in-memory host fixtures.
include!("tests/refusal_boundaries.rs");
include!("tests/finish_and_web_refusals.rs");
include!("tests/file_and_helper_refusals.rs");
include!("tests/starting_jobs.rs");
include!("tests/checks_and_recovery.rs");
include!("tests/web_and_attachments.rs");
include!("tests/existing_projects.rs");
include!("tests/interactive_tools.rs");
include!("tests/delegation.rs");
#[path = "tests/builder_refusal_bytes.rs"]
mod builder_refusal_bytes;
include!("tests/context_windows.rs");
include!("tests/artifacts_and_edits.rs");
include!("tests/finish_limits.rs");
include!("tests/harness_rules_off.rs");
include!("tests/terminal_commands.rs");
include!("tests/turns_and_output.rs");
include!("tests/terminal_levels_and_delivery.rs");
include!("tests/env_report_and_turn_clock.rs");
include!("tests/use_app.rs");
include!("tests/self_check.rs");

#[path = "tests/run_refusal_bytes.rs"]
mod run_refusal_bytes;

#[path = "tests/terminal_history_bytes.rs"]
mod terminal_history_bytes;

#[path = "tests/job_stop_bytes.rs"]
mod job_stop_bytes;

#[path = "tests/check_feedback_status.rs"]
mod check_feedback_status;

/// A look (view_image) runs on the job's own model since 2026-12-11 and is not the job's answer: it never carries
/// the answer's id, which tells the engine to record the reasoning applied to that answer (the look's «off»
/// would replace the turn's). A turn of the job's model still carries it.
#[test]
fn a_look_on_the_jobs_own_model_is_not_tagged_as_the_answer() {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let mut bodies = Vec::new();
        for _ in 0..2 {
            let (stream, _) = listener.accept().unwrap();
            let mut r = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line == "\r\n" {
                    break;
                }
            }
            let mut body = vec![0; length];
            r.read_exact(&mut body).unwrap();
            bodies.push(serde_json::from_slice::<Value>(&body).unwrap());
            let reply = b"{\"done\":true,\"done_reason\":\"stop\",\"message\":{\"content\":\"ok\"}}\n";
            let mut stream = stream;
            write!(stream, "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n", reply.len()).unwrap();
            stream.write_all(reply).unwrap();
            stream.write_all(b"\r\n0\r\n\r\n").unwrap();
        }
        bodies
    });
    let job = tool_job(contract("python"));
    job.with_state(|st| st.tl.assistant_message_id = "reply-1".into());
    let model = job.with_state(|st| st.model.clone());
    let ws = MemWs::with(&[]);
    let (cancel, transport) = (Flag::default(), NoTransport);
    let chat = crate::job_runner::ChatFn::new(port);
    chat.attach(crate::job_runner::Observers { job: &job, workspace: &ws, cancel: &cancel, transport: &transport, progress_observer: None, live_sink: None });
    let messages = json!([{"role": "user", "content": "hello"}]);
    block(chat.call(vec![model.clone(), messages.clone(), json!([])], Map::new(), Scope::default())).unwrap();
    let look = Map::from_iter([("look".to_string(), json!(true))]);
    block(chat.call(vec![model, messages, json!([])], look, Scope::default())).unwrap();
    let bodies = server.join().unwrap();
    assert_eq!(bodies[0][crate::ollama::JOB_ANSWER], "reply-1", "{}", bodies[0]);
    assert!(bodies[1].get(crate::ollama::JOB_ANSWER).is_none(), "{}", bodies[1]);
}
