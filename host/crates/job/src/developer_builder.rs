//! Builder subagents (2026-10-30, founder: "subagents build parts of the work, in parallel where
//! the machine allows"). Rust only; the Python host is frozen.
//!
//! Arc defines a part with `delegate(task, kind="build", files, check)`: what to build, the files
//! the part may create or change, and the check that proves it. The builder works in its own copy
//! of the project (`.earendel/parts/<id>/`, a fresh workspace with its own sandbox), with the
//! subagent loop of developer_subagent.rs and a larger budget. When it reports, the host runs the
//! part's check in that copy; only a passing part is merged back, and only when none of its files
//! changed in the project since the copy was taken. Otherwise Arc gets a clear refusal:
//! `part_check_failed` with the check's output, `merge_conflict` with the paths, or the reason the
//! builder stopped. A part that is not merged is not thrown away (2026-11-29): the files the builder
//! wrote inside its part, and nobody changed in the project meanwhile, are left in the project and
//! named in `kept`, so Arc finishes from them. An accepted Stop withholds both
//! merges and unfinished drafts. The copy is removed either way.
//!
//! Several build calls in one turn run at the same time, up to the job's `parallel` cap, which the
//! host sets from the engine's free slots and memory ([`run_bounded`], tool_loop.rs).

use crate::refusals::{refusal, Reason};
use earendel_sandbox::check_profile::CheckProfile;
use crate::developer_job::{Host, Job};
use crate::developer_subagent::{stopped as user_stopped, BuilderCut, Subagent};
use crate::jobs_host::{JobError, Workspace, JR};
use crate::jobs_py::{self as py, dict, get, s};
use pycompat::text;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::Poll;

/// A builder's turns, or the helpers' steps from Settings when the person set more. No wall clock: a
/// builder is bounded by its turns, its conversation and the person's Stop, never by time (founder,
/// 2026-11-29: no time cap cuts a slow model; a fixed 30 minutes, then an hour, forced a part to report
/// on a 10 tokens/s model). A builder that runs out of budget can leave drafts.
pub const BUILD_TURNS: i64 = 24;
/// A builder reads and writes a part's code: twice an explorer's conversation, for a 64K context;
/// it grows with the served context and never exceeds Arc's own view (`Subagent::budget`).
pub const BUILD_CONTEXT_BYTES: usize = 160 * 1024;
pub const PARTS_DIR: &str = ".earendel/parts";
pub const MAX_PART_FILES: usize = 20;
/// Times a failed part check goes back to its builder before the part is given up.
pub const CHECK_RETRIES: usize = 2;
const CHECK_EXCERPT: usize = 1500;

/// One part as Arc defined it.
#[derive(Debug, Clone)]
pub struct Part {
    /// Files (exact paths) or folders (ending in `/`) the part may create, change or delete.
    pub files: Vec<String>,
    /// `{"profile", "path"}` for run_check, or `{"command"}` for run_command.
    pub check: Value,
}

impl Part {
    /// The part from the delegate call's arguments, or the refusal Arc reads.
    pub fn of(arguments: &Value) -> Result<Part, Value> {
        // A model may send the list or the object as JSON text.
        let decoded = |key: &str| match get(arguments, key) {
            Value::String(t) if t.trim_start().starts_with(['[', '{']) => serde_json::from_str(t).unwrap_or_else(|_| get(arguments, key).clone()),
            other => other.clone(),
        };
        let (files, check) = (decoded("files"), decoded("check"));
        let files: Vec<String> = match &files {
            Value::Array(list) => list.iter().filter_map(Value::as_str).map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect(),
            Value::String(one) => one.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect(),
            _ => Vec::new(),
        };
        if files.is_empty() {
            return Err(Reason::PartFilesRequired.with_fields([("detail", s("A build part lists the files it may create or change, e.g. [\"parser.py\", \"tests/test_parser.py\"]."))]));
        }
        if files.len() > MAX_PART_FILES {
            return Err(Reason::PartTooLarge.with_fields([("limit", json!(MAX_PART_FILES))]));
        }
        if let Some(bad) = files.iter().find(|p| p.starts_with('/') || p.split('/').any(|c| c == ".." || c == ".earendel" || c == "build")) {
            return Err(Reason::PartPathNotAllowed.with_fields([("path", s(bad))]));
        }
        let check = match &check {
            Value::Object(m) if m.get("profile").and_then(Value::as_str).is_some_and(|p| !p.is_empty()) => {
                json!({"profile": m["profile"], "path": m.get("path").cloned().unwrap_or(json!(""))})
            }
            Value::Object(m) if m.get("command").and_then(Value::as_str).is_some_and(|c| !c.trim().is_empty()) => {
                let command = m["command"].as_str().unwrap_or("");
                sandbox_check(command).unwrap_or_else(|| json!({"command": command}))
            }
            Value::String(command) if !command.trim().is_empty() => sandbox_check(command).unwrap_or_else(|| json!({"command": command})),
            _ => {
                return Err(Reason::PartCheckRequired.with_detail(
                    "A build part names the check that proves it: {\"profile\": \"python_test\", \"path\": \"tests\"} or {\"command\": \"python3 main.py sample.txt\"}.",
                ));
            }
        };
        Ok(Part { files, check })
    }

    pub fn allows(&self, path: &str) -> bool {
        self.files.iter().any(|f| if f.ends_with('/') { path.starts_with(f.as_str()) } else { f == path })
    }

    /// What the builder reads about its part.
    pub fn opening(&self, open: bool) -> String {
        let tests = if self.check["profile"] == CheckProfile::PythonTest.as_str() {
            let folder = self.check["path"].as_str().filter(|p| !p.is_empty()).unwrap_or("tests");
            let runner = if open {
                "with pytest when installed in your project venv (python3 -m venv .venv, then .venv/bin/python -m pip install pytest), otherwise with unittest"
            } else {
                "with pytest when it is installed in build/venv (install_package pytest), otherwise with unittest"
            };
            format!("\ntests: write them as test_*.py files in {folder}/ among your files; the check runs them with the project folder on the import path, {runner}")
        } else {
            String::new()
        };
        format!(
            "<part>\nfiles you may create or change: {}\ncheck the host runs before merging: {}{tests}\n</part>",
            self.files.join(", "),
            py::dumps_utf8(&self.check).unwrap_or_default()
        )
    }

