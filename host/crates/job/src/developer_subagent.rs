//! Port of `delegate` (scripts/developer_subagent.py, 2026-10-26, founder): Arc hands one focused
//! job to a subagent with a fresh, short context.
//!
//! Small local models degrade as the conversation grows. A subagent starts from its own short
//! instruction and the task Arc wrote, works with a restricted tool set for a bounded number of
//! turns, and returns one short result; Arc's context grows by that result only. With one GPU the
//! subagent runs on the job's own model, in turn with Arc, through the job's own tool execution
//! (same sandbox, same guarded writer). It can never finish the job, ask the person or delegate
//! again. Off by default (`ToolLoopJob.delegate`), as in Python.

use crate::refusals::{refusal, Reason};
use crate::developer_job::{Generator, Host, Job};
use crate::pyshared::Fut;
use crate::developer_tools as dt;
use crate::jobs_host::{JobError, Scope, JR};
use crate::jobs_py::{self as py, dict, get, s};
use pycompat::text;
use serde_json::{json, Map, Value};
use std::sync::OnceLock;

/// Only the person's current instruction can narrow the job's delegation
/// switch. Ignore examples, quoted labels and code, as in the request router.
pub(crate) fn declined(request: &str) -> bool {
    let current = earendel_core::developer_intent::after_follow(request);
    let text = earendel_core::rea_intent::rea_unquoted(current).to_lowercase();
    pycompat::pyre!(concat!(
        r"\b(?:non\s+(?:delegare|usare\s+(?:sotto|sub)?agenti)|senza\s+(?:delegare|(?:sotto|sub)?agenti)|",
        r"(?:do\s+not|don['’]t)\s+(?:delegate|use\s+(?:any\s+)?(?:sub)?agents)|",
        r"(?:without|no)\s+(?:sub)?agents|without\s+delegat(?:ing|ion))\b"
    )).is_search(&text)
}

pub const KINDS: [(&str, &[&str]); 4] = [
    ("explore", &["list_files", "read_file", "search_files", "view_image", "query_table", "read_skill"]),
    ("diagnose", &["list_files", "read_file", "search_files", "view_image", "query_table", "read_skill", "run_check", "run_command"]),
    ("experiment", &["list_files", "read_file", "search_files", "view_image", "query_table", "read_skill", "run_check", "run_command", "write_file", "apply_edit", "notebook_edit"]),
    // Rust only (2026-10-30, founder): a builder owns one part, in its own copy of the project;
    // its changes are kept when the part's check passes (developer_builder.rs).
    ("build", &["list_files", "read_file", "search_files", "view_image", "query_table", "read_skill", "run_check", "run_command", "write_file", "apply_edit", "notebook_edit", "delete_file"]),
];
pub const MAX_TURNS: i64 = 10;
pub const MAX_CALLS_PER_TURN: usize = 4;
pub const DELEGATIONS_PER_JOB: i64 = 6;
pub const TASK_CHARS: usize = 2000;
/// A report's length: about 2,000 tokens, still a small share of Arc's context (a tool result may be
/// 128 KiB); 2,000 characters until 2026-11-29 cut a builder's account of its part.
pub const RESULT_CHARS: usize = 8000;
/// The subagent's whole conversation for a model served with a 64K context, where Arc's own view is
/// 144 KiB; it grows with the served context as Arc's view does ([`Subagent::budget`]). Past it, one
/// last turn may only report.
pub const CONTEXT_BYTES: usize = 64 * 1024;
/// History: a subagent turn wrote at most 8,192 tokens; since 2026-11-29 (founder) it writes up to its
/// model's maximum, the served context. Kept for the frozen bridge's state table.
pub const OUTPUT_TOKENS: i64 = 8192;
pub const THINK_BUDGET_BYTES: i64 = 8 * 1024;
/// History: a delegation's wall clock (15 minutes, then an hour from Settings › Models › Helpers,
/// 5-60 minutes). Since 2026-11-29 (founder: no time cap cuts a slow model) a helper, like a builder,
/// is bounded by its turns, its conversation and the person's Stop, never by time. Kept for the
/// frozen bridge's state table.
pub const WALL_LIMIT_S: f64 = 3600.0;
/// `ARGUMENTS`: (required, optional) of the delegate call.
pub const ARGUMENTS: (&[&str], &[&str]) = (&["task"], &["kind", "files", "check"]);

pub const RULES: [(&str, &str); 4] = [
    ("explore", "You only read: you cannot change files or run programs."),
    ("diagnose", "You can read, run checks and run commands. Do not change source files: no command that writes or deletes them."),
    ("experiment", "You can write and edit files and run them to test an idea. Work in this temporary copy. It is discarded after the experiment. Report what you learned."),
    ("build", "You build one part of the project in your own copy of it: write the code of your part, only in the files listed in <part>, run its check yourself, and report what you built. When the part's check passes, your files are merged into the project."),
];
pub const INSTRUCTION: &str = include_str!("jobs_texts/subagent_instruction.txt");

