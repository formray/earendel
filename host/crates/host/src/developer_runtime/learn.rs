//! `developer_runtime.learn_after_job` and `yield_learning` (M1.24, "the person always comes first").
//!
//! After a native tool-loop job the runtime records its skill reads and keeps the job in awaiting/
//! until the person's next message decides it (`developer_skill_learning.after_job`, no model call;
//! lessons.rs `person_spoke` calls `person_outcome`, which queues the jobs the person let stand). Unless a drain is
//! already running it then starts `drain(idle, lease=ADMISSION)`: the writer call runs later, only
//! while the person has nothing active (`idle`: the admission lock is free and no active turn is
//! busy), only on a model Ollama already holds, under the developer job's own lease. Every chat
//! request and job start goes through `task_loop.handle_completion`, whose first line is
//! `yield_learning()`: it cancels every running drain, and the cancelled writer call drops its
//! Ollama connection at once (the request future is dropped, which closes the socket), as
//! Python's `finally` closes the asyncio socket.
//!
//! The host's part ([`Env::learning_after_job`], [`Env::learning_drain`], [`Env::learning_yield`])
//! is Python's own module in the bridge and [`native`] in the Rust host.

use earendel_core::developer_contract::Field;
use super::{py, Rt, R};
use serde_json::{json, Map, Value};

impl Rt<'_> {
    /// `learn_after_job(job, result, history, turn, body, job_id, loop)`.
    #[allow(clippy::too_many_arguments)]
    pub fn learn_after_job(&self, job: &Value, result: &Value, history: &Value, turn: &Value, body: &Value, job_id: &Value, lp: &Value) -> R<()> {
        if let Some(f) = self.global("learn_after_job") {
            let args = vec![job.clone(), result.clone(), history.clone(), turn.clone(), body.clone(), job_id.clone(), lp.clone()];
            return self.sync_kw(&f, None, args, Map::new()).map(|_| ());
        }
        if self.get(result, "reason")? == json!("needs_clarification") || !self.has_attr(job, "brief")? {
            return Ok(());
        }
        let contract = self.get(turn, "developer_contract")?;
        let contract = if py::truthy(&contract) { contract } else { json!({}) };
        let reviewer = self.attr_or_none(job, "review_v2_model")?;
        let model = if py::truthy(&reviewer) { reviewer } else { self.get(body, "model")? };
        let request = self.get_or(&contract, Field::Request.name(), json!(""))?;
        let runtime = self.get_or(&contract, Field::Runtime.name(), json!(""))?;
        let brief = self.attr_or_none(job, "brief")?;
        let result = if py::is_ref(result) { self.sync(result, Some("copy"), vec![])? } else { result.clone() };
        // The person's outcome reaches the job by its journal's id (lessons.rs), not the record's name.
        let journal_id = self.attr_or_none(job, "journal_id")?;
        let job_id = if journal_id.is_string() { journal_id } else { job_id.clone() };
        let args = vec![job_id, result, history.clone(), request, runtime, model];
        self.env.learning_after_job(args, brief)?;
        self.env.learning_drain(lp)
    }

    /// `yield_learning()`: cancel any skill drafting still running; how many were cancelled.
    pub fn yield_learning(&self) -> R<i64> {
        if let Some(f) = self.global("yield_learning") {
            return self.sync_kw(&f, None, vec![], Map::new()).map(|v| v.as_i64().unwrap_or(0));
        }
        self.env.learning_yield()
    }

    /// `obj.get(key, default)` on a plain dict or a host reference.
    fn get_or(&self, obj: &Value, key: &str, default: Value) -> R<Value> {
        if py::is_ref(obj) {
            return self.sync(obj, Some("get"), vec![json!(key), default]);
        }
        Ok(if py::is_dict(obj) && py::dhas(obj, key) { py::ditem(obj, key)? } else { default })
    }
}

/// The Rust host's side: the module in core, the drain on its own thread, the registry
/// `yield_learning` cancels.
pub mod native {
    use earendel_core::developer_skill_learning::{self as dsl, Ctx, Raised};
    use earendel_core::skill_usage::pyval::Py;
    use serde_json::{json, Value};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::sync::Notify;