    /// A write outside the part never reaches the copy.
    pub fn refuse_outside(&self, tool: &str, arguments: &Value) -> Option<Value> {
        if !["write_file", "apply_edit", "notebook_edit", "delete_file"].contains(&tool) {
            return None;
        }
        let path = get(arguments, "path").as_str().unwrap_or("");
        (!self.allows(path)).then(|| Reason::OutsidePart.with_fields([("path", s(path)), ("files", json!(self.files))]))
    }

    /// A smaller part for a second builder when the first ran out of thinking budget (live test
    /// 2026-10-30, b2): the part's Python sources without its tests, or its first file alone, checked
    /// by compiling them; the files left go back to Arc. None when the part is a single file or not
    /// Python, the only sources the host compiles as a check.
    pub fn smaller(&self) -> Option<(Part, Vec<String>)> {
        if self.files.len() < 2 {
            return None;
        }
        let test = |f: &String| f.to_lowercase().contains("test");
        let mut keep: Vec<String> = self.files.iter().filter(|f| !test(f)).cloned().collect();
        if keep.is_empty() || keep.len() == self.files.len() {
            keep = vec![self.files[0].clone()];
        }
        if !keep.iter().all(|f| f.ends_with(".py")) {
            return None;
        }
        let left: Vec<String> = self.files.iter().filter(|f| !keep.contains(f)).cloned().collect();
        let path = if keep.len() == 1 { keep[0].clone() } else { String::new() };
        Some((Part { files: keep, check: json!({"profile": CheckProfile::PythonCheck, "path": path}) }, left))
    }

    /// The tool call that runs the check, and its arguments.
    pub(crate) fn call(&self) -> (&'static str, Value) {
        match self.check.get("command") {
            Some(command) => ("run_command", json!({"command": command})),
            None => ("run_check", json!({"profile": self.check["profile"], "path": self.check["path"]})),
        }
    }
}

/// A Python test command as the sandbox runs tests: `python3 -m unittest tests.test_x`,
/// `python3 -m unittest discover -s tests` or `python3 -m pytest tests/test_x.py` become the
/// `python_test` profile on that tests folder (live test 2026-10-30: `-m unittest tests.test_x` failed in
/// every part's copy, while the profile runs the same tests). `None` for any other command, and for
/// tests outside a folder (the profile reads a folder).
pub fn sandbox_check(command: &str) -> Option<Value> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let runner = words.iter().position(|w| *w == "unittest" || *w == "pytest")?;
    let python = words.first().is_some_and(|w| w.starts_with("python"));
    let module = runner >= 1 && words[runner - 1] == "-m";
    if !(python && module) {
        return None;
    }
    if words.iter().any(|w| ["&&", "||", ";", "|", ">"].contains(w)) {
        return None;
    }
    let rest = &words[runner + 1..];
    let folder = if let Some(at) = rest.iter().position(|w| *w == "-s" || *w == "--start-directory") {
        rest.get(at + 1).map(|f| f.trim_end_matches('/').to_string())
    } else {
        match rest.iter().find(|w| !w.starts_with('-') && **w != "discover") {
            None => Some("tests".to_string()),
            Some(target) if target.contains('/') => Some(target.rsplit_once('/').map(|(dir, _)| dir.to_string()).unwrap_or_default()),
            Some(target) if !target.ends_with(".py") && target.contains('.') => target.split('.').next().map(str::to_string),
            Some(target) if !target.ends_with(".py") => Some(target.to_string()),
            Some(_) => None,
        }
    }?;
    let clean = !folder.is_empty() && !folder.starts_with('/') && folder.split('/').all(|c| !c.is_empty() && c != ".." && c != ".");
    clean.then(|| json!({"profile": CheckProfile::PythonTest, "path": folder}))
}

/// The check a brief's part is proved by, decided by the host: its test command, else the Python
/// tests folder its files hold (`tests/test_a.py` -> `tests`, `test_a.py` -> the project root), else
/// a plain command (`python3 a.py x`, `node a.js`). `None`: nothing the host can run for it alone.
pub fn part_check(part: &Value, runtime: &str) -> Option<Value> {
    let said = part["check"].as_str().unwrap_or("").trim();
    if let Some(check) = sandbox_check(said) {
        return Some(check);
    }
    let files: Vec<&str> = part["files"].as_array().map(|f| f.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    if runtime == "python" {
        if let Some(test) = files.iter().find(|f| {
            let name = f.rsplit('/').next().unwrap_or(f);
            name.starts_with("test_") && name.ends_with(".py")
        }) {
            let folder = test.rsplit_once('/').map(|(dir, _)| dir.to_string()).unwrap_or_default();
            return Some(json!({"profile": CheckProfile::PythonTest, "path": folder}));
        }
    }
    let runner = ["python3 ", "python ", "node ", "npm ", "cargo ", "go ", "bash ", "sh ", "./"];
    let plain = !said.contains(['&', '|', ';', '>', '`', '$']);
    (plain && runner.iter().any(|r| said.starts_with(r))).then(|| json!({"command": said}))
}

/// Files across the parts from which a plan counts as large: more than four modules with their
/// tests. Below it, helpers that run one after the other cost more than they save.
pub const LARGE_PLAN_FILES: usize = 9;

/// A part that owns the program's entry point (main, __main__, cli, app, index): it connects the
/// other pieces, so it is the main builder's, never a helper's.
pub fn owns_entry_point(part: &Value) -> bool {
    part["files"].as_array().into_iter().flatten().filter_map(Value::as_str).any(|path| {
        let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
        let stem = name.split('.').next().unwrap_or(&name);
        matches!(stem, "main" | "__main__" | "cli" | "app" | "index")
    })
}

/// The brief's parts a helper can build alone: every part but the entry point's.
fn helper_parts(brief: &Value) -> Vec<&Value> {
    brief.get("parts").and_then(Value::as_array).into_iter().flatten().filter(|p| !owns_entry_point(p)).collect()
}

/// Whether splitting this plan among helpers pays (collaudo-unica 2026-11-25: three helpers in a row
/// on one slot, 318 + 318 + 716 s for a small project, 36 minutes in all). At least two pieces a
/// helper can build alone, split by module, and either room to build them at the same time
/// (`parallel` of two or more) or a large plan ([`LARGE_PLAN_FILES`]), where a fresh context per
/// piece is worth the helpers' turn-taking.
pub fn split_pays(brief: &Value, parallel: usize) -> bool {
    let parts = helper_parts(brief);
    if parts.len() < 2 || crate::developer_brief::parts_problem(brief).is_some() {
        return false;
    }
    let files: usize = parts.iter().map(|p| p["files"].as_array().map_or(0, Vec::len)).sum();
    parallel >= 2 || files >= LARGE_PLAN_FILES
}

/// The build calls the host starts itself after the brief (2026-11-01, founder: the orchestrator
/// starts helpers deterministically; on final15 the model ignored `delegate` even for four separate
/// programs): one per part, when the split pays ([`split_pays`]), each one module with its tests
/// ([`crate::developer_brief::parts_problem`]) and each with a check the host can run. `None`: Arc
/// builds alone.
pub fn host_build_calls(brief: &Value, runtime: &str, parallel: usize) -> Option<Vec<Value>> {
    if !split_pays(brief, parallel) {
        return None;
    }
    helper_parts(brief)
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            let check = part_check(p, runtime)?;
            let files = p["files"].as_array().filter(|f| !f.is_empty())?.clone();
            let task = format!("{} Write its sources and its own tests; the main builder writes the entry point and connects the parts.", p["goal"].as_str().unwrap_or("").trim());
            Some(json!({"id": format!("host_part_{}", i + 1), "type": "function", "function": {"name": "delegate", "arguments": {
                "kind": "build", "task": task, "files": files, "check": check}}}))
        })
        .collect()
}