/// `TOOL`: the delegate entry of Arc's tool table.
pub fn tool() -> &'static Value {
    static CELL: OnceLock<Value> = OnceLock::new();
    CELL.get_or_init(|| serde_json::from_str(include_str!("jobs_texts/subagent_tool.json")).expect("tool"))
}

/// `REPORT`: the subagent's only way to end.
pub fn report() -> &'static Value {
    static CELL: OnceLock<Value> = OnceLock::new();
    CELL.get_or_init(|| serde_json::from_str(include_str!("jobs_texts/subagent_report.json")).expect("report"))
}

fn allowed(kind: &str) -> &'static [&'static str] {
    KINDS.iter().find(|(k, _)| *k == kind).map(|(_, a)| *a).unwrap_or(&[])
}

fn rule(kind: &str) -> &'static str {
    RULES.iter().find(|(k, _)| *k == kind).map(|(_, r)| *r).unwrap_or("")
}

fn kind_names() -> Value {
    Value::Array(KINDS.iter().map(|(k, _)| s(k)).collect())
}

/// The constants the differential compares with the Python module (tests/rust_port/jobs/texts_diff.py).
pub fn constants() -> Value {
    dict(vec![
        ("KINDS", Value::Object(KINDS.iter().map(|(k, a)| (k.to_string(), json!(a))).collect())),
        ("RULES", Value::Object(RULES.iter().map(|(k, r)| (k.to_string(), s(r))).collect())),
        ("MAX_TURNS", json!(MAX_TURNS)),
        ("MAX_CALLS_PER_TURN", json!(MAX_CALLS_PER_TURN)),
        ("DELEGATIONS_PER_JOB", json!(DELEGATIONS_PER_JOB)),
        ("TASK_CHARS", json!(TASK_CHARS)),
        ("RESULT_CHARS", json!(RESULT_CHARS)),
        ("CONTEXT_BYTES", json!(CONTEXT_BYTES)),
        ("OUTPUT_TOKENS", json!(OUTPUT_TOKENS)),
        ("THINK_BUDGET_BYTES", json!(THINK_BUDGET_BYTES)),
        ("WALL_LIMIT_S", json!(WALL_LIMIT_S as i64)),
        ("ARGUMENTS", json!([ARGUMENTS.0, ARGUMENTS.1])),
        ("INSTRUCTION", s(INSTRUCTION)),
        ("TOOL", tool().clone()),
        ("REPORT", report().clone()),
    ])
}

/// `len(json.dumps(messages, ensure_ascii=False).encode())`.
fn size(messages: &[Value]) -> JR<usize> {
    Ok(py::dumps_utf8(&Value::Array(messages.to_vec()))?.len())
}

/// Run one subagent for Arc's delegate call; returns the bounded result Arc sees.
pub async fn delegate(job: &Job, h: &Host<'_>, arguments: &Value, turn: i64) -> JR<Value> {
    if !job.a().delegate {
        return Ok(Reason::DelegateDisabled.without_detail());
    }
    let task = text::strip(&py::str_of(py::idx(arguments, "task")?)).to_string();
    let kind = get(arguments, "kind");
    let kind = if py::truthy(kind) { py::str_of(kind) } else { "explore".to_string() };
    if !KINDS.iter().any(|(k, _)| *k == kind) {
        return Ok(Reason::UnknownKind.with_fields([("kinds", kind_names())]));
    }
    if task.is_empty() {
        return Ok(Reason::EmptyTask.without_detail());
    }
    if text::len(&task) > TASK_CHARS {
        return Ok(Reason::TaskTooLong.with_fields([("limit", json!(TASK_CHARS))]));
    }
    let delegations = job.with_state(|st| {
        st.tl.delegations += 1;
        st.tl.delegations
    });
    if delegations > DELEGATIONS_PER_JOB {
        return Ok(Reason::DelegationLimit.with_fields([("limit", json!(DELEGATIONS_PER_JOB))]));
    }
    if kind == "build" {
        let part = match crate::developer_builder::Part::of(arguments) {
            Ok(part) => part,
            Err(refused) => return Ok(refused),
        };
        return crate::developer_builder::build(job, h, task, part, turn).await;
    }
    // The Agenti panel lists the subagent from here (agent_board.rs); the person may stop it.
    let model = job.with_state(|st| py::str_of(&st.model));
    let agent = job.board().open(&kind, &task, &model);
    job.live(h, "step", &format!("Delego ({kind}): {}", text::head(&task, 120)));
    let result = run_helper(job, h, task, &kind, turn, &agent).await;
    if let Err(error) = &result {
        agent.close(Err(error.message()));
    }
    result
}