    /// One drain's cancellation: set once, wakes every await of that drain; `done` once it ended.
    #[derive(Default)]
    pub struct Cancel {
        set: AtomicBool,
        done: AtomicBool,
        notify: Notify,
    }

    impl Cancel {
        pub fn cancel(&self) {
            self.set.store(true, Ordering::SeqCst);
            self.notify.notify_waiters();
        }

        pub fn is_set(&self) -> bool {
            self.set.load(Ordering::SeqCst)
        }

        /// Resolves once cancelled.
        pub async fn cancelled(&self) {
            loop {
                let wait = self.notify.notified();
                if self.is_set() {
                    return;
                }
                wait.await;
            }
        }
    }

    /// `_LEARNING`: the running drains (removed when they finish).
    static LEARNING: Mutex<Vec<Arc<Cancel>>> = Mutex::new(Vec::new());

    /// Told each skill a drain learned (its record: `job`, `name`, `description`): the native chat
    /// shows it in the job's conversation. Set once, by the chat when it opens.
    type Learned = Box<dyn Fn(&Value) + Send + Sync>;
    static ON_LEARNED: std::sync::OnceLock<Learned> = std::sync::OnceLock::new();

    pub fn on_learned(tell: Learned) {
        let _ = ON_LEARNED.set(tell);
    }

    /// The records of skills learned, passed to [`on_learned`]'s listener.
    pub fn tell_learned(records: &[Value]) {
        let Some(tell) = ON_LEARNED.get() else { return };
        for record in records.iter().filter(|r| r["outcome"] == json!("learned")) {
            tell(record);
        }
    }

    fn running() -> std::sync::MutexGuard<'static, Vec<Arc<Cancel>>> {
        LEARNING.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `yield_learning()`: cancel every drain not done yet; how many.
    pub fn yield_learning() -> i64 {
        let list = running();
        let mut count = 0;
        for cancel in list.iter().filter(|c| !c.done.load(Ordering::SeqCst)) {
            cancel.cancel();
            count += 1;
        }
        count
    }

