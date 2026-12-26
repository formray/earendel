//! Port of `ToolLoopJob` (scripts/developer_tools.py): DeveloperJob with a tool-call actor;
//! completion rules are inherited unchanged.
//!
//! The actor works through Ollama /api/chat tool calls; every call goes through the guarded
//! writer and the sandboxed check profiles; finish requests the mandatory checks, the static
//! review, packaging and export. The conversation keeps a stable prefix (system prompt and
//! opening never change) and grows by whole exchanges; past a high-water mark one compaction folds the older ones.

use earendel_sandbox::check_profile::CheckProfile;
use earendel_core::developer_contract::{Field, Runtime};
use earendel_i18n::{tr, trf};
use crate::developer_job::{RequiredField, py_min, Generator, Host, Job};
use crate::developer_jobs::{self as dj, Apply};
use crate::pyshared::Fut;
use crate::developer_tools::{self as dt, ToolsConfig};
use crate::refusals::Reason;
use crate::harness_rules::Family;
use crate::write_diagnostics as wd;
use crate::jobs_host::{monotonic, JobError, Scope, JR};
use crate::jobs_py::{self as py, get, s};
use earendel_core::developer_context::pyobj;
use earendel_core::ollama_stream as stream;
use pycompat::text;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

mod app_use;
mod check_feedback;
mod commands;
mod conversation;
mod dispatch;
mod discovery;
mod edits;
mod environment;
mod finish;
mod guarded_calls;
mod inputs;
mod memory;
mod observation;
mod orchestration;
pub use orchestration::can_reassign_builder;
mod person;
mod progress;
mod project_files;
mod readers;
mod render;
mod rework;
mod services;
mod tool_arguments;
mod tool_policy;

pub use render::*;
pub use tool_policy::*;

/// A command started with `run_command background` (docs/design/tool-parity.md G4).
#[derive(Clone)]
pub struct BackgroundRun {
    pub id: u64,
    pub command: String,
    pub handle: std::sync::Arc<dyn crate::jobs_host::Background>,
    /// Output bytes already shown to the model.
    pub read: usize,
    /// The last lines of an ended command were shown as `tail` (once per run).
    pub tail_shown: bool,
    /// An ended run kept only so its whole output can be read ([`Job::keep_output`]).
    pub kept: bool,
    /// The terminal result has already been processed.
    pub noted: bool,
    /// A foreground command moved to the background after the wait: the turn it ran at and whether it
    /// read stdin. Its end leaves its run as any command's (a `command` history row); None for a run
    /// started in the background, a server moved once it listened, or an output kept to be read.
    pub moved: Option<(i64, bool)>,
}

impl std::fmt::Debug for BackgroundRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackgroundRun").field("id", &self.id).field("command", &self.command).field("read", &self.read).finish()
    }
}

/// A tool call running now: its name, what it works on ([`in_flight_subject`]), when it began, and
/// whether it waits for the person's yes (an approval) rather than working.
#[derive(Debug, Clone)]
pub struct InFlight {
    pub id: u64,
    pub name: String,
    pub subject: String,
    pub started: f64,
    pub waiting: bool,
}

/// What a tool call works on, as the person reads it in the status: the package, the command's first
/// line, the check, the file. Short; empty when the tool names nothing.
pub fn in_flight_subject(name: &str, arguments: &Value) -> String {
    let arg = |k: &str| get(arguments, k).as_str().map(str::trim).unwrap_or("").to_string();
    let subject = match name {
        "install_package" => arg("name"),
        "run_command" | "try_input_variants" => arg("command").lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or("").to_string(),
        "run_check" => format!("{} {}", arg("profile"), arg("path")).trim().to_string(),
        "delegate" => arg("task"),
        "use_app" => ["command", "target", "action"].iter().map(|k| arg(k)).find(|v| !v.is_empty()).unwrap_or_default(),
        _ => ["path", "url", "query", "name"].iter().map(|k| arg(k)).find(|v| !v.is_empty()).unwrap_or_default(),
    };
    let subject = subject.split_whitespace().collect::<Vec<_>>().join(" ");
    if subject.chars().count() > 60 {
        format!("{}…", subject.chars().take(59).collect::<String>())
    } else {
        subject
    }
}

/// Takes its call off [`ToolState::in_flight`] when the call ends, however it ends (an error, a
/// cancellation that drops the future).
struct InFlightGuard<'a> {
    job: &'a Job,
    id: u64,
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        self.job.tl(|t| t.in_flight.retain(|c| c.id != self.id));
    }
}