/// Own one disposable directory. Anchor deletion to the original parent and
/// verify the leaf's identity, including on an error or a dropped future.
struct Draft {
    parent: std::os::fd::OwnedFd,
    name: String,
    identity: (u64, u64),
}

impl Draft {
    fn reserve(root: &std::path::Path, relative: &str) -> JR<Self> {
        use rustix::fs::{mkdirat, statat, AtFlags, Mode};
        earendel_sandbox::fsops::Root::from_resolved(root.to_owned()).parent(relative, true, true, |dir, name| {
            let parent = rustix::io::dup(dir)?;
            mkdirat(dir, name, Mode::from_bits_truncate(0o700))?;
            let st = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
            Ok(Self { parent, name: name.into(), identity: (st.st_dev as u64, st.st_ino as u64) })
        }).map_err(|_| JobError::raise("WorkspaceError", "experiment_copy_unavailable"))
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        use rustix::fs::{statat, AtFlags};
        use std::os::fd::AsFd;
        let dir = self.parent.as_fd();
        if let Ok(st) = statat(dir, self.name.as_str(), AtFlags::SYMLINK_NOFOLLOW) {
            if (st.st_dev as u64, st.st_ino as u64) == self.identity {
                let _ = earendel_sandbox::files::remove_tree_at(dir, self.name.as_str());
            }
        }
    }
}

async fn run_helper(job: &Job, h: &Host<'_>, task: String, kind: &str, turn: i64, agent: &crate::agent_board::Agent) -> JR<Value> {
    use crate::developer_builder::{digests, on, snapshot, PARTS_DIR};
    use std::path::Path;
    // Keep the reservation outside the clone itself: an unsupported APFS
    // clone may recreate its own destination during a file-by-file fallback.
    let draft;
    let copy_root;
    let copy = if kind == "experiment" {
        let Some(root) = h.workspace.root()? else {
            let refused = Reason::BuilderUnavailable.without_detail();
            agent.close(Ok(&refused));
            return Ok(refused);
        };
        let relative = format!("{PARTS_DIR}/experiment-{}", crate::journal::new_job_id());
        let root = Path::new(&root);
        draft = h.workspace.has("clone_into").then(|| Draft::reserve(root, &relative)).transpose()?;
        copy_root = root.join(relative).join("project");
        let cloned = h.workspace.clone_into(&copy_root)?;
        let copy = h.workspace.open_fresh(&copy_root).await?;
        if draft.is_some() && copy.root()?.as_deref().map(Path::new) != Some(copy_root.as_path()) {
            return Err(JobError::raise("WorkspaceError", "experiment_copy_mismatch"));
        }
        if cloned.is_none() {
            for (path, content) in snapshot(h.workspace)? {
                copy.write_file(&s(&path), &content)?;
            }
        }
        Some(copy)
    } else {
        None
    };
    let before = copy.as_deref().map(digests).transpose()?;
    let child = copy.as_deref().map(|ws| on(h, ws));
    let mut run = Subagent::new(job, child.as_ref().unwrap_or(h), task, kind, turn, agent.clone());
    let outcome = run.work().await?;
    // Keep the existing wire field. These changes disappear with the draft.
    // Never replay a baseline into the live project or touch its undo stack.
    let restored = if let Some(before) = before {
        let after = digests(run.h.workspace)?;
        let paths = before.keys().chain(after.keys()).filter(|p| before.get(*p) != after.get(*p));
        json!(paths.collect::<std::collections::BTreeSet<_>>())
    } else {
        json!([])
    };
    agent.close(Ok(&outcome));
    let mut row = dict(vec![
        ("step", json!(turn)),
        ("phase", s("delegate")),
        ("kind", s(&kind)),
        ("turns", json!(run.turns)),
        ("ok", get(&outcome, "ok").clone()),
    ]);
    for key in ["reason", "budget_reached"] {
        if py::has(&outcome, key) {
            py::set(&mut row, key, outcome[key].clone());
        }
    }
    if py::truthy(&restored) {
        py::set(&mut row, "restored", restored.clone());
    }
    job.history_push(row);
    let mut result = outcome;
    if run.investigating {
        py::set(&mut result, "host_observations", Value::Array(run.observations));
        if let Some(report) = result.as_object_mut().and_then(|r| r.remove("result")) {
            py::set(&mut result, "untrusted_evidence", report);
        }
    }
    py::set(&mut result, "kind", s(&kind));
    py::set(&mut result, "turns", json!(run.turns));
    if py::truthy(&restored) {
        py::set(&mut result, "restored", restored);
    }
    Ok(result)
}

/// The subagent's generator: `job.chat(model, view, tools, timeout=..., think=..., ...)`.
struct SubagentGenerator<'a> {
    job: &'a Job,
    h: &'a Host<'a>,
    tools: Value,
    think: Value,
    /// Whether the person's level for the job may set this turn's thinking.
    may_choose: bool,
}