    /// `datetime.date.today().isoformat()` (local time).
    pub fn today() -> String {
        // SAFETY: time and localtime_r only write into values we own.
        unsafe {
            let now = libc::time(std::ptr::null_mut());
            let mut tm: libc::tm = std::mem::zeroed();
            libc::localtime_r(&now, &mut tm);
            format!("{:04}-{:02}-{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday)
        }
    }

    pub fn ctx(scripts: &Path) -> Ctx {
        Ctx::from_env(scripts, &today())
    }

    /// The job result without the values the learning record cannot hold (the archive `payload`
    /// is Python bytes): `after_job` reads only `ok` and `review_concerns`, and Python's takes any
    /// dict, so a delivered job must not fail on them.
    pub fn learnable(value: &Value) -> Value {
        use earendel_core::developer_context::pyobj;
        let keep = |v: &Value| matches!(pyobj::kind(v), None | Some("str" | "float" | "tuple" | "dict"));
        match value {
            Value::Object(map) if pyobj::kind(value).is_none() => {
                Value::Object(map.iter().filter(|(_, v)| keep(v)).map(|(k, v)| (k.clone(), learnable(v))).collect())
            }
            Value::Object(map) if matches!(pyobj::kind(value), Some("tuple" | "dict")) => {
                let mut out = map.clone();
                if let Some(Value::Array(items)) = map.get("items") {
                    let items = items.iter().filter(|v| keep(v) && !v.as_array().is_some_and(|pair| pair.iter().any(|x| !keep(x))));
                    out.insert("items".into(), Value::Array(items.map(learnable).collect()));
                }
                Value::Object(out)
            }
            Value::Array(items) => Value::Array(items.iter().filter(|v| keep(v)).map(learnable).collect()),
            other => other.clone(),
        }
    }

    // The core must not guess test counts or trust an exit code alone. Reuse
    // the job's runner-specific summaries and override any existing flag.
    fn checked_history(mut history: Value) -> Value {
        if let Some(rows) = history.as_array_mut() {
            for row in rows {
                if row["phase"] == "check" && row["profile"].as_str().is_some_and(|p| p.ends_with("_test")) {
                    let passed = row["ok"] == true && row["exit_code"] == 0
                        && earendel_job::developer_jobs::guard_test_result(&row["profile"], row)["ok"] == true;
                    row["tests_passed"] = Value::Bool(passed);
                }
            }
        }
        history
    }

    #[test]
    fn digest_requires_positive_test_counts_even_when_the_process_exits_zero() {
        for (summary, passed) in [
            ("", false),
            ("test result: ok. 0 passed; 0 failed", false),
            ("test result: FAILED. 1 passed; 1 failed", false),
            ("test result: ok. 1 passed; 0 failed", true),
        ] {
            let history = checked_history(json!([
                {"step":1,"phase":"check","origin":"actor","profile":"rust_test","path":"lib.rs","ok":false,"exit_code":1},
                {"step":2,"phase":"tool","tool":"apply_edit","path":"lib.rs","ok":true},
                {"step":3,"phase":"check","origin":"finish","profile":"rust_test","path":"lib.rs","ok":true,
                 "exit_code":0,"tests_passed":true,"stdout":summary}
            ]));
            let digest = dsl::digest(&Py::from_value(&history).unwrap(), &Py::None, &Py::s("rust")).unwrap();
            assert_eq!(digest.contains("same target:"), passed, "{summary}: {digest}");
            assert!(!digest.contains("test result:"));
        }
    }

    /// `developer_skill_learning.after_job(job_id, result, history, request, runtime, model, brief=brief)`.
    pub fn after_job(scripts: &Path, args: &[Value], brief: &Value) -> Result<Value, String> {
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
        let py = |v: Value| Py::from_value(&v).map_err(|e| e.msg);
        dsl::after_job(&ctx(scripts), &arg(0), &py(learnable(&arg(1)))?, &py(checked_history(arg(2)))?, &py(arg(3))?, &py(arg(4))?, &arg(5), &py(brief.clone())?)
            .map_err(|e| e.msg)
    }

    /// What one drain needs from the host.
    pub struct Setup {
        pub scripts: PathBuf,
        /// Ollama's port (the writer call and `/api/ps`).
        pub port: u16,
        /// `idle()`: nothing of the person's is active.
        pub idle: Box<dyn Fn() -> bool + Send>,
        /// `ADMISSION`, the developer job's lease.
        pub lease: Option<Arc<tokio::sync::Mutex<()>>>,
        pub wait_s: f64,
        pub poll_s: f64,
    }

    struct Host {
        setup: Setup,
        cancel: Arc<Cancel>,
        runtime: tokio::runtime::Runtime,
        guard: Option<tokio::sync::OwnedMutexGuard<()>>,
    }

    fn raised(value: &Value) -> Raised {
        let kind = value["kind"].as_str().unwrap_or("Exception").to_string();
        let args = value["args"].as_array().cloned().unwrap_or_default();
        let message = match args.as_slice() {
            [] => String::new(),
            [one] => earendel_core::py::py_str(one),
            [errno, strerror] if errno.is_i64() => format!("[Errno {errno}] {}", earendel_core::py::py_str(strerror)),
            many => format!("({})", many.iter().map(earendel_core::developer_context::pyobj::repr).collect::<Vec<_>>().join(", ")),
        };
        Raised { kind, message }
    }

    impl dsl::Host for Host {
        fn is_idle(&mut self) -> Result<bool, Raised> {
            Ok((self.setup.idle)())
        }

        fn sleep(&mut self, seconds: f64) -> Result<(), Raised> {
            let cancel = self.cancel.clone();
            self.runtime.block_on(async move {
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => Err(Raised::cancelled()),
                    () = tokio::time::sleep(std::time::Duration::from_secs_f64(seconds.max(0.0))) => Ok(()),
                }
            })
        }

        fn is_resident(&mut self, model: &Value) -> Result<bool, Raised> {
            // resident(model): urllib on /api/ps, 5 s; an OSError or ValueError means "not resident".
            let request = crate::resident_model::io::HttpRequest::get(format!("http://127.0.0.1:{}/api/ps", self.setup.port), 5.0);
            match crate::resident_model::io::native_urlopen(&request) {
                Ok(body) => dsl::resident_in(&body, model),
                Err(_) => Ok(false),
            }
        }

        fn has_lease(&self) -> bool {
            self.setup.lease.is_some()
        }

        fn acquire(&mut self) -> Result<(), Raised> {
            let Some(lease) = self.setup.lease.clone() else { return Ok(()) };
            let cancel = self.cancel.clone();
            let guard = self.runtime.block_on(async move {
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => Err(Raised::cancelled()),
                    guard = lease.lock_owned() => Ok(guard),
                }
            })?;
            self.guard = Some(guard);
            Ok(())
        }