/// The host's proposal when the brief found two or more independent parts (live test 2026-10-30: three
/// separate tools, no helper words, no delegation): each part as a ready build call, all in one turn.
pub fn parts_note(brief: &Value) -> Option<String> {
    parts_note_for(brief, false)
}

/// [`parts_note`]; with `host_builds`, the host starts the helpers itself and Arc integrates.
pub fn parts_note_for(brief: &Value, host_builds: bool) -> Option<String> {
    let parts = brief.get("parts")?.as_array()?;
    if parts.len() < 2 {
        return None;
    }
    let lines: Vec<String> = parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let files: Vec<&str> = p["files"].as_array().map(|f| f.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            let check = p["check"].as_str().filter(|c| !c.is_empty()).unwrap_or("its tests");
            format!("{}. {} (files: {}; check: {})", i + 1, p["goal"].as_str().unwrap_or(""), files.join(", "), check)
        })
        .collect();
    let what = if host_builds {
        "Subagents build these pieces now, at the same time; their results come back to you as delegate results. Then you integrate: write the entry point, connect the pieces, run the checks and finish. A piece whose subagent did not finish you finish yourself: its result says which of its files are already in the project."
    } else {
        "Build them at the same time: in your next turn call delegate with kind build once per piece (task, files, check), then integrate the pieces, run the checks and finish. If you see that they do depend on each other, build them yourself."
    };
    Some(format!(
        "<parts note=\"From the brief: pieces of this request that do not depend on each other.\">\n{}\n{what}\n</parts>",
        lines.join("\n")
    ))
}

/// `files` of a workspace: path to content.
pub(crate) fn snapshot(ws: &dyn Workspace) -> JR<BTreeMap<String, Value>> {
    let mut out = BTreeMap::new();
    for row in py::list(&ws.list_files()?) {
        let path = py::idx(row, "path")?.clone();
        out.insert(py::str_of(&path), ws.read_file(&path)?);
    }
    Ok(out)
}

/// The sources of a workspace: path to the SHA-256 of their content, as its listing gives it (a
/// file is read again only when it changed). Two of them compare like two [`snapshot`]s.
pub(crate) fn digests(ws: &dyn Workspace) -> JR<BTreeMap<String, Value>> {
    let mut out = BTreeMap::new();
    for row in py::list(&ws.list_files()?) {
        out.insert(py::str_of(py::idx(row, "path")?), py::idx(row, "sha256")?.clone());
    }
    Ok(out)
}

/// The content of `paths` in `ws`.
fn contents<'p>(ws: &dyn Workspace, paths: impl IntoIterator<Item = &'p String>) -> JR<BTreeMap<String, Value>> {
    paths.into_iter().map(|path| Ok((path.clone(), ws.read_file(&s(path))?))).collect()
}

/// The same collaborators on another workspace.
pub(crate) fn on<'b>(h: &'b Host<'b>, workspace: &'b dyn Workspace) -> Host<'b> {
    Host {
        workspace,
        cancel: h.cancel,
        generator: h.generator,
        reviewer: h.reviewer,
        chat: h.chat,
        notify: h.notify,
        briefer: h.briefer,
        progress_observer: h.progress_observer,
        live_sink: h.live_sink,
        vision: h.vision,
        review_v2_generate: h.review_v2_generate,
        overrides: h.overrides.clone(),
        engine_probe: h.engine_probe,
        thinking_supported: h.thinking_supported,
        chat_turn_module: h.chat_turn_module,
        chat_turn_default: h.chat_turn_default,
        transport: h.transport,
        web: h.web,
        today: h.today.clone(),
        connectors: h.connectors,
    }
}

/// What a builder reads when its report came back because the part's check failed.
pub fn check_feedback(part: &Part, checked: &Value, open: bool) -> Value {
    let output = excerpt(checked);
    Reason::PartCheckFailed.with_fields([
        ("check", part.check.clone()),
        ("exit_code", get(checked, "exit_code").clone()),
        ("output", s(&output)),
        ("detail", s(&check_detail(part, &output, open))),
    ])
}