#[derive(Debug, Clone, Default)]
pub struct ToolState {
    /// Only explicit public updates, separate from project progress and reasoning.
    updates: person::Updates,
    /// Questions asked with ask_person in this job.
    pub questions_asked: usize,
    /// What the person wrote in the job's chat while it runs, not yet given to the model.
    pub corrections: Vec<String>,
    /// Delivered corrections, in arrival order, with the exchange that contains each one.
    pub delivered_corrections: Vec<(usize, String)>,
    /// connector_write calls this job made (never reset: `connector_calls` keeps only the last 50).
    pub connector_writes: usize,
    /// Background commands not yet reported as ended, and the last id given.
    pub background: Vec<BackgroundRun>,
    pub background_ids: u64,
    pub max_turns: i64,
    pub cfg: ToolsConfig,
    /// The opening (system prompt and first user message); `messages` is this plus every
    /// exchange's full messages.
    pub opening: Vec<Value>,
    /// One entry per actor turn: its messages, never shortened.
    pub exchanges: Vec<Vec<Value>>,
    /// The leading exchanges folded into [`compact_note`](Self::compact_note) by the last compaction.
    pub compacted: usize,
    /// The host's compact state that stands for the folded exchanges, fixed at that compaction so the
    /// prefix after it stays cached until the next one.
    pub compact_note: Option<String>,
    /// Compactions so far in this job.
    pub compactions: usize,
    /// The last turn's prompt and output tokens as the engine counted them: past the high-water mark
    /// ([`dt::COMPACT_AT`] of the context) the next view compacts.
    pub last_context_tokens: i64,
    pub finish_attempts: i64,
    pub tool_counts: Map<String, Value>,
    pub plan: Value,
    /// The exchange that holds the latest plan: once it is dropped, the drop note carries the plan.
    pub plan_exchange: usize,
    /// Plans accepted so far: the live view shows a plan only over an older revision.
    pub plan_revision: u64,
    /// Tool calls since the plan was last sent ([`plan_reminder`]).
    pub calls_since_plan: u32,
    pub act_now: bool,
    /// False, or the helper's file name.
    pub data_helper: Value,
    /// Finishes refused because the program parses numbers by hand next to an unused data helper.
    pub helper_blocks: i64,
    /// Finishes refused because a source carries Chinese, Japanese or Korean text.
    pub script_blocks: i64,
    /// Finishes refused because a program reads words as ASCII letters only ([`ascii_word_files`]).
    pub ascii_word_blocks: i64,
    pub observed_state: Option<String>,
    pub failing_checks: i64,
    /// (tool, arguments) -> (source state, turn, short result).
    pub calls_seen: HashMap<(String, String), (String, i64, String)>,
    /// (tool, arguments) of runs stopped at their time limit and already let through once more.
    pub timed_out_retried: BTreeSet<(String, String)>,
    /// Commands and installs that succeeded so far: they change what a later call meets (a library
    /// installed, a folder made under build/) without changing a project file.
    pub outside_changes: u64,
    /// source state -> first turn it existed.
    pub states_seen: HashMap<String, i64>,
    /// (tool, arguments) -> what the last run of that call showed, returned with a `repeated_call`.
    pub earlier_results: HashMap<(String, String), Value>,
    /// (tool, arguments) -> the [`failure_signature`] of its last failed run and the first turn
    /// that failed that way.
    pub failures_seen: HashMap<(String, String), (String, i64)>,
    pub brief: Value,
    /// The acceptance contract (developer_checker), Null when absent or invalid.
    pub acceptance_contract: Value,
    /// The checker's last verdict (with the source state it ran on), Null before it ran.
    pub checker_verdict: Value,
    /// The end-of-job rule (lavori-veloci 2026-11-24): when the first finish came (monotonic), how
    /// many reworks were asked, and every refusal already given (stage and detail).
    pub first_finish_at: Option<f64>,
    pub reworks: i64,
    pub refused: BTreeSet<String>,
    /// A failure the rule delivered without rework (stage: detail): what goes out is not verified.
    pub declined_failure: Option<String>,
    /// The job reached a limit («turn_limit», «time_limit», «no_progress») and its final pass runs:
    /// nothing is sent back for rework, what is there is delivered with its facts.
    pub limit_reached: Option<String>,
    /// The last reply the model wrote without a tool call (cut to the summary's size): the summary of
    /// a delivery made at the no-tool-call limit.
    pub last_prose: Option<String>,
    /// A write was refused because the request read as run-only; a second one lifts it
    /// (`run_only_lifted`: the job works and delivers as a project from then on).
    pub run_only_refused: bool,
    pub run_only_lifted: bool,
    /// The share of the view's budget the next views may use (1 = all): a turn cut because the
    /// engine's context was full lowers it, so earlier steps give way (audit 2026-11-29).
    pub squeeze: f64,
    /// Arc's own turn is being generated (the engine may name a tool call before it ends).
    pub own_turn: Option<i64>,
    /// A write_file refused when the engine named it, before its content ([`Job::refuse_rewrite_early`]):
    /// its path and the refusal the model reads.
    pub early_refusal: Option<(String, Value)>,
    /// `finish` calls refused because no source had content ([`SOURCE_REFUSALS`] end the job).
    pub source_refusals: usize,
    /// Turns in a row that changed nothing (every call refused or repeated, files unchanged).
    pub idle_turns: usize,
    /// Turns in a row that changed no file while the program was written and its checks passed
    /// ([`QUIET_TURNS_AFTER_PASS`]).
    pub quiet_turns: usize,
    /// The model was told once that the checks passed and it can call finish.
    pub quiet_told: bool,
    /// A rework is open (a finish was sent back, the next finish closes it): it is answered with
    /// edits; the files whose whole rewrite was already refused once.
    pub rework_open: bool,
    pub edit_refused: BTreeSet<String>,
    /// Whole rewrites refused per file in this job (rewrite_during_rework).
    pub edit_refusals: HashMap<String, usize>,
    /// apply_edit calls whose `old` did not occur in the file, per file in this job.
    pub edit_misses: HashMap<String, usize>,
    /// Finish calls sent back because the person had written during that turn.
    pub finish_deferred: usize,
    /// The project's files when this job started: on an iteration («non funziona, cambia X») they are
    /// changed with apply_edit, not rewritten (founder decision 2026-11-25: the person iterates in the chat).
    pub start_files: BTreeSet<String>,
    /// Stable first-turn preferences. These are never authority to run a tool.
    pub tool_focus: BTreeSet<&'static str>,
    /// Each listed file's sha256 when this job started: a request that keeps every source unchanged
    /// names what a command changed (review 2026-11-29).
    pub start_hashes: BTreeMap<String, String>,
    /// The same for the project's files that are no sources (a picture, a database a command wrote):
    /// the real workspace lists them apart ([`Workspace::list_other_files`]).
    pub start_other_hashes: BTreeMap<String, String>,
    /// Files Arc itself wrote in this job: a later whole rewrite of a long one is refused once
    /// (coordinator, 2026-11-25: a 12,066-token main.rs rewritten whole in the next turn, 5.5 min).
    pub written_files: BTreeSet<String>,
    /// Second implementations refused once (a new program source beside the delivered page).
    pub second_refused: BTreeSet<String>,
    /// A change told once that a delivered file of the kind asked for is byte-identical to before (item 25).
    pub unchanged_told: bool,
    /// The model has already received its automatic browser observations at finish.
    pub page_facts_told: bool,
    /// The vision model could not answer once in this job (in «one» it cannot load beside the worker):
    /// later view_image calls are refused at once instead of waiting again (collaudo-app, build 20: 50 s).
    pub vision_down: bool,
    /// The model and the level its last turn thought at, as the engine applied them
    /// (`earendel_reasoning`): the delivery's facts and the bench rows name them.
    pub reasoning: Option<Value>,
    /// What the model ran itself (run_command, run_check, check_web), the last run per file or
    /// command: the facts the delivery lists (founder decision 2026-11-25: no verdict, only facts).
    pub ran: Vec<Value>,
    /// The project's own earlier tests run at finish: (passed, output head).
    pub existing_tests_outcome: Option<(bool, String)>,
    /// What a finish gate that only guesses (a form, an intention) found: written in the delivery for
    /// the person, never a refusal (coordinator's rule, 2026-11-25).
    pub delivery_notes: Vec<String>,
    /// The delivery note made of finish's `not_run`, replaced by a later finish.
    pub not_run_note: Option<String>,
    /// The window apps use_app launched in this job, with what it clicked, read and saw
    /// ([`crate::app_use`]); None until its first call.
    pub apps: Option<crate::app_use::Shared>,
    /// The picture of the page the last check_web opened (build/web-check), for the card; None when
    /// that check made none.
    pub web_shot: Option<String>,
    /// Distinct `report_environment` notes listed in the delivery ([`crate::env_report::LISTED_PER_JOB`]).
    pub environment_reports: usize,
    /// The delivery note made of finish's `how_to_use`, replaced by a later finish.
    pub how_to_use_note: Option<String>,
    /// The tool calls running now, oldest first ([`Job::tool_in_flight`]): the status the person sees
    /// says what runs and for how long while a slow tool works.
    pub in_flight: Vec<InFlight>,
    pub in_flight_ids: u64,
    /// The call the engine named while the model still writes its arguments (`earendel_call`), until
    /// the turn's generation ends: shown in flight when nothing runs ([`Job::tool_in_flight`]).
    pub named_call: Option<InFlight>,
    /// What the actor is composing, even when arguments arrive before a file name.
    /// Only a fixed phase label and its start time are eligible for progress events.
    pub preparing: Option<(&'static str, f64)>,
    /// The model's window before the engine was asked (the measured table): the served window
    /// never raises it ([`Job::learn_served_context`]).
    pub measured_num_ctx: Option<i64>,
    /// The window was read again once the job's first request had loaded the model.
    pub window_confirmed: bool,
    /// The person's attached files (add_inputs): dicts with name, path, bytes, and data/text or
    /// skipped.
    pub inputs: Vec<Value>,
    /// Attached documents already read as text, by sha256: a long PDF is parsed once per job.
    pub documents: HashMap<String, earendel_documents::Document>,
    pub input_run: Option<Value>,
    pub preferences_path: Value,
    pub preferences: Value,
    pub memory_text: Value,
    pub memory_note: Value,
    pub finish_summary: Value,
    pub input_output: Value,
    pub change_refusals: i64,
    pub previous_output: Value,
    pub change_shown: Value,
    pub program_run: Option<Value>,
    pub speeds: Vec<f64>,
    /// The source state of the last observation and what that run left in its working
    /// directory, when it left something (Rust host only).
    pub working_directory_writes: Option<(String, Value)>,
    /// Pages read with read_web_page (final URLs, in order): the sources added to the summary.
    pub web_sources: Vec<String>,
    /// connector_read calls (`{"service", "action", "state"}`), for the status stack. Once one has
    /// returned, the job has no web tools: a page or an issue it read cannot make it send the
    /// person's data out through a search or a page address.
    pub connector_calls: Vec<Value>,
    /// Finishes refused for working_directory_writes.
    pub working_directory_blocks: i64,
    /// `_review_unavailable`: the source state on which the review model broke down.
    pub review_unavailable: Option<String>,
    /// `_previous_sources`: the source files before the last change, for on=previous.
    pub previous_sources: Option<Map<String, Value>>,
    /// `_app_state`: source state build/app was last built from.
    pub app_state: Option<String>,
    /// `_phase_seconds`: where the job's time went, reported with its result.
    pub phase_seconds: std::collections::BTreeMap<String, f64>,
    /// `_stretched`: the deadline was stretched once.
    pub stretched: bool,
    /// The job's first limit in seconds, kept when the deadline first moves (stretch or extension).
    pub base_limit: Option<f64>,
    /// The chat the job works for: a command waiting for the person's yes names it.
    pub chat_id: String,
    /// The chat reply this job owns. Helper models do not identify themselves as its author.
    pub assistant_message_id: String,
    /// An opted-out turn stays private even if a later turn enables memory before this job runs.
    pub personal_memory_off: bool,
    /// Diagnostics after a write (Rust host only): checks over budget in a row, per language.
    pub diagnose_over_budget: HashMap<String, i64>,
    /// Original Python sources inspected for repair evidence, at most once per file.
    pub inspected_sources: BTreeSet<String>,
    /// `_delegations`: delegate calls this job made (developer_subagent).
    pub delegations: i64,
    /// Builder parts that may run at the same time (developer_builder.rs); the host sets it from
    /// the engine's free slots and memory. 0 or 1: one at a time.
    pub parallel: usize,
    /// The engine gave the model fewer slots than the Mac's size allows because its memory is taken
    /// (`memory_limited` in `GET /earendel/slots`): helpers wait in turn.
    pub memory_limited: bool,
    /// The build calls the host starts itself in the first turn (developer_builder::host_build_calls).
    pub host_parts: Vec<Value>,
    /// Nonempty only during the automatic serial batch, through its combined checks.
    pub(crate) combined_checks: Vec<Value>,
    /// Files of the shown run whose deletion was refused once (delete_file).
    pub kept_examples: std::collections::BTreeSet<String>,
    /// The project's own tests that passed before the job, and how long they took (seconds).
    pub existing_tests: Option<(Vec<String>, f64)>,
    /// The existing tests were looked for once.
    pub existing_measured: bool,
    /// The project's source state when the job started (source_state).
    pub start_state: Option<String>,
}

/// Runs the project's test files (paths from the project's root), each discovered in its own
/// folder. The command runs below the root (the sandbox refuses an absolute path as an argument), so
/// the root is the nearest folder upward that holds the first file.
const EXISTING_TESTS_CODE: &str = "import os,sys,unittest\nroot=os.getcwd()\nwhile not os.path.isfile(os.path.join(root,sys.argv[1])) and os.path.dirname(root)!=root:\n    root=os.path.dirname(root)\nsys.path.insert(0,root)\nos.chdir(root)\nsuite=unittest.TestSuite()\nfor f in sys.argv[1:]:\n    d=os.path.join(root,os.path.dirname(f))\n    suite.addTests(unittest.defaultTestLoader.discover(d,pattern=os.path.basename(f),top_level_dir=d))\nn=suite.countTestCases()\nr=unittest.TextTestRunner(verbosity=1).run(suite)\nsys.exit(0 if n and r.wasSuccessful() else 1)";

/// A Python test file the project already has (`test_x.py`, `x_test.py`), outside build/ and the
/// host's folders.
pub fn is_existing_test(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let hidden = path.split('/').any(|p| p.starts_with('.') || p == "build" || p == "__pycache__");
    !hidden && name.ends_with(".py") && (name.starts_with("test_") || name.ends_with("_test.py"))
}

/// Whether a request asks for tests as part of the delivery (audit 2026-11-29): a named test framework,
/// tests as a thing to write («with unit tests», «add tests for», «con i test», «test unitari»). The
/// word «test» as part of the domain («a script that tests whether…», «test data», «testo») is not.
pub fn asks_for_tests(request: &str) -> bool {
    let named = pycompat::pyre!(r"(?i)\b(pytest|unittest|jest|vitest|mocha|node:test|node --test)\b");
    // Possessives and «relativi» too (rc.14 walk: «…con i suoi test» was told «do not write unit tests»).
    let english = pycompat::pyre!(r"(?i)\b(with|plus|add|write|include|including)\s+(its\s+|their\s+|the\s+|some\s+|a\s+few\s+)?(own\s+)?(unit\s+|automated\s+|integration\s+)?tests\b|\band\s+(its|their|some)\s+(own\s+)?tests\b|\band\s+(write\s+)?tests\s+for\b|\bunit[- ]tests?\b|\btest suite\b");
    let italian = pycompat::pyre!(r"(?i)\bcon\s+(i\s+|dei\s+|gli\s+)?(suoi\s+|propri\s+|relativi\s+)?test\b(?!\s+data)|\be\s+i\s+(suoi|propri|relativi)\s+test\b|\btest\s+(unitari|automatici|di unità)\b|\b(scrivi|scrivere|aggiungi|aggiungere|includi|includere)\s+(anche\s+)?(i\s+|dei\s+)?(suoi\s+|propri\s+|relativi\s+)?test\b");
    named.is_search(request) || english.is_search(request) || italian.is_search(request)
}

/// The time the existing tests get at finish: three times what they took at the start, plus 10 s,
/// between 20 s and 5 minutes.
pub fn existing_tests_limit(seconds: f64) -> f64 {
    (3.0 * seconds + 10.0).clamp(20.0, 300.0)
}

/// The Agenti panel's line when build parts wait in turn because the Mac's memory is taken.
pub const QUEUED_FOR_MEMORY: &str = "sotto-agenti in coda: memoria del Mac occupata";

/// [`QUEUED_FOR_MEMORY`] when `parts` build parts run `cap` at a time for lack of memory.
pub fn queued_note(parts: usize, cap: usize, memory_limited: bool) -> Option<&'static str> {
    (memory_limited && parts > cap.max(1)).then(|| earendel_i18n::tr(QUEUED_FOR_MEMORY))
}