impl Generator for SubagentGenerator<'_> {
    fn generate<'a>(&'a self, model: Value, messages: Value, timeout: Value, scope: Scope) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            // The window this model is served at, as Arc's own turn sends (tool_loop.rs ActorGenerator).
            let num_ctx = self.job.with_state(|st| st.tl.cfg.num_ctx_for(model.as_str().unwrap_or("")));
            let mut kwargs = Map::new();
            kwargs.insert("timeout".into(), timeout);
            let level = self.job.with_state(|st| st.tl.cfg.think_level.clone());
            // The person's level for this job reaches its subagents too, on a turn that would think.
            let chosen = level.as_deref().filter(|_| self.may_choose).and_then(crate::developer_tools::chosen_thinking);
            let think = chosen.unwrap_or_else(|| self.think.clone());
            kwargs.insert("think".into(), think);
            // The model's maximum output, no stop on its thinking (founder, 2026-11-29); helpers turned
            // off in Sotto-agenti do not think at all (`think` false).
            kwargs.insert("num_predict".into(), json!(num_ctx));
            kwargs.insert("num_ctx".into(), json!(num_ctx));
            kwargs.insert("model_sampling".into(), json!(true));
            match self.h.chat {
                Some(chat) => chat.call(vec![model, messages, self.tools.clone()], kwargs, scope).await,
                None => Err(JobError::raise("TypeError", "'NoneType' object is not callable")),
            }
        })
    }
}

/// A lost stream is not a report. A worker that already ran project code
/// cannot be replaced without risking a second execution of that code.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum BuilderCut {
    ReturnDraft,
    CanHandoff,
}

pub(crate) struct Subagent<'a> {
    job: &'a Job,
    h: &'a Host<'a>,
    task: String,
    kind: String,
    parent_turn: i64,
    pub(crate) turns: i64,
    agent: crate::agent_board::Agent,
    /// A builder's part: the files it may change and its check, shown in its opening.
    part: Option<crate::developer_builder::Part>,
    /// The part's check as the host last ran it when the builder reported (its tool result).
    pub(crate) checked: Option<Value>,
    pub(crate) cut: Option<BuilderCut>,
    /// Reports the host sent back because the part's check failed.
    check_retries: usize,
    /// Capture the assignment once. A queued correction cannot widen its permissions.
    investigating: bool,
    observations: Vec<Value>,
}

/// What Arc receives when the person stopped the subagent from the Agenti panel.
pub(crate) fn stopped(job: &Job, h: &Host<'_>) -> Value {
    job.live(h, "step", "  aiuto fermato dalla persona");
    Reason::StoppedByPerson.with_fields([("detail", s(crate::agent_board::STOPPED_DETAIL))])
}

impl<'a> Subagent<'a> {
    pub(crate) fn new(job: &'a Job, h: &'a Host<'a>, task: String, kind: &str, parent_turn: i64, agent: crate::agent_board::Agent) -> Subagent<'a> {
        let investigating = matches!(kind, "explore" | "diagnose")
            && job.with_state(|st| st.tl.combined_checks.first().is_some_and(|c| c["investigation"] == kind));
        Subagent { job, h, task, kind: kind.to_string(), parent_turn, turns: 0, agent, part: None,
            checked: None, cut: None, check_retries: 0, investigating, observations: Vec::new() }
    }

    pub(crate) fn with_part(mut self, part: crate::developer_builder::Part) -> Subagent<'a> {
        self.part = Some(part);
        self
    }