/// What the builder reads when its check failed: the usual words, or the cause when it is one a
/// builder cannot guess (live test final17: four parts failed on "NO TESTS RAN" or `import pytest`).
pub fn check_detail(part: &Part, output: &str, open: bool) -> String {
    let folder = part.check["path"].as_str().filter(|p| !p.is_empty()).unwrap_or("tests");
    if output.contains("No module named 'pytest'") {
        let install = if open {
            "Install pytest in your project venv (python3 -m venv .venv, then .venv/bin/python -m pip install pytest)"
        } else {
            "pytest is not in build/venv: install it from the offline mirror (install_package pytest)"
        };
        format!("{install}, or write the tests with unittest (import unittest, classes of unittest.TestCase) in test_*.py files in {folder}/, then call report again.")
    } else if output.contains("NO TESTS RAN") || output.contains("Ran 0 tests") {
        format!("The check found no tests: write test_*.py files in {folder}/ (they are among your files) with unittest.TestCase classes and test_ methods, then call report again.")
    } else {
        "The host ran your part's check in your copy and it failed, so nothing was merged. Fix your part's files until this check passes, then call report again.".to_string()
    }
}

fn excerpt(result: &Value) -> String {
    let joined = format!("{}\n{}", py::str_of(get(result, "stdout")), py::str_of(get(result, "stderr")));
    let joined = joined.trim();
    let chars: Vec<char> = joined.chars().collect();
    chars[chars.len().saturating_sub(CHECK_EXCERPT)..].iter().collect()
}

/// Build one part: copy, work, check, merge. The result is what Arc reads. A builder that ran out of
/// thinking budget is followed by one more on [`Part::smaller`], so the part is not left for Arc to
/// write in a hurry (live test 2026-10-30, b2: the codice fiscale validator Arc then wrote refused
/// valid codes).
pub async fn build(job: &Job, h: &Host<'_>, task: String, part: Part, turn: i64) -> JR<Value> {
    let first = build_once(job, h, task.clone(), part.clone(), turn, false).await?;
    if first.get("reason").and_then(Value::as_str) != Some(BUDGET_REASON)
        || job.with_state(|st| !st.tl.combined_checks.is_empty()) {
        return Ok(first);
    }
    let Some((smaller, left)) = part.smaller() else { return Ok(first) };
    let retry = format!(
        "{task}\n\nA first builder ran out of thinking budget on this part. Build only {} now, short and plain; {} will be written later.",
        smaller.files.join(", "),
        left.join(", ")
    );
    let mut second = build_once(job, h, retry, smaller.clone(), turn, true).await?;
    py::set(&mut second, "retried_smaller", json!(true));
    py::set(&mut second, "left_to_arc", json!(left));
    // What either builder left in the project without a passed check (the second started from the
    // first's files): Arc finishes from there instead of writing the part again.
    let mut kept: Vec<Value> = [&first, &second].iter().flat_map(|r| get(r, "kept").as_array().cloned().unwrap_or_default()).collect();
    kept.sort_by_key(py::str_of);
    kept.dedup();
    let names = kept.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
    // Files the project had before either builder that one of them replaced: the second's copy already
    // held the first's new files, so those count only when the first replaced them.
    let list = |r: &Value, key: &str| -> Vec<String> { get(r, key).as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect() };
    let (first_kept, first_replaced) = (list(&first, "kept"), list(&first, "replaced"));
    let mut replaced: Vec<String> = first_replaced.clone();
    replaced.extend(list(&second, "replaced").into_iter().filter(|p| !first_kept.contains(p) || first_replaced.contains(p)));
    replaced.sort();
    replaced.dedup();
    let detail = if second.get("ok") == Some(&json!(true)) {
        // The first builder's drafts of the files left to Arc may already be in the project; what the
        // second merged replaced its files as any merge does.
        let drafts: Vec<String> = first_kept.iter().filter(|p| !smaller.allows(p)).cloned().collect();
        let drafts_replaced: Vec<String> = drafts.iter().filter(|p| first_replaced.contains(p)).cloned().collect();
        replaced = drafts_replaced.clone();
        let drafts = if drafts.is_empty() {
            String::new()
        } else {
            format!(" The first builder's drafts are in the project ({}): finish from them.{}", drafts.join(", "), replaced_note(&drafts_replaced))
        };
        format!("The first builder ran out of thinking budget; a second one built only {} and it is merged. Write {} yourself.{drafts}",
                smaller.files.join(", "), left.join(", "))
    } else if kept.is_empty() {
        format!("The first builder ran out of thinking budget, and a second one on {} did not finish it either. Write the part yourself.", smaller.files.join(", "))
    } else {
        format!("The first builder ran out of thinking budget, and a second one on {} did not finish it either. Their files are in the project as they left them ({names}): finish the part from there.{}", smaller.files.join(", "), replaced_note(&replaced))
    };
    if !kept.is_empty() {
        py::set(&mut second, "kept", Value::Array(kept));
    }
    if !replaced.is_empty() {
        py::set(&mut second, "replaced", json!(replaced));
    }
    py::set(&mut second, "detail", s(&detail));
    Ok(second)
}

/// Why a builder stopped when it ran out of thinking budget.
pub const BUDGET_REASON: &str = "subagent_thinking_budget";

async fn build_once(job: &Job, h: &Host<'_>, task: String, part: Part, turn: i64, retry: bool) -> JR<Value> {
    let Some(root) = h.workspace.root()? else { return Ok(Reason::BuilderUnavailable.without_detail()) };
    let model = job.with_state(|st| py::str_of(&st.model));
    let agent = job.board().open("build", &task, &model);
    // Agent IDs include a process ID, which can repeat after a crash. Never
    // adopt an orphaned draft or clean it up as part of this new assignment.
    let copy_root = PathBuf::from(&root).join(PARTS_DIR).join(format!("{}-{}", agent.id, crate::journal::new_job_id()));
    let started_at = crate::journal::now_s();
    job.live(h, "step", &earendel_i18n::trf!("Affido una parte ({}): {}", part.files.join(", "), text::head(&task, 100)));
    let outcome = build_in_copy(job, h, &task, &part, turn, &agent, &copy_root).await;
    // The copy is the host's own scratch: removed whatever happened (only under .earendel/parts).
    if copy_root.starts_with(Path::new(&root).join(PARTS_DIR)) {
        let _ = std::fs::remove_dir_all(&copy_root);
    }
    let (mut result, turns) = match outcome {
        Ok(pair) => pair,
        Err(error) => {
            agent.close(Err(error.message()));
            return Err(error);
        }
    };
    let copy = result.as_object_mut().and_then(|r| r.remove("copy"));
    agent.close(Ok(&result));
    let check_ok = get(get(&result, "check"), "ok").clone();
    agent.outcome(&part_outcome(&result));
    let mut row = dict(vec![
        ("step", json!(turn)),
        ("phase", s("delegate")),
        ("kind", s("build")),
        ("turns", json!(turns)),
        ("ok", get(&result, "ok").clone()),
        ("files", json!(part.files)),
        // When it worked, so the delivery can say whether parts worked at the same time.
        ("started_at", json!(started_at)),
        ("ended_at", json!(crate::journal::now_s())),
    ]);
    for key in ["reason", "budget_reached", "merged", "conflicts", "kept", "replaced"] {
        if py::has(&result, key) {
            py::set(&mut row, key, result[key].clone());
        }
    }
    if !check_ok.is_null() {
        py::set(&mut row, "check_ok", check_ok);
    }
    if retry {
        py::set(&mut row, "retry", json!(true));
    }
    if let Some(copy) = copy {
        py::set(&mut row, "copy", copy);
    }
    job.history_push(row);
    py::set(&mut result, "kind", s("build"));
    py::set(&mut result, "turns", json!(turns));
    Ok(result)
}