/// `json.dumps(arguments, sort_keys=True, ensure_ascii=False)`.
fn arguments_key(arguments: &Value) -> JR<String> {
    py::dumps(arguments, &pycompat::json::Dumps::new().ascii(false).sorted(true))
}

/// A page can be the output of a job that must also run checks. Keep the normal
/// actor for an independent project check or tests to write, even on an empty
/// workspace. Quoted examples and supplied HTML are data, not instructions.
fn asks_for_html_checks(request: &str) -> bool {
    use earendel_core::developer_intent::{normalize_developer_intent, run_only_requested};
    if pycompat::pyre!(r"(?i)<!doctype\s+html\b|<html\b").is_search(request) {
        return false;
    }
    let intent = normalize_developer_intent(&s(request));
    // A check can name the interaction itself, with no mention of a project
    // or test suite. A build-and-check request is never a run-only request.
    let check_action = pycompat::pyre!(concat!(
        r"(?i)(?:^|[.!?;,:]\s*|\b(?:and|then|also|e|poi|anche)\s+)",
        r"(?:(?:please|could you|can you|per favore|puoi)\s+)?",
        r"(?:test(?!\s+(?:data|case|cases|suite)\b)|check(?!\s+box\b)|verify|validate|",
        r"try out|controlla|verifica|prova|testa|collauda|",
        // Requests can describe an action rather than use the word “test”.
        // Keep nouns such as “click counter” and “exercise data” on the direct path.
        r"(?:open|preview|launch|load|apri(?:la|lo)?|visualizza|carica)\b[^.!?;\n]{0,80}\b(?:browser|webkit|anteprima)|",
        r"(?:exercise|interact with|use|try|usa|aziona|interagisci con)\s+(?:(?:all|the|both|its|i|le|tutti|entrambi)\s+){0,3}",
        r"(?:controls?|buttons?|sliders?|inputs?|form|shortcuts?|controlli|pulsanti|cursori|comandi|scorciatoie)|",
        r"click(?!\s+(?:counter|count|handler|event|sound)\b)|tap|press|drag|clicca|premi|trascina)\b"
    ));
    asks_for_tests(&intent) || check_action.is_search(&intent) || pycompat::pyre!(r"[.!?;]\s+").split_str(&intent, 0).iter().any(|clause| {
        pycompat::pyre!(r"(?i)\b(?:project|progetto|tests?)\b").is_search(clause) && run_only_requested(clause)
    })
}

/// Recover only a new standalone page. Existing project files and attachments require
/// the actor's normal tools and conversation to preserve the user's source material.
fn missing_html_delivery(job: &Job, h: &Host<'_>) -> Option<String> {
    let request = job.inputs.field(Field::Request);
    let request = request.as_str()?;
    if !job.fresh_single_html(h) || asks_for_html_checks(request) {
        return None;
    }
    crate::static_delivery::entry("html", &[], request, job.inputs.named_output())
}

/// A stopped text response can become one guarded write. Partial streams, tool calls,
/// prose and truncated responses never become workspace files. HTML permits omitted
/// end tags. For a literal document at the end of the request, its supplied bytes
/// give us an independent boundary even when there is no closing html tag.
fn completed_html<'a>(reply: &'a Value, request: &str) -> Option<&'a str> {
    if reply["done_reason"] != "stop" {
        return None;
    }
    let calls = &reply["tool_calls"];
    if !calls.is_null() && !calls.as_array()?.is_empty() {
        return None;
    }
    let mut page = reply["content"].as_str()?.trim();
    if page.starts_with("```") {
        let (fence, body) = page.split_once('\n')?;
        if !(fence.trim_end().eq_ignore_ascii_case("```html") || fence.trim_end() == "```") {
            return None;
        }
        page = body.trim_end().strip_suffix("```")?.trim();
    }
    let tag = page.split_once('>')?.0;
    let document = tag.eq_ignore_ascii_case("<!doctype html") ||
        tag.split_ascii_whitespace().next()?.eq_ignore_ascii_case("<html");
    let closed = page.get(page.len().saturating_sub(7)..).is_some_and(|tail| tail.eq_ignore_ascii_case("</html>"));
    (document && (closed || request.trim_end().ends_with(page))).then_some(page)
}

/// The actor's generator: `self.chat(model, messages, TOOLS, timeout=..., think=..., ...)`.
struct ActorGenerator<'a> {
    job: &'a Job,
    h: &'a Host<'a>,
    turn: i64,
    thinks: Value,
    direct_content: bool,
}

impl ActorGenerator<'_> {
    fn tools(&self) -> Value {
        if self.direct_content {
            return json!([]);
        }
        offered_tools(self.job, self.h)
    }
}

/// The tools the actor is offered on a turn that may call tools: the table for the job's terminal,
/// then what this job and this host add (delegate, the web, check_web, connectors, ask_person).
pub(crate) fn offered_tools(job: &Job, h: &Host<'_>) -> Value {
    catalog_tools(job, h, false)
}

/// Only the projection changes: both forms use this job's host, permissions and native schemas.
fn catalog_tools(job: &Job, h: &Host<'_>, include_deferred: bool) -> Value {
    let attrs = job.a();
    let mut tools = match (attrs.shell, h.workspace.terminal() == "open") {
        (true, true) => dt::open_tools().clone(),
        (true, false) if include_deferred => dt::fenced_catalog().clone(),
        (true, false) => dt::tools().clone(),
        (false, _) => dt::no_shell_tools().clone(),
    };
    if job.can_probe_window(h) {
        dt::restore_window_observation(&mut tools, h.workspace.terminal() == "open");
    }
    if !attrs.vision {
        if let Value::Array(list) = &mut tools {
            list.retain(|t| t["function"]["name"] != dt::VIEW_IMAGE);
        }
    }
    if attrs.delegate {
        if let Value::Array(list) = &mut tools {
            list.push(crate::developer_subagent::tool().clone());
        }
    }
    if attrs.env_report {
        if let Value::Array(list) = &mut tools {
            list.push(crate::env_report::tool().clone());
        }
    }
    if job.offers_use_app(h) {
        if let Value::Array(list) = &mut tools {
            let session = job.with_state(|st| st.tl.apps.clone());
            let schema = match session {
                Some(shared) => shared.lock().unwrap_or_else(|e| e.into_inner()).offered_tool(),
                None => crate::app_use::tool().clone(),
            };
            list.push(schema);
        }
    }
    let connector_read = !job.with_state(|st| st.tl.connector_calls.is_empty());
    if h.web.is_some() && !connector_read {
        if let (Value::Array(list), Value::Array(web)) = (&mut tools, dt::web_tools()) {
            list.extend(web.iter().cloned());
        }
    }
    if job.web_job(h) || (include_deferred && h.workspace.has("check_web")) {
        if let Some(list) = tools.as_array_mut() {
            let mut tool = dt::web_tool();
            if h.workspace.terminal() == "open" {
                tool["function"]["parameters"]["properties"]["path"]["description"] = json!("Project-relative HTML path (optional for the only HTML page or index.html), or http://127.0.0.1:PORT/... for the page your background command serves on the port it listens on.");
            }
            list.push(tool);
        }
    }
    // A family of the host's steering that is off takes its sentence out of the descriptions too.
    if let Some(list) = tools.as_array_mut() {
        for tool in list.iter_mut() {
            let name = tool["function"]["name"].as_str().unwrap_or("").to_string();
            let changed = tool["function"]["description"].as_str().and_then(|d| attrs.rules.tool_description(&name, d));
            if let Some(description) = changed {
                tool["function"]["description"] = json!(description);
            }
        }
    }
    crate::connector_tool::extend(&mut tools, h.connectors);
    if job.user_message.is_some() {
        if let Some(list) = tools.as_array_mut() {
            list.push(person::update_tool());
        }
    }
    if crate::person_questions::installed().is_some() {
        if let Some(list) = tools.as_array_mut() {
            list.push(crate::person_questions::tool().clone());
        }
    }
    // Without a shell, run_check is the only build and test tool: the small set does not apply.
    if let Some(list) = tools.as_array_mut().filter(|_| !include_deferred) {
        let focus = job.with_state(|st| st.tl.tool_focus.clone());
        let priority = |t: &Value| focus.contains(t["function"]["name"].as_str().unwrap_or(""));
        if attrs.small_toolset && attrs.shell {
            list.retain(|t| priority(t) || !dt::SMALL_TOOLSET_DEFERRED.iter().any(|n| t["function"]["name"] == *n));
        }
        if !focus.is_empty() {
            list.sort_by_key(|t| !priority(t));
        }
    }
    tools
}

impl Generator for ActorGenerator<'_> {
    fn generate<'a>(&'a self, model: Value, messages: Value, timeout: Value, scope: Scope) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let (cfg, act_now) = self.job.with_state(|st| (st.tl.cfg.clone(), st.tl.act_now));
            // ACTOR_THINK and not self._act_now and thinks
            let think = if !cfg.actor_think || act_now || self.direct_content { json!(false) } else { self.thinks.clone() };
            // In Automatic the first action, like later work, uses the family's job default.
            // Inkling On leaves effort to the template (high); only the person's choice requests max.
            let chosen = cfg.think_level.as_deref().filter(|_| cfg.actor_think && !act_now && !self.direct_content)
                .and_then(crate::developer_tools::chosen_thinking);
            let mut kwargs = Map::new();
            kwargs.insert("timeout".into(), timeout);
            if self.direct_content {
                kwargs.insert("thinking_budget_tokens".into(), json!(0));
            } else if let Some(tokens) = cfg.actor_think_tokens.filter(|_| cfg.think_level.as_deref().and_then(crate::developer_tools::chosen_thinking).is_none()) {
                // This benchmark switch never overrides a chosen effort. The local engine
                // resolves its own High fallback after reading the model family and settings.
                kwargs.insert("thinking_budget_tokens".into(), json!(tokens));
            }
            let think = chosen.unwrap_or(think);
            let think_bytes = cfg.actor_think_budget_bytes;
            kwargs.insert("think".into(), think);
            // The model's maximum output: the context it is served with (founder, 2026-11-29).
            let num_ctx = cfg.num_ctx_for(model.as_str().unwrap_or(""));
            kwargs.insert("num_predict".into(), json!(cfg.actor_output_tokens.min(num_ctx)));
            kwargs.insert("num_ctx".into(), json!(num_ctx));
            kwargs.insert("model_sampling".into(), json!(true));
            kwargs.insert("think_budget".into(), json!(think_bytes));
            match self.h.chat {
                Some(chat) => {
                    // This call returns text. Only a complete response can become a guarded file write.
                    if self.direct_content {
                        self.job.progress_event(self.h, Some("generating_content"), true, vec![]);
                    }
                    let tools = self.tools();
                    if let Some(journal) = self.job.journal() {
                        journal.actor_request(self.turn, &tools);
                    }
                    chat.call(vec![model, messages, tools], kwargs, scope).await
                }
                None => Err(JobError::raise("TypeError", "'NoneType' object is not callable")),
            }
        })
    }
}