        fn release(&mut self) {
            self.guard = None;
        }

        fn generate(&mut self, model: &Value, messages: Value) -> Result<Value, Raised> {
            let turn = earendel_job::ollama::ChatTurn {
                model: earendel_core::py::py_str(model),
                messages,
                tools: json!([]),
                timeout: Some(dsl::WRITER_LIMIT_S as f64),
                port: self.setup.port,
                format_schema: Some(dsl::writer_schema()),
                think: json!(false),
                num_predict: json!(dsl::WRITER_TOKENS),
                num_ctx: Value::Null,
                model_sampling: false,
                think_budget: None,
                actor_num_ctx: json!(earendel_job::developer_tools::actor_num_ctx()),
                keep_alive: json!(earendel_job::developer_tools::KEEP_ALIVE),
                stream_limit: earendel_job::developer_tools::STREAM_LIMIT_BYTES,
                max_plan_bytes: earendel_job::developer_jobs::MAX_PLAN_BYTES,
                silence_s: None,
                options: Default::default(),
                wire: earendel_job::ollama::Wire::Ollama,
            };
            let cancel = self.cancel.clone();
            // Cancelling drops the request future and with it the socket: Ollama sees the
            // connection close at once and stops generating.
            let reply = self.runtime.block_on(async move {
                let mut sink = earendel_core::ollama_stream::NoSink;
                earendel_job::ollama::chat_turn(&turn, &mut sink, cancel.cancelled()).await
            });
            match reply {
                Ok((reply, _metrics)) => dsl::reply_draft(&reply),
                Err(earendel_job::ollama::Raised(value)) => Err(raised(&value)),
            }
        }
    }

    /// One drain to the end on the calling thread (records, or the exception it raised).
    pub fn drain_now(setup: Setup, cancel: Arc<Cancel>) -> Result<Vec<Value>, String> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        let ctx = ctx(&setup.scripts);
        let (wait_s, poll_s) = (setup.wait_s, setup.poll_s);
        let mut host = Host { setup, cancel, runtime, guard: None };
        match dsl::drain(&ctx, &mut host, wait_s, poll_s, None) {
            Ok(records) => Ok(records),
            Err(dsl::Failure::Raised(r)) => Err(format!("{}: {}", r.kind, r.message)),
            Err(dsl::Failure::Py(e)) => Err(format!("{}: {}", e.kind, e.msg)),
        }
    }

    /// `asyncio.create_task(drain(idle, lease=ADMISSION))` unless one is still running; kept in
    /// `_LEARNING` until it ends. Returns the thread, for tests.
    pub fn start_drain(setup: Setup) -> Option<std::thread::JoinHandle<Result<Vec<Value>, String>>> {
        let cancel = {
            let mut list = running();
            if list.iter().any(|c| !c.done.load(Ordering::SeqCst)) {
                return None;
            }
            list.clear();
            let cancel = Arc::new(Cancel::default());
            list.push(cancel.clone());
            cancel
        };
        let mine = cancel.clone();
        Some(std::thread::spawn(move || {
            let records = drain_now(setup, cancel);
            if let Ok(learned) = &records {
                tell_learned(learned);
            }
            mine.done.store(true, Ordering::SeqCst);
            running().retain(|c| !Arc::ptr_eq(c, &mine));
            records
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::native::*;
    use std::sync::Arc;

    #[test]
    fn yield_cancels_each_running_drain_once() {
        let cancel = Arc::new(Cancel::default());
        assert!(!cancel.is_set());
        cancel.cancel();
        assert!(cancel.is_set());
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(cancel.cancelled());
    }

    /// S4 leak check 2026-10-26: every verified job failed at delivery with "a bytes value cannot be
    /// handled here", because the job result carries the archive (`payload`, Python bytes) and the
    /// learning record's value type has no bytes. Python's `after_job` takes any dict.
    #[test]
    fn a_result_with_the_archive_bytes_reaches_the_learning_record() {
        use earendel_core::skill_usage::pyval::Py;
        let result = serde_json::json!({"ok": true, "payload": {"\u{0}py": "bytes", "hex": "504b0304"},
            "name": "progetto.zip", "nested": [{"\u{0}py": "bytearray", "hex": "00"}]});
        assert!(Py::from_value(&result).is_err(), "the unfiltered result is what failed");
        let value = Py::from_value(&learnable(&result)).expect("learnable result converts");
        let Py::Dict(pairs) = value else { panic!("a dict") };
        assert!(pairs.iter().any(|(k, v)| matches!((k, v), (Py::Str(k), Py::Bool(true)) if k == "ok")));
        assert!(pairs.iter().any(|(k, v)| matches!((k, v), (Py::Str(k), Py::Str(n)) if k == "name" && n == "progetto.zip")));
    }
}

#[cfg(test)]
mod hook_tests {
    /// Body of `fn name` in `source`, up to `limit` bytes.
    fn body<'a>(source: &'a str, name: &str, limit: usize) -> &'a str {
        let start = source.find(name).unwrap_or_else(|| panic!("{name} not found"));
        &source[start..(start + limit).min(source.len())]
    }

    #[test]
    fn test_every_request_and_job_start_yields_first() {
        // test_skill_learning.PersonFirst: a skill being drafted yields to any new request, and the drain
        // runs only under the developer job's lease (ADMISSION).
        let handler = body(include_str!("../task_loop/completion.rs"), "pub async fn handle_completion", 600);
        let first = handler.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("//") && !l.starts_with("pub async fn"));
        assert_eq!(first, Some("crate::developer_runtime::learn::native::yield_learning();"));
        let drain = body(include_str!("../task_loop/runtime_env.rs"), "fn learning_drain", 1200);
        assert!(drain.contains("lease: Some(self.0.host.admission.clone())"), "{drain}");
        assert!(drain.contains("native::start_drain(setup)"));
    }

    #[test]
    fn the_native_chat_keeps_a_job_for_its_skill_under_its_lesson_id_and_drafts_on_confirmation() {
        // 2026-12-10: the native chat kept the skill under the journal's id and the lesson under the
        // chat job's id, so the person's next message never queued a skill. One id now; and the
        // message that confirms a job starts the drain (it waits for idle), not only the next job.
        let runner = include_str!("../chat_v1/runner.rs");
        assert!(runner.contains("learn_skill(&job.job_id, &result, &learning,"), "the skill's id");
        assert!(runner.contains("record_lesson(&dir, &input.conversation.id, &job.job_id,"), "the lesson's id");
        // The separate brief is off by default (0.5.0): a job with no brief learns too.
        let learn = body(runner, "fn learn_skill(", 900);
        assert!(!learn.contains("brief.is_null()"), "{learn}");
        let spoke = body(runner, "fn person_spoke(", 900);
        assert!(spoke.contains("if spoke.skills_queued > 0 {") && spoke.contains("start_skill_drain(scripts);"), "{spoke}");
        // A drained skill is told to the chat (chat_v1 learned_line).
        let start = body(include_str!("learn.rs"), "pub fn start_drain", 1400);
        assert!(start.contains("tell_learned(learned);"), "{start}");
        assert!(include_str!("../chat_v1.rs").contains("learned_line(svc.clone());"));
    }

    #[test]
    fn test_the_runtime_calls_learning_after_a_job() {
        // test_skill_learning.Hooks: the runtime starts learning after a job, and the module ships in the
        // host (compiled into earendel-core, where the Python host bundles developer_skill_learning.py).
        assert!(include_str!("owned.rs").contains("self.learn_after_job(&job, &result_ref, &history, turn, body, &job_id, lp)?;"));
        assert!(include_str!("../../../core/src/lib.rs").contains("pub mod developer_skill_learning;"));
    }
}