async fn build_in_copy(
    job: &Job,
    h: &Host<'_>,
    task: &str,
    part: &Part,
    turn: i64,
    agent: &crate::agent_board::Agent,
    copy_root: &Path,
) -> JR<(Value, i64)> {
    // The copy: the project's files cloned (APFS: instant, no disk used) or, where the workspace
    // cannot, its sources written one by one. Its sources as they are now are the base the builder's
    // changes are measured from.
    let cloned = h.workspace.clone_into(copy_root)?;
    let written = if cloned.is_none() { Some(snapshot(h.workspace)?) } else { None };
    let copy = match h.workspace.open_fresh(copy_root).await {
        Ok(copy) => copy,
        Err(error) => return Ok((unavailable(&error), 0)),
    };
    for (path, content) in written.iter().flatten() {
        copy.write_file(&s(path), content)?;
    }
    let how = cloned.as_ref().map_or_else(|| s("written"), |c| get(c, "how").clone());
    let base = digests(copy.as_ref())?;
    // A later serial unit may have waited while another tool or the person
    // edited its targets. Its own new copy would hide those conflicts.
    let coordinated = job.with_state(|st| !st.tl.combined_checks.is_empty());
    if coordinated {
        let conflicts = job.with_state(|st| part.files.iter().filter(|path| {
            let current = base.get(*path).map(py::str_of);
            current.as_ref() != st.tl.start_hashes.get(*path)
                || base.keys().any(|other| other != *path && other.eq_ignore_ascii_case(path))
        }).cloned().collect::<Vec<_>>());
        if !conflicts.is_empty() {
            let result = Reason::MergeConflict.with_fields([
                ("conflicts", json!(conflicts)),
                ("detail", s("Files changed while queued. No builder ran. Read the current versions and reconcile in the parent.")),
            ]);
            return Ok((with_copy(result, &how), 0));
        }
    }
    if coordinated {
        if let Some(journal) = job.journal() {
            if let Some(copy) = copy_root.file_name().and_then(|n| n.to_str()) {
                agent.checkpoint(&journal, copy);
            }
        }
    }
    let child = on(h, copy.as_ref());
    let worker = || Subagent::new(job, &child, task.to_string(), "build", turn, agent.clone()).with_part(part.clone());
    let mut run = worker();
    let mut report = run.work().await?;
    let cut = run.cut.filter(|_| coordinated);
    if let Some(cut) = cut {
        // Keep a single private copy, Stop handle, journal checkpoint and turn
        // allowance. Only the worker and its conversation are replaced, once.
        let project = digests(h.workspace)?;
        let changes = sorted_changes(part, &base, &digests(copy.as_ref())?, &project);
        if cut == BuilderCut::CanHandoff && project == base && !changes.clean.is_empty()
            && changes.outside.is_empty() && changes.conflicts.is_empty() && changes.deleted.is_empty() {
            let poll = job.with_state(|st| st.tl.cfg.model_wait_poll_s).min(job.remaining(h)?);
            let back = tokio::select! {
                biased;
                _ = agent.stopped() => return Ok((with_copy(user_stopped(job, h), &how), run.turns)),
                _ = crate::job_runner::on_cancel(Some(h.cancel)) => return Err(JobError::cancelled()),
                ready = job.wait_for_engine(h, py::float(poll)) => ready?,
            };
            if back && !agent.stop_asked() && !h.cancel.is_set() && digests(h.workspace)? == base {
                let spent = run.turns;
                job.history_push(json!({"phase":"builder_handoff", "step":turn, "files":part.files,
                    "reason":report["reason"], "turns":spent}));
                job.live(h, "step", earendel_i18n::pick("Riassegno la parte interrotta. Il nuovo agente riparte dalla bozza locale.", "Reassigning the interrupted part. The new worker will continue from its private draft."));
                run = worker();
                run.turns = spent;
                report = run.work().await?;
            }
        }
        if h.cancel.is_set() {
            return Err(JobError::cancelled());
        }
        if agent.stop_asked() {
            if report["reason"] != crate::agent_board::STOPPED_REASON {
                report = user_stopped(job, h);
            }
            return Ok((with_copy(report, &how), run.turns));
        }
        // A replacement may decline the task in plain text. Only an explicit
        // report can ask the host to run code inherited from another worker.
        if report["ok"] == true && run.checked.is_none() {
            report = Reason::SubagentNoReport.with_fields([("result", report["result"].clone())]);
        }
        if report["ok"] != true {
            // Never execute an abandoned draft or promote it to the project.
            // Give Arc the same bounded previews as for ordinary conflicts.
            let changes = sorted_changes(part, &base, &digests(copy.as_ref())?, &digests(h.workspace)?);
            if changes.is_empty() {
                return Ok((with_copy(report, &how), run.turns));
            }
            let drafts = contents(copy.as_ref(), changes.clean.iter().chain(&changes.conflicts))?;
            withheld_drafts(&mut report, &drafts, &changes.clean, &changes.conflicts);
            report["detail"] = s("The interrupted part was not merged. Inspect the private drafts and reconcile with the current project.");
            return Ok((with_copy(report, &how), run.turns));
        }
    }
    let turns = run.turns;
    let reported = report.get("ok") == Some(&json!(true));
    let changes = sorted_changes(part, &base, &digests(copy.as_ref())?, &digests(h.workspace)?);
    // A part the person stopped stays as it was left, and a builder that changed nothing has nothing
    // to hand back.
    let stopped = report.get("reason").and_then(Value::as_str) == Some(crate::agent_board::STOPPED_REASON);
    if !reported && (stopped || changes.is_empty()) {
        return Ok((with_copy(report, &how), turns));
    }
    // The part's own check, in the copy, before anything reaches the project: as the subagent ran it
    // when the builder reported (and sent a failure back to it), or now for a report given as text
    // and for a builder that stopped without one.
    let (name, arguments) = part.call();
    let checked = match run.checked.take() {
        Some(checked) => checked,
        None => {
            if h.cancel.is_set() {
                return Err(JobError::cancelled());
            }
            if agent.stop_asked() {
                return Ok((with_copy(user_stopped(job, h), &how), turns));
            }
            agent.step(name, &arguments, job.journal().map(|j| j.last_seq() + 1));
            job.call_tool_for_helper(&child, name, &arguments, turn).await?.0.unwrap_or(Value::Null)
        }
    };
    // Both paths through the check already seal the checkpoint in dispatch.
    // Keep promotion protected even if a future profile skips its tool call.
    if coordinated {
        if let Some(journal) = job.journal() {
            journal.before_builder_effect()?;
        }
    }
    // Taken again after the check, which may have waited on a run while another part merged: from
    // here to the writes nothing awaits, so no part's merged file is written over unseen.
    let final_files = digests(copy.as_ref())?;
    let mut changes = sorted_changes(part, &base, &final_files, &digests(h.workspace)?);
    let now = contents(copy.as_ref(), changes.clean.iter().chain(&changes.conflicts))?;
    let missing: Vec<_> = part.files.iter().filter(|path| coordinated && !final_files.contains_key(*path)).collect();
    let check_ok = checked.get("ok") == Some(&json!(true));
    let check = json!({"call": name, "arguments": arguments, "ok": check_ok, "exit_code": get(&checked, "exit_code")});
    // Both report paths can wait on a private check. A panel Stop accepted
    // during that wait or the final reads must also veto the failed-check
    // path, which otherwise leaves unfinished files in the parent project.
    if h.cancel.is_set() {
        return Err(JobError::cancelled());
    }
    if !agent.begin_handoff() {
        return Ok((with_copy(user_stopped(job, h), &how), turns));
    }
    // Merge: a reported part whose check passed, with nothing outside it and only files nobody changed
    // in the project since the copy was taken.
    if reported && check_ok && missing.is_empty() && changes.outside.is_empty() && changes.conflicts.is_empty() {
        for path in &changes.clean {
            h.workspace.write_file(&s(path), &now[path])?;
        }
        for path in &changes.deleted {
            h.workspace.delete_file(&s(path))?;
        }
        job.current_review(h)?;
        let mut out = report;
        py::set(&mut out, "merged", json!(changes.all()));
        py::set(&mut out, "check", check);
        return Ok((with_copy(out, &how), turns));
    }
    // Not merged, and not thrown away (revisione 2026-11-29: a helper's half hour of files was deleted
    // one failing test away): what the builder wrote inside its part goes into the project, never
    // over a file changed there meanwhile, and Arc reads that the part is unfinished and why. A file
    // the builder deleted stays in the project.
    // Unverified drafts may create new files, never replace pre-existing
    // sources in an automatically allocated batch. Return those edits to Arc.
    let mut withheld = Vec::new();
    if coordinated {
        changes.clean.retain(|p| {
            if cut.is_none() && !base.contains_key(p) { return true; }
            withheld.push(p.clone());
            false
        });
    }
    for path in &changes.clean {
        h.workspace.write_file(&s(path), &now[path])?;
    }
    if !changes.clean.is_empty() {
        job.current_review(h)?;
    }
    let reason = if !reported {
        report.get("reason").and_then(Value::as_str).unwrap_or(Reason::SubagentFailed.as_str()).to_string()
    } else if !check_ok {
        Reason::PartCheckFailed.as_str().to_string()
    } else if !changes.outside.is_empty() {
        Reason::OutsidePart.as_str().to_string()
    } else if !missing.is_empty() {
        Reason::SubagentFailed.as_str().to_string()
    } else {
        Reason::MergeConflict.as_str().to_string()
    };
    // Kept files the project already had: the builder's version is now there in place of the earlier one.
    let replaced: Vec<String> = changes.clean.iter().filter(|p| base.contains_key(*p)).cloned().collect();
    let mut out = refusal(&reason, [("check", check), ("kept", json!(changes.clean)), ("changed", json!(changes.all()))]);
    py::set(&mut out, "detail", s(&handed_back_detail(&reason, &changes, check_ok, &replaced)));
    if !replaced.is_empty() {
        py::set(&mut out, "replaced", json!(replaced));
    }
    if !check_ok {
        py::set(&mut out, "output", s(&excerpt(&checked)));
    }
    if let Some(outside) = changes.outside.first() {
        py::set(&mut out, "path", s(outside));
        py::set(&mut out, "files", json!(part.files));
    }
    if !missing.is_empty() {
        py::set(&mut out, "missing", json!(missing));
    }
    withheld_drafts(&mut out, &now, &withheld, &changes.conflicts);
    for key in ["result", "budget_reached"] {
        if py::has(&report, key) {
            py::set(&mut out, key, report[key].clone());
        }
    }
    Ok((with_copy(out, &how), turns))
}

