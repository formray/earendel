//! Port of `DeveloperJob` (scripts/developer_jobs.py): phases, progress, guarded writes,
//! mandatory checks, the static review and the context the plan actor reads. The plan loop
//! (`DeveloperJob.run`) is in `plan_engine.rs`; the tool-loop subclass in `tool_loop.rs`; the v2
//! review mixin in `review_v2_job.rs`.
//!
//! One struct serves the three Python classes (`DeveloperJob`, `ToolLoopJob`, and either with
//! `ReviewV2Mixin`): `Kind` says which methods are overridden. Mutable state lives behind one
//! mutex that is never held across a call into the host, so a progress read can run while a
//! generation is awaited (the Python job is read the same way from the event loop).

use earendel_sandbox::check_profile::CheckProfile;
use earendel_core::developer_contract::{Contract, Field, Runtime};
use crate::developer_jobs::{self as dj, JobsConfig};
use crate::pyshared::Fut;
use crate::jobs_host::{monotonic, Callable, Cancel, JobError, Scope, Workspace, JR};
use crate::jobs_py::{self as py, dict, get, s};
use earendel_core::developer_context::{self as dc, pyobj};
use earendel_core::developer_review as review;
use pycompat::json::Dumps;
use pycompat::pyre;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

/// Which Python class this job is.
#[derive(Debug, Clone, Default)]
pub struct Kind {
    pub tool_loop: bool,
    pub review_v2: bool,
}

/// Class attributes a subclass may override (`type('X', (ToolLoopJob,), {...})`).
#[derive(Debug, Clone)]
pub struct ClassAttrs {
    pub brief_first: bool,
    pub shell: bool,
    /// `delegate` (developer_subagent, 2026-10-26): Arc may hand a focused question to a
    /// fresh-context subagent; off until measured.
    pub delegate: bool,
    /// A model can read the picture (its projector is loaded with it): only then is view_image offered
    /// (final2, 2026-11-25: offered and called twice with no vision model). On by default.
    pub vision: bool,
    /// The local model view_image asks: `None` the job's own model (founder, 2026-12-11: every chat model reads
    /// pictures itself, no images model); for a job on a cloud model, the local model the host chose.
    pub vision_model: Option<String>,
    pub input_dir: String,
    pub check_dir: String,
    pub max_input_files: usize,
    pub max_input_bytes: usize,
    pub input_preview_lines: usize,
    /// A reference document (PDF, Word, PowerPoint, notebook) larger than `max_input_bytes` is
    /// kept for read_file up to this size, without a copy in build/in/ (Rust only, 2026-10-29).
    pub max_document_bytes: usize,
    /// An audio or video file (earendel-media) is kept for read_file's transcript up to this size.
    pub max_media_bytes: usize,
    pub input_preview_chars: usize,
    pub refusals_per_source: i64,
    pub review_v2_thinking: Value,
    pub review_v2_model: Value,
    /// The small toolset (`EARENDEL_TOOLSET=small`, 0.5.0 s3): the tools of
    /// [`crate::developer_tools::SMALL_TOOLSET_DEFERRED`] are found with find_tools instead of offered.
    pub small_toolset: bool,
    /// The host's steering families (harness_rules): all on unless `EARENDEL_RULES_OFF` or the
    /// developer settings turn some off.
    pub rules: crate::harness_rules::Rules,
    /// `report_environment` offered ([`crate::env_report`]): off unless `EARENDEL_ENV_REPORT` or the
    /// app's developer-settings.json (`env_report`) turns it on.
    pub env_report: bool,
    /// «turn N of M · elapsed Ss» on every turn's newest tool result ([`crate::env_report::turn_line`]):
    /// off unless `EARENDEL_TURN_CLOCK` or developer-settings.json (`turn_clock`) turns it on.
    pub turn_clock: bool,
    /// Web pages named among the data that are not instructions in the opening
    /// ([`crate::developer_tools::web_pages_are_data`]): off unless `EARENDEL_WEB_DATA` or
    /// developer-settings.json (`web_data`) turns it on.
    pub web_data: bool,
    /// `use_app` offered ([`crate::app_use`]): on unless `EARENDEL_USE_APP` or developer-settings.json
    /// (`use_app`) turns it off; offered only at the open terminal and when the app carries the driver.
    pub use_app: bool,
    /// The self-check instruction ([`crate::self_check`]): on unless `EARENDEL_SELF_CHECK` or
    /// developer-settings.json (`self_check`) turns it off.
    pub self_check: bool,
}

impl Default for ClassAttrs {
    fn default() -> Self {
        ClassAttrs {
            brief_first: false,
            shell: true,
            delegate: false,
            vision: true,
            vision_model: None,
            input_dir: "build/in".into(),
            check_dir: "build/host-check".into(),
            max_input_files: 4,
            max_input_bytes: 1024 * 1024,
            input_preview_lines: 8,
            max_document_bytes: earendel_documents::MAX_DOCUMENT_BYTES,
            max_media_bytes: 512 * 1024 * 1024,
            input_preview_chars: 1500,
            refusals_per_source: 2,
            review_v2_thinking: json!(true),
            review_v2_model: Value::Null,
            small_toolset: crate::developer_tools::small_toolset_wanted(std::env::var("EARENDEL_TOOLSET").ok().as_deref()),
            rules: crate::harness_rules::Rules::from_env(),
            env_report: crate::env_report::from_env(crate::env_report::ENV_REPORT_SWITCH),
            turn_clock: crate::env_report::from_env(crate::env_report::TURN_CLOCK_SWITCH),
            web_data: crate::env_report::from_env(crate::developer_tools::WEB_DATA_SWITCH),
            use_app: crate::app_use::from_env(),
            self_check: crate::self_check::from_env(),
        }
    }
}

/// The objects one call works with. In the bridge they are the Python objects of the proxy,
/// rebuilt for every call; in the host they are the job's Rust collaborators.
pub struct Host<'a> {
    pub workspace: &'a dyn Workspace,
    pub cancel: &'a dyn Cancel,
    pub generator: Option<&'a dyn Callable>,
    pub reviewer: Option<&'a dyn Callable>,
    pub chat: Option<&'a dyn Callable>,
    pub notify: Option<&'a dyn Callable>,
    pub briefer: Option<&'a dyn Callable>,
    pub progress_observer: Option<&'a dyn Callable>,
    pub live_sink: Option<&'a dyn Callable>,
    /// The optional vision-model callback used by view_image.
    pub vision: Option<&'a dyn Callable>,
    pub review_v2_generate: Option<&'a dyn Callable>,
    /// Methods replaced on the instance (`job.wait_for_engine = f`, `patch.object(job, 'check')`).
    pub overrides: HashMap<String, &'a dyn Callable>,
    /// The engine probe of `wait_for_engine` when the host provides one (the bridge does).
    pub engine_probe: Option<&'a dyn Callable>,
    /// Module functions the job calls by global name, when the host provides them.
    pub thinking_supported: Option<&'a dyn Callable>,
    /// `developer_tools.chat_turn` as `make_brief` finds it at call time, and as
    /// `ollama_generate` bound it at definition (review v2 and acceptance defaults).
    pub chat_turn_module: Option<&'a dyn Callable>,
    pub chat_turn_default: Option<&'a dyn Callable>,
    pub transport: &'a dyn Transport,
    /// Web search and page reading (earendel-web). `None` (bench runner, bridge, tests): the job
    /// is not offered the web tools, as before 0.3.1.
    pub web: Option<&'static earendel_web::Web>,
    /// Today's local date and time ([`crate::developer_tools::today_line`]), then the person's
    /// Memoria profile when there is one (`<person>`, earendel-host's personal_memory), for the app's
    /// jobs only. `None` (bench runner, bridge, tests): the first message stays as it was.
    pub today: Option<String>,
    /// The services the person connected in the app ([`crate::connector_tool`]). `None` (bench
    /// runner, bridge, tests): no `connector_read`, the tools stay as they were.
    pub connectors: Option<&'static dyn crate::connector_tool::Connectors>,
}

/// The default model transport when no callable replaces it (production host).
pub trait Transport {
    /// `thinking_supported(model)`.
    fn thinking_supported<'a>(&'a self, model: &'a Value) -> Fut<'a, JR<bool>>;
    /// `wait_for_engine(limit)`'s probe of the local engine.
    fn engine_answers<'a>(&'a self, limit: f64) -> Fut<'a, JR<bool>>;
    /// The context window the engine serves `model` at (`/api/show`'s `<arch>.context_length`):
    /// the embedded engine fits the working model from 64K up by the Mac's memory, so it can be less
    /// than MODEL_NUM_CTX. `None` when unknown (no engine, a cloud model, a test): the measured
    /// table stands.
    fn served_context<'a>(&'a self, _model: &'a Value) -> Fut<'a, Option<i64>> {
        Box::pin(async { None })
    }
}

/// `await generator(model, messages, timeout=...)`.
pub trait Generator {
    fn generate<'a>(&'a self, model: Value, messages: Value, timeout: Value, scope: Scope) -> Fut<'a, JR<Value>>;
}

/// A host callable used as a generator.
pub struct CallableGenerator<'c>(pub Option<&'c dyn Callable>);

impl Generator for CallableGenerator<'_> {
    fn generate<'a>(&'a self, model: Value, messages: Value, timeout: Value, scope: Scope) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let Some(f) = self.0 else {
                return Err(JobError::raise("TypeError", "'NoneType' object is not callable"));
            };
            let mut kwargs = Map::new();
            kwargs.insert("timeout".into(), timeout);
            f.call(vec![model, messages], kwargs, scope).await
        })
    }
}

/// `_review_attempt`.
#[derive(Debug, Clone)]
pub struct ReviewAttempt {
    pub identity: String,
    pub checks: Vec<Value>,
    /// Identity of the report object (`previous['report'] is report`), and the report.
    pub report_gen: u64,
    pub report: Value,
    pub reviewer: Option<u64>,
    pub actor_summary_sha256: String,
}