    fn allowed(&self) -> &'static [&'static str] {
        if self.investigating {
            return if self.kind == "diagnose" {
                &["list_files", "read_file", "search_files", "run_check"]
            } else {
                &["list_files", "read_file", "search_files"]
            };
        }
        if self.part.is_some() && self.job.with_state(|st| !st.tl.combined_checks.is_empty()) {
            // The host runs the assigned profile. No shell, deletion, or second
            // delegation from a work unit created by the automatic planner.
            return &["list_files", "read_file", "search_files", "write_file", "apply_edit"];
        }
        allowed(&self.kind)
    }

    /// Turns and conversation bytes: a builder writes a part, so it gets more. The conversation grows
    /// with the model's view as Arc's does (the bases are set for a 64K context); a builder's never
    /// exceeds Arc's own view. No wall clock (founder, 2026-11-29: no time cap cuts a slow model):
    /// turns, the conversation and the person's Stop bound every helper.
    pub(crate) fn budget(&self) -> (i64, usize) {
        self.job.with_state(|st| {
            let cfg = &st.tl.cfg;
            let view = cfg.view_bytes_for(st.model.as_str().unwrap_or(""));
            let scaled = |base: usize| (base as u128 * view as u128 / dt::TOOL_CONTEXT_BYTES as u128) as usize;
            match self.part {
                // Settings › Helpers raise a builder's steps too.
                Some(_) => (crate::developer_builder::BUILD_TURNS.max(cfg.subagent_turns), scaled(crate::developer_builder::BUILD_CONTEXT_BYTES).min(view)),
                // Impostazioni › Modelli › Sotto-agenti: the steps the person chose (today's by default).
                None => (cfg.subagent_turns, scaled(CONTEXT_BYTES)),
            }
        })
    }

    fn tools(&self) -> Value {
        let offered = match (self.job.a().shell, self.h.workspace.terminal().as_str()) {
            (false, _) => dt::no_shell_tools(),
            (true, "open") => dt::open_tools(),
            (true, _) => dt::tools(),
        };
        let mut out: Vec<Value> = py::list(offered)
            .iter()
            .filter(|tool| tool["function"]["name"].as_str().is_some_and(|n| self.allowed().contains(&n) && (n != dt::VIEW_IMAGE || self.job.a().vision)))
            .cloned()
            .collect();
        // A helper must finish its own command before reporting. Only the
        // parent owns process handles, so omit the parent's options entirely.
        if let Some(run) = out.iter_mut().find(|t| t["function"]["name"] == "run_command") {
            if let Some(properties) = run["function"]["parameters"]["properties"].as_object_mut() {
                for key in ["background", "alongside", "interactive"] {
                    properties.remove(key);
                }
            }
        }
        if self.investigating {
            if let Some(check) = out.iter_mut().find(|t| t["function"]["name"] == "run_check") {
                check["function"]["description"] = json!("Check syntax of current project sources.");
                check["function"]["parameters"]["properties"] = json!({
                    "profile":{"type":"string","enum":["python_check","node_check"]},
                    "path":{"type":"string"}
                });
            }
        }
        out.push(report().clone());
        Value::Array(out)
    }

    fn opening(&self) -> JR<Vec<Value>> {
        let (place, network) = crate::developer_tools::subagent_place(&self.h.workspace.terminal());
        let system = INSTRUCTION
            .replace("{place}", place)
            .replace("{network}", network)
            .replace("{rule}", if self.investigating && self.kind == "diagnose" {
                "Read sources. Only python_check and node_check syntax checks on current files are allowed. Never run project code."
            } else { rule(&self.kind) })
            .replace("{calls}", &MAX_CALLS_PER_TURN.to_string())
            .replace("{reads}", &crate::developer_tools::MAX_READS_PER_TURN.to_string())
            .replace("{turns}", &(self.budget().0 - self.turns).to_string())
            .replace("{chars}", &RESULT_CHARS.to_string());
        let mut files = Vec::new();
        for row in py::list(&self.h.workspace.list_files()?) {
            files.push(format!("- {} ({} bytes)", py::str_of(py::idx(row, "path")?), py::str_of(py::idx(row, "bytes")?)));
        }
        let files = files.join("\n");
        let mut parts = vec![
            format!("<task>\n{}\n</task>", self.task),
            format!("<files>\n{}\n</files>", if files.is_empty() { "(none)" } else { &files }),
        ];
        if let Some(part) = &self.part {
            parts.push(part.opening(self.h.workspace.terminal() == "open"));
            if self.turns > 0 {
                parts.push("A previous worker was interrupted before any check. Read the drafts in this private copy and continue from them. Do not replay completed changes.".into());
            }
            if !self.allowed().contains(&"run_check") {
                parts.push("Read existing sources before editing. Write only your named files, including the tests. Call report to run your assigned check; the host returns failures for repair. Name the public interfaces for integration.".into());
            }
        }
        if self.allowed().contains(&"run_command") && self.h.workspace.has("commands") {
            let commands = self.h.workspace.commands()?;
            let commands = get(&commands, "commands");
            let installed: Vec<&str> = match py::plain_dict(commands) {
                Some(m) => m.iter().filter(|(_, ok)| py::truthy(ok)).map(|(n, _)| n.as_str()).collect(),
                None => Vec::new(),
            };
            let installed = installed.join(", ");
            parts.push(format!("<commands>installed: {}</commands>", if installed.is_empty() { "none" } else { &installed }));
        }
        Ok(vec![dict(vec![("role", s("system")), ("content", s(&system))]), dict(vec![("role", s("user")), ("content", s(&parts.join("\n")))])])
    }

    /// The part's check, run by the host in the builder's copy, as the builder's own step.
    async fn run_part_check(&self, part: &crate::developer_builder::Part) -> JR<Value> {
        let (name, arguments) = part.call();
        self.agent.step(name, &arguments, self.job.journal().map(|j| j.last_seq() + 1));
        let (result, _) = self.job.call_tool_for_helper(self.h, name, &arguments, self.parent_turn).await?;
        Ok(result.unwrap_or(Value::Null))
    }

    pub(crate) async fn work(&mut self) -> JR<Value> {
        let job = self.job;
        let h = self.h;
        let mut messages = self.opening()?;
        let model = job.with_state(|st| st.model.clone());
        let thinks = match h.thinking_supported {
            Some(f) => f.call(vec![model.clone()], Map::new(), Scope::default()).await?,
            None => json!(h.transport.thinking_supported(&model).await?),
        };
        let (max_turns, context_bytes) = self.budget();
        let mut budget: Option<&str> = None;
        // Replies in a row with neither a tool call nor a word (developer_tools::NO_TOOL_STREAK_LIMIT).
        let mut empty_streak = 0;
        loop {
            if self.agent.stop_asked() {
                return Ok(stopped(job, h));
            }
            if budget.is_none() {
                if self.turns >= max_turns {
                    budget = Some("turns");
                } else if size(&messages)? > context_bytes {
                    budget = Some("context");
                }
                if let Some(reached) = budget {
                    let label = if reached == "turns" { "turn" } else { reached };
                    messages.push(dict(vec![
                        ("role", s("user")),
                        ("content", s(&format!("Your {label} budget is used up. Call report now with what you found and what you could not establish."))),
                    ]));
                } else if max_turns - self.turns == 2 && self.turns > 0 {
                    // As the main loop warns at 10 and 3 turns left: the helper plans its last steps.
                    messages.push(dict(vec![
                        ("role", s("user")),
                        ("content", s("2 turns are left, this one included: finish the most important step now, and call report by your last turn with what you found and what you could not establish.")),
                    ]));
                }
            }
            let forced = budget.is_some();
            // thinks and not forced
            // Sotto-agenti › Ragionamento «Spento» (no budget): the subagent answers without thinking.
            let off = job.with_state(|st| st.tl.cfg.subagent_think_bytes) == 0;
            let think = if py::truthy(&thinks) { json!(!forced && !off) } else { thinks.clone() };
            let tools = if forced { json!([report().clone()]) } else { self.tools() };
            // The person's level for the job applies unless this turn must report or helpers were
            // turned off (Sotto-agenti › Spento).
            let generator = SubagentGenerator { job, h, tools, think, may_choose: !forced && !off };
            self.turns += 1;
            self.agent.working();
            // A stop from the panel drops the model call at once.
            let generated = tokio::select! {
                biased;
                _ = self.agent.stopped() => return Ok(stopped(job, h)),
                generated = job.generation(h, &generator, Value::Array(messages.clone())) => generated,
            };
            let reply = match generated.and_then(py::unpack2) {
                Ok((reply, _)) => reply,
                Err(error) if error.is("TimeoutError") => {
                    if error.message() == "developer_deadline" {
                        return Err(error);
                    }
                    return Ok(refusal(&format!("subagent_{}", py::or(error.message(), "timeout")), []));
                }
                Err(error) if error.is("ValueError") => {
                    if ["project_context_too_large", "host_support_changed"].contains(&error.message()) {
                        return Err(error);
                    }
                    if self.part.is_some() && !self.allowed().contains(&"run_check")
                        && matches!(error.message(), "local_model_truncated" | "local_model_incomplete")
                        && !model.as_str().is_some_and(|m| m.starts_with("cloud/")) {
                        self.cut = Some(if !forced && self.turns < max_turns && self.check_retries == 0
                            && job.with_state(|st| st.tl.cfg.generation_retries > 0) {
                            BuilderCut::CanHandoff
                        } else {
                            BuilderCut::ReturnDraft
                        });
                    }
                    return Ok(refusal(&format!("subagent_{}", error.message()), []));
                }
                Err(error) => return Err(error),
            };
            let calls_value = get(&reply, "tool_calls");
            let calls: Vec<Value> = if py::truthy(calls_value) { py::list(calls_value).to_vec() } else { Vec::new() };
            let reported = calls.iter().find(|c| {
                let function = get(c, "function");
                py::truthy(function) && get(function, "name").as_str() == Some("report")
            });
            if let Some(reported) = reported {
                if self.agent.stop_asked() {
                    return Ok(stopped(job, h));
                }
                let arguments = get(&reported["function"], "arguments");
                let arguments = if py::truthy(arguments) { arguments.clone() } else { json!({}) };
                // A builder's report counts only once its part's check passes: the host runs it in the
                // copy, and a failure goes back to the builder (live test 2026-10-30: every part failed
                // a check its builder never saw, and Arc rewrote the parts itself).
                if let Some(part) = self.part.clone() {
                    let checked = self.run_part_check(&part).await?;
                    if self.agent.stop_asked() {
                        return Ok(stopped(job, h));
                    }
                    let passed = checked.get("ok") == Some(&json!(true));
                    if !passed && budget.is_none() && self.check_retries < crate::developer_builder::CHECK_RETRIES {
                        self.check_retries += 1;
                        let content = get(&reply, "content");
                        messages.push(dict(vec![
                            ("role", s("assistant")),
                            ("content", if py::truthy(content) { content.clone() } else { s("") }),
                            ("tool_calls", Value::Array(vec![reported.clone()])),
                        ]));
                        let feedback = crate::developer_builder::check_feedback(&part, &checked, h.workspace.terminal() == "open");
                        let content = crate::developer_tools::model_tool_result("report", &feedback)?;
                        messages.push(dict(vec![("role", s("tool")), ("tool_name", s("report")), ("content", s(&content))]));
                        continue;
                    }
                    self.checked = Some(checked);
                }
                return Ok(answer(&arguments, budget));
            }
            if calls.is_empty() {
                let content = get(&reply, "content");
                let content = if py::truthy(content) { py::str_of(content) } else { String::new() };
                let content = text::strip(&content);
                if !content.is_empty() {
                    return Ok(answer(&dict(vec![("result", s(content))]), budget));
                }
                if forced {
                    return Ok(Reason::SubagentNoReport.with_fields([("detail", s("The helper stopped without a report or a word."))]));
                }
                // Audit 2026-11-29: empty replies went on until the turns ran out. After the job's own
                // streak limit the helper is asked for its report at once, as at a budget; a builder's
                // files then go to its part's check either way.
                empty_streak += 1;
                if empty_streak >= job.tcfg_no_tool_streak() {
                    budget = Some("no_tool_calls");
                    messages.push(dict(vec![("role", s("user")), ("content", s(&format!("You replied {empty_streak} times without a tool call or a word. Call report now with what you found and what you could not establish.")))]));
                    continue;
                }
                messages.push(dict(vec![("role", s("user")), ("content", s("No tool was called. Continue, or call report."))]));
                continue;
            }
            empty_streak = 0;
            if forced {
                return Ok(Reason::SubagentNoReport.without_detail());
            }
            let content = get(&reply, "content");
            let mut assistant = dict(vec![
                ("role", s("assistant")),
                ("content", if py::truthy(content) { content.clone() } else { s("") }),
                ("tool_calls", Value::Array(calls.clone())),
            ]);
            if py::truthy(get(&reply, "thinking")) {
                py::set(&mut assistant, "thinking", reply["thinking"].clone());
            }
            messages.push(assistant);
            let (mut reads, mut actions) = (0, 0);
            for item in calls.iter() {
                if self.agent.stop_asked() {
                    return Ok(stopped(job, h));
                }
                // (item.get('function') or {}).get('name', '')
                let function = get(item, "function");
                let tool_name = if py::truthy(function) && py::has(function, "name") { function["name"].clone() } else { s("") };
                let read = tool_name.as_str().is_some_and(crate::developer_tools::is_read_tool);
                let (count, cap) = if read { (&mut reads, crate::developer_tools::MAX_READS_PER_TURN) } else { (&mut actions, MAX_CALLS_PER_TURN) };
                *count += 1;
                let result = self.execute(item, *count <= cap).await?;
                // Distinguish the host's record from claims in the report. Never
                // copy source or command output into this bounded list.
                if self.investigating && self.observations.len() < 12 {
                    let mut fact = json!({"tool":text::head(tool_name.as_str().unwrap_or(""), 40)});
                    for key in ["ok", "reason", "profile", "exit_code", "path"] {
                        if let Some(v) = result.get(key) {
                            fact[key] = v.as_str().map_or_else(|| v.clone(), |value| s(text::head(value, 160)));
                        }
                    }
                    self.observations.push(fact);
                }
                let content = crate::developer_tools::model_tool_result(tool_name.as_str().unwrap_or(""), &result)?;
                messages.push(dict(vec![("role", s("tool")), ("tool_name", tool_name), ("content", s(&content))]));
            }
        }
    }

    /// `runs`: whether this call is among those a turn runs (reads beside the actions, as in Arc's turn).
    pub(crate) async fn execute(&self, item: &Value, runs: bool) -> JR<Value> {
        let function = if py::is_dict(item) { get(item, "function").clone() } else { Value::Null };
        let name = if py::is_dict(&function) { get(&function, "name").clone() } else { s("") };
        if !runs {
            return Ok(Reason::NotExecuted.with_fields([("detail", s(&format!(
                "Not run: a turn runs at most {MAX_CALLS_PER_TURN} calls that change or run something and {} reads. Send it again next turn if you still need it.",
                crate::developer_tools::MAX_READS_PER_TURN
            )))]));
        }
        let name = match name.as_str() {
            Some(n) if self.allowed().contains(&n) => n.to_string(),
            _ => {
                // The tools this helper is offered (view_image only with vision), report last.
                let tools: Vec<Value> = py::list(&self.tools()).iter().map(|tool| tool["function"]["name"].clone()).collect();
                return Ok(Reason::NotAllowedForSubagent.with_fields([("tools", Value::Array(tools))]));
            }
        };
        let raw = if py::has(&function, "arguments") { get(&function, "arguments").clone() } else { json!({}) };
        let arguments = match self.job.tool_arguments(&name, &raw) {
            Ok(arguments) => arguments,
            Err(error) if error.is("ValueError") => {
                // The same result the job's own turn reads: what was wrong and what to send.
                let mut refused = self.job.argument_refusal(&name, &error);
                py::set(&mut refused, "tools", Value::Array(self.allowed().iter().map(|n| s(n)).collect()));
                return Ok(refused);
            }
            Err(error) => return Err(error),
        };
        // Some check profiles run arbitrary project code. "previous" swaps the
        // working tree. Neither belongs in a pre-edit investigation.
        if name == "run_check" && self.investigating
            && (!matches!(arguments["profile"].as_str(), Some("python_check" | "node_check"))
                || arguments.get("on").is_some_and(|on| on != "current"))
        {
            return Ok(Reason::NotAllowedForSubagent.with_detail("Only python_check and node_check on current files."));
        }
        // A background command belongs to Arc's own turns: a helper's would outlive its report.
        if name == "run_command" && py::flag(get(&arguments, "background")) {
            return Ok(Reason::BackgroundNotForSubagent.without_detail());
        }
        if let Some(part) = &self.part {
            if let Some(refused) = part.refuse_outside(&name, &arguments) {
                return Ok(refused);
            }
        }
        // Every subagent records its own steps: several may work at once (agent_board.rs).
        self.agent.step(&name, &arguments, self.job.journal().map(|j| j.last_seq() + 1));
        let (result, _) = self.job.call_tool_for_helper(self.h, &name, &arguments, self.parent_turn).await?;
        self.job.live(self.h, "step", &format!("  aiuto · {name}"));
        Ok(result.unwrap_or(Value::Null))
    }
}