/// A bounded preview lets the parent reconcile drafts without changing the user's sources.
fn withheld_drafts(out: &mut Value, now: &BTreeMap<String, Value>, withheld: &[String], conflicts: &[String]) {
    if !withheld.is_empty() {
        py::set(out, "not_applied", json!(withheld));
    }
    if !conflicts.is_empty() || !withheld.is_empty() {
        py::set(out, "conflicts", json!(conflicts));
        let theirs: serde_json::Map<String, Value> =
            conflicts.iter().chain(withheld).filter_map(|p| now.get(p).map(|c| (p.to_string(), json!(text::head(&py::str_of(c), 4000))))).collect();
        py::set(out, "part_version", Value::Object(theirs));
    }
}

/// The result with how the builder's copy was made (`copy`: cloned, copied or written), which
/// [`build_once`] moves to the job's history row.
fn with_copy(mut result: Value, how: &Value) -> Value {
    py::set(&mut result, "copy", how.clone());
    result
}

/// The Agenti panel's line for a part: merged, or why not and whether its files were left in the
/// project all the same. In Earendel's language.
pub fn part_outcome(result: &Value) -> String {
    let pick = earendel_i18n::pick;
    if let (true, Some(paths)) = (result.get("ok") == Some(&json!(true)), get(result, "merged").as_array()) {
        let names = paths.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
        return format!("{} {names} \u{b7} {}", pick("Unito:", "Merged:"), pick("verifica superata", "check passed"));
    }
    let kept = get(result, "kept").as_array().is_some_and(|k| !k.is_empty());
    let fate = if kept { pick("file lasciati nel progetto", "files left in the project") } else { pick("non unito", "not merged") };
    match result.get("reason").and_then(Value::as_str) {
        Some("part_check_failed") => format!("{}: {fate}", pick("Verifica della parte non superata", "The part's check failed")),
        Some("merge_conflict") if kept => pick("File lasciati nel progetto; altri in conflitto con il progetto", "Files left in the project; others in conflict with the project").to_string(),
        Some("merge_conflict") => format!("{}: {fate}", pick("In conflitto con il progetto", "In conflict with the project")),
        Some("outside_part") => format!("{}: {fate}", pick("Ha scritto anche fuori dalla sua parte", "Also wrote outside its part")),
        Some(crate::agent_board::STOPPED_REASON) => pick("Fermato dalla persona", "Stopped by you").to_string(),
        Some(BUDGET_REASON) => format!("{}: {fate}", pick("Ragionamento troppo lungo", "Reasoning too long")),
        // Any other reason (no report, out of turns, unavailable...): words, never the raw code.
        Some(_) => format!("{}: {fate}", pick("Non finita", "Not finished")),
        None => String::new(),
    }
}