/// The brief's generator: `briefer(model, request, runtime, timeout=..., files=...)`.
struct BriefGenerator<'a> {
    job: &'a Job,
    h: &'a Host<'a>,
}

impl Generator for BriefGenerator<'_> {
    fn generate<'a>(&'a self, model: Value, _messages: Value, timeout: Value, scope: Scope) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            let contract = &self.job.inputs;
            let limit = py_min(timeout, json!(crate::developer_brief::BRIEF_LIMIT_S));
            let previews = self.job.input_previews();
            let files: Value = Value::Array(
                previews
                    .iter()
                    .map(|(path, lines)| py::tuple(vec![s(path.rsplit('/').next().unwrap_or(path)), s(lines)]))
                    .collect(),
            );
            let request = contract.required(Field::Request)?.clone();
            // A page is briefed as a page, whatever runtime holds its workspace.
            let runtime = if contract.static_format() == Some("html") { s("html") } else { contract.required(Field::Runtime)?.clone() };
            match self.h.briefer {
                Some(briefer) => {
                    let mut kwargs = Map::new();
                    kwargs.insert("timeout".into(), limit);
                    if !previews.is_empty() {
                        kwargs.insert("files".into(), files);
                    }
                    briefer.call(vec![model, request, runtime], kwargs, scope).await
                }
                None => {
                    let chat = crate::jobs_bridge::NativeChat { h: self.h, scope, python: self.h.chat_turn_module, brief_job: Some(self.job) };
                    let files = if previews.is_empty() { Value::Null } else { files };
                    let written = std::env::var("EARENDEL_BRIEF_LANGUAGE").ok();
                    // The project's existing files: the brief quotes their names and invents none.
                    let sources: Vec<(String, String)> = self.job.source_snapshot(self.h)?.iter().map(|(p, t)| (p.clone(), py::str_of(t))).collect();
                    let fresh = !contract.continues() && !contract.clarified()
                        && !py::truthy(contract.field(Field::ResumeContext))
                        && self.job.with_state(|st| st.tl.inputs.is_empty() && st.tl.start_files.is_empty());
                    let (brief, metrics) =
                        crate::developer_brief::make_brief_for_turn(&model, &request, &runtime, &limit, &chat, &files, written.as_deref(), true, &sources, self.h.workspace.terminal() == "open", fresh)
                            .await
                            .map_err(JobError::from)?;
                    Ok(py::tuple(vec![brief, metrics]))
                }
            }
        })
    }
}







/// `developer_checker.ollama_vision(self.chat)`: `model` (the job's own, with its projector) reads an image the
/// program wrote, at the window the job's turns use, so the loaded model serves it as it is.
struct CheckerVision<'a> {
    h: &'a Host<'a>,
    model: String,
    num_ctx: i64,
}

impl crate::developer_checker::Vision for CheckerVision<'_> {
    fn see<'a>(&'a self, prompt: String, image: Vec<u8>) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            use crate::developer_checker as checker;
            if let Some(vision) = self.h.vision {
                return vision.call(vec![s(&prompt), py::bytes_value(&image)], Map::new(), Scope::default()).await;
            }
            let messages = json!([{"role": "user", "content": prompt, "images": [base64(&image)]}]);
            let reply = match self.h.chat {
                Some(chat) => {
                    let mut kwargs = Map::new();
                    kwargs.insert("format_schema".into(), checker::vision_schema().clone());
                    // No output cap (null): a model that thinks first ends inside its thinking with an empty
                    // answer under a cap (night trial 2026-12-11, qwen3-vl: 600 tokens, all thinking).
                    kwargs.insert("num_predict".into(), Value::Null);
                    kwargs.insert("num_ctx".into(), json!(self.num_ctx));
                    // Not the job's answer: the engine records no reasoning for it (job_runner `ChatFn`).
                    kwargs.insert("look".into(), json!(true));
                    let pair = chat.call(vec![s(&self.model), messages, json!([]), json!(checker::VISION_LIMIT_S)], kwargs, Scope::default()).await?;
                    py::unpack2(pair)?.0
                }
                None => {
                    let turn = crate::ollama::ChatTurn {
                        model: self.model.clone(),
                        messages,
                        tools: json!([]),
                        timeout: Some(checker::VISION_LIMIT_S as f64),
                        port: earendel_address::port(),
                        format_schema: Some(checker::vision_schema().clone()),
                        think: json!(false),
                        num_predict: Value::Null,
                        num_ctx: json!(self.num_ctx),
                        model_sampling: false,
                        think_budget: None,
                        actor_num_ctx: json!(dt::actor_num_ctx()),
                        keep_alive: s(crate::ollama::KEEP_ALIVE),
                        stream_limit: dt::STREAM_LIMIT_BYTES,
                        max_plan_bytes: dj::MAX_PLAN_BYTES,
                        silence_s: None,
                        options: Default::default(),
                        wire: crate::ollama::Wire::Ollama,
                    };
                    let mut sink = earendel_core::ollama_stream::NoSink;
                    match crate::ollama::chat_turn(&turn, &mut sink, crate::job_runner::on_cancel(Some(self.h.cancel))).await {
                        Ok((reply, _)) => reply,
                        Err(_) if self.h.cancel.is_set() => return Err(JobError::cancelled()),
                        Err(_) => return Err(JobError::value(Reason::VisionUnavailable.as_str())),
                    }
                }
            };
            let value: Value = serde_json::from_str(&py::str_or_empty(get(&reply, "content"))).map_err(|_| JobError::value("vision_invalid"))?;
            if !get(&value, "matches").is_boolean() {
                return Err(JobError::value("vision_invalid"));
            }
            Ok(value)
        })
    }
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

fn not_executed(cfg: &ToolsConfig) -> Value {
    Value::from_iter([
        ("ok", json!(false)),
        ("reason", Reason::NotExecuted.value()),
        ("detail", Value::String(format!(
            "Not run: a turn runs at most {} calls that change or run something and {} reads, and none after finish. Send it again in your next turn if you still need it.",
            cfg.max_calls_per_turn,
            dt::MAX_READS_PER_TURN
        ))),
    ])
}

/// Which calls of a turn run: reads up to [`dt::MAX_READS_PER_TURN`], the others up to
/// `max_calls_per_turn` (audit 2026-11-29: reads counted against the four).
fn calls_that_run(calls: &[Value], max_calls: usize) -> Vec<bool> {
    let (mut reads, mut actions, mut messages) = (0, 0, 0);
    calls
        .iter()
        .map(|call| {
            let name = get(get(call, "function"), "name").as_str().unwrap_or("");
            let (count, cap) = if name == dt::USER_MESSAGE {
                (&mut messages, 1)
            } else if dt::is_read_tool(name) && !(name == dt::COMMAND_STATUS && {
                // A command can also be stopped or given input. Count mutations as actions.
                let args = &call["function"]["arguments"];
                !args.is_object() || py::has(args, "send_line") || py::has(args, "close_input") || py::flag(&args["stop"])
            }) {
                (&mut reads, dt::MAX_READS_PER_TURN)
            } else {
                (&mut actions, max_calls)
            };
            *count += 1;
            *count <= cap
        })
        .collect()
}

/// `str(text).replace(root, '')`.
fn without_root(value: &Value, root: &str) -> String {
    let t = py::str_of(value);
    if root.is_empty() {
        t
    } else {
        t.replace(root, "")
    }
}

/// `text[-n:]` in code points.
fn tail(value: &str, n: usize) -> String {
    text::tail(value, n).to_string()
}

impl Job {
    #[track_caller]
    fn tl<R>(&self, f: impl FnOnce(&mut ToolState) -> R) -> R {
        self.with_state(|st| f(&mut st.tl))
    }

    /// The turn's generation ended: the call it named is no longer being written.
    pub fn end_named_call(&self) {
        self.tl(|t| {
            t.named_call = None;
            t.preparing = None;
        });
    }

    /// Prefer the newest executing call. During argument generation the engine may instead have
    /// named a proposed call; mark it as preparing until the dispatcher actually starts it.
    pub fn tool_in_flight(&self, now: f64) -> Value {
        self.with_state(|st| {
            let executing = st.tl.in_flight.last();
            let Some(call) = executing.or(st.tl.named_call.as_ref()) else { return Value::Null };
            let ms = ((now - call.started) * 1000.0).max(0.0).min(86_400_000.0) as i64;
            let mut view = json!({"name": call.name, "subject": call.subject, "elapsed_ms": ms, "waiting": call.waiting});
            if executing.is_none() {
                view["preparing"] = json!(true);
            }
            view
        })
    }