fn answer(arguments: &Value, budget: Option<&str>) -> Value {
    let mut found = if py::is_dict(arguments) { get(arguments, "result").clone() } else { Value::Null };
    if let Some(raw) = py::text_of(arguments) {
        // json.loads(arguments).get('result'), or the text itself when that is not a dict
        found = match serde_json::from_str::<Value>(&raw) {
            Ok(Value::Object(m)) => m.get("result").cloned().unwrap_or(Value::Null),
            _ => arguments.clone(),
        };
    }
    let text_value = match py::text_of(&found) {
        Some(t) if !text::strip(&t).is_empty() => text::strip(&t).to_string(),
        _ => return Reason::SubagentEmptyReport.without_detail(),
    };
    let mut out = dict(vec![("ok", json!(true)), ("result", s(text::head(&text_value, RESULT_CHARS)))]);
    if text::len(&text_value) > RESULT_CHARS {
        py::set(&mut out, "truncated", json!(true));
    }
    if let Some(reached) = budget {
        py::set(&mut out, "budget_reached", s(reached));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_a_report_given_as_text_or_json_is_bounded() {
        // Revisione 2026-11-29: a builder's account of its part fits (it was cut at 2,000 characters).
        assert!(answer(&json!({ "result": "y".repeat(5000) }), None).get("truncated").is_none());
        let long = "x".repeat(RESULT_CHARS + 5);
        let out = answer(&json!({ "result": long }), Some("turns"));
        assert_eq!(out["result"].as_str().unwrap().len(), RESULT_CHARS);
        assert_eq!((out["truncated"].clone(), out["budget_reached"].clone()), (json!(true), json!("turns")));
        assert_eq!(answer(&json!("{\"result\": \" found it \"}"), None)["result"], json!("found it"));
        assert_eq!(answer(&json!("[1]"), None)["result"], json!("[1]"));
        assert_eq!(answer(&json!({ "result": "  " }), None).to_string(),
        r#"{"ok":false,"reason":"subagent_empty_report"}"#);
    }

    /// final6 live test (2026-10-30): "falle fare in parallelo a più aiutanti" got 0 delegate calls;
    /// the tool read as a way to ask one question, not as the helpers the person asked for.
    #[test]
    fn the_tool_says_it_is_the_helpers_a_person_asks_for() {
        let description = tool()["function"]["description"].as_str().unwrap();
        // Since builders (2026-10-30, founder): the helpers build parts, several in one turn at once.
        assert!(description.contains("the person asks for agents or subagents"), "{description}");
        assert!(description.contains("call delegate once per part in the same turn"), "{description}");
        assert!(description.contains("merges the files into the project when the check passes"), "{description}");
    }

    #[test]
    fn test_each_kind_has_a_rule_and_the_tool_offers_every_kind() {
        for (kind, tools) in KINDS {
            assert!(!rule(kind).is_empty());
            assert!(!tools.contains(&"finish") && !tools.contains(&"delegate"));
        }
        assert_eq!(tool()["function"]["parameters"]["properties"]["kind"]["enum"], kind_names());
        assert!(INSTRUCTION.contains("{rule}") && INSTRUCTION.contains("{turns}"));
    }
}