/// The files a builder changed in its copy, sorted by what may become of them in the project.
#[derive(Debug, Default, PartialEq)]
pub struct Changes {
    /// Written in the copy, inside the part, and untouched in the project since the copy was taken.
    pub clean: Vec<String>,
    /// Changed in the copy but outside the part (a command wrote them): they never reach the project.
    pub outside: Vec<String>,
    /// Inside the part, but changed in the project while the part was built.
    pub conflicts: Vec<String>,
    /// Inside the part and deleted in the copy; only a merge deletes them in the project.
    pub deleted: Vec<String>,
}

impl Changes {
    fn is_empty(&self) -> bool {
        self.clean.is_empty() && self.outside.is_empty() && self.conflicts.is_empty() && self.deleted.is_empty()
    }

    /// Every changed path, in order.
    fn all(&self) -> Vec<String> {
        let mut all: Vec<String> = [&self.clean, &self.outside, &self.conflicts, &self.deleted].into_iter().flatten().cloned().collect();
        all.sort();
        all
    }
}

/// [`Changes`] of a part: `base` is the project when the copy was taken, `copy` the builder's copy
/// now, `project` the project now (other parts may have merged meanwhile).
pub fn sorted_changes(part: &Part, base: &BTreeMap<String, Value>, copy: &BTreeMap<String, Value>, project: &BTreeMap<String, Value>) -> Changes {
    let mut out = Changes::default();
    let written = copy.iter().filter(|(p, c)| base.get(*p) != Some(c)).map(|(p, _)| p);
    let gone = base.keys().filter(|p| !copy.contains_key(*p));
    for path in written.chain(gone) {
        let list = if !part.allows(path) {
            &mut out.outside
        } else if project.get(path) != base.get(path) {
            &mut out.conflicts
        } else if copy.contains_key(path) {
            &mut out.clean
        } else {
            &mut out.deleted
        };
        list.push(path.clone());
    }
    for list in [&mut out.clean, &mut out.outside, &mut out.conflicts, &mut out.deleted] {
        list.sort();
    }
    out
}

/// What Arc reads about a part that was not merged: what happened, where its files are and what to
/// do next.
fn handed_back_detail(reason: &str, changes: &Changes, check_ok: bool, replaced: &[String]) -> String {
    let what = match reason {
        "part_check_failed" => "The part's check still fails (see output), so the part is not merged as passed.".to_string(),
        "outside_part" => format!("The builder also changed {}, outside its part, so the part is not merged as passed.", changes.outside.join(", ")),
        "merge_conflict" => "These files changed in the project while the part was built: read them and merge the part's version yourself.".to_string(),
        other => format!("The builder stopped before finishing its part ({other})."),
    };
    if changes.clean.is_empty() {
        return format!("{what} It left no other file you can use: finish the part yourself.");
    }
    let kept = changes.clean.join(", ");
    let next = match (reason, check_ok) {
        ("part_check_failed", _) => format!("{what} Its files are in the project as it left them ({kept}): fix them there and run the check again."),
        (_, true) => format!("{what} Its files are in the project as it left them ({kept}); the part's check passed in the builder's copy: finish the part from there."),
        (_, false) => format!("{what} Its files are in the project as it left them ({kept}) and the part's check fails on them (see output): fix them there and run the check again."),
    };
    format!("{next}{}", replaced_note(replaced))
}

/// The sentence that names kept files which took the place of the project's earlier version.
fn replaced_note(replaced: &[String]) -> String {
    match replaced.len() {
        0 => String::new(),
        1 => format!(" {} replaced the version the project had before.", replaced[0]),
        _ => format!(" {} replaced the versions the project had before.", replaced.join(", ")),
    }
}

/// Run `futures` with at most `cap` at a time, results in their order. The job's runtime has one
/// thread: the futures interleave while they wait on the model or on a sandbox run.
pub async fn run_bounded<'a, T: 'a>(futures: Vec<Pin<Box<dyn Future<Output = T> + 'a>>>, cap: usize) -> Vec<T> {
    run_bounded_timed(futures, cap).await.into_iter().map(|(value, _)| value).collect()
}