    fn begin_in_flight(&self, name: &str, arguments: &Value) -> InFlightGuard<'_> {
        let subject = in_flight_subject(name, arguments);
        let id = self.tl(|t| {
            t.in_flight_ids += 1;
            let id = t.in_flight_ids;
            t.in_flight.push(InFlight { id, name: name.to_string(), subject, started: monotonic(), waiting: false });
            id
        });
        InFlightGuard { job: self, id }
    }

    /// The newest running call waits for the person (`true`) or works again (`false`, its clock
    /// starting over): the status says it waits, not that it runs.
    fn in_flight_waiting(&self, waiting: bool) {
        self.tl(|t| {
            if let Some(call) = t.in_flight.last_mut() {
                call.waiting = waiting;
                if !waiting {
                    call.started = monotonic();
                }
            }
        });
    }

    /// [`ToolsConfig::no_tool_streak_limit`], for a helper's own streak (developer_subagent.rs).
    pub fn tcfg_no_tool_streak(&self) -> i64 {
        self.with_state(|st| st.tl.cfg.no_tool_streak_limit)
    }

    pub(crate) fn tcfg(&self) -> ToolsConfig {
        self.with_state(|st| st.tl.cfg.clone())
    }

    /// `ToolLoopJob.__init__` after `DeveloperJob.__init__`.
    pub fn init_tool_loop(&self, max_turns: i64) {
        self.with_state(|st| {
            st.progress.insert("round_limit".into(), json!(max_turns));
            st.tl.max_turns = max_turns;
            st.tl.plan = json!([]);
            st.tl.data_helper = json!(false);
            st.tl.preferences = json!({});
            st.tl.change_shown = json!([]);
            st.generation_limit_s = Some(json!(st.tl.cfg.actor_turn_limit_s));
        })
    }

    /// `ToolLoopJob.run`.
    pub async fn run_tool_loop(&self, h: &Host<'_>) -> JR<Value> {
        let result = self.run_tool_loop_inner(h).await;
        // A stage the delivery did not take is never left behind (as the plan engine's run).
        if !self.with_state(|st| st.migration_ready) {
            self.close_migration(h)?;
        }
        result
    }

    async fn run_tool_loop_inner(&self, h: &Host<'_>) -> JR<Value> {
        let mut outcome = self.run_turns(h).await;
        // Nothing the job started outlives it.
        self.stop_background(h);
        let reserved = self.with_state(|st| std::mem::take(&mut st.reserve_s));
        if let Err(error) = &outcome {
            let past = self.with_state(|st| st.deadline) - reserved <= monotonic();
            let at_time_limit = error.is("TimeoutError") && (error.message() == "developer_deadline" || (error.message().is_empty() && past));
            let turn = self.history().iter().filter(|row| get(row, "phase").as_str() == Some("turn")).count() as i64 + 1;
            if at_time_limit && reserved > 0.0 && !h.cancel.is_set() {
                match self.finish_at_limit(h, turn, "time_limit").await {
                    Ok(Some(final_)) => outcome = Ok(self.with_summary(final_)),
                    Ok(None) => {}
                    Err(later) if later.is_exception() => {}
                    Err(later) => outcome = Err(later),
                }
                self.stop_background(h);
            } else if error.is_exception() && !at_time_limit && !h.cancel.is_set() && !self.run_only()
                // If the project changed before admission, or a worker cannot
                // seal its private checkpoint, never run delivery checks.
                && !matches!(error.message(), "builder_recovery_requires_review" | "builder_checkpoint_unavailable")
                && self.changed_since_start(h).unwrap_or(false) {
                // Audit 2026-11-29: an error that ended the turns (the engine, the project's size, the
                // host) ended the job failed with the files in the folder. They go out with the facts
                // and the error in the history; if that fails too, the job fails as before.
                self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("stopped_on_error")), ("type", s(&error.type_name())), ("reason", s(error.message()))]));
                // The error's own time is not the delivery's: a short room for the checks and the export.
                self.with_state(|st| st.deadline = st.deadline.max(monotonic() + LIMIT_GRACE_S));
                if let Ok(Some(final_)) = self.finish_at_limit(h, turn, "error").await {
                    outcome = Ok(self.with_summary(final_));
                }
                self.stop_background(h);
            }
        }
        match outcome {
            Ok(value) => Ok(value),
            Err(error) if error.is_cancelled() => {
                self.with_state(|st| {
                    if st.review_status == "pending" {
                        st.review_status = "incomplete".into();
                    }
                });
                h.cancel.set();
                Err(error)
            }
            Err(error) if error.is_exception() => {
                self.with_state(|st| {
                    if st.review_status == "pending" {
                        st.review_status = "incomplete".into();
                    }
                });
                let error = if !(error.is("TimeoutError") || error.is("OSError") || error.is("ValueError")) {
                    // 2026-10-20: an unexpected exception escaped the job and left the chat on
                    // "eseguo build e test" forever. Record its type and place, then fail visibly.
                    self.history_push(Value::from_iter([
                        ("phase", s("internal_error")),
                        ("type", s(&error.type_name())),
                        ("where", Value::String(format!("{}: {}", error.type_name(), error.message()))),
                    ]));
                    JobError::value("internal_error")
                } else {
                    error
                };
                let deadline = self.with_state(|st| st.deadline);
                let reason = if error.message().is_empty() {
                    if monotonic() >= deadline { "developer_deadline".to_string() } else { "local_model_timeout".to_string() }
                } else {
                    error.message().to_string()
                };
                let metrics = error.metrics_or_cause();
                self.history_push(Value::from_iter([("phase", s("failure")), ("ok", json!(false)), ("reason", s(&reason)), ("metrics", metrics.clone())]));
                let out = self.with_state(|st| {
                    Value::from_iter([
                        ("ok", json!(false)),
                        ("reason", s(&reason)),
                        ("metrics", metrics),
                        ("history", Value::Array(st.history.clone())),
                        ("review_status", s(&st.review_status)),
                        ("model_review", st.review_report.clone()),
                    ])
                });
                Ok(self.with_summary(out))
            }
            Err(error) => Err(error),
        }
    }

    /// What the project holds when the job starts: its source state, its files and their hashes.
    pub fn note_start_files(&self, h: &Host<'_>) -> JR<()> {
        let state = self.source_state(h)?;
        // The host's own data helper, just written by seed_data_helper, is not a file the project had
        // (collaudo-livelli l3, 2026-11-27: it made an empty project look runnable, and a run-only
        // contract delivered nothing).
        let helper = self.with_state(|st| st.tl.data_helper.as_str().map(str::to_string));
        let rows = h.workspace.list_files()?;
        let files: BTreeSet<String> = py::list(&rows)
            .iter()
            .filter_map(|r| r["path"].as_str().map(str::to_string))
            .filter(|p| helper.as_deref() != Some(p.as_str()))
            .collect();
        let hashes = file_hashes(&rows);
        let others = file_hashes(&h.workspace.list_other_files()?);
        let focus = discovery::focus(self.inputs.request().unwrap_or_default(), files.iter().chain(others.keys()));
        self.tl(|t| {
            t.tool_focus = focus;
            t.start_state = Some(state);
            t.start_files = files;
            t.start_hashes = hashes;
            t.start_other_hashes = others;
        });
        Ok(())
    }

    fn empty_project(&self, h: &Host<'_>) -> bool {
        self.with_state(|st| st.tl.inputs.is_empty())
            && h.workspace.list_files().is_ok_and(|rows| rows.as_array().is_some_and(Vec::is_empty))
    }

    fn single_html(&self) -> bool {
        // Also a page the contract chose because the request named no technology.
        crate::static_delivery::single_html_page(self.inputs.request().unwrap_or_default())
            || (self.inputs.static_format() == Some("html") && self.inputs.field(Field::Role).as_str() != Some("backend"))
    }

    fn fresh_single_html(&self, h: &Host<'_>) -> bool {
        self.single_html() && self.empty_project(h)
    }

    /// The window the engine serves this job's model at, when it is smaller than the measured one
    /// (review of 9dbc0738: the engine fits the working model from 64K up by the Mac's memory, and a
    /// view or a helper sized for 256K overflowed a model served at 64K). Arc's view, every helper's
    /// conversation and every turn's num_ctx follow `num_ctx_for`, so they all take it from here.
    ///
    /// Read at the job's start, the window is the engine's prediction for a model not loaded yet; if
    /// free memory changes before the first request loads it, it loads at another window. So it is
    /// read again once that request has loaded the model ([`Job::confirm_served_context`]), and each
    /// read sets the window, smaller or back up, never past the measured one.
    pub async fn learn_served_context(&self, h: &Host<'_>) {
        let model = self.with_state(|st| py::str_of(&st.model));
        let Some(served) = h.transport.served_context(&s(&model)).await else { return };
        self.with_state(|st| {
            let before = st.tl.cfg.num_ctx_for(&model);
            let measured = *st.tl.measured_num_ctx.get_or_insert(before);
            let cfg = &mut st.tl.cfg;
            if served > 0 {
                cfg.model_num_ctx.retain(|(m, _)| *m != model);
                cfg.model_num_ctx.push((model, served.min(measured)));
            }
        })
    }

    /// After the job's first request that succeeded: the model is loaded now, so the engine reports the
    /// window it really serves (`/api/show` of a loaded model is its live window, as `/api/ps`), and
    /// every later step is sized for it. Once per job, on the tool loop.
    pub async fn confirm_served_context(&self, h: &Host<'_>) {
        if !self.kind.tool_loop || self.with_state(|st| std::mem::replace(&mut st.tl.window_confirmed, true)) {
            return;
        }
        self.learn_served_context(h).await;
    }

    async fn run_turns(&self, h: &Host<'_>) -> JR<Value> {
        self.guard_builder_restart(h)?;
        self.learn_served_context(h).await;
        self.prepare_support(h, false)?;
        self.reuse_inputs(h)?;
        self.seed_data_helper(h)?;
        self.load_memory(h)?;
        self.load_preferences()?;
        self.capture_previous_output(h).await?;
        if self.with_state(|st| st.tl.start_state.is_none()) {
            self.note_start_files(h)?;
        }
        self.measure_existing_tests(h).await;
        let run_only = self.run_only();
        if self.a().brief_first && !run_only && self.with_state(|st| st.tl.brief.is_null()) {
            // An explicitly single-source deliverable has no modules to hand off. The actor
            // starts from the person's request and retains its normal tools, including questions.
            let request = self.inputs.field(Field::Request);
            // A picture, a sound or a video is one short script too (live test 2026-11-30, item 8 «redo»:
            // a 132 s brief turned a chart into a command-line program with options).
            let asked = request.as_str().unwrap_or_default();
            let one_file = earendel_core::developer_intent::single_source_request(asked)
                || earendel_core::developer_intent::asks_for_program_made_file(asked);
            let static_file = matches!(self.inputs.static_format(), Some("json" | "csv" | "txt" | "md"));
            let simple_new = self.single_html() || static_file || one_file || earendel_core::developer_intent::small_cli_request(asked);
            // The startup snapshot excludes the helper this job seeded. A fresh table tool
            // otherwise paid for a brief merely because its runtime supplied a parser.
            let fresh = self.with_state(|st| st.tl.inputs.is_empty() && st.tl.start_files.is_empty());
            // So is a change to a one-file or picture project, and any change to a project of one file:
            // Arc reads its files itself (live test 2026-11-30: briefs of 112-418 s before the first turn
            // of nine changes, programs and pages, each restating the first request). A change to a
            // project of several files keeps its brief.
            let continues = self.inputs.continues();
            let one_file_project = h.workspace.list_files().is_ok_and(|rows| rows.as_array().is_some_and(|r| r.len() == 1));
            if !((simple_new && fresh) || (continues && (one_file || one_file_project))) {
                if let Some(stopped) = self.make_brief(h).await? {
                    return Ok(stopped);
                }
            }
        }
        // The brief's independent parts: the host starts a builder for each in the first turn. Not on a
        // read-only request: a builder's part is merged into the sources.
        if self.a().delegate && !run_only && !self.with_state(|st| st.source_readonly) {
            let runtime = self.inputs.field(Field::Runtime).as_str().unwrap_or("").to_string();
            let parallel = self.with_state(|st| st.tl.parallel);
            let brief = self.with_state(|st| st.tl.brief.clone());
            let calls = crate::developer_builder::host_build_calls(&brief, &runtime, parallel).unwrap_or_default();
            let host_builds = !calls.is_empty();
            self.tl(|t| t.host_parts = calls);
            if brief.is_null() {
                self.allocate_units(h, &runtime).await?;
            }
            // In the journal at once, not only at the end: the plan the helpers were started from.
            if let (Some(journal), true) = (self.journal(), py::truthy(&brief)) {
                let pays = host_builds || crate::developer_builder::split_pays(&brief, parallel);
                journal.plan(&brief, crate::developer_builder::parts_note_for(&brief, host_builds).filter(|_| pays).as_deref(), host_builds);
            }
        }
        let opening = self.opening(h)?;
        self.tl(|t| {
            t.opening = py::list(&opening).to_vec();
            t.exchanges.clear();
            t.delivered_corrections.clear();
            t.compacted = 0;
            t.compact_note = None;
            t.last_context_tokens = 0;
        });
        if run_only {
            self.host_note(dt::RUN_ONLY_NOTE);
        }
        let model = self.with_state(|st| st.model.clone());
        let thinks = match h.thinking_supported {
            Some(f) => f.call(vec![model.clone()], Map::new(), Scope::default()).await?,
            None => json!(h.transport.thinking_supported(&model).await?),
        };
        let mut next_html = if run_only || !self.with_state(|st| st.tl.host_parts.is_empty()) { None } else { missing_html_delivery(self, h) };
        let mut tried_html = false;
        let mut no_tool_streak = 0;
        let mut cut_streak = 0;
        let mut cycle = progress::EditCycle::default();
        let mut previews = progress::PreviewRun::default();
        let mut inspections = progress::InspectionRun::default();
        let max_turns = self.with_state(|st| st.tl.max_turns);
        {
            // Room for the final pass at the time limit ([`Self::finish_at_limit`]).
            self.with_state(|st| {
                let left = st.deadline - monotonic();
                st.reserve_s = (left * LIMIT_RESERVE_SHARE).clamp(0.0, LIMIT_RESERVE_MAX_S);
            })
        }
        for turn in 1..=max_turns {
            self.remaining(h)?;
            self.progress_event(h, Some("generation"), true, vec![("round", json!(turn))]);
            self.phase(h, if turn == 1 { earendel_i18n::tr("Progetto: genero le modifiche.") } else { earendel_i18n::tr("Progetto: correggo e verifico.") }).await?;
            let received = self.take_corrections();
            if received {
                // A source-only recovery turn would drop these messages and has no tools.
                if self.user_message.is_some() {
                    next_html = None;
                }
                cycle = progress::EditCycle::default();
                previews = progress::PreviewRun::default();
                inspections = progress::InspectionRun::default();
                // A plan made before a correction no longer authorizes its queued work.
                self.tl(|t| {
                    if !t.combined_checks.is_empty() {
                        t.host_parts.clear();
                        t.combined_checks.clear();
                    }
                });
            }
            if self.user_message.is_some() && next_html.is_none() {
                self.prompt_update(received, monotonic());
            }
            // Before the view: the line rides on the tool result this turn sends for the first time.
            self.turn_clock(turn, max_turns);
            let mut view = self.view()?;
            self.live(h, "turn", &turn.to_string());
            let left = max_turns - turn + 1;
            if (left == 10 || left == 3) && self.rule(Family::HostNotes) {
                // 2026-10-21: correct programs were lost because the actor kept polishing
                // until the turn limit without calling finish again.
                // Owned by the «Note del host» switch (rule_host_notes, harness_rules::Family::HostNotes);
                // the env-report branch's «turn N of 80» line touches the same place: merge by hand.
                self.host_note(&format!("{left} turns are left. If the program already does what the request asks on its examples, call finish now; otherwise fix only the most important remaining problem, then call finish."));
                view = self.view()?;
            }
            let recovery = next_html.take();
            if let Some(path) = &recovery {
                view = json!([
                    {"role":"system","content":format!("Return the complete standalone HTML document as source text. Use <!DOCTYPE html> and a final </html> tag for newly authored pages. Preserve the source when the user asks for an exact copy. Implement the user's request and acceptance criteria within the output budget. {} {}", earendel_sandbox::offline_html::AUTHOR_NOTE, earendel_sandbox::offline_html::DELIVERY_NOTE)},
                    {"role":"user","content":json!({"request":self.inputs.field(Field::Request),"filename":path}).to_string()}
                ]);
            }
            let generator = ActorGenerator { job: self, h, turn, thinks: thinks.clone(), direct_content: recovery.is_some() };
            self.with_state(|st| st.live_active = h.live_sink.is_some());
            let generating = monotonic();
            let host_parts = self.with_state(|st| std::mem::take(&mut st.tl.host_parts));
            let outcome = if turn == 1 && !host_parts.is_empty() {
                // The first turn is the host's: one build call per part, no model call.
                Ok((json!({"content": "", "tool_calls": host_parts, "done_reason": "stop"}), json!({})))
            } else {
                // Arc's own turn: the engine may name a write_file before its content (refuse_rewrite_early).
                let direct = recovery.is_some();
                self.tl(|t| {
                    t.own_turn = (!direct).then_some(turn);
                    t.early_refusal = None;
                });
                if turn == 1 {
                    self.progress_event(h, Some("first_action"), true, vec![]);
                    self.phase(h, earendel_i18n::tr("Progetto: preparo il primo passo.")).await?;
                }
                if !direct && turn > 1 {
                    self.include_experience(turn, &mut view);
                }
                let generated = async { py::unpack2(self.generation(h, &generator, view.clone()).await?) }.await;
                // Text or a tool normally closes the live reasoning. An empty or interrupted
                // response has neither, and the final pass may have no next turn to close it.
                if !generated.as_ref().is_ok_and(|(reply, _)| py::truthy(get(reply, "content")) || py::truthy(get(reply, "tool_calls"))) {
                    self.live(h, "text", "");
                }
                if turn == 1 || direct {
                    self.progress_event(h, Some("generation"), true, vec![]);
                }
                self.tl(|t| t.own_turn = None);
                self.end_named_call();
                generated
            };
            self.spent("actor", generating);
            self.with_state(|st| st.live_active = false);
            let (mut reply, metrics) = match outcome {
                Ok(pair) => pair,
                Err(error) if error.is("TimeoutError") => {
                    if error.message() != "local_model_timeout" {
                        return Err(error);
                    }
                    // One turn ran past its limit: keep the job, act without reasoning next.
                    let limit = self.with_state(|st| st.generation_limit_s.clone().unwrap_or(Value::Null));
                    self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("turn")), ("ok", json!(false)), ("reason", Reason::TurnTimeout.value()), ("limit_s", limit)]));
                    self.tl(|t| t.act_now = true);
                    self.host_note("Your previous turn took too long and was stopped before any tool call. Act now: make the single most useful tool call for the next step.");
                    continue;
                }
                Err(error) if error.is("ValueError") => {
                    if error.message() == "cloud_project_failed" {
                        self.history_push(json!({"step":turn,"phase":"turn","ok":false,"reason":error.message(),"metrics":error.metrics()}));
                        return Ok(self.with_summary(self.stop_result(error.message())));
                    }
                    if error.message() == "project_context_too_large" || error.message() == "host_support_changed" {
                        return Err(error);
                    }
                    if error.message() == EARLY_REFUSAL {
                        // A write_file refused when the engine named it, before its content: the
                        // model reads the refusal as the answer to that call, and the turn goes on.
                        if let Some((path, refusal)) = self.tl(|t| t.early_refusal.take()) {
                            self.history_push(json!({"step": turn, "phase": "turn", "ok": false, "reason": EARLY_REFUSAL, "path": path}));
                            let placeholder = "[not written: the call was refused when it began]";
                            let assistant = json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "write_file", "arguments": {"path": path, "content": placeholder}}}]});
                            let mut shown = refusal.clone();
                            py::set(&mut shown, "refused_before_content", json!(true));
                            let text_value = dt::model_tool_result("write_file", &shown)?;
                            self.add_exchange(vec![
                                assistant,
                                json!({"role": "tool", "tool_name": "write_file", "content": text_value}),
                            ]);
                            self.history_push(json!({"step": turn, "phase": "tool", "tool": "write_file", "ok": false, "reason": Reason::EditRequired.as_str(), "path": path}));
                            continue;
                        }
                    }
                    if [stream::REPEATING, stream::ENGINE_SILENT].contains(&error.message()) {
                        // Founder decision 2026-11-29: a turn that degenerates is stopped by what it
                        // produces, not by a clock; only that turn ends, and the job goes on. What it
                        // produced is dropped, as a cut turn's is.
                        let repeating = error.message() == stream::REPEATING;
                        let elapsed = py::float(dt::round1(monotonic() - generating));
                        self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("turn")), ("ok", json!(false)), ("reason", s(error.message())),
                                                    ("metrics", error.metrics()), ("elapsed_s", elapsed)]));
                        if repeating {
                            // The loop is usually in the reasoning: the next turn acts without it.
                            self.tl(|t| t.act_now = true);
                            self.host_note("Your previous turn was stopped because it repeated the same lines over and over; nothing else came of it, and it was dropped. Continue from where the work is: make the single most useful tool call for the next step.");
                        } else {
                            self.host_note(&format!(
                                "During your previous turn the engine sent nothing at all for {} minutes and reported no work, so the host stopped that turn; nothing of it was kept. Continue: make the single most useful tool call for the next step.",
                                (crate::ollama::ENGINE_SILENCE_S / 60.0).round() as i64
                            ));
                        }
                        continue;
                    }
                    if error.message() == "thinking_budget" {
                        // Reasoning ran past its budget before any output (M1.15: 1.6 % of turns
                        // took 24 % of generation): act now, without reasoning, on the next turn.
                        // Its time, which no metrics show (live job 2026-11-03: six such turns, ≈ 140 s each).
                        let elapsed = py::float(dt::round1(monotonic() - generating));
                        self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("turn")), ("ok", json!(false)), ("reason", Reason::ThinkingBudget.value()),
                                                    ("elapsed_s", elapsed)]));
                        self.tl(|t| t.act_now = true);
                        if !run_only && !tried_html {
                            next_html = missing_html_delivery(self, h);
                            tried_html = next_html.is_some();
                        }
                        self.host_note("Your previous turn reasoned past its budget and was stopped before any tool call. Act now: make the single most useful tool call for the next step.");
                        continue;
                    }
                    self.history_push(Value::from_iter([
                        ("step", json!(turn)),
                        ("phase", s("turn")),
                        ("ok", json!(false)),
                        ("reason", s(error.message())),
                        ("metrics", error.metrics()),
                        ("context_bytes", json!(dt::size(&view)?)),
                    ]));
                    let history = self.history();
                    let recent: Vec<&Value> = history.iter().filter(|row| get(row, "phase").as_str() == Some("turn")).collect();
                    let recent: Vec<&Value> = recent.iter().rev().take(3).rev().copied().collect();
                    if recent.len() == 3 && recent.iter().all(|row| !py::truthy(get(row, "ok")) && get(row, "reason").as_str() == Some(error.message())) {
                        // The engine refuses every turn the same way (2026-10-24: 80 turns in
                        // seconds on a 400). What was written goes out with the facts (audit
                        // 2026-11-29: it ended failed with the files in the folder); a run-only
                        // request's report is what ran, when something ran.
                        let reason = error.message().to_string();
                        if run_only {
                            if !self.with_state(|st| st.tl.ran.is_empty()) {
                                if let (_, Some(final_)) = self.run_only_report(h, turn + 1).await? {
                                    return Ok(self.with_summary(final_));
                                }
                            }
                        } else if self.changed_since_start(h)? {
                            // Only what this job changed: an unchanged project goes back with the
                            // engine's cause and what to do next (review 2026-11-29).
                            if let Some(final_) = self.finish_at_limit(h, turn + 1, "model_failed").await? {
                                return Ok(self.with_summary(final_));
                            }
                        }
                        return Ok(self.with_summary(self.stop_result(&reason)));
                    }
                    // Size advice only when the failure is about length (no output cap since 2026-11-29).
                    let long = ["length", "truncat", "too_long", "too_large"].iter().any(|w| error.message().contains(w));
                    let next = if long { "Write a long file in parts, or change an existing one with apply_edit." } else { "Make the next tool call again; if the same failure comes back, try a different call." };
                    self.host_note(&format!("Your previous turn failed on the host ({}), so none of its tool calls ran. {next}", error.message()));
                    continue;
                }
                Err(error) => return Err(error),
            };
            let direct_html = recovery.is_some();
            if let Some(path) = recovery {
                let page = completed_html(&reply, self.inputs.request().unwrap_or_default()).filter(|_| missing_html_delivery(self, h).as_ref() == Some(&path));
                let calls = page.map(|content| json!([
                    {"function":{"name":"write_file","arguments":{"path":path,"content":content}}},
                    {"function":{"name":"finish","arguments":{"summary":path}}}
                ]));
                self.history_push(json!({"step":turn,"phase":"html_direct","trigger":if turn == 1 {"initial"} else {"thinking_budget"},"document_complete":calls.is_some(),"path":path}));
                reply["tool_calls"] = calls.unwrap_or_else(|| json!([]));
                reply["content"] = json!("");
            }
            self.tl(|t| t.act_now = false);
            if let Some(journal) = self.journal() {
                journal.model_call(turn, "actor", &metrics);
            }
            let context_tokens = dt::turn_context_tokens(&metrics);
            self.tl(|t| t.last_context_tokens = context_tokens);
            // An «act now» or direct-page turn runs without thinking by the job's own rule: it never
            // replaces the level the job's other turns thought at.
            if let Some(r) = get(&metrics, "earendel_reasoning").as_object() {
                let r = Value::Object(r.clone());
                self.tl(|t| {
                    if r["level"] != json!(earendel_core::thinking::OFF) || t.reasoning.is_none() {
                        t.reasoning = Some(r);
                    }
                });
            }
            let (eval_count, eval_duration) = (get(&metrics, "eval_count").clone(), get(&metrics, "eval_duration").clone());
            if py::truthy(&eval_count) && py::truthy(&eval_duration) {
                let speed = py::num(&eval_count).unwrap_or(0.0) / (py::num(&eval_duration).unwrap_or(0.0) / 1e9);
                let cfg = self.tcfg();
                let context_bytes = dt::size(&view)?;
                let limit = self.tl(|t| {
                    t.speeds.push(speed);
                    if t.speeds.len() > 5 {
                        let cut = t.speeds.len() - 5;
                        t.speeds.drain(..cut);
                    }
                    let lowest = t.speeds.iter().copied().skip(1).fold(t.speeds[0], |a, b| if b < a { b } else { a });
                    dt::turn_limit_for(Some(lowest), context_bytes, &cfg)
                });
                self.with_state(|st| st.generation_limit_s = Some(json!(limit)));
                self.stretch_deadline();
            }
            let calls = py::list(py::idx(&reply, "tool_calls")?).to_vec();
            let truncated = get(&reply, "done_reason").as_str() == Some("length");
            let mut names = Vec::new();
            for c in &calls {
                if !py::is_dict(c) {
                    return Err(JobError::raise("AttributeError", format!("'{}' object has no attribute 'get'", pyobj::type_name(c))));
                }
                let function = if py::has(c, "function") { get(c, "function").clone() } else { json!({}) };
                if !py::is_dict(&function) {
                    return Err(JobError::raise("AttributeError", format!("'{}' object has no attribute 'get'", pyobj::type_name(&function))));
                }
                names.push(get(&function, "name").clone());
            }
            self.history_push(Value::from_iter([
                ("step", json!(turn)),
                ("phase", s("turn")),
                ("ok", json!(!truncated)),
                ("metrics", metrics.clone()),
                ("context_bytes", json!(dt::size(&view)?)),
                ("done_reason", get(&reply, "done_reason").clone()),
                ("tools", Value::Array(names)),
            ]));
            let content = py::str_of(py::idx(&reply, "content")?);
            // Audit 2026-11-29: a cut turn dropped every call and blamed the output limit. Its cause is
            // read from the counts (the context full, or the output limit), its complete calls run,
            // and three cut turns in a row deliver what exists.
            let mut cut_note: Option<String> = None;
            if truncated {
                cut_streak += 1;
                let model = self.with_state(|st| py::str_of(&st.model));
                let cfg = self.tcfg();
                let num_ctx = cfg.num_ctx_for(&model) as f64;
                let used = context_tokens as f64;
                let context_full = used >= num_ctx * 0.97;
                if context_full {
                    // The next view is shorter: earlier steps give way first.
                    self.tl(|t| t.squeeze = (if t.squeeze > 0.0 { t.squeeze } else { 1.0 } * 0.75).max(0.3));
                }
                // The turn's output bound is the served context unless a setting made it smaller (no
                // output cap of Earendel's since 2026-11-29): only then is it named as a limit.
                let cause = if context_full {
                    format!("the context is full ({} of {} tokens): the host has shortened earlier steps, so read again what you need", used as i64, num_ctx as i64)
                } else if (cfg.actor_output_tokens as f64) < num_ctx {
                    format!("it reached the output limit of {} tokens set for this job", cfg.actor_output_tokens)
                } else {
                    "it filled the model's context before it ended".to_string()
                };
                if cut_streak >= 3 && !run_only {
                    self.history_push(json!({"step": turn, "phase": "cut_off", "turns": cut_streak}));
                    if let Some(final_) = self.finish_at_limit(h, turn + 1, "cut_off").await? {
                        return Ok(self.with_summary(final_));
                    }
                }
                if calls.is_empty() {
                    let t = dt::excerpt(&content, 2048);
                    self.add_exchange(vec![json!({"role": "assistant", "content": t})]);
                    if text::strip(&content).is_empty() {
                        // Reasoning ran to the end without acting: the next turn acts without thinking,
                        // and a missing page is written directly (what the old thinking stop triggered).
                        self.tl(|t| t.act_now = true);
                        if !run_only && !tried_html {
                            next_html = missing_html_delivery(self, h);
                            tried_html = next_html.is_some();
                        }
                    }
                    self.host_note(&format!("Your previous turn was cut off before any complete tool call: {cause}. Act now: make the single most useful tool call for the next step, small (apply_edit, or a long file in parts)."));
                    continue;
                }
                cut_note = Some(format!("Your previous turn was cut off: {cause}. The calls that arrived complete ran; one cut off did not (`cut_off`): send it again, smaller (apply_edit, or a long file in parts)."));
            } else {
                cut_streak = 0;
            }
            if calls.is_empty() {
                no_tool_streak += 1;
                let t = dt::excerpt(&content, 2048);
                self.add_exchange(vec![json!({"role": "assistant", "content": t})]);
                let said = text::strip(&content).to_string();
                if !said.is_empty() {
                    // The model's own words for the person, kept for a delivery made at the streak limit.
                    let units: usize = said.chars().map(char::len_utf16).sum();
                    let cut = if units > dt::SUMMARY_MAX_CHARS { cut_summary(&said, dt::SUMMARY_MAX_CHARS) } else { said.clone() };
                    self.tl(|t| t.last_prose = Some(cut));
                } else {
                    // Reasoning and no word, no call: the next turn acts without thinking, as the
                    // constant's rule says (developer_tools.rs, NO_TOOL_STREAK_LIMIT).
                    self.tl(|t| t.act_now = true);
                }
                if no_tool_streak >= self.tcfg().no_tool_streak_limit {
                    // Audit 2026-11-29: «Done, the program is complete» in prose three times ended the
                    // job failed with the files in the folder. They go out with the facts, as at the
                    // turn limit, with the model's last words as the summary; a run-only request's
                    // report is what ran and those words.
                    self.history_push(json!({"step": turn, "phase": "no_tool_calls", "turns": no_tool_streak}));
                    let words = self.tl(|t| {
                        if let Some(words) = t.last_prose.clone() {
                            t.finish_summary = s(&words);
                        }
                        t.last_prose.clone()
                    });
                    if run_only {
                        if let (_, Some(final_)) = self.run_only_report(h, turn + 1).await? {
                            return Ok(self.with_summary(final_));
                        }
                    } else if let Some(final_) = self.finish_at_limit(h, turn + 1, "no_tool_calls").await? {
                        return Ok(self.with_summary(final_));
                    }
                    // Nothing to deliver: the model's last words still reach the person.
                    let mut stopped = self.stop_result(Reason::NoToolCalls.as_str());
                    if let Some(words) = words {
                        py::set(&mut stopped, "last_words", s(&words));
                    }
                    return Ok(self.with_summary(stopped));
                }
                self.host_note("No tool was called. Continue with tool calls. If the work is complete, call finish with this text as its summary.");
                continue;
            }
            no_tool_streak = 0;
            self.tl(|t| t.last_prose = None);
            self.assistant_note(h, turn, get(&reply, "content"));
            let mut full = Value::from_iter([
                ("role", Value::from("assistant")),
                ("content", Value::String(content)),
                ("tool_calls", Value::Array(calls.clone())),
            ]);
            // Ollama's Qwen renderers read earlier reasoning only from this field.
            let thought = get(&reply, "thinking");
            if py::truthy(thought) {
                full["thinking"] = thought.clone();
            }
            let mut pairs = vec![full];
            let mut final_: Option<Value> = None;
            let cfg = self.tcfg();
            // Two or more build parts in one turn work at the same time (developer_builder.rs).
            let coordinated = turn == 1 && self.with_state(|st| !st.tl.combined_checks.is_empty());
            // Each automatic delegate goes through the normal guarded/journalled path,
            // one at a time even when the engine happens to have spare slots.
            let mut ready = if coordinated { HashMap::new() } else {
                self.build_parts_together(h, &calls, cfg.max_calls_per_turn, turn).await
            };
            let mut direct_write_failed = false;
            let state_before = self.source_state(h)?;
            let green_before = self.checks_green(h)?;
            let mut progressed = false;
            let mut only_reply = false;
            let mut viewed = false;
            let mut waited = false;
            let runs = calls_that_run(&calls, cfg.max_calls_per_turn);
            for (index, call) in calls.iter().enumerate() {
                let function = get(call, "function").clone();
                let name = get(&function, "name").as_str().unwrap_or("").to_string();
                let result = if coordinated && self.with_state(|st| !st.tl.corrections.is_empty()) {
                    json!({"ok":false,"reason":"request_changed","detail":"Skipped queued assignment. Read the new instruction before continuing."})
                } else if final_.is_some() || direct_write_failed || !runs[index] {
                    not_executed(&cfg)
                } else {
                    if !py::is_dict(&function) {
                        return Err(JobError::raise("AttributeError", format!("'{}' object has no attribute 'get'", pyobj::type_name(&function))));
                    }
                    let raw_arguments = if py::has(&function, "arguments") { get(&function, "arguments").clone() } else { json!({}) };
                    match self.tool_arguments(&name, &raw_arguments) {
                        // The call the turn's end cut in the middle (audit 2026-11-29).
                        Err(error) if error.is("ValueError") && truncated && index + 1 == calls.len() => Reason::CutOff.with_detail("This call was cut off by the end of your turn, so it did not run. Send it again, smaller: apply_edit for a change, or a long file in parts."),
                        Err(error) if error.is("ValueError") => {
                            // The tools offered this turn (check_web only where offered, view_image only with vision).
                            let mut result = self.argument_refusal(&name, &error);
                            py::set(&mut result, "tools", self.offered_tool_names(h));
                            result
                        }
                        Err(error) => return Err(error),
                        // Serial waits in one generated batch must not stack
                        // up while the operator is waiting for the next turn.
                        Ok(arguments) if name == dt::COMMAND_STATUS && py::has(&arguments, "timeout_ms")
                            && std::mem::replace(&mut waited, true) => {
                            Reason::InvalidArgumentValue.with_detail("Each turn allows one wait. Inspect the prior result before waiting again.")
                        }
                        Ok(arguments) => {
                            let (result, f) = match ready.remove(&index) {
                                Some(done) => done?,
                                None => self.guarded_call(h, &name, &arguments, turn).await?,
                            };
                            final_ = f;
                            result
                        }
                    }
                };
                if direct_html && name == "write_file" && !py::truthy(get(&result, "ok")) {
                    direct_write_failed = true;
                }
                viewed |= name == dt::VIEW_IMAGE && result["ok"] == true;
                if name == dt::USER_MESSAGE {
                    only_reply = calls.len() == 1 && result["sent"] == true;
                } else if made_progress(&result) {
                    progressed = true;
                }
                let mut row = Value::from_iter([("step", json!(turn)), ("phase", s("tool")), ("tool", s(&name)), ("ok", get(&result, "ok").clone())]);
                for key in ["reason", "path", "stage", "changed"] {
                    if py::has(&result, key) {
                        row[key] = result[key].clone();
                    }
                }
                self.history_push(row);
                let text_value = dt::model_tool_result(&name, &result)?;
                pairs.push(json!({"role": "tool", "tool_name": name, "content": text_value}));
            }
            self.add_exchange(pairs);
            if coordinated {
                self.reconcile_units(h, turn).await?;
            }
            if let Some(note) = cut_note {
                self.host_note(&note);
            }
            if let Some(final_) = final_ {
                return Ok(self.with_summary(final_));
            }
            // A reply alone neither advances the workspace nor consumes an idle
            // turn. Rejected and duplicate messages still hit the normal guards.
            if only_reply {
                continue;
            }
            // A turn whose every call was refused or repeated, on unchanged files, changed nothing
            // (collaudo-f72833bb e4: 62 identical runs refused; e5: 39 identical plans). After
            // NO_PROGRESS_TURNS of them the job delivers what it has, as at the turn limit.
            let state_after = self.source_state(h)?;
            if !run_only && self.rule(Family::HostNotes) && !self.with_state(|st| st.source_readonly) {
                if let Some(turns) = inspections.observe(&state_before, &state_after, &calls) {
                    self.history_push(json!({"step": turn, "phase": "inspection_streak", "turns": turns}));
                    self.host_note(&format!(
                        "{turns} inspection turns without a source change. Use what you have learned to make the smallest needed edit or run a focused test. If a fact is missing, check just that fact. If the work is done, call finish."
                    ));
                }
            }
            if cycle.restored(&state_before, &state_after) {
                self.advise_restored_check(&mut cycle, &state_after, turn);
            }
            // The board-games job (2026-11-29, 20261129T221332791Z-fab8adc4): node_check and node_test
            // passed at turns 25-26, then one edit and only different commands that exited 0 (jest again,
            // curl, the port, the server in the foreground). Each counted as progress below, finish was
            // never called, and the job went on until the person stopped it. Once the program is
            // written and every check passed at its latest run, QUIET_TURNS_AFTER_PASS turns that change
            // no file deliver the files with the facts of what ran (finish runs the checks again on them).
            let written = self.with_state(|st| st.tl.start_state.as_deref().is_some_and(|start| start != state_after));
            if self.user_message.is_some() && !run_only && self.rule(Family::HostNotes)
                && previews.advise(&state_after, viewed && written && state_before == state_after)
                && !self.with_state(|st| st.history.iter().any(|row| row["phase"] == "check"))
            {
                self.host_note("Several previews of the same source version. If building something, get the core working and run a check before refining details. If blocked, explain why with send_message_to_user.");
            }
            // With the self-check on (founder 2026-12-10), a turn that uses the page or the window is
            // the loop the opening asks for, not a quiet turn: it neither counts nor resets the count.
            let used_it = self.a().self_check && calls.iter().any(|c| matches!(get(&get(c, "function").clone(), "name").as_str(), Some("use_app" | "check_web")));
            if used_it {
            } else if self.rule(Family::StopRules) && written && green_before && state_after == state_before && self.checks_green(h)? {
                let (quiet, told) = self.tl(|t| {
                    t.quiet_turns += 1;
                    (t.quiet_turns, std::mem::replace(&mut t.quiet_told, true))
                });
                if quiet >= QUIET_TURNS_AFTER_PASS {
                    self.history_push(json!({"step": turn, "phase": "checks_passed_quiet", "turns": quiet}));
                    if let Some(final_) = self.finish_at_limit(h, turn + 1, "checks_passed_quiet").await? {
                        return Ok(self.with_summary(final_));
                    }
                    // Nothing was delivered (no source with content, or a refusal): the job goes on as
                    // before, not as one at a limit.
                    self.tl(|t| {
                        t.limit_reached = None;
                        t.quiet_turns = 0;
                    });
                } else if !told && self.rule(Family::HostNotes) {
                    self.host_note(&format!("Every check you ran passed at its last run, and your last turn changed no file. If the work is done, call finish now to deliver it. After {} more turns in a row that change no file, the job delivers the files as they are, with what ran.", QUIET_TURNS_AFTER_PASS - 1));
                }
            } else {
                self.tl(|t| t.quiet_turns = 0);
            }
            if progressed || state_after != state_before {
                self.tl(|t| t.idle_turns = 0);
            } else {
                let idle = self.tl(|t| {
                    t.idle_turns += 1;
                    t.idle_turns
                });
                if idle >= NO_PROGRESS_TURNS && self.rule(Family::StopRules) {
                    self.history_push(json!({"step": turn, "phase": "no_progress", "turns": idle}));
                    if let Some(final_) = self.finish_at_limit(h, turn + 1, "no_progress").await? {
                        return Ok(self.with_summary(final_));
                    }
                    self.history_push(json!({"step": turn, "phase": "source", "ok": false, "reason": Reason::SourceCreationRequired.as_str()}));
                    return Ok(self.with_summary(self.stop_result(Reason::CorrectionLimit.as_str())));
                }
                if idle == NO_PROGRESS_TURNS - 2 && self.rule(Family::StopRules) && self.rule(Family::HostNotes) {
                    self.host_note(&format!("Your last {idle} turns changed nothing: every call was refused or repeated a call whose result you already have. After two more such turns the job ends and delivers the files as they are. Make a different call that moves the work on, or call finish."));
                }
            }
        }
        if let Some(final_) = self.finish_at_limit(h, max_turns + 1, "turn_limit").await? {
            return Ok(self.with_summary(final_));
        }
        Ok(self.with_summary(self.stop_result(Reason::TurnLimit.as_str())))
    }
}


#[cfg(test)]
mod helper_tests;
#[cfg(test)]
mod delivered_tests;
#[cfg(test)]
mod document_window_tests;