/// Every attribute of the Python job.
#[derive(Debug, Clone)]
pub struct State {
    pub model: Value,
    pub review_report: Value,
    pub report_gen: u64,
    pub review_status: String,
    pub review_attempt: Option<ReviewAttempt>,
    pub review_reconsidered: BTreeSet<String>,
    pub review_reconsideration_completed: BTreeSet<String>,
    pub completed_check_batches: HashMap<String, BTreeSet<String>>,
    pub started: f64,
    pub deadline: f64,
    /// Seconds kept before the deadline while the turns run, for the final pass at the time limit
    /// (tool_loop `finish_at_limit`): `remaining` counts them as spent until the pass starts.
    pub reserve_s: f64,
    pub history: Vec<Value>,
    pub feedback: Vec<Value>,
    pub(crate) reviewed_run: Option<(String, Value)>,
    pub(crate) reviewed_denied: bool,
    pub progress: Map<String, Value>,
    pub phase_at: f64,
    pub last_event: f64,
    pub last_fragment: Option<f64>,
    pub progress_emitted_at: Option<f64>,
    pub stream_previous: (i128, i128),
    pub host_context_prerequisites: Option<Value>,
    pub support: Value,
    pub prepared_support: Value,
    pub migration_binding: Value,
    pub migration_stage: Value,
    pub migration_ready: bool,
    pub migration_result: Value,
    /// The sha256 of migration.sql as the current stage ran it: the tool loop delivers and promotes a
    /// migration only while migration.sql is still that (the plan engine binds its sources through its
    /// static review instead).
    pub migration_sql: Option<String>,
    pub source_readonly: bool,
    /// The plan engine's sources left out of its one message when the project is larger than it
    /// ([`crate::developer_jobs::frame_selection`]): named in the message, never refused.
    pub frame_omitted: Vec<String>,
    /// `getattr(self, 'generation_limit_s', GENERATION_LIMIT_S)`.
    pub generation_limit_s: Option<Value>,
    /// Inside the tool loop's `LIVE.set(self.live_sink)`.
    pub live_active: bool,
    pub tl: crate::tool_loop::ToolState,
    /// `_review_v2_refused` (ReviewV2Mixin).
    pub review_v2_refused: Option<BTreeMap<String, i64>>,
    /// Review steps whose thinking ran out in this job: asked without thinking from then on.
    pub review_no_thinking: Vec<String>,
    /// The action journal (Rust host only; None in the bridge and the differentials).
    pub journal: Option<std::sync::Arc<crate::journal::Journal>>,
    /// What `job_start` will record, until the job runs and opens its journal.
    pub journal_fields: Option<Value>,
    /// The live tree the Agenti panel draws (agent_board.rs).
    pub board: std::sync::Arc<crate::agent_board::Board>,
}