/// [`run_bounded`] with the seconds each future ran once admitted, its wait for a place left out.
pub async fn run_bounded_timed<'a, T: 'a>(futures: Vec<Pin<Box<dyn Future<Output = T> + 'a>>>, cap: usize) -> Vec<(T, f64)> {
    let gate = std::rc::Rc::new(tokio::sync::Semaphore::new(cap.max(1)));
    let gated: Vec<Pin<Box<dyn Future<Output = (T, f64)> + 'a>>> = futures
        .into_iter()
        .map(|future| {
            let gate = gate.clone();
            Box::pin(async move {
                let _permit = gate.acquire().await;
                let started = crate::jobs_host::monotonic();
                let value = future.await;
                (value, crate::jobs_host::monotonic() - started)
            }) as Pin<Box<dyn Future<Output = (T, f64)> + 'a>>
        })
        .collect();
    join_all(gated).await
}

/// Seconds the job's deadline gains when its parts had to wait for one another: the batch's wall
/// time beyond its longest part, the time a person would not have spent had the parts run together.
/// None when they did run together (one wave).
pub fn waiting_seconds(wall: f64, ran: &[f64], cap: usize) -> Option<f64> {
    let longest = ran.iter().copied().fold(0.0, f64::max);
    (ran.len() > cap.max(1) && wall > longest).then_some(wall - longest)
}

async fn join_all<'a, T: 'a>(futures: Vec<Pin<Box<dyn Future<Output = T> + 'a>>>) -> Vec<T> {
    let mut pending: Vec<Option<Pin<Box<dyn Future<Output = T> + 'a>>>> = futures.into_iter().map(Some).collect();
    let mut done: Vec<Option<T>> = pending.iter().map(|_| None).collect();
    std::future::poll_fn(move |cx| {
        let mut waiting = false;
        for (slot, out) in pending.iter_mut().zip(done.iter_mut()) {
            if let Some(future) = slot.as_mut() {
                match future.as_mut().poll(cx) {
                    Poll::Ready(value) => {
                        *out = Some(value);
                        *slot = None;
                    }
                    Poll::Pending => waiting = true,
                }
            }
        }
        if waiting {
            Poll::Pending
        } else {
            Poll::Ready(done.iter_mut().map(|v| v.take().expect("each future finished once")).collect())
        }
    })
    .await
}

/// A workspace that cannot open a copy (the bridge's Python one) refuses the part.
fn unavailable(error: &JobError) -> Value {
    Reason::BuilderUnavailable.with_fields([("detail", s(text::head(error.message(), 300)))])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// final22 gym: four parts of 4, 3.3, 4.3 and 18 minutes ran one at a time (Heavy at 1 slot).
    #[test]
    fn parts_that_waited_for_one_another_give_back_the_time_beyond_the_longest() {
        let ran = [240.0, 198.0, 258.0, 1080.0];
        assert_eq!(waiting_seconds(1800.0, &ran, 1), Some(720.0));
        assert_eq!(waiting_seconds(1100.0, &ran, 4), None, "all four together: nothing waited");
        assert_eq!(waiting_seconds(1080.0, &[1080.0], 1), None, "one part");
        assert_eq!(waiting_seconds(1300.0, &ran, 2), Some(220.0));
    }

    #[test]
    fn the_timed_runner_counts_each_part_from_when_it_gets_its_place() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let futures: Vec<Pin<Box<dyn Future<Output = usize>>>> = (0..3usize)
            .map(|i| Box::pin(async move { tokio::time::sleep(std::time::Duration::from_millis(60)).await; i }) as Pin<Box<dyn Future<Output = usize>>>)
            .collect();
        let started = crate::jobs_host::monotonic();
        let timed = rt.block_on(run_bounded_timed(futures, 1));
        let wall = crate::jobs_host::monotonic() - started;
        assert_eq!(timed.iter().map(|(i, _)| *i).collect::<Vec<_>>(), vec![0, 1, 2]);
        assert!(timed.iter().all(|(_, s)| *s >= 0.05 && *s < 0.15), "each about 60 ms, not its wait: {timed:?}");
        assert!(wall >= 0.17, "one at a time: {wall}");
    }

    #[test]
    fn python_test_commands_run_as_the_sandbox_runs_tests() {
        let profile = |p: &str| Some(json!({"profile": "python_test", "path": p}));
        assert_eq!(sandbox_check("python3 -m unittest tests.test_date"), profile("tests"));
        assert_eq!(sandbox_check("python3 -m unittest tests/test_date.py -v"), profile("tests"));
        assert_eq!(sandbox_check("python3 -m unittest discover -s tests"), profile("tests"));
        assert_eq!(sandbox_check("python3 -m unittest discover"), profile("tests"));
        assert_eq!(sandbox_check("python -m unittest"), profile("tests"));
        assert_eq!(sandbox_check("python3 -m pytest checks/unit/test_x.py"), profile("checks/unit"));
        assert_eq!(sandbox_check("python3 -m unittest test_date.py"), None, "a test file at the root: the profile reads a folder");
        assert_eq!(sandbox_check("python3 main.py sample.txt"), None);
        assert_eq!(sandbox_check("cd tests && python3 -m unittest"), None);
        assert_eq!(sandbox_check("python3 -m unittest ../outside.test"), None);
        assert_eq!(Part::of(&json!({"files": ["a.py"], "check": {"command": "python3 -m unittest tests.test_a"}})).unwrap().check, json!({"profile": "python_test", "path": "tests"}));
        assert_eq!(Part::of(&json!({"files": ["a.py"], "check": "python3 a.py"})).unwrap().check, json!({"command": "python3 a.py"}));
    }

    #[test]
    fn the_parts_note_needs_two_pieces() {
        let one = json!({"parts": [{"goal": "A", "files": ["a.py"], "check": ""}]});
        assert_eq!(parts_note(&one), None);
        assert_eq!(parts_note(&json!({})), None);
        let two = json!({"parts": [{"goal": "A", "files": ["a.py"], "check": ""}, {"goal": "B", "files": ["b.py", "tests/test_b.py"], "check": "python_test"}]});
        let note = parts_note(&two).unwrap();
        assert!(note.contains("1. A (files: a.py; check: its tests)") && note.contains("2. B (files: b.py, tests/test_b.py; check: python_test)"), "{note}");
    }
}