// One thread may enter several different jobs. Detect re-entry before trying to lock,
// including A → B → A. Pop the location on unwind as well as on success.
thread_local! {
    static HELD_STATES: std::cell::RefCell<Vec<(usize, &'static std::panic::Location<'static>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

struct StateAccess;
impl Drop for StateAccess {
    fn drop(&mut self) {
        HELD_STATES.with_borrow_mut(|held| { held.pop(); });
    }
}

pub struct Job {
    // Internal integrity metadata stays out of the model's previous-job context.
    resume_guard: Option<Value>,
    pub(crate) user_message: Option<crate::job_runner::UserMessageSink>,
    pub(crate) experience: Option<earendel_core::developer_skill_learning::Ctx>,
    pub(crate) reviewed_suite: Option<crate::job_runner::ReviewedSuite>,
    pub inputs: Contract,
    pub kind: Kind,
    /// Class attributes, refreshed by each bridge call (an instance may set one).
    pub attrs: Mutex<ClassAttrs>,
    pub cfg: Mutex<JobsConfig>,
    state: Mutex<State>,
}

/// `min(a, b)` as Python returns it (the first minimal argument keeps its type).
pub fn py_min(a: Value, b: Value) -> Value {
    match (py::num(&a), py::num(&b)) {
        (Some(x), Some(y)) if y < x => b,
        _ => a,
    }
}

/// A check stopped at its time limit carries the limit it had (`limit_s`): the job's remaining time
/// may have made it shorter than the profile's (review 2026-11-29).
fn with_limit_had(mut result: Value, timeout: &Value) -> Value {
    if py::truthy(get(&result, "timed_out")) && get(&result, "limit_s").is_null() {
        if let (Some(m), Some(limit)) = (result.as_object_mut(), py::num(timeout)) {
            m.insert("limit_s".into(), json!(limit));
        }
    }
    result
}

/// `max(a, b)` as Python returns it.
pub fn py_max(a: Value, b: Value) -> Value {
    match (py::num(&a), py::num(&b)) {
        (Some(x), Some(y)) if y > x => b,
        _ => a,
    }
}

/// Required fields keep the job's dictionary errors for malformed historical contracts.
pub(crate) trait RequiredField {
    fn required(&self, field: Field) -> JR<&Value>;
}

impl RequiredField for Contract {
    fn required(&self, field: Field) -> JR<&Value> {
        py::idx(self.as_value(), field.name())
    }
}

impl Job {
    /// Run one synchronous operation on this job's state. References to its fields stay
    /// inside the closure; compute values needed by another job operation before entering it.
    #[track_caller]
    pub fn with_state<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        let key = std::ptr::from_ref(self).addr();
        let caller = std::panic::Location::caller();
        HELD_STATES.with_borrow_mut(|held| {
            if let Some((_, first)) = held.iter().find(|(job, _)| *job == key) {
                panic!("nested job state access at {caller}; already held at {first}");
            }
            held.push((key, caller));
        });
        let _access = StateAccess;
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut state)
    }

    /// The class attributes (`self.shell`, `self.INPUT_DIR`, ...).
    pub fn a(&self) -> ClassAttrs {
        self.attrs.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whether a family of the host's steering is on for this job (harness_rules).
    pub fn rule(&self, family: crate::harness_rules::Family) -> bool {
        self.attrs.lock().unwrap_or_else(|e| e.into_inner()).rules.on(family)
    }

    pub fn cfg(&self) -> JobsConfig {
        self.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn contract(&self) -> Value {
        self.inputs.as_value().clone()
    }

    pub fn contract_get(&self, key: &str) -> Value {
        get(self.inputs.as_value(), key).clone()
    }

    /// `self.contract[key]` (KeyError when missing).
    pub fn contract_idx(&self, key: &str) -> JR<Value> {
        py::idx(self.inputs.as_value(), key).cloned()
    }

    pub fn history_push(&self, row: Value) {
        self.with_state(|st| st.history.push(row));
    }

    /// Record this job's tool calls in `journal` (journal.rs).
    pub fn attach_journal(&self, journal: std::sync::Arc<crate::journal::Journal>) {
        self.with_state(|st| st.journal = Some(journal));
    }

    /// Journal this job when it runs, with `fields` for `job_start`. The host builds a job once to
    /// validate a request and again to run it; only the run may leave a journal.
    pub fn defer_journal(&self, fields: Value) {
        self.with_state(|st| st.journal_fields = Some(fields));
    }

    /// Open the deferred journal on `ws`, once (`journal::begin`).
    /// `job_start` names the chat the job runs for, so the app's side panel lists a chat's own jobs
    /// (founder, 2026-11-30: Background activity is the open chat's).
    pub fn open_journal(&self, ws: &dyn crate::jobs_host::Workspace) {
        let Some(mut fields) = self.with_state(|st| st.journal_fields.take()) else { return };
        if self.with_state(|st| st.journal.is_some()) {
            return;
        }
        let chat = self.with_state(|st| st.tl.chat_id.clone());
        if let (false, Some(map)) = (chat.is_empty(), fields.as_object_mut()) {
            map.entry("chat_id").or_insert(Value::String(chat));
        }
        if let Some(journal) = crate::journal::begin(ws, fields) {
            self.attach_journal(journal);
        }
    }

    pub fn journal(&self) -> Option<std::sync::Arc<crate::journal::Journal>> {
        self.with_state(|st| st.journal.clone())
    }

    /// The job's live tree for the Agenti panel (agent_board.rs).
    pub fn board(&self) -> std::sync::Arc<crate::agent_board::Board> {
        self.with_state(|st| st.board.clone())
    }

    pub fn history(&self) -> Vec<Value> {
        self.with_state(|st| st.history.clone())
    }

    /// `DeveloperJob.__init__` (and `ToolLoopJob.__init__` for a tool loop). `limit_s` arrives
    /// as the contract's value; `round_limit` as MAX_ROUNDS at construction.
    pub fn new(kind: Kind, mut attrs: ClassAttrs, cfg: JobsConfig, mut contract: Value, model: Value, prepared_support: Value) -> Job {
        // A per-job opt-out takes the same path as disabling helpers in Settings,
        // including lookup, direct calls, brief builders and parallel dispatch.
        if attrs.delegate && contract[Field::Request.name()].as_str().is_some_and(crate::developer_subagent::declined) {
            attrs.delegate = false;
        }
        if let Some(format) = contract[Field::Request.name()].as_str().and_then(crate::static_delivery::format) {
            contract[Field::StaticFormat.name()] = json!(format);
        }
        let started = monotonic();
        let state = State {
            model,
            review_report: Value::Null,
            report_gen: 0,
            review_status: "not_started".into(),
            review_attempt: None,
            review_reconsidered: BTreeSet::new(),
            review_reconsideration_completed: BTreeSet::new(),
            completed_check_batches: HashMap::new(),
            started,
            deadline: started,
            reserve_s: 0.0,
            history: Vec::new(),
            feedback: Vec::new(),
            reviewed_run: None,
            reviewed_denied: false,
            progress: Map::new(),
            phase_at: started,
            last_event: started,
            last_fragment: None,
            progress_emitted_at: None,
            stream_previous: (0, 0),
            host_context_prerequisites: None,
            support: Value::Null,
            prepared_support,
            migration_binding: Value::Null,
            frame_omitted: Vec::new(),
            migration_stage: Value::Null,
            migration_ready: false,
            migration_result: Value::Null,
            migration_sql: None,
            source_readonly: false,
            generation_limit_s: None,
            live_active: false,
            tl: crate::tool_loop::ToolState::default(),
            review_v2_refused: None,
            review_no_thinking: Vec::new(),
            journal: None,
            journal_fields: None,
            board: std::sync::Arc::default(),
        };
        let resume_guard = contract.get_mut(Field::ResumeContext.name())
            .and_then(Value::as_object_mut).and_then(|facts| facts.remove("resume_guard"));
        Job { resume_guard, user_message: None, experience: None, reviewed_suite: None, inputs: Contract::from(contract), kind, attrs: Mutex::new(attrs), cfg: Mutex::new(cfg), state: Mutex::new(state) }
    }

    /// The body of `DeveloperJob.__init__` that talks to the workspace.
    pub async fn init(&self, h: &Host<'_>, migration_binding: Value) -> JR<()> {
        if self.resume_guard.as_ref().is_some_and(|guard| !crate::journal::resume_still_current(h.workspace, guard)) {
            return Err(JobError::value("recovery_requires_review"));
        }
        let cfg = self.cfg();
        let contract = &self.inputs;
        self.with_state(|st| {
            let limit = contract.optional(Field::LimitS).cloned().unwrap_or_else(|| json!(cfg.developer_limit_s as i64));
            let limit = py_min(limit, json!(cfg.developer_limit_s as i64));
            st.deadline = st.started + py::num(&limit).unwrap_or(f64::NAN);
            let mut progress = Map::new();
            for (k, v) in [
                ("phase", s("preparing")),
                ("round", json!(0)),
                ("round_limit", json!(cfg.max_rounds)),
                ("output_bytes", json!(0)),
                ("thinking_bytes", json!(0)),
                ("checks_started", json!(0)),
                ("checks_completed", json!(0)),
                ("checks_passed", json!(0)),
                ("checks_failed", json!(0)),
            ] {
                progress.insert(k.into(), v);
            }
            st.progress = progress;
        });
        if !migration_binding.is_null() {
            if !contract.needs_migration() {
                return Err(JobError::value("migration_not_requested"));
            }
            self.with_state(|st| st.migration_binding = migration_binding);
            self.validate_migration_binding(h)?;
        } else if contract.needs_migration() {
            return Err(JobError::value("copied_data_selection_required"));
        }
        let readonly = contract.source_readonly()
            && (matches!(contract.runtime(), Some(Runtime::Node | Runtime::Python))
                || contract.field(Field::Runtime) == "generic"
                || contract.field(Field::Runtime).as_str().and_then(earendel_core::developer_intent::interpreted_cli).is_some());
        self.with_state(|st| st.source_readonly = readonly);
        if readonly {
            // Unbounded here: past the plan engine's limits the job's first context says why,
            // with the detail in its history, rather than an init exception with the code alone.
            let snapshot = self.source_files(h)?;
            if !snapshot.values().any(|t| !pycompat::text::strip(&py::str_of(t)).is_empty()) {
                return Err(JobError::value("source_verification_sources_required"));
            }
            let has_binding = !self.with_state(|st| st.migration_binding.is_null());
            let sql = snapshot.get("migration.sql").map(py::str_of).unwrap_or_default();
            if has_binding && pycompat::text::strip(&sql).is_empty() {
                return Err(JobError::value("source_verification_sql_required"));
            }
        }
        if !self.with_state(|st| st.prepared_support.is_null()) {
            self.prepare_support(h, false)
        } else {
            // An imported project has no ancestor job receipt. Recognize only
            // the exact current host tool before admission builds its context.
            self.prepare_support(h, true)
        }
    }

    /// Only the authenticated host resolver supplies copied-data identity.
    pub fn validate_migration_binding(&self, h: &Host<'_>) -> JR<()> {
        let binding = self.with_state(|st| st.migration_binding.clone());
        let keys = ["data_id", "generation", "original_sha256", "current"];
        let ok = py::plain_dict(&binding).is_some_and(|m| m.len() == keys.len() && keys.iter().all(|k| m.contains_key(*k)));
        if !ok {
            return Err(JobError::value("invalid_migration_binding"));
        }
        let actual = h.workspace.data_inspect(&binding["data_id"])?;
        let mut picked = Map::new();
        for key in binding.as_object().expect("dict").keys() {
            picked.insert(key.clone(), py::idx(&actual, key)?.clone());
        }
        if !py::eq(&Value::Object(picked), &binding) {
            return Err(JobError::value("copied_data_changed"));
        }
        Ok(())
    }

    /// The sha256 of migration.sql now; None when there is none to read.
    fn migration_sql_sha(&self, h: &Host<'_>) -> JR<Option<String>> {
        match h.workspace.read_file(&s("migration.sql")) {
            Ok(text) => Ok(Some(py::sha_text(&text)?)),
            Err(_) => Ok(None),
        }
    }

    /// A stage is held and migration.sql is still the file it ran.
    pub fn migration_sql_current(&self, h: &Host<'_>) -> JR<bool> {
        let (staged, held) = self.with_state(|st| (st.migration_sql.clone(), !st.migration_stage.is_null()));
        Ok(held && staged.is_some() && staged == self.migration_sql_sha(h)?)
    }

    pub fn close_migration(&self, h: &Host<'_>) -> JR<()> {
        let stage = self.with_state(|st| {
            st.migration_ready = false;
            st.migration_sql = None;
            std::mem::take(&mut st.migration_stage)
        });
        if !stage.is_null() {
            h.workspace.discard_migration(&stage)?;
        }
        Ok(())
    }

    /// Runtime final phase, after reviewed sources were byte-verified/uploaded.
    pub async fn commit_migration(&self, h: &Host<'_>) -> JR<Value> {
        let (binding, result, ready, stage) = self.with_state(|st| (st.migration_binding.clone(), st.migration_result.clone(), st.migration_ready, st.migration_stage.clone()));
        if binding.is_null() {
            return Ok(Value::Null);
        }
        if !result.is_null() {
            return Ok(result);
        }
        if !ready || stage.is_null() {
            return Err(JobError::value("migration_not_verified"));
        }
        if h.cancel.is_set() {
            return Err(JobError::raise("DataError", "cancelled"));
        }
        self.validate_migration_binding(h)?;
        // The tool loop has no static review (founder decision 2026-11-25): the stage recorded the
        // migration.sql it ran, and the promotion happens only while that is still the file.
        let same_sources = if self.kind.tool_loop {
            self.migration_sql_current(h)?
        } else {
            !self.current_review(h)?.is_null()
        };
        if !same_sources {
            return Err(JobError::value("review_source_changed"));
        }
        let result = match h.workspace.promote_migration(&stage, h.cancel.as_value()) {
            Ok(result) => result,
            Err(error) if error.is("DataError") && error.message() == "receipt_publication_failed" => {
                match h.workspace.recover_migration_promotion(&stage) {
                    Ok(result) => result,
                    Err(recovery) if recovery.is("DataError") => {
                        let observed = h.workspace.data_inspect(&binding["data_id"])?;
                        let candidate = &stage["proof"]["candidate"];
                        let generation = py::num(&binding["generation"]).map(|g| g + 1.0);
                        if py::num(&observed["generation"]) == generation && py::eq(&observed["current"]["sha256"], &candidate["sha256"]) {
                            let mut pending = observed.as_object().cloned().unwrap_or_default();
                            pending.insert("publication_pending".into(), json!(true));
                            self.with_state(|st| st.migration_result = Value::Object(pending));
                        }
                        return Err(recovery);
                    }
                    Err(other) => return Err(other),
                }
            }
            Err(error) => return Err(error),
        };
        self.with_state(|st| st.migration_result = result.clone());
        Ok(result)
    }

    fn support_source(&self) -> JR<Vec<u8>> {
        let path = self.cfg().scripts_dir.join("developer-support").join("earendel_macos.rs");
        std::fs::read(&path).map_err(|e| JobError::raise("OSError", e.to_string()))
    }

    /// Seed empty projects or recognize an exact imported graphical Rust tool.
    pub fn prepare_support(&self, h: &Host<'_>, imported_only: bool) -> JR<()> {
        let contract = &self.inputs;
        let prepared = self.with_state(|st| st.prepared_support.clone());
        let runtime = contract.required(Field::Runtime)?.clone();
        if !prepared.is_null() && runtime.as_str() != Some("rust") {
            return Err(JobError::value("host_support_runtime_mismatch"));
        }
        if prepared.is_null() && (runtime.as_str() != Some("rust") || !contract.needs_launch()) {
            return Ok(());
        }
        let paths = h.workspace.list_files()?;
        let paths = py::list(&paths).to_vec();
        if prepared.is_null() {
            if !paths.is_empty() && !paths.iter().any(|row| py::eq(get(row, "path"), &s("earendel_macos.rs"))) {
                return Ok(());
            }
            if imported_only && paths.is_empty() {
                return Ok(());
            }
        }
        let original = self.support_source()?;
        // SDK self-tests stay in the authoritative tool source. The application
        // test executable must count only tests supplied for that application.
        let marker = b"#[cfg(test)]\nmod tests {";
        let cut = original.windows(marker.len()).position(|w| w == marker).unwrap_or(original.len());
        let payload = String::from_utf8(original[..cut].to_vec())
            .map_err(|_| JobError::raise("UnicodeDecodeError", "'utf-8' codec can't decode"))?;
        let definition = dict(vec![
            ("path", s("earendel_macos.rs")),
            ("source_sha256", s(&py::sha256_hex(&original))),
            ("workspace_sha256", s(&py::sha256_hex(payload.as_bytes()))),
            ("api", s(dj::SUPPORT_API)),
        ]);
        if !prepared.is_null() {
            let keys = ["path", "source_sha256", "workspace_sha256"];
            let ok = py::plain_dict(&prepared).is_some_and(|m| m.len() == 3 && keys.iter().all(|k| m.contains_key(*k)));
            if !ok {
                return Err(JobError::value("host_support_receipt_invalid"));
            }
            if !py::eq(&prepared["path"], &definition["path"]) || !py::eq(&prepared["source_sha256"], &definition["source_sha256"]) {
                return Err(JobError::value("host_support_version_unavailable"));
            }
            if !py::eq(&prepared["workspace_sha256"], &definition["workspace_sha256"]) {
                return Err(JobError::value("host_support_receipt_invalid"));
            }
            let actual = py::encode(&h.workspace.read_file(&definition["path"])?)?;
            if !py::eq(&s(&py::sha256_hex(&actual)), &prepared["workspace_sha256"]) {
                return Err(JobError::value("host_support_changed"));
            }
        } else if !paths.is_empty() {
            // Neither caller metadata nor a filename grants host-tool
            // identity. Keep different versions as ordinary source; never
            // replace, truncate or silently trust imported tool bytes.
            if py::encode(&h.workspace.read_file(&definition["path"])?)? != payload.as_bytes() {
                return Ok(());
            }
        } else {
            h.workspace.write_file(&definition["path"], &s(&payload))?;
        }
        self.with_state(|st| st.support = definition);
        Ok(())
    }

    pub fn progress_snapshot(&self, now: Option<f64>) -> Value {
        let now = now.unwrap_or_else(monotonic);
        self.with_state(|st| {
            let age = |when: f64| -> Value {
                let ms = ((now - when) * 1000.0).trunc();
                json!((ms.max(0.0) as i64).min(3_600_000))
            };
            let mut value = st.progress.clone();
            let mut phase_at = st.phase_at;
            if let Some((phase, since)) = st.tl.preparing {
                if st.tl.in_flight.is_empty() && matches!(value.get("phase").and_then(Value::as_str), Some("first_action" | "generation")) {
                    value.insert("phase".into(), s(phase));
                    phase_at = since;
                }
            }
            value.insert("phase_elapsed_ms".into(), age(phase_at));
            value.insert("last_event_age_ms".into(), age(st.last_event));
            value.insert("last_fragment_age_ms".into(), st.last_fragment.map(age).unwrap_or(Value::Null));
            dj::clean_job_progress(&Value::Object(value))
        })
    }

    pub fn progress_event(&self, h: &Host<'_>, phase: Option<&str>, force: bool, counts: Vec<(&str, Value)>) {
        let now = monotonic();
        let emit = self.with_state(|st| {
            if let Some(phase) = phase {
                st.progress.insert("phase".into(), s(phase));
                st.phase_at = now;
            }
            for (k, v) in counts {
                st.progress.insert(k.into(), v);
            }
            st.last_event = now;
            h.progress_observer.is_some() && (force || st.progress_emitted_at.is_none_or(|at| now - at >= 1.0))
        });
        if emit {
            // Observability is never allowed to change generation/check outcomes.
            let snapshot = self.progress_snapshot(Some(now));
            if let Some(observer) = h.progress_observer {
                let _ = observer.call_sync(vec![snapshot], Map::new());
            }
            self.with_state(|st| st.progress_emitted_at = Some(now));
        }
    }

    /// The current value of a progress counter, plus one.
    pub fn bump(&self, key: &str) -> Value {
        let n = py::num(get(&Value::Object(self.with_state(|st| st.progress.clone())), key)).unwrap_or(0.0) as i64;
        json!(n + 1)
    }

    /// The local server holds file arguments until the call is complete. Report
    /// activity for the actor's current file only, without guessing its size.
    pub fn file_advanced(&self, h: &Host<'_>) {
        if self.with_state(|st| st.tl.preparing.is_some() && st.tl.in_flight.is_empty()) {
            self.progress_event(h, None, false, vec![]);
        }
    }

    pub fn stream_progress(&self, h: &Host<'_>, value: &Value) {
        let max_plan_bytes = self.cfg().max_plan_bytes as i128;
        let mut changed = false;
        self.with_state(|st| {
            for (source, target) in [("outputbytes", "output_bytes"), ("thinkingbytes", "thinking_bytes")] {
                let current = get(value, source);
                let previous = if source == "outputbytes" { st.stream_previous.0 } else { st.stream_previous.1 };
                if let Some(current) = pyobj::int_i128(current) {
                    if previous <= current && current <= max_plan_bytes {
                        let delta = current - previous;
                        let base = pyobj::int_i128(st.progress.get(target).unwrap_or(&Value::Null)).unwrap_or(0);
                        st.progress.insert(target.into(), json!(base + delta));
                        if source == "outputbytes" {
                            st.stream_previous.0 = current;
                        } else {
                            st.stream_previous.1 = current;
                        }
                        changed = changed || delta > 0;
                    }
                }
            }
            if changed {
                st.last_fragment = Some(monotonic());
            }
        });
        if changed {
            self.progress_event(h, None, false, vec![]);
        }
    }

    pub async fn phase(&self, h: &Host<'_>, value: &str) -> JR<()> {
        if let Some(notify) = h.notify {
            notify.call(vec![s(value)], Map::new(), Scope::default()).await?;
        }
        Ok(())
    }

    /// Seconds left before the deadline; CancelledError once cancelled.
    pub fn remaining(&self, h: &Host<'_>) -> JR<f64> {
        if h.cancel.is_set() {
            return Err(JobError::cancelled());
        }
        let remaining = self.with_state(|st| st.deadline - st.reserve_s - monotonic());
        if remaining <= 0.0 {
            return Err(JobError::timeout("developer_deadline"));
        }
        Ok(remaining)
    }

    pub fn source_snapshot(&self, h: &Host<'_>) -> JR<Map<String, Value>> {
        let snapshot = self.source_files(h)?;
        self.plan_limits_checked(snapshot)
    }

    /// The listed sources, path to text, without build/ and target/ and the support file; a
    /// plan-engine job reads them through [`Job::source_snapshot`], which keeps its limits.
    fn source_files(&self, h: &Host<'_>) -> JR<Map<String, Value>> {
        let support = self.with_state(|st| st.support.clone());
        let mut snapshot = Map::new();
        let files = h.workspace.list_files()?;
        for entry in py::items(&files).cloned().unwrap_or_default() {
            let path = if py::is_dict(&entry) { py::idx(&entry, "path")?.clone() } else { entry.clone() };
            let text_path = py::str_of(&path);
            if text_path.starts_with("build/") || text_path.starts_with("target/") {
                continue;
            }
            if py::truthy(&support) && py::eq(&path, &support["path"]) {
                let actual = py::encode(&h.workspace.read_file(&path)?)?;
                if !py::eq(&s(&py::sha256_hex(&actual)), &support["workspace_sha256"]) {
                    return Err(JobError::value("host_support_changed"));
                }
                continue;
            }
            let content = h.workspace.read_file(&path)?;
            snapshot.insert(text_path, content);
        }
        Ok(snapshot)
    }

    fn plan_limits_checked(&self, snapshot: Map<String, Value>) -> JR<Map<String, Value>> {
        if self.kind.tool_loop {
            return Ok(snapshot);
        }
        // The plan engine frames its sources in one context and its review, both bounded by the
        // workspace limits. A project larger than that is never refused (coordinator, 2026-11-29): the
        // frame holds the files the request and the migration name first, then the rest that fit, and
        // names the ones left out ([`State::frame_omitted`]). Until then a project that grew past the
        // frame during the job (its own migration.sql included) stopped with source_limit.
        let cfg = self.cfg();
        let request = py::str_of(self.inputs.field(Field::Request));
        let binding = self.with_state(|st| py::str_of(&st.migration_binding));
        let (selected, omitted) = dj::frame_selection(snapshot, &[request.as_str(), binding.as_str()], &cfg);
        self.with_state(|st| st.frame_omitted = omitted);
        Ok(selected)
    }

    fn support_check(&self) -> JR<()> {
        let support = self.with_state(|st| st.support.clone());
        if py::truthy(&support) {
            let original = self.support_source()?;
            if !py::eq(&s(&py::sha256_hex(&original)), &support["source_sha256"]) {
                return Err(JobError::value("host_support_changed"));
            }
        }
        Ok(())
    }

    pub fn review_messages(&self, h: &Host<'_>) -> JR<Value> {
        // Bind both immutable prepared bytes and the authoritative host SDK
        // version; the API description alone never certifies that identity.
        self.support_check()?;
        let contract = &self.inputs;
        let snapshot = Value::Object(self.source_snapshot(h)?);
        let (support, binding) = self.with_state(|st| (st.support.clone(), st.migration_binding.clone()));
        let cfg = self.cfg();
        let migration = s(dj::SQLITE_MIGRATION_SPEC);
        let input = review::ReviewInput {
            request: contract.required(Field::Request)?,
            runtime: contract.required(Field::Runtime)?,
            role: contract.required(Field::Role)?,
            source: &snapshot,
            host_support: &support,
            context_bytes: &Value::Null,
            selected_data: if binding.is_null() { &Value::Null } else { &binding },
            migration_environment: if binding.is_null() { &Value::Null } else { &migration },
        };
        Ok(review::build_review_messages(&input, &cfg.job_specs(), &cfg.ws)?)
    }

    pub fn current_review(&self, h: &Host<'_>) -> JR<Value> {
        if self.kind.review_v2 {
            return self.current_review_v2(h);
        }
        if self.with_state(|st| st.review_report.is_null()) {
            return Ok(Value::Null);
        }
        let messages = self.review_messages(h)?;
        let current = dc::decode_context(&messages[1]["content"], &self.cfg().ws)?;
        self.with_state(|st| {
            if !py::eq(py::idx(&current, "review_fingerprint")?, py::idx(&st.review_report, "review_fingerprint")?) {
                st.review_report = Value::Null;
                st.report_gen += 1;
                st.review_status = "not_started".into();
                return Ok(Value::Null);
            }
            Ok(st.review_report.clone())
        })
    }

    /// Exact critic input and fixed review settings, without actor/timing noise.
    pub fn review_identity(&self, messages: &Value) -> JR<String> {
        let schema = review::review_schema(dj::plan_schema())?;
        let model = self.with_state(|st| st.model.clone());
        let ctx = crate::developer_tools::fallback_context(model.as_str().unwrap_or(""), crate::developer_tools::actor_num_ctx());
        let value = dict(vec![
            ("model", model),
            ("response_profile", s("review")),
            ("think", json!(false)),
            ("temperature", json!(0)),
            ("num_ctx", json!(ctx)),
            ("schema", schema),
            ("messages", messages.clone()),
        ]);
        Ok(py::sha256_hex(py::canonical(&value)?.as_bytes()))
    }

    fn resolver_identity(&self, h: &Host<'_>, profile: &Value, path: &Value) -> JR<String> {
        let identity = if h.workspace.has("check_identity") {
            h.workspace.check_identity(profile, path)?
        } else {
            py::tuple(vec![profile.clone(), path.clone()])
        };
        // Actual host command identity keeps entrypoint aliases equivalent.
        // JSON also orders valid command tuples alongside raw rejected paths.
        py::dumps(&identity, &Dumps::new().sorted(true))
    }

    pub fn check_identity(&self, h: &Host<'_>) -> JR<Vec<Value>> {
        let feedback = self.with_state(|st| st.feedback.clone());
        let mut rows = Vec::new();
        for row in &feedback {
            if !py::has(row, "profile") {
                continue;
            }
            let path = if py::has(row, "path") { get(row, "path").clone() } else { s("") };
            let identity = self.resolver_identity(h, py::idx(row, "profile")?, &path)?;
            rows.push(json!([identity, get(row, "ok"), get(row, "exit_code"), py::truthy(get(row, "timed_out")), py::truthy(get(row, "cancelled"))]));
        }
        rows.sort_by_key(|r| py::dumps_default(r).unwrap_or_default());
        Ok(rows)
    }

    pub fn review_no_progress(&self, h: &Host<'_>) -> JR<bool> {
        if self.kind.review_v2 {
            return self.review_no_progress_v2(h);
        }
        let report = self.current_review(h)?;
        let (previous, report_gen) = self.with_state(|st| (st.review_attempt.clone(), st.report_gen));
        if report.is_null() || py::truthy(py::idx(&report, "finish")?) {
            return Ok(false);
        }
        let Some(previous) = previous else { return Ok(false) };
        if previous.report_gen != report_gen || previous.reviewer != h.reviewer.map(|r| r.identity()) {
            return Ok(false);
        }
        if previous.identity != self.review_identity(&self.review_messages(h)?)? {
            return Ok(false);
        }
        Ok(previous.checks == self.check_identity(h)?)
    }

    /// A completed unresolved contestation leaves repair, not another empty completion.
    pub fn review_repair_required(&self, h: &Host<'_>) -> JR<bool> {
        if self.kind.review_v2 {
            return Ok(false);
        }
        let (readonly, status) = self.with_state(|st| (st.source_readonly, st.review_status.clone()));
        if readonly || status != "concern" || !self.review_no_progress(h)? {
            return Ok(false);
        }
        self.with_state(|st| Ok(st.review_attempt.as_ref().is_some_and(|a| st.review_reconsideration_completed.contains(&a.identity))))
    }

    /// A changed, bounded response requests inspection; it never grants PASS.
    pub fn reconsideration(&self, actor_summary: &Value) -> Value {
        if self.kind.review_v2 {
            return Value::Null;
        }
        let bytes = self.cfg().reconsideration_bytes;
        self.with_state(|st| {
            let Some(previous) = st.review_attempt.clone() else { return Value::Null };
            let Some(summary) = actor_summary.as_str().filter(|t| !pycompat::text::strip(t).is_empty()) else {
                return Value::Null;
            };
            let digest = py::sha256_hex(summary.as_bytes());
            let prior = get(&st.review_report, "summary").clone();
            if summary.len() > bytes
                || st.review_reconsidered.contains(&previous.identity)
                || digest == previous.actor_summary_sha256
                || prior.as_str() == Some(summary)
            {
                return Value::Null;
            }
            // Consume before constructing/calling the critic. Timeout, Stop or an
            // invalid response cannot reopen the same unchanged project's allowance.
            st.review_reconsidered.insert(previous.identity.clone());
            dict(vec![
                ("prior_concern", prior),
                ("actor_response", s(summary)),
                ("base_review_input_sha256", s(&previous.identity)),
            ])
        })
    }

    /// True once the local engine answers again (a restart or an update stops it briefly).
    pub async fn wait_for_engine(&self, h: &Host<'_>, limit: Value) -> JR<bool> {
        if let Some(f) = h.overrides.get("wait_for_engine") {
            let value = f.call(vec![limit], Map::new(), Scope::default()).await?;
            return Ok(py::truthy(&value));
        }
        if let Some(probe) = h.engine_probe {
            let value = probe.call(vec![limit], Map::new(), Scope::default()).await?;
            return Ok(py::truthy(&value));
        }
        h.transport.engine_answers(py::num(&limit).unwrap_or(0.0)).await
    }

    pub async fn generation(&self, h: &Host<'_>, generator: &dyn Generator, messages: Value) -> JR<Value> {
        // A stream cut by an engine restart (0.2.10 native chat: Ollama updated itself during the
        // review of a correct program) is retried, after the engine answers again: once by default,
        // `generation_retries` times when the person chose (Limiti di Arc).
        let retries = self.with_state(|st| st.tl.cfg.generation_retries);
        let (poll, wait_limit) = self.with_state(|st| (st.tl.cfg.model_wait_poll_s, st.tl.cfg.model_wait_limit_s));
        let mut attempt = 0;
        let mut waited = 0.0;
        // The wait for a loading model follows the job's time when it began (its time is given back).
        let mut budget: Option<f64> = None;
        loop {
        match self.generation_once(h, generator, messages.clone()).await {
            Ok(value) => {
                self.confirm_served_context(h).await;
                return Ok(value);
            }
            Err(error) if self.with_state(|st| st.model.as_str().is_some_and(|s| s.starts_with("cloud/")))
                && error.metrics()["upstream_status"].as_i64().is_some() => {
                return Err(JobError::value("cloud_project_failed").with("metrics", error.metrics()));
            }
            // The engine is loading the model (503 while it waits for memory): asked again, not a
            // retry (live final27t, 2026-11-03: a job ended in 1.9 s while Heavy reloaded for it).
            Err(error) if waits_for_model(&error) && waited + poll <= wait_limit.min(*budget.get_or_insert((self.remaining(h)? - 60.0).max(0.0))) => {
                self.history_push(dict(vec![
                    ("phase", s("model_wait")),
                    ("upstream_error", get(&error.metrics(), "upstream_error").clone()),
                    ("waited_s", py::float(waited)),
                ]));
                tokio::select! {
                    biased;
                    _ = crate::job_runner::on_cancel(Some(h.cancel)) => return Err(JobError::cancelled()),
                    _ = tokio::time::sleep(std::time::Duration::from_secs_f64(poll)) => {}
                }
                waited += poll;
                // The engine loading the model is not the job's work: its time is given back.
                self.pause_clock(poll, "model_wait");
                continue;
            }
            // TimeoutError is an OSError subclass, with its own handling (act-now turn, deadline).
            Err(error) if error.is("TimeoutError") => return Err(error),
            // Refused for what it says: the same request would be refused the same way.
            Err(error) if refused_for_the_request(&error) => return Err(error),
            Err(error) if attempt >= retries => return Err(error),
            Err(error) if error.is("ValueError") || error.is("OSError") => {
                let reason = if error.is("ValueError") { error.message().to_string() } else { "local_model_unreachable".into() };
                if !["local_model_truncated", "local_model_incomplete", "local_model_failed", "local_model_unreachable"].contains(&reason.as_str()) {
                    return Err(error);
                }
                let left = self.remaining(h)? - 60.0;
                let limit = py_min(json!(180), py_max(json!(0), py::float(left)));
                // Stop must also interrupt the gap between HTTP requests. Drop only the
                // probe so the job still runs its normal cancellation and journal cleanup.
                let back = tokio::select! {
                    biased;
                    _ = crate::job_runner::on_cancel(Some(h.cancel)) => return Err(JobError::cancelled()),
                    result = self.wait_for_engine(h, limit) => result?,
                };
                if h.cancel.is_set() {
                    return Err(JobError::cancelled());
                }
                let upstream = get(&error.metrics(), "upstream_error").clone();
                self.history_push(dict(vec![
                    ("phase", s("engine_retry")),
                    ("reason", s(&reason)),
                    ("engine_back", json!(back)),
                    ("upstream_error", upstream),
                ]));
                if !back {
                    return Err(error);
                }
                // An engine that was not answering at the job's start, or came back, may serve the
                // model at another window: Arc's view and the helpers follow it.
                self.learn_served_context(h).await;
            }
            Err(error) => return Err(error),
        }
        attempt += 1;
        }
    }

    async fn generation_once(&self, h: &Host<'_>, generator: &dyn Generator, messages: Value) -> JR<Value> {
        let remaining = self.remaining(h)?;
        if remaining <= 1.0 {
            return Err(JobError::timeout("developer_deadline"));
        }
        // No clock on a turn (founder decision 2026-11-29): a turn that degenerates is stopped by what it
        // produces (the stream's repetition stop, the engine's silence), and only the job's own end
        // bounds it. `generation_limit_s` stays a measure in the history, not a cap.
        let generation_timeout = py::float(remaining - 1.0);
        self.with_state(|st| st.stream_previous = (0, 0));
        let scope = Scope { deadline: Some(monotonic() + remaining), stream: true, live: self.with_state(|st| st.live_active) };
        let model = self.with_state(|st| st.model.clone());
        // `async with asyncio.timeout(remaining)`: a Rust generator is cancelled (dropped) at the
        // deadline; a Python one gets the same timeout from the bridge (`Scope::deadline`).
        let outcome = match tokio::time::timeout(
            std::time::Duration::from_secs_f64(remaining.max(0.0)),
            generator.generate(model, messages, generation_timeout.clone(), scope),
        )
        .await
        {
            Ok(outcome) => outcome,
            Err(_) => Err(JobError::timeout("")),
        };
        // The last snapshot of a generation reports the underlying job phase,
        // including after cancellation or a failed stream.
        self.end_named_call();
        self.progress_event(h, None, true, vec![]);
        let result = match outcome {
            Ok(result) => result,
            // The job's own end (the outer timeout above, or a generator's at the deadline) is the
            // deadline; a turn's own timeout (a socket that timed out) while the job still has time is
            // that turn's, and the caller goes on (review 2026-11-29).
            Err(error) if error.is("TimeoutError") && (error.message().is_empty() || self.with_state(|st| monotonic() >= st.deadline - st.reserve_s - 1.5)) => {
                let metrics = error.metrics_or_cause();
                return Err(JobError::timeout("developer_deadline").with("metrics", metrics));
            }
            Err(error) => return Err(error),
        };
        self.remaining(h)?;
        Ok(result)
    }

    /// The plan job's static review (`generate_review` or the injected reviewer).
    pub async fn review(&self, h: &Host<'_>, step: Value, actor_summary: Value, reconsideration: Value) -> JR<bool> {
        if self.kind.review_v2 {
            return self.review_v2(h, step).await;
        }
        let cfg = self.cfg();
        let base_messages = self.review_messages(h)?;
        let captured = dc::decode_context(&base_messages[1]["content"], &cfg.ws)?;
        let identity = self.review_identity(&base_messages)?;
        let reviewer_id = h.reviewer.map(|r| r.identity());
        let messages = if reconsideration.is_null() {
            base_messages.clone()
        } else {
            review::with_reconsideration(&base_messages, &reconsideration, &cfg.job_specs(), &cfg.ws)?
        };
        let input_identity = self.review_identity(&messages)?;
        self.with_state(|st| st.review_status = "pending".into());
        self.progress_event(h, Some("review"), true, vec![]);
        self.phase(h, earendel_i18n::tr("Progetto: eseguo una review statica del comportamento.")).await?;
        let generated = self.generation(h, &CallableGenerator(h.reviewer), messages).await?;
        let (plan, metrics) = py::unpack2(generated)?;
        dj::validate_plan(&plan, false, cfg.max_plan_bytes)?;
        let verdict = review::validate_review(&plan)?;
        let actual_messages = self.review_messages(h)?;
        let actual = dc::decode_context(&actual_messages[1]["content"], &cfg.ws)?;
        if !py::eq(py::idx(&actual, "review_fingerprint")?, py::idx(&captured, "review_fingerprint")?)
            || self.review_identity(&actual_messages)? != identity
            || h.reviewer.map(|r| r.identity()) != reviewer_id
        {
            return Err(JobError::value("review_source_changed"));
        }
        let mut report = verdict.as_object().cloned().unwrap_or_default();
        report.insert("model".into(), self.with_state(|st| st.model.clone()));
        for key in ["review_fingerprint", "source_fingerprint", "request_sha256"] {
            report.insert(key.into(), py::idx(&captured, key)?.clone());
        }
        report.insert("summary_sha256".into(), s(&py::sha_text(&verdict["summary"])?));
        let report = Value::Object(report);
        let finish = py::truthy(&verdict["finish"]);
        let checks = self.check_identity(h)?;
        self.with_state(|st| {
            st.review_report = report.clone();
            st.report_gen += 1;
            st.review_status = if finish { "completed".into() } else { "concern".into() };
            let summary_sha = py::sha256_hex(py::str_or_empty(&actor_summary).as_bytes());
            st.review_attempt = Some(ReviewAttempt {
                identity: identity.clone(),
                checks,
                report_gen: st.report_gen,
                report: report.clone(),
                reviewer: reviewer_id,
                actor_summary_sha256: summary_sha,
            });
            if !reconsideration.is_null() {
                st.review_reconsideration_completed.insert(identity.clone());
            }
            let mut row = Map::new();
            row.insert("step".into(), step);
            row.insert("phase".into(), s("review"));
            row.insert("scope".into(), s("model_static_review"));
            for (k, v) in report.as_object().expect("dict") {
                row.insert(k.clone(), v.clone());
            }
            row.insert("metrics".into(), metrics);
            row.insert("review_input_sha256".into(), s(&input_identity));
            row.insert("base_review_input_sha256".into(), s(&identity));
            if !reconsideration.is_null() {
                row.insert("reconsideration".into(), reconsideration);
            }
            st.history.push(Value::Object(row));
        });
        Ok(finish)
    }

    /// Whether a Rust program without a Cargo.toml must still be a Cargo package: at the open level, in
    /// a job with the terminal, unless it is a window app on the host's module (one main.rs), the
    /// request asks for one main.rs ([`rust_single_file`]: the bench's Rust tasks), or the project
    /// already was a loose main.rs when the job started. Decided from the start, not from the files of
    /// the moment, so a main.rs written against the opening is still checked with cargo at finish; a
    /// job stopped before its start was noted is read from its files.
    pub fn cargo_form(&self, h: &Host<'_>) -> bool {
        self.with_state(|st| {
            let loose = match st.tl.start_state {
                Some(_) => st.tl.start_files.contains("main.rs"),
                None => h.workspace.read_file(&s("main.rs")).is_ok(),
            };
            h.workspace.terminal() == "open"
                && self.kind.tool_loop
                && self.a().shell
                && !loose
                && !py::truthy(&st.support)
                && !rust_single_file(self.inputs.as_value()[Field::Request.name()].as_str().unwrap_or(""))
        })
    }

    /// Infer only a newly written, unambiguous script in a language-neutral CLI job.
    /// Input scripts and actual package manifests cannot stand in for the requested program.
    fn generated_cli(&self, h: &Host<'_>) -> JR<Option<&'static str>> {
        use earendel_core::developer_intent as intent;
        if !self.script_only() || !self.with_state(|st| st.tl.start_state.is_some())
            || intent::names_runtime(self.inputs.request().unwrap_or_default()) {
            return Ok(None);
        }
        let rows = h.workspace.list_files()?;
        let mut candidate = None;
        for row in py::list(&rows) {
            let Some(path) = row["path"].as_str() else { return Ok(None) };
            let initial = self.with_state(|st| st.tl.start_files.contains(path));
            let host_helper = self.with_state(|st| st.tl.data_helper.as_str() == Some(path)
                && st.tl.start_hashes.get(path).is_some_and(|hash| row["sha256"].as_str() == Some(hash.as_str())));
            if host_helper {
                continue;
            }
            let name = std::path::Path::new(path);
            let ext = name.extension().and_then(|e| e.to_str()).unwrap_or_default();
            if name.file_name().and_then(|n| n.to_str()) == Some("package.json") {
                return Ok(None);
            }
            let runtime = if let Some(cli) = intent::cli_for_extension(ext) {
                cli.runtime
            } else if matches!(ext, "md" | "txt" | "rst" | "csv" | "tsv" | "json" | "jsonl") {
                continue;
            } else if matches!(ext, "py" | "js" | "mjs" | "cjs" | "ts" | "rs" | "sh" | "bash" | "zsh") {
                return Ok(None);
            } else if !initial && self.ran_new_script(h, path)? {
                "generic"
            } else {
                return Ok(None);
            };
            if initial || candidate.is_some_and(|previous| previous != runtime) {
                return Ok(None);
            }
            candidate = Some(runtime);
        }
        Ok(candidate)
    }

    /// The observed command directly ran this file or invoked the interpreter in its shebang.
    /// Used only to select applicable checks. Never execute a command taken from source text.
    fn ran_new_script(&self, h: &Host<'_>, path: &str) -> JR<bool> {
        let runs = self.with_state(|st| st.tl.ran.iter().filter(|r| r["ok"] == true)
            .filter_map(|r| r["what"].as_str().map(str::to_owned)).collect::<Vec<_>>());
        if runs.is_empty() {
            return Ok(false);
        }
        let content = h.workspace.read_file(&s(path))?;
        let Some(shebang) = content.as_str().and_then(|v| v.lines().next()).and_then(|v| v.strip_prefix("#!")) else { return Ok(false) };
        let mut head = shebang.split_ascii_whitespace();
        let executable = |word: &str| word.rsplit('/').next().unwrap_or("").to_string();
        let Some(mut interpreter) = head.next().map(executable) else { return Ok(false) };
        if interpreter == "env" {
            interpreter = head.next().unwrap_or_default().to_owned();
        }
        Ok(runs.iter().any(|command| {
            let mut argv = command.split_ascii_whitespace();
            let Some(program) = argv.next() else { return false };
            program.strip_prefix("./") == Some(path) || (executable(program) == interpreter
                && argv.next().is_some_and(|arg| arg.strip_prefix("./").unwrap_or(arg) == path))
        }))
    }

    fn media_outputs(&self, h: &Host<'_>, use_sources: bool) -> JR<(Vec<String>, Vec<String>)> {
        let request = self.inputs.request().unwrap_or_default();
        let mut paths = Vec::new();
        if use_sources && earendel_core::developer_intent::asks_for_media_file(request) {
            paths = crate::developer_checker::source_paths(h.workspace);
            paths.extend(py::list(&h.workspace.list_other_files()?).iter().filter_map(|row| row["path"].as_str().map(str::to_owned)));
        }
        let media = earendel_media::preferred_outputs(request, paths.iter().filter_map(|p| {
            earendel_media::Kind::of(p).map(|kind| (p.as_str(), kind.name()))
        })).into_iter().map(str::to_owned).collect();
        Ok((paths, media))
    }

    pub(crate) fn existing_check_scope(&self) -> bool {
        self.inputs.continues() || self.with_state(|st| st.source_readonly)
    }

    /// The actor chose the stack. On fresh work only new or edited sources describe the
    /// implementation. On a continued project its unchanged sources still belong to it.
    fn open_project_checks(&self, h: &Host<'_>, target: Option<&str>) -> JR<Vec<Value>> {
        let listing = h.workspace.list_files()?;
        let rows = py::list(&listing);
        let existing = self.existing_check_scope();
        let mut unchanged_paths = BTreeSet::new();
        let paths: Vec<&str> = self.with_state(|st| rows.iter().filter_map(|row| {
            let path = row["path"].as_str()?;
            if target.is_some_and(|target| target != path) || row["read_only"] == true || path.starts_with("build/in/") || st.support["path"].as_str() == Some(path)
                || st.tl.inputs.iter().any(|input| input["path"].as_str() == Some(path)) {
                return None;
            }
            let unchanged = st.tl.start_hashes.get(path).is_some_and(|hash| Some(hash.as_str()) == row["sha256"].as_str());
            if unchanged && (!existing || st.tl.data_helper.as_str() == Some(path)) { return None; }
            if unchanged { unchanged_paths.insert(path); }
            Some(path)
        }).collect());
        // A file's syntax is its text: a source this job left unchanged reads as it did before, so
        // syntax checks look at the changed ones (S5 live 2026-12-04: Django keeps a file that does not
        // compile on purpose, and finish compiled all 6,829 files). The project's own test suite is held
        // only when it passed at the start (`existing_tests`): one that failed before the job, or that
        // the project runs its own way, is not this job's to fix.
        let changed: Vec<&str> = paths.iter().copied().filter(|p| !unchanged_paths.contains(p)).collect();
        let suite_passed_at_start = self.with_state(|st| st.tl.existing_tests.is_some());
        // Whole-workspace syntax checks are safe only if all files they would visit are eligible.
        let excluded = |matches: &dyn Fn(&str) -> bool| rows.iter().filter_map(|row| row["path"].as_str())
            .any(|path| matches(path) && !paths.contains(&path));
        let mut checks = Vec::new();
        let has = |name| paths.contains(&name);
        if has("Cargo.toml") {
            checks.push(json!({"profile":CheckProfile::CargoBuild,"path":""}));
            checks.push(json!({"profile":CheckProfile::CargoTest,"path":""}));
        } else if has("main.rs") {
            checks.push(json!({"profile":CheckProfile::RustBuild,"path":"main.rs"}));
            checks.push(json!({"profile":CheckProfile::RustTest,"path":"main.rs"}));
        }
        let python = |p: &str| p.ends_with(".py");
        let python_test = |p: &str| p.starts_with("tests/") && crate::tool_loop::is_existing_test(p);
        let shell = |p: &str| p.ends_with(".sh") || p.ends_with(".bash") || p.ends_with(".zsh");
        let shell_test = |p: &str| p.starts_with("tests/") && shell(p);
        for (profile, source, suite, test) in [
            (CheckProfile::PythonCheck, &python as &dyn Fn(&str) -> bool, CheckProfile::PythonTest, &python_test as &dyn Fn(&str) -> bool),
            (CheckProfile::ShellCheck, &shell, CheckProfile::ShellTest, &shell_test),
        ] {
            if !paths.iter().any(|p| source(p)) { continue; }
            let edited: Vec<&str> = changed.iter().copied().filter(|p| source(p)).collect();
            if rows.iter().filter_map(|row| row["path"].as_str()).any(|p| source(p) && !edited.contains(&p)) {
                for path in &edited {
                    checks.push(json!({"profile":profile,"path":path}));
                }
            } else if !edited.is_empty() {
                checks.push(json!({"profile":profile,"path":""}));
            }
            let held = profile != CheckProfile::PythonCheck || suite_passed_at_start
                || !paths.iter().any(|p| test(p) && unchanged_paths.contains(p));
            if paths.iter().any(|p| test(p)) && !excluded(test) && held {
                checks.push(json!({"profile":suite,"path":""}));
            }
        }
        let mut pages = paths.iter().copied().filter(|path| !path.starts_with("docs/") && !path.starts_with("doc/") && std::path::Path::new(path)
            .extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm")));
        let page = if has("index.html") { Some("index.html") } else { pages.next().filter(|_| pages.next().is_none()) };
        let package = has("package.json");
        // A help page beside a native program is not its entry point. Data, fonts and other
        // static assets may accompany an HTML project without declaring a toolchain.
        let native = paths.iter().any(|path| matches!(std::path::Path::new(path).extension().and_then(|e| e.to_str()),
            Some("swift" | "go" | "rs" | "c" | "cpp" | "cc" | "m" | "mm" | "cs" | "java" | "kt" | "lua" | "rb")));
        if let Some(page) = page.filter(|_| checks.is_empty() && !package && !native) {
            checks.push(json!({"profile":CheckProfile::CheckWeb,"path":page}));
        } else {
            let js = |p: &str| p.ends_with(".js") || p.ends_with(".mjs") || p.ends_with(".cjs");
            for path in paths.iter().filter(|p| js(p)) {
                checks.push(json!({"profile":CheckProfile::NodeCheck,"path":path}));
            }
            let package_test = if package && h.workspace.terminal() == "open" {
                let content = h.workspace.read_file(&s("package.json"))?;
                serde_json::from_str::<Value>(content.as_str().unwrap_or("")).ok()
                    .is_some_and(|v| earendel_sandbox::recipe::package_script(&v, "test").is_some())
            } else { false };
            let js_test = |p: &str| [".test.js", ".test.mjs", ".test.cjs"].iter().any(|suffix| p.ends_with(suffix));
            if package_test {
                checks.push(json!({"profile":CheckProfile::NodeTest,"path":""}));
            } else if paths.iter().any(|p| js_test(p)) {
                if excluded(&js_test) || excluded(&|p| p == "package.json" || p.ends_with("/package.json")) {
                    for path in paths.iter().filter(|p| js_test(p)) {
                        checks.push(json!({"profile":CheckProfile::NodeTest,"path":path}));
                    }
                } else {
                    checks.push(json!({"profile":CheckProfile::NodeTest,"path":""}));
                }
            }
        }
        for path in &changed {
            let extension = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or_default();
            if earendel_core::developer_intent::cli_for_extension(extension).is_some() {
                checks.push(json!({"profile":CheckProfile::ScriptSyntax,"path":path}));
            }
        }
        Ok(checks)
    }

    pub fn mandatory_checks(&self, h: &Host<'_>) -> JR<Vec<Value>> {
        if let Some(f) = h.overrides.get("mandatory_checks") {
            return Ok(py::list(&f.call_sync(vec![], Map::new())?).to_vec());
        }
        let contract = &self.inputs;
        let runtime = contract.required(Field::Runtime)?.clone();
        let mut checks = Vec::new();
        // An imported project is built and tested the way its own files say (its recipe), not
        // with the profiles of a project Arc writes from scratch.
        let recipe = h.workspace.read_recipe()?;
        // For a standalone script added to an existing project, its attachment determines
        // which source to validate. Imported projects retain the checks from their own recipe.
        let target = if contract.continues() && recipe.is_none() { self.standalone_target() } else { None };
        let steps: Vec<&str> = ["build", "test"].into_iter().filter(|step| recipe.as_ref().is_some_and(|r| r["commands"].get(*step).is_some())).collect();
        if !steps.is_empty() {
            checks.extend(steps.into_iter().map(|step| json!({"profile": RECIPE_PROFILE, "path": step})));
        } else if let Some(format) = contract.as_value()[Field::StaticFormat.name()].as_str().filter(|_| recipe.is_none()) {
            let paths = crate::developer_checker::source_paths(h.workspace);
            let profile = if format == "html" { CheckProfile::CheckWeb } else { CheckProfile::CheckStaticFile };
            let path = crate::static_delivery::entry(format, &paths, contract.request().unwrap_or_default(), contract.named_output());
            // A data file of a name the host made up (no such file, none named in the request) is not a
            // deliverable to check: collaudo-f72833bb e4 reported «file output.json: no» in a Python
            // project whose request said only «the data saved in a JSON file».
            let invented = contract.named_output().is_none()
                && path.as_ref().is_some_and(|p| !paths.contains(p) && *p == format!("output.{format}"));
            if format == "html" || !invented {
                checks.push(json!({"profile": profile, "path": path}));
            }
        } else if runtime == "generic" {
            if recipe.is_none() {
                checks.extend(self.open_project_checks(h, target.as_deref())?);
                let (_, media) = self.media_outputs(h, true)?;
                checks.extend(media.into_iter().map(|path| json!({"profile":CheckProfile::CheckMedia,"path":path})));
            }
        } else if let Some(language) = match runtime.as_str() {
            Some(name) if earendel_core::developer_intent::interpreted_cli(name).is_some() => Some(name),
            Some("python" | "node") if recipe.is_none() => self.generated_cli(h)?,
            _ => None,
        } {
            // Other toolchains use the project's recipe and the commands the model actually ran.
            // There is no built-in parser for them and no synthetic passing check.
            if let Some(cli) = earendel_core::developer_intent::interpreted_cli(language) {
                let paths = crate::developer_checker::source_paths(h.workspace);
                checks.extend(paths.iter().filter(|path| target.as_ref().is_none_or(|target| target == *path))
                    .filter(|path| std::path::Path::new(path).extension().and_then(|e| e.to_str()) == Some(cli.extension))
                    .map(|path| json!({"profile": CheckProfile::ScriptSyntax, "path":path})));
                if checks.is_empty() {
                    checks.push(json!({"profile": CheckProfile::ScriptSyntax, "path":null}));
                }
            }
        } else if runtime.as_str() == Some("rust") {
            let files = h.workspace.list_files()?;
            let paths: Vec<Value> = py::items(&files)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|x| if py::is_dict(&x) { get(&x, "path").clone() } else { x })
                .collect();
            let has = |p: &str| paths.iter().any(|x| x.as_str() == Some(p));
            // A Cargo.toml decides: cargo builds it (with a root main.rs as its binary). Without one, at
            // the open level a new program is a Cargo package too (live 2026-11-30: a word counter came
            // as one loose main.rs, with no `cargo run` and no `cargo test`): see [`Job::cargo_form`].
            if !has("Cargo.toml") && !self.cargo_form(h) {
                checks.push(json!({"profile": CheckProfile::RustBuild, "path": "main.rs"}));
                checks.push(json!({"profile": CheckProfile::RustTest, "path": "main.rs"}));
            } else {
                checks.push(json!({"profile": CheckProfile::CargoBuild, "path": ""}));
                checks.push(json!({"profile": CheckProfile::CargoTest, "path": ""}));
            }
        } else if runtime.as_str() == Some("python") {
            let (paths, media) = self.media_outputs(h, recipe.is_none())?;
            if media.is_empty() || paths.iter().any(|p| p.ends_with(".py")) {
                checks.push(json!({"profile": CheckProfile::PythonCheck, "path": ""}));
                checks.push(json!({"profile": CheckProfile::PythonTest, "path": ""}));
            } else if paths.iter().any(|p| p.ends_with(".sh")) {
                checks.push(json!({"profile": CheckProfile::ShellCheck,"path":""}));
            }
            checks.extend(media.into_iter().map(|path| json!({"profile":CheckProfile::CheckMedia,"path":path})));
        } else if runtime.as_str() == Some("shell") {
            // Syntax of every script, then the test scripts that run it on test data (collaudo-unica).
            checks.push(json!({"profile": CheckProfile::ShellCheck, "path": ""}));
            checks.push(json!({"profile": CheckProfile::ShellTest, "path": ""}));
        } else {
            let files = h.workspace.list_files()?;
            let mut paths = Vec::new();
            for row in py::list(&files) {
                let path = py::idx(row, "path")?;
                let t = py::str_of(path);
                if t.ends_with(".js") || t.ends_with(".mjs") || t.ends_with(".cjs") {
                    paths.push(path.clone());
                }
            }
            // The chat can choose Node as its JavaScript runtime for an offline
            // page. Check the actual browser entry instead of a fictitious main.js.
            let has = |name: &str| py::list(&files).iter().any(|row| row["path"] == name);
            let browser_entry = paths.is_empty() && runtime == "node" && recipe.is_none()
                && !contract.continues() && !self.run_only() && contract.field(Field::Role) != "backend"
                && has("index.html") && !has("package.json")
                && crate::static_delivery::opens_index(contract.request().unwrap_or_default());
            if browser_entry {
                checks.push(json!({"profile":CheckProfile::CheckWeb,"path":"index.html"}));
            } else {
                if paths.is_empty() {
                    paths.push(s("main.js"));
                }
                for path in paths {
                    checks.push(dict(vec![("profile", s(CheckProfile::NodeCheck.as_str())), ("path", path)]));
                }
            }
            if !browser_entry || self.tests_wanted() {
                checks.push(json!({"profile": CheckProfile::NodeTest, "path": ""}));
            }
        }
        if !self.with_state(|st| st.migration_binding.is_null()) {
            checks.push(json!({"profile": CheckProfile::SqliteMigrate, "path": "migration.sql"}));
        }
        if runtime != "generic" && self.kind.tool_loop && self.script_only() && !self.tests_wanted() {
            checks.retain(|c| !py::str_of(&c["profile"]).ends_with("_test"));
        }
        Ok(checks)
    }

    pub async fn check(&self, h: &Host<'_>, check: &Value, remaining: f64) -> JR<Value> {
        // Check targets are project names, never shell operands. This also
        // covers automatic rechecks and the checks at finish.
        if check["path"].as_str().is_some_and(|path| path.starts_with(['/', '~'])
            || matches!(path.split('/').next(), Some("$HOME" | "${HOME}"))
            || path.split('/').any(|part| part == ".."))
        {
            return Ok(crate::developer_tools::project_path_refusal());
        }
        if let Some(f) = h.overrides.get("check") {
            return f.call(vec![check.clone(), py::float(remaining)], Map::new(), Scope::default()).await;
        }
        let profile = get(check, "profile").as_str().and_then(CheckProfile::from_name);
        if matches!(profile, Some(CheckProfile::CheckWeb | CheckProfile::CheckStaticFile)) && check["path"].is_null() {
            return Ok(json!({"ok":false,"reason":"ambiguous_static_file"}));
        }
        match profile {
            Some(CheckProfile::CheckWeb) => {
                let request = self.inputs.field(Field::Request);
                let print = crate::static_delivery::print_requested(request.as_str().unwrap_or(""));
                let result = h.workspace.check_web(check["path"].clone(), json!([]), h.cancel.as_value(), print).await?;
                let mut result = crate::static_delivery::internet_as_requested(request.as_str().unwrap_or(""), result);
                let observations = crate::static_delivery::page_facts(&result);
                if result["reason"] == "page_errors" && !observations.is_empty() {
                    // The page opened. Console and resource errors remain in the observations.
                    result["ok"] = json!(true);
                    result["reason"] = Value::Null;
                }
                result["observations"] = json!(observations);
                // A sleeping display may render no frame. There is nothing for the model to fix.
                if result["reason"] == "no_frames" {
                    result["ok"] = json!(true);
                    result["unobserved"] = json!(true);
                }
                return Ok(result);
            }
            Some(CheckProfile::ScriptSyntax) => {
                let configured = self.inputs.field(Field::Runtime).as_str().and_then(earendel_core::developer_intent::interpreted_cli);
                let Some(path) = check["path"].as_str() else {
                    return Ok(json!({"ok":false, "reason":"missing_script_source", "detail":configured.map(|cli| cli.extension)}));
                };
                let cli = std::path::Path::new(path).extension().and_then(|e| e.to_str())
                    .and_then(earendel_core::developer_intent::cli_for_extension)
                    .ok_or_else(|| JobError::value("unknown_script_runtime"))?;
                let mut argv = cli.syntax.iter().copied().map(s).collect::<Vec<_>>();
                argv.push(s(&format!("./{path}")));
                let timeout = py::float(remaining);
                let mut result = h.workspace.run_command(Value::Array(argv), Some(h.cancel.as_value()), timeout.clone(), None).await?;
                if result["exit_code"] == 127 {
                    result["reason"] = s("missing_script_checker");
                    result["detail"] = s(cli.syntax[0]);
                }
                return Ok(with_limit_had(result, &timeout));
            }
            Some(CheckProfile::CheckMedia) => {
                let path = check["path"].as_str().ok_or_else(|| JobError::value("missing_media_path"))?;
                let kind = earendel_media::Kind::of(path).ok_or_else(|| JobError::value("unsupported_media_kind"))?;
                let timeout = py::float(remaining);
                let mut result = h.workspace.run_command(json!(["ffprobe", "-v", "error", "-protocol_whitelist", "file",
                    "-format_whitelist", "mov,wav,mp3,aac,flac,aiff,caf", "-show_entries", "stream=codec_name,codec_type,duration",
                    "-of", "json", "-i", format!("./{path}")]), Some(h.cancel.as_value()), timeout.clone(), None).await?;
                if result["exit_code"] == 127 {
                    result["reason"] = json!("missing_ffprobe");
                }
                if result["ok"] == true {
                    let info: Value = serde_json::from_str(result["stdout"].as_str().unwrap_or("")).unwrap_or(Value::Null);
                    if !info["streams"].as_array().is_some_and(|streams| streams.iter().any(|s| s["codec_type"] == kind.name())) {
                        result["ok"] = json!(false);
                        result["reason"] = json!(format!("missing_{}_stream", kind.name()));
                    }
                }
                return Ok(with_limit_had(result, &timeout));
            }
            Some(CheckProfile::CheckStaticFile) => return crate::static_delivery::check_text(h.workspace, check["path"].as_str().unwrap_or("")),
            Some(CheckProfile::Recipe) => {
                // No wall-clock limit of its own (founder decision 2026-11-29): the job's remaining time;
                // the sandbox stops a run only when it printed nothing and used no CPU for a while.
                let timeout = py::float(remaining);
                let result = h.workspace.run_recipe(py::idx(check, "path")?.clone(), h.cancel.as_value(), timeout.clone()).await?;
                return Ok(with_limit_had(result, &timeout));
            }
            None | Some(CheckProfile::NodeCheck | CheckProfile::NodeTest | CheckProfile::PythonCheck | CheckProfile::PythonTest | CheckProfile::RustBuild |
                CheckProfile::RustTest | CheckProfile::CargoBuild | CheckProfile::CargoTest | CheckProfile::ShellCheck | CheckProfile::ShellTest |
                CheckProfile::LaunchGui | CheckProfile::LaunchCli | CheckProfile::Diagnose) => {
                let timeout = py::float(remaining);
                let result = h.workspace.run(py::idx(check, "profile")?.clone(), py::idx(check, "path")?.clone(), h.cancel.as_value(), timeout.clone()).await?;
                // At the open level a check runs without the sandbox, as the open commands do: the
                // delivery says so (audit 2026-11-29).
                if get(&result, "backend").as_str() == Some("open") {
                    self.delivery_note(earendel_i18n::tr(crate::developer_checker::OPEN_TERMINAL_NOTE).to_string());
                }
                return Ok(with_limit_had(result, &timeout));
            }
            Some(CheckProfile::SqliteMigrate) => {}
        }
        let binding = self.with_state(|st| st.migration_binding.clone());
        if binding.is_null() {
            return Err(JobError::value("copied_data_selection_required"));
        }
        self.validate_migration_binding(h)?;
        self.close_migration(h)?;
        let sql = self.migration_sql_sha(h)?;
        let stage = h
            .workspace
            .stage_migration(
                binding["data_id"].clone(),
                binding["current"]["user_version"].clone(),
                s("migration.sql"),
                h.cancel.as_value(),
                py_min(json!(30), py::float(remaining)),
            )
            .await?;
        if !py::truthy(get(&stage, "ok")) {
            let mut stage = stage;
            if let Some(m) = stage.as_object_mut() {
                m.shift_remove("\u{0}stage");
            }
            return Ok(stage);
        }
        self.with_state(|st| {
            st.migration_stage = stage.clone();
            st.migration_sql = sql;
        });
        // Only inert metadata goes to the model, history and receipt. The
        // stage capability and private filesystem paths remain host-only.
        let mut out = py::plain_dict(py::idx(&stage, "execution")?).cloned().unwrap_or_default();
        out.insert("migration_proof".into(), py::idx(&stage, "proof")?.clone());
        out.insert("promoted".into(), json!(false));
        Ok(Value::Object(out))
    }

    pub fn verification_binding(&self, h: &Host<'_>) -> JR<Option<String>> {
        // Migration staging has its own mutable data lifecycle. Do not suppress
        // its checks using source-only observations; readonly requests also keep
        // their established verification flow.
        let (readonly, binding) = self.with_state(|st| (st.source_readonly, st.migration_binding.clone()));
        if readonly || !binding.is_null() {
            return Ok(None);
        }
        let source = self.source_snapshot(h)?;
        self.support_check()?;
        let mut hashes = Map::new();
        for (path, text_value) in &source {
            hashes.insert(path.clone(), s(&py::sha_text(text_value)?));
        }
        let contract = &self.inputs;
        let (model, support) = self.with_state(|st| (st.model.clone(), st.support.clone()));
        let value = dict(vec![
            ("source", Value::Object(hashes)),
            ("request", contract.required(Field::Request)?.clone()),
            ("runtime", contract.required(Field::Runtime)?.clone()),
            ("role", contract.required(Field::Role)?.clone()),
            ("model", model),
            ("host_support", support),
            ("prerequisites", h.workspace.prerequisites()?),
        ]);
        Ok(Some(py::sha256_hex(py::canonical(&value)?.as_bytes())))
    }

    pub fn canonical_check(&self, h: &Host<'_>, check: &Value) -> JR<String> {
        self.resolver_identity(h, py::idx(check, "profile")?, py::idx(check, "path")?)
    }

    /// The plan actor's messages (`DeveloperJob.context`).
    pub fn context(&self, h: &Host<'_>) -> JR<Value> {
        if let Some(f) = h.overrides.get("context") {
            return f.call_sync(vec![], Map::new());
        }
        crate::plan_context::context(self, h)
    }
}

/// The check profile of an imported project's recipe step (`path` is the step: build or test).
pub const RECIPE_PROFILE: &str = CheckProfile::Recipe.as_str();

/// A Rust request that asks for one file: it names a root `main.rs` (not `src/main.rs`: «Un solo file
/// main.rs, senza crate esterni», «main.rs, no external crates», as every Rust task of the bench with a
/// verifier does, and those verifiers compile main.rs with rustc), or asks for the program in a single
/// file. A single file the program writes («merges the logs into a single file») is not one.
pub fn rust_single_file(request: &str) -> bool {
    pyre!(r"(?i)(?:^|[^/\w.])main\.rs\b|\bin\s+(?:a|one)\s+single\s+(?:source\s+)?file\b|\bsingle[\s-]file\s+(?:rust\s+)?(?:program|tool|cli|app)\b").is_search(request)
        || earendel_core::developer_intent::single_source_request(request)
}

/// `re.fullmatch(r'edits\[\d+\]\.path', field)`.
pub fn edit_path_field(field: &str) -> bool {
    pyre!(r"edits\[\d+\]\.path").is_fullmatch(field)
}

/// The engine refused the request itself: a 4xx other than timeout or rate limit, or a 500 whose
/// words say it could not read the request (llama-server: «Failed to parse tool call arguments as
/// JSON», S1's quick bench 2026-12-04). Sending the same request again gets the same refusal.
pub(crate) fn refused_for_the_request(error: &JobError) -> bool {
    if !(error.is("ValueError") && error.message() == "local_model_failed") {
        return false;
    }
    let metrics = error.metrics();
    let words = get(&metrics, "upstream_error").as_str().unwrap_or_default().to_lowercase();
    match get(&metrics, "upstream_status").as_i64() {
        Some(408 | 429) | None => false,
        Some(status) if (400..500).contains(&status) => true,
        Some(500) => words.contains("parse") || words.contains("invalid"),
        _ => false,
    }
}

/// The engine refused with 503: the model is loading or waits for memory, and loads by itself.
pub(crate) fn waits_for_model(error: &JobError) -> bool {
    error.is("ValueError") && error.message() == "local_model_failed" && get(&error.metrics(), "upstream_status") == &json!(503)
}

#[cfg(test)]
mod phase_tests {
    fn sources(dir: &std::path::Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                // This module names the marker itself.
                out.push(text.split(concat!("mod ", "phase_tests")).next().unwrap_or("").to_string());
            }
        }
    }

    /// A job's phase reaches Arc's activity as given, so it is named through `tr` where it is
    /// announced: 6d saw «Progetto: eseguo build e test.» in an English app, the one phase passed as a
    /// bare literal. `earendel-i18n`'s own tests then require its English.
    #[test]
    fn every_phase_a_job_names_goes_through_tr() {
        let mut texts = Vec::new();
        sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut texts);
        let marker = concat!("phase(h, ", "\"");
        let literal: Vec<String> = texts
            .iter()
            .flat_map(|t| t.match_indices(marker).map(move |(at, _)| t[at + marker.len()..].split('"').next().unwrap_or("").to_string()))
            .collect();
        assert!(literal.is_empty(), "phases without tr: {literal:?}");
        assert!(texts.iter().any(|t| t.contains(concat!("phase(h, earendel_i18n::", "tr("))), "the scan reads the job's sources");
    }
}
