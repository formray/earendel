//! Port of the module functions of `scripts/developer_jobs.py`: owned local developer jobs.
//! Plans/prose never confer execution authority.
//!
//! The authenticated task module creates a workspace; the selected existing local model
//! proposes source changes and receives actual compiler/test feedback. OS confinement belongs to
//! developer_workspace, not to the model's instructions.
//!
//! The `DeveloperJob` class is in `developer_job.rs`; the HTTP transport of `generate_plan` is
//! `ollama.rs`. Texts the model reads are extracted from the Python module into `jobs_texts/`
//! (tests/rust_port/jobs/extract_texts.py) and pinned against Python by
//! tests/rust_port/jobs/texts_diff.py.

use earendel_sandbox::check_profile::CheckProfile;
use crate::jobs_host::{JobError, Workspace, JR};
use crate::jobs_py::{self as py, dict, get, s};
use earendel_core::developer_context::{self as dc, pyobj, WorkspaceLimits};
use pycompat::json::Dumps;
use pycompat::pyre;
use pycompat::text;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::OnceLock;

pub const SOURCE_VERIFICATION_ACTION: &str = include_str!("jobs_texts/jobs_source_verification_action.txt");
pub const MAX_ROUNDS: i64 = 12;
pub const GENERATION_LIMIT_S: i64 = 900;
pub const MAX_PLAN_BYTES: usize = 1024 * 1024;
/// The prompt budget of a 262144-token context (256K for every service, 2026-10-29): the reply
/// reserve and template room taken out, one byte per token. It was 27648 for the 32768 window.
pub const CONTEXT_BYTES: usize = 262144 - 4096 - 1024;
pub const MACOS_API_EXAMPLE_ID: &str = "earendel_macos.counter.v1";
pub const MACOS_API_EXAMPLE: &str = include_str!("jobs_texts/jobs_macos_api_example.txt");
pub const PROFILES: [&str; 7] =
    CheckProfile::names([CheckProfile::RustBuild, CheckProfile::RustTest, CheckProfile::PythonCheck, CheckProfile::PythonTest, CheckProfile::NodeCheck, CheckProfile::NodeTest, CheckProfile::SqliteMigrate]);
pub const INSTRUCTION: &str = include_str!("jobs_texts/jobs_instruction.txt");
/// INSTRUCTION without the Rust blocks (computed in Python by exact block removal).
const GENERIC_INSTRUCTION: &str = "Implement the requested project. Respect any named language, platform and interface. When left open, choose the language and project structure that fit the task and available tools. Return only one JSON plan containing files, checks, finish and summary. Each source file has a workspace-relative path and its complete content. Keep existing project conventions, preserve read-only files, and use the actual results of available checks to guide repairs.";
pub const NON_RUST_INSTRUCTION: &str = include_str!("jobs_texts/jobs_non_rust_instruction.txt");
pub const COMPACT_NON_RUST_INSTRUCTION: &str = include_str!("jobs_texts/jobs_compact_non_rust_instruction.txt");
pub const NODE_PREVIEW_SPEC: &str = include_str!("jobs_texts/jobs_node_preview_spec.txt");
pub const SQLITE_MIGRATION_SPEC: &str = include_str!("jobs_texts/jobs_sqlite_migration_spec.txt");
pub const COMPACT_NODE_PREVIEW_SPEC: &str = include_str!("jobs_texts/jobs_compact_node_preview_spec.txt");
pub const COMPACT_SQLITE_MIGRATION_SPEC: &str = include_str!("jobs_texts/jobs_compact_sqlite_migration_spec.txt");
pub const TEST_EVIDENCE_NOTE: &str = include_str!("jobs_texts/jobs_test_evidence_note.txt");
/// The host-support API description (a literal inside `DeveloperJob.prepare_support`).
pub const SUPPORT_API: &str = include_str!("jobs_texts/jobs_support_api.txt");
pub const RUST_ERROR_SUMMARY_BYTES: i128 = 8192;

/// `PLAN_SCHEMA` (key order as Python builds it; `checks.profile.enum` is
/// `sorted(PROFILES - {'sqlite_migrate'})`).
pub fn plan_schema() -> &'static Value {
    static CELL: OnceLock<Value> = OnceLock::new();
    CELL.get_or_init(|| serde_json::from_str(include_str!("jobs_texts/jobs_plan_schema.json")).expect("plan schema"))
}

/// `SUCCESS_FEEDBACK_DEFAULTS`.
pub fn success_feedback_defaults() -> Value {
    json!({"ok": true, "exit_code": 0, "timed_out": false, "cancelled": false, "stdout": "", "stderr": ""})
}

/// Module constants the Python functions read at call time (tests patch some of them), plus the
/// `developer_workspace` bounds and the folder holding `developer-support/` and the skills.
#[derive(Debug, Clone)]
pub struct JobsConfig {
    pub max_rounds: i64,
    pub max_plan_bytes: usize,
    pub context_bytes: usize,
    pub generation_limit_s: f64,
    pub developer_limit_s: f64,
    pub reconsideration_bytes: usize,
    pub ws: WorkspaceLimits,
    pub scripts_dir: PathBuf,
}

impl Default for JobsConfig {
    fn default() -> Self {
        JobsConfig {
            max_rounds: MAX_ROUNDS,
            max_plan_bytes: MAX_PLAN_BYTES,
            context_bytes: CONTEXT_BYTES,
            generation_limit_s: GENERATION_LIMIT_S as f64,
            developer_limit_s: earendel_core::developer_intent::DEVELOPER_LIMIT_S as f64,
            reconsideration_bytes: earendel_core::developer_review::RECONSIDERATION_BYTES,
            ws: WorkspaceLimits {
                max_files: 128,
                max_file_bytes: 128 * 1024,
                max_source_bytes: 1024 * 1024,
                internal: [".earendel", ".earendel-tmp", "build", "__pycache__", "node_modules", "target"]
                    .iter()
                    .map(|x| x.to_string())
                    .collect(),
                secret_names: Vec::new(),
                secret_suffixes: [".pem", ".key", ".p12", ".pfx", ".keychain", ".keychain-db"]
                    .iter()
                    .map(|x| x.to_string())
                    .collect(),
            },
            scripts_dir: PathBuf::from("scripts"),
        }
    }
}

impl JobsConfig {
    /// `developer_review`'s view of the developer_jobs constants.
    pub fn job_specs(&self) -> earendel_core::developer_review::JobSpecs {
        earendel_core::developer_review::JobSpecs {
            context_bytes: self.context_bytes as i128,
            node_preview_spec: NODE_PREVIEW_SPEC.into(),
            sqlite_migration_spec: SQLITE_MIGRATION_SPEC.into(),
            compact_node_preview_spec: COMPACT_NODE_PREVIEW_SPEC.into(),
            compact_sqlite_migration_spec: COMPACT_SQLITE_MIGRATION_SPEC.into(),
        }
    }
}

/// `actor_instruction(runtime)`: unsupported runtimes retain the established conservative
/// instruction.
pub fn actor_instruction(runtime: &Value) -> &'static str {
    if runtime.as_str() == Some("generic") {
        GENERIC_INSTRUCTION
    } else if py::eq(runtime, &s("node")) || py::eq(runtime, &s("python")) {
        NON_RUST_INSTRUCTION
    } else {
        INSTRUCTION
    }
}

/// Model view for Node/Python only; exact host facts stay in provenance.
///
/// Rust compilation/signing prerequisites cannot affect these plan profiles. Recognize only the
/// existing production values, retaining unknown metadata. This projection never changes
/// admission, tool selection or the workspace.
pub fn non_rust_context_prerequisites(prerequisites: &Value) -> Value {
    let mut result = prerequisites.clone();
    let Some(map) = result.as_object_mut().filter(|_| pyobj::kind(prerequisites).is_none()) else {
        return result;
    };
    for (key, expected) in [("app_signing_available", json!(true)), ("compiler_children", s("trusted_rustc_clang_only"))] {
        if let Some(v) = map.get(key) {
            let same_type = matches!((v, &expected), (Value::Bool(_), Value::Bool(_)) | (Value::String(_), Value::String(_)));
            if same_type && *v == expected {
                map.shift_remove(key);
            }
        }
    }
    if matches!(map.get("sdk_available"), Some(Value::Bool(_))) {
        map.shift_remove("sdk_available");
    }
    let disabled = json!({(CheckProfile::CargoBuild.as_str()): "untrusted_build_script_lifecycle", (CheckProfile::CargoTest.as_str()): "untrusted_build_script_lifecycle"});
    if map.get("disabled_profiles").is_some_and(|v| dict_eq(v, &disabled)) {
        map.shift_remove("disabled_profiles");
    }
    if let Some(Value::Object(tools)) = map.get_mut("tools_available") {
        for name in ["cargo", "clang", "rustc"] {
            if matches!(tools.get(name), Some(Value::Bool(_))) {
                tools.shift_remove(name);
            }
        }
    }
    result
}

/// `a == b` for dicts regardless of key order.
fn dict_eq(a: &Value, b: &Value) -> bool {
    py::eq(a, b)
}

fn path_key(path: &str) -> String {
    text::casefold(&text::nfc(path))
}

/// `_path_key` of a str value (lone surrogates kept apart by their units).
fn path_key_v(path: &Value) -> String {
    match pyobj::py_str(path) {
        Some(pyobj::PyStr::Plain(p)) => path_key(p),
        Some(lone) => format!("\u{0}{:?}", lone.units()),
        None => String::new(),
    }
}

/// Only validator-owned field names, reasons and constant bounds are exposed.
pub fn invalid_plan(field: &str, reason: &str, metadata: Vec<(&str, Value)>) -> JobError {
    let mut error = Map::new();
    error.insert("field".into(), s(field));
    error.insert("reason".into(), s(reason));
    for (k, v) in metadata {
        error.insert(k.into(), v);
    }
    JobError::value("invalid_plan").with("plan_error", Value::Object(error))
}

/// After hash/path admission, report only bounded literal-match diagnostics.
fn literal_edit_error(reason: &str, index: usize, path: &Value, occurrences: i64) -> JobError {
    JobError::value(reason).with(
        "plan_error",
        dict(vec![
            ("field", s(&format!("edits[{index}].old"))),
            ("reason", s(reason)),
            ("path", path.clone()),
            ("edit_index", json!(index)),
            ("literal_occurrences", json!(occurrences)),
            ("count_capped_at", json!(2)),
            ("source_version_matches", json!(true)),
        ]),
    )
}

fn plan_bytes(text_value: &Value, field: &str) -> JR<usize> {
    match pyobj::py_str(text_value) {
        Some(pyobj::PyStr::Plain(t)) => Ok(t.len()),
        _ => Err(invalid_plan(field, "invalid_utf8", vec![])),
    }
}

/// The keys of a dict value as texts (non-str keys of a tagged dict become a marker no plan
/// field name equals).
fn dict_keys(v: &Value) -> Vec<String> {
    match pyobj::kind(v) {
        None => v.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default(),
        Some("dict") => v["items"]
            .as_array()
            .map(|a| a.iter().map(|pair| pair[0].as_str().map(String::from).unwrap_or_else(|| "\u{0}key".into())).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn dict_has(v: &Value, key: &str) -> bool {
    dict_keys(v).iter().any(|k| k == key)
}

fn keys_equal(v: &Value, keys: &[&str]) -> bool {
    let mut have = dict_keys(v);
    have.sort();
    have.dedup();
    let mut want: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
    want.sort();
    have == want
}

/// `value[key]` for a dict value (plain or tagged).
fn item<'a>(v: &'a Value, key: &str) -> &'a Value {
    match pyobj::kind(v) {
        None => get(v, key),
        Some("dict") => v["items"]
            .as_array()
            .and_then(|a| a.iter().find(|pair| pair[0].as_str() == Some(key)))
            .map(|pair| &pair[1])
            .unwrap_or(&py::NONE),
        _ => &py::NONE,
    }
}

fn str_len(v: &Value) -> usize {
    pyobj::py_str(v).map(|x| x.units().len()).unwrap_or(0)
}

/// `validate_plan(value, *, migration_allowed=False)`.
pub fn validate_plan(value: &Value, migration_allowed: bool, max_plan_bytes: usize) -> JR<Value> {
    validate_plan_bounded(value, migration_allowed, Some(max_plan_bytes))
}

/// What one model message may carry: a file's whole content, or one side of an edit.
const MAX_MESSAGE_CONTENT_BYTES: usize = 128 * 1024;

/// [`validate_plan`]; with `max_plan_bytes` None the plan is the host's own (notebook_edit builds
/// the whole notebook from one cell): neither the plan's size nor one content's is bounded by a
/// message, only each file's size by the writer.
fn validate_plan_bounded(value: &Value, migration_allowed: bool, max_plan_bytes: Option<usize>) -> JR<Value> {
    let max_content = max_plan_bytes.map(|_| MAX_MESSAGE_CONTENT_BYTES).unwrap_or(usize::MAX);
    let required = ["files", "checks", "finish", "summary"];
    if !py::is_dict(value) {
        return Err(invalid_plan("$", "type_mismatch", vec![("allowed", json!(["object"]))]));
    }
    for field in required {
        if !dict_has(value, field) {
            return Err(invalid_plan(field, "missing_field", vec![]));
        }
    }
    if !dict_keys(value).iter().all(|k| required.contains(&k.as_str()) || k == "edits") {
        return Err(invalid_plan("$", "unexpected_fields", vec![("allowed", json!(["files", "checks", "finish", "summary", "edits"]))]));
    }
    if !item(value, "finish").is_boolean() {
        return Err(invalid_plan("finish", "type_mismatch", vec![("allowed", json!(["boolean"]))]));
    }
    if !py::is_str(item(value, "summary")) {
        return Err(invalid_plan("summary", "type_mismatch", vec![("allowed", json!(["string"]))]));
    }
    if str_len(item(value, "summary")) > 2000 {
        return Err(invalid_plan("summary", "limit_exceeded", vec![("limits", json!({"max_chars": 2000}))]));
    }
    for (field, maximum) in [("files", 32usize), ("checks", 8)] {
        let Some(list) = item(value, field).as_array() else {
            return Err(invalid_plan(field, "type_mismatch", vec![("allowed", json!(["array"]))]));
        };
        if list.len() > maximum {
            return Err(invalid_plan(field, "limit_exceeded", vec![("limits", json!({"max_items": maximum}))]));
        }
    }
    let files = item(value, "files").as_array().cloned().unwrap_or_default();
    let checks = item(value, "checks").as_array().cloned().unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    for (index, entry) in files.iter().enumerate() {
        let field = format!("files[{index}]");
        if !py::is_dict(entry) {
            return Err(invalid_plan(&field, "type_mismatch", vec![("allowed", json!(["object"]))]));
        }
        if !keys_equal(entry, &["path", "content"]) {
            return Err(invalid_plan(&field, "fields_mismatch", vec![("allowed", json!(["path", "content"]))]));
        }
        for key in ["path", "content"] {
            if !py::is_str(item(entry, key)) {
                return Err(invalid_plan(&format!("{field}.{key}"), "type_mismatch", vec![("allowed", json!(["string"]))]));
            }
        }
        if seen.contains(&path_key_v(item(entry, "path"))) {
            return Err(invalid_plan(&format!("{field}.path"), "duplicate_path", vec![]));
        }
        if plan_bytes(item(entry, "content"), &format!("{field}.content"))? > max_content {
            return Err(invalid_plan(&format!("{field}.content"), "limit_exceeded", vec![("limits", json!({"max_bytes": MAX_MESSAGE_CONTENT_BYTES}))]));
        }
        seen.insert(path_key_v(item(entry, "path")));
    }
    let edits = if dict_has(value, "edits") { item(value, "edits").clone() } else { json!([]) };
    let Some(edits) = edits.as_array().cloned() else {
        return Err(invalid_plan("edits", "type_mismatch", vec![("allowed", json!(["array"]))]));
    };
    if edits.len() > 32 {
        return Err(invalid_plan("edits", "limit_exceeded", vec![("limits", json!({"max_items": 32}))]));
    }
    let mut edit_paths: std::collections::HashMap<String, (Value, Value)> = Default::default();
    for (index, entry) in edits.iter().enumerate() {
        let field = format!("edits[{index}]");
        if !py::is_dict(entry) {
            return Err(invalid_plan(&field, "type_mismatch", vec![("allowed", json!(["object"]))]));
        }
        if !keys_equal(entry, &["path", "before_sha256", "old", "new"]) {
            return Err(invalid_plan(&field, "fields_mismatch", vec![("allowed", json!(["path", "before_sha256", "old", "new"]))]));
        }
        let path = item(entry, "path");
        if !py::is_str(path) {
            return Err(invalid_plan(&format!("{field}.path"), "type_mismatch", vec![("allowed", json!(["string"]))]));
        }
        if str_len(path) == 0 || str_len(path) > 240 {
            return Err(invalid_plan(&format!("{field}.path"), "limit_exceeded", vec![("limits", json!({"min_chars": 1, "max_chars": 240}))]));
        }
        if seen.contains(&path_key_v(path)) {
            return Err(invalid_plan(&format!("{field}.path"), "duplicate_path", vec![]));
        }
        let before = item(entry, "before_sha256");
        if !py::is_str(before) {
            return Err(invalid_plan(&format!("{field}.before_sha256"), "type_mismatch", vec![("allowed", json!(["string"]))]));
        }
        let hex = before.as_str().is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        if !hex {
            return Err(invalid_plan(&format!("{field}.before_sha256"), "invalid_sha256", vec![("allowed", json!(["^[0-9a-f]{64}$"]))]));
        }
        let key = path_key_v(path);
        if let Some((previous_path, previous_sha)) = edit_paths.get(&key) {
            if previous_path != path {
                return Err(invalid_plan(&format!("{field}.path"), "duplicate_path", vec![]));
            }
            if previous_sha != before {
                return Err(invalid_plan(&format!("{field}.before_sha256"), "conflicting_source_sha256", vec![]));
            }
        }
        if !py::is_str(item(entry, "old")) {
            return Err(invalid_plan(&format!("{field}.old"), "type_mismatch", vec![("allowed", json!(["string"]))]));
        }
        if str_len(item(entry, "old")) == 0 {
            return Err(invalid_plan(&format!("{field}.old"), "limit_exceeded", vec![("limits", json!({"min_chars": 1}))]));
        }
        if !py::is_str(item(entry, "new")) {
            return Err(invalid_plan(&format!("{field}.new"), "type_mismatch", vec![("allowed", json!(["string"]))]));
        }
        for key in ["old", "new"] {
            if plan_bytes(item(entry, key), &format!("{field}.{key}"))? > max_content {
                return Err(invalid_plan(&format!("{field}.{key}"), "limit_exceeded", vec![("limits", json!({"max_bytes": MAX_MESSAGE_CONTENT_BYTES}))]));
            }
        }
        edit_paths.insert(key, (path.clone(), before.clone()));
    }
    for (index, entry) in checks.iter().enumerate() {
        let field = format!("checks[{index}]");
        if !py::is_dict(entry) {
            return Err(invalid_plan(&field, "type_mismatch", vec![("allowed", json!(["object"]))]));
        }
        if !keys_equal(entry, &["profile", "path"]) {
            return Err(invalid_plan(&field, "fields_mismatch", vec![("allowed", json!(["profile", "path"]))]));
        }
        let profile = item(entry, "profile");
        if !py::is_str(profile) {
            return Err(invalid_plan(&format!("{field}.profile"), "type_mismatch", vec![("allowed", json!(["string"]))]));
        }
        let mut profiles: Vec<&str> = PROFILES.iter().copied().filter(|p| migration_allowed || *p != CheckProfile::SqliteMigrate.as_str()).collect();
        profiles.sort();
        if !profile.as_str().is_some_and(|p| profiles.contains(&p)) {
            return Err(invalid_plan(&format!("{field}.profile"), "unsupported_value", vec![("allowed", json!(profiles))]));
        }
        let path = item(entry, "path");
        if !py::is_str(path) {
            return Err(invalid_plan(&format!("{field}.path"), "type_mismatch", vec![("allowed", json!(["string"]))]));
        }
        if profile.as_str() == Some(CheckProfile::SqliteMigrate.as_str()) && !matches!(path.as_str(), Some("") | Some("migration.sql")) {
            return Err(invalid_plan(&format!("{field}.path"), "unsupported_value", vec![("allowed", json!(["", "migration.sql"]))]));
        }
    }
    let size = match py::dumps(value, &Dumps::new().ascii(false)) {
        Ok(text) => text.len(),
        Err(error) if error.is("UnicodeEncodeError") => return Err(invalid_plan("$", "invalid_utf8", vec![])),
        Err(error) => return Err(error),
    };
    if let Some(max_plan_bytes) = max_plan_bytes.filter(|max| size > *max) {
        return Err(invalid_plan("$", "limit_exceeded", vec![("limits", json!({"max_bytes": max_plan_bytes}))]));
    }
    Ok(value.clone())
}

/// What the plan engine's one message holds beside the sources: the request, its instructions, the
/// last checks' output and the plan schema.
pub const PLAN_FRAME_RESERVE_BYTES: usize = 64 * 1024;

/// True when the project's sources fit the plan engine's one message ([`frame_holds`]): at most the
/// workspace's file count, no source longer than one framed file, and no more text than that message
/// holds beside its instructions. The plan engine (a data migration, a check that keeps every source,
/// the «plan» setting) frames every source at once; a project past this runs on the tool loop, which
/// reads any file (review 2026-11-29: an imported repository of any ordinary size stopped with
/// source_limit; a project with one long source kept the plan engine, whose frame showed that file's
/// name only). build/ and target/ are not sources the job reads.
pub fn plan_frame_fits(workspace: &dyn Workspace, cfg: &JobsConfig) -> JR<bool> {
    let rows = workspace.list_files()?;
    let sizes: Vec<usize> = py::list(&rows)
        .iter()
        .filter(|row| {
            let path = py::str_of(get(row, "path"));
            !path.starts_with("build/") && !path.starts_with("target/")
        })
        .map(|row| py::num(get(row, "bytes")).unwrap_or(0.0) as usize)
        .collect();
    Ok(frame_holds(&sizes, cfg))
}

/// Whether the plan engine's one message holds sources of these sizes whole: the one rule
/// [`plan_frame_fits`] routes by and [`frame_selection`] frames by.
fn frame_holds(sizes: &[usize], cfg: &JobsConfig) -> bool {
    let budget = cfg.ws.max_source_bytes.min(cfg.context_bytes.saturating_sub(PLAN_FRAME_RESERVE_BYTES));
    sizes.len() <= cfg.ws.max_files && sizes.iter().sum::<usize>() <= budget && sizes.iter().all(|n| *n <= cfg.ws.max_file_bytes)
}

/// The sources the plan engine's one message holds when the project is larger than it: first the files
/// a text in `named` mentions (the request, the migration's binding: by path or by file name) and
/// migration.sql, then the others, shallowest first, while the frame's file count and its text
/// ([`plan_frame_fits`]' budget) allow; a file longer than one framed source is left out. Returns the
/// frame and the paths left out, in order. A project that fits comes back whole.
pub fn frame_selection(snapshot: Map<String, Value>, named: &[&str], cfg: &JobsConfig) -> (Map<String, Value>, Vec<String>) {
    let budget = cfg.ws.max_source_bytes.min(cfg.context_bytes.saturating_sub(PLAN_FRAME_RESERVE_BYTES));
    let size = |t: &Value| py::str_of(t).len();
    if frame_holds(&snapshot.values().map(size).collect::<Vec<_>>(), cfg) {
        return (snapshot, Vec::new());
    }
    let mentioned = |path: &str| {
        let file = path.rsplit('/').next().unwrap_or(path);
        path == "migration.sql" || named.iter().any(|text| text.contains(path) || (file.len() >= 3 && text.contains(file)))
    };
    let mut order: Vec<(bool, usize, String)> = snapshot.keys().map(|p| (!mentioned(p), p.matches('/').count(), p.clone())).collect();
    order.sort();
    let (mut selected, mut omitted, mut used) = (Map::new(), Vec::new(), 0usize);
    for (_, _, path) in order {
        let bytes = size(&snapshot[&path]);
        if selected.len() < cfg.ws.max_files && used + bytes <= budget && bytes <= cfg.ws.max_file_bytes {
            used += bytes;
            selected.insert(path.clone(), snapshot[&path].clone());
        } else {
            omitted.push(path);
        }
    }
    (selected, omitted)
}

/// What `apply_plan_changes` needs besides the plan.
pub struct Apply<'a> {
    pub support: &'a Value,
    pub require_source_change: bool,
    pub migration_allowed: bool,
    pub source_readonly: bool,
    /// The tool loop's writes: past the strict level the sandbox's raised listing bounds them. The
    /// plan engine frames every source in one context, so it keeps the workspace limits.
    pub tool_loop: bool,
}

/// Preflight exact replacements, then commit using the existing guarded writer.
pub fn apply_plan_changes(workspace: &dyn Workspace, plan: &Value, a: &Apply, cfg: &JobsConfig) -> JR<()> {
    validate_plan(plan, a.migration_allowed, cfg.max_plan_bytes)?;
    apply_validated(workspace, plan, a, cfg)
}

/// [`apply_plan_changes`] for a plan the host built itself from a smaller request (notebook_edit:
/// the whole notebook from one cell). What bounds a model's message does not apply (review
/// 2026-11-29: a notebook past 128 KiB could not be edited); every other check does, the size of
/// each file included.
pub fn apply_host_built_changes(workspace: &dyn Workspace, plan: &Value, a: &Apply, cfg: &JobsConfig) -> JR<()> {
    validate_plan_bounded(plan, a.migration_allowed, None)?;
    apply_validated(workspace, plan, a, cfg)
}

fn apply_validated(workspace: &dyn Workspace, plan: &Value, a: &Apply, cfg: &JobsConfig) -> JR<()> {
    let files = py::list(item(plan, "files")).to_vec();
    let edits = py::list(item(plan, "edits")).to_vec();
    if a.source_readonly && (!files.is_empty() || !edits.is_empty()) {
        // Sampling is advisory. Reject the whole batch, even identical copies,
        // before workspace reads/writes or edit preflight can publish anything.
        return Err(JobError::value("source_preservation_required"));
    }
    // The workspace's reentrant lock prevents another operation on this owner
    // between hash validation and publication. No await occurs in this batch.
    workspace.lock()?;
    let outcome = apply_locked(workspace, &files, &edits, a, cfg);
    workspace.unlock()?;
    outcome
}

fn apply_locked(workspace: &dyn Workspace, files: &[Value], edits: &[Value], a: &Apply, cfg: &JobsConfig) -> JR<()> {
    if workspace.running()? {
        return Err(JobError::value("workspace_busy"));
    }
    let rows = workspace.list_files()?;
    // sizes: path -> bytes, in the workspace's order; path values kept for workspace calls.
    let mut sizes: Vec<(String, Value, Value)> = Vec::new();
    for row in py::list(&rows) {
        let path = py::idx(row, "path")?.clone();
        let bytes = py::idx(row, "bytes")?.clone();
        let key = py::str_of(&path);
        match sizes.iter_mut().find(|(k, _, _)| *k == key) {
            Some(slot) => slot.2 = bytes,
            None => sizes.push((key, path, bytes)),
        }
    }
    let mut existing_case: Vec<(String, String)> = Vec::new();
    for (path, _, _) in &sizes {
        let key = path_key(path);
        match existing_case.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = path.clone(),
            None => existing_case.push((key, path.clone())),
        }
    }
    let existing = |key: &str| existing_case.iter().find(|(k, _)| k == key).map(|(_, p)| p.clone());
    let mut changes: Vec<(Value, Value)> = files.iter().map(|f| (item(f, "path").clone(), item(f, "content").clone())).collect();
    let support_path = get(a.support, "path");
    for entry in files.iter().chain(edits.iter()) {
        let path = item(entry, "path");
        workspace.parts(path)?;
        if py::truthy(a.support) && path_key_v(path) == path_key_v(support_path) {
            return Err(JobError::value("host_support_immutable"));
        }
        if let Some(found) = existing(&path_key_v(path)) {
            if Some(found.as_str()) != path.as_str() {
                return Err(JobError::value("project_path_alias"));
            }
        }
    }
    // Reject file/directory collisions and macOS equivalent parent names
    // before the first write, including collisions between planned files.
    let mut paths: Vec<String> = sizes.iter().map(|(k, _, _)| k.clone()).collect();
    paths.extend(files.iter().map(|f| py::str_of(item(f, "path"))));
    paths.extend(edits.iter().map(|e| py::str_of(item(e, "path"))));
    let file_keys: std::collections::HashSet<String> = paths.iter().map(|p| path_key(p)).collect();
    let mut directories: std::collections::HashMap<String, String> = Default::default();
    for path in &paths {
        let parts: Vec<&str> = path.split('/').collect();
        for count in 1..parts.len() {
            let parent = parts[..count].join("/");
            let key = path_key(&parent);
            if file_keys.contains(&key) {
                return Err(JobError::value("project_path_conflict"));
            }
            if directories.get(&key).is_some_and(|d| *d != parent) {
                return Err(JobError::value("project_path_alias"));
            }
            directories.insert(key, parent);
        }
    }
    let mut grouped: Vec<(Value, Vec<(usize, Value)>)> = Vec::new();
    for (index, entry) in edits.iter().enumerate() {
        let path = item(entry, "path").clone();
        match grouped.iter_mut().find(|(p, _)| *p == path) {
            Some(slot) => slot.1.push((index, entry.clone())),
            None => grouped.push((path, vec![(index, entry.clone())])),
        }
    }
    for (path, group) in &grouped {
        let key = py::str_of(path);
        if !sizes.iter().any(|(k, _, _)| *k == key) {
            return Err(JobError::value("edit_file_missing"));
        }
        let source_value = workspace.read_file(path)?;
        let source = py::text_of(&source_value).unwrap_or_default();
        if py::sha256_hex(&py::encode(&source_value)?) != py::str_of(item(&group[0].1, "before_sha256")) {
            return Err(JobError::value("edit_version_mismatch"));
        }
        let mut intervals: Vec<(usize, usize, Value, usize)> = Vec::new();
        for (index, entry) in group {
            let old = py::text_of(item(entry, "old")).unwrap_or_default();
            let Some(offset) = source.find(&old) else {
                return Err(literal_edit_error("edit_source_missing", *index, path, 0));
            };
            let next = offset + source[offset..].chars().next().map(char::len_utf8).unwrap_or(1);
            if next <= source.len() && source[next..].contains(&old) {
                return Err(literal_edit_error("edit_source_ambiguous", *index, path, 2));
            }
            intervals.push((offset, offset + old.len(), item(entry, "new").clone(), *index));
        }
        intervals.sort_by_key(|interval| interval.0);
        for pair in intervals.windows(2) {
            let (left, right) = (&pair[0], &pair[1]);
            if right.0 < left.1 {
                // Report only the first conflict, original plan indices and
                // half-open UTF-8 byte spans. Never expose source/replacements.
                let spans: Vec<Value> = [left, right].iter().map(|(start, end, _, _)| json!({"start_byte": start, "end_byte": end})).collect();
                return Err(JobError::value("edit_source_overlap").with(
                    "plan_error",
                    dict(vec![
                        ("field", s("edits")),
                        ("reason", s("edit_source_overlap")),
                        ("path", path.clone()),
                        ("edit_indices", json!([left.3, right.3])),
                        ("original_spans", Value::Array(spans)),
                    ]),
                ));
            }
        }
        let mut updated = source.clone();
        for (start, end, replacement, _) in intervals.iter().rev() {
            updated = format!("{}{}{}", &updated[..*start], py::text_of(replacement).unwrap_or_default(), &updated[*end..]);
        }
        changes.push((path.clone(), s(&updated)));
    }
    // Where commands write in the project (any level but strict) a project holds as many sources as
    // it needs, each up to the sandbox's TOLERANT_MAX_FILE_BYTES (audit 2026-11-29: 128 files, then
    // 1024, then 128 KiB a file refused writes a real project needs); what is bounded is one message,
    // by the plan's own size. Strict keeps the workspace's limits. The plan engine follows the same
    // rule (coordinator, 2026-11-29): its frame chooses which sources it shows ([`frame_selection`]).
    let raised = workspace.terminal() != "strict";
    let max_file_bytes = if raised { earendel_sandbox::terminal::TOLERANT_MAX_FILE_BYTES } else { cfg.ws.max_file_bytes };
    for (path, content) in &changes {
        let size = py::encode(content).map(|b| b.len()).unwrap_or(0);
        if size > max_file_bytes {
            let detail = format!("One file may hold at most {} here: split it into smaller files.", if raised { format!("{} MiB", max_file_bytes >> 20) } else { format!("{} KiB", max_file_bytes >> 10) });
            return Err(JobError::value("file_too_large").with("plan_error", s(&detail)));
        }
        let key = py::str_of(path);
        match sizes.iter_mut().find(|(k, _, _)| *k == key) {
            Some(slot) => slot.2 = json!(size),
            None => sizes.push((key, path.clone(), json!(size))),
        }
    }
    let total: f64 = sizes.iter().map(|(_, _, b)| py::num(b).unwrap_or(0.0)).sum();
    if !raised && (sizes.len() > cfg.ws.max_files || total > cfg.ws.max_source_bytes as f64) {
        // Only the strict level the person chose reaches here (not «delete files»: a project may hold
        // what it needs, audit 2026-11-29).
        let detail = format!(
            "At the strict terminal level a project holds at most {} files and {} MB of sources, and this write would pass it. Put generated data under build/ (it is not a source), or write fewer, larger files; at the protected level, which the person chooses, a project holds as many sources as it needs.",
            cfg.ws.max_files,
            cfg.ws.max_source_bytes >> 20
        );
        return Err(JobError::value("source_limit").with("plan_error", s(&detail)));
    }
    // Validate the entire batch first, including hashes and immutable paths.
    // Identical writes are not repairs and must not invalidate artifacts or
    // create rollback versions merely by repeating the existing source.
    let mut effective = Vec::new();
    for (path, content) in changes {
        let present = existing_case.iter().any(|(_, p)| Some(p.as_str()) == path.as_str());
        if !present || !py::eq(&workspace.read_file(&path)?, &content) {
            effective.push((path, content));
        }
    }
    if a.require_source_change && effective.is_empty() {
        return Err(JobError::value("source_change_required"));
    }
    let mut written: Vec<Value> = Vec::new();
    for (path, content) in &effective {
        match workspace.write_file(path, content).map_err(|error| previous_too_large_detail(error, path)) {
            Ok(()) => written.push(path.clone()),
            Err(error) if error.is("OSError") || error.is("ValueError") => {
                let mut failed = false;
                for path in written.iter().rev() {
                    match workspace.rollback_file(path) {
                        Ok(()) => {}
                        Err(e) if e.is("OSError") || e.is("ValueError") => failed = true,
                        Err(e) => return Err(e),
                    }
                }
                if failed {
                    return Err(JobError::value("project_update_rollback_failed"));
                }
                return Err(error);
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// The sandbox refuses a write onto an existing file that is not listed as a source and too large
/// to keep as its previous version; the model reads what happened and what to do.
fn previous_too_large_detail(error: JobError, path: &Value) -> JobError {
    if error.message() != "previous_version_too_large" {
        return error;
    }
    let detail = format!(
        "{} already exists and is too large to keep as a previous version, so it was left as it was. Write to another path, or remove it with a command first.",
        py::str_of(path)
    );
    error.with("plan_error", s(&detail))
}

/// Read compiler headers/spans/notes; source excerpts and warnings are noise.
fn rust_error_blocks(stderr: &str, workspace_root: Option<&str>) -> Vec<Value> {
    let root = workspace_root.map(|r| format!("{}/", text::rstrip_chars(r, "/")));
    let cleaned = pyre!(r"\x1b\[[0-?]*[ -/]*[@-~]").sub("", stderr, 0);
    let mut out = Vec::new();
    let mut current: Option<Map<String, Value>> = None;
    for line in py::splitlines(&cleaned) {
        if let Some(header) = pyre!(r"^error(?:\[(E\d{4})\])?:\s*(.*)$").match_(line) {
            if let Some(c) = current.take() {
                out.push(Value::Object(c));
            }
            let message = header.group(2).unwrap_or("");
            // rustc's final error count is a footer, not another repair cause.
            current = if message.starts_with("aborting due to ") {
                None
            } else {
                let mut m = Map::new();
                m.insert("code".into(), header.group(1).map(s).unwrap_or(Value::Null));
                m.insert("message".into(), s(message));
                m.insert("locations".into(), json!([]));
                m.insert("details".into(), json!([]));
                Some(m)
            };
            continue;
        }
        if pyre!(r"^warning(?:\[[^]]+\])?:").is_match(line) {
            if let Some(c) = current.take() {
                out.push(Value::Object(c));
            }
        }
        let Some(cur) = current.as_mut() else { continue };
        if let Some(span) = pyre!(r"^\s*(?:-->|:::)\s+(.+):(\d+):(\d+)\s*$").match_(line) {
            let mut path = span.group(1).unwrap_or("").to_string();
            if let Some(root) = &root {
                if let Some(rest) = path.strip_prefix(root.as_str()) {
                    path = rest.to_string();
                }
            }
            let value = format!("{}:{}:{}", path, span.group(2).unwrap_or(""), span.group(3).unwrap_or(""));
            let locations = cur.get_mut("locations").and_then(Value::as_array_mut).expect("locations");
            if !locations.iter().any(|v| v.as_str() == Some(value.as_str())) {
                locations.push(s(&value));
            }
            continue;
        }
        let detail = pyre!(r"^\s*(?:=\s*)?(?:help|note):\s*(.+)$").match_(line);
        let label = pyre!(r"^\s*\|\s*[\^~\-]+\s+(.+)$").match_(line);
        let continuation = pyre!(r"^\s+((?:expected|found)\s+.+)$").match_(line);
        let value = if let Some(d) = detail {
            Some(text::strip(text::lstrip_chars(text::strip(d.as_str()), "= ")).to_string())
        } else if let Some(l) = label {
            l.group(1).map(String::from)
        } else {
            continuation.and_then(|c| c.group(1).map(String::from))
        };
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            let value = text::split_ws(&value).join(" ");
            let details = cur.get_mut("details").and_then(Value::as_array_mut).expect("details");
            if !details.iter().any(|v| v.as_str() == Some(value.as_str())) {
                details.push(s(&value));
            }
        }
    }
    if let Some(c) = current {
        out.push(Value::Object(c));
    }
    out
}

/// Bound actual unique Rust causes without changing the retained raw results.
pub fn rust_error_summary(feedback: &[Value], workspace_root: Option<&str>, max_bytes: i128) -> JR<Value> {
    if max_bytes < 256 {
        return Err(JobError::value("invalid_diagnostic_limit"));
    }
    let mut unique: Vec<(String, Map<String, Value>)> = Vec::new();
    let mut parsed = 0i64;
    for entry in feedback {
        let profile = get(entry, "profile");
        let Some(name) = profile.as_str().filter(|p| matches!(CheckProfile::from_name(p), Some(CheckProfile::RustBuild | CheckProfile::RustTest | CheckProfile::CargoBuild | CheckProfile::CargoTest))) else {
            continue;
        };
        let stderr = if py::has(entry, "stderr") { py::str_of(get(entry, "stderr")) } else { String::new() };
        for error in rust_error_blocks(&stderr, workspace_root) {
            parsed += 1;
            // Compiler source lines and warning differences do not affect the
            // identity; distinct type/borrow details and locations still do.
            let key = py::dumps(&error, &Dumps::new().ascii(false).sorted(true))?;
            match unique.iter_mut().find(|(k, _)| *k == key) {
                Some((_, row)) => {
                    let profiles = row.get_mut("profiles").and_then(Value::as_array_mut).expect("profiles");
                    if !profiles.iter().any(|p| p.as_str() == Some(name)) {
                        profiles.push(s(name));
                    }
                }
                None => {
                    let mut row = error.as_object().cloned().unwrap_or_default();
                    row.insert("profiles".into(), json!([name]));
                    unique.push((key, row));
                }
            }
        }
    }
    let count = unique.len() as i64;
    let mut summary = dict(vec![
        ("errors", json!([])),
        ("parsed_error_count", json!(parsed)),
        ("unique_error_count", json!(count)),
        ("deduplicated_error_count", json!(parsed - count)),
        ("omitted_error_count", json!(count)),
        ("max_bytes", json!(max_bytes)),
    ]);
    let mut omitted = count;
    for (_, error) in unique {
        summary["errors"].as_array_mut().expect("errors").push(Value::Object(error));
        omitted -= 1;
        summary["omitted_error_count"] = json!(omitted);
        if py::dumps(&summary, &Dumps::new().ascii(false))?.len() as i128 > max_bytes {
            summary["errors"].as_array_mut().expect("errors").pop();
            omitted += 1;
            summary["omitted_error_count"] = json!(omitted);
            // Keep compiler order: later, smaller records must not displace the
            // first observed cause. All excluded causes remain counted above.
            break;
        }
    }
    Ok(summary)
}

/// Narrow known actor sampling; never grant workspace authority.
pub fn plan_schema_for_messages(messages: &Value, cfg: &JobsConfig) -> Value {
    plan_schema_identity(messages, cfg).0
}

/// [`plan_schema_for_messages`], and whether Python returns `PLAN_SCHEMA` itself (not a copy).
pub fn plan_schema_identity(messages: &Value, cfg: &JobsConfig) -> (Value, bool) {
    let schema = plan_schema_inner(messages, cfg);
    let same = &schema == plan_schema();
    // Python returns the module object unless it built a modified copy; an unmodified copy
    // only arises with sqlite_migration absent, where `schema` is PLAN_SCHEMA itself.
    (schema, same)
}

fn plan_schema_inner(messages: &Value, cfg: &JobsConfig) -> Value {
    let base = plan_schema().clone();
    let compact = format!("{COMPACT_NON_RUST_INSTRUCTION}{}", dc::CONTEXT_FRAME_INSTRUCTION);
    let Some(list) = messages.as_array().filter(|l| l.len() == 2 && l.iter().all(py::is_dict)) else {
        return base;
    };
    let system = item(&list[0], "content");
    let known = [INSTRUCTION, GENERIC_INSTRUCTION, NON_RUST_INSTRUCTION, compact.as_str()];
    if !py::eq(item(&list[0], "role"), &s("system"))
        || !system.as_str().is_some_and(|c| known.contains(&c))
        || !py::eq(item(&list[1], "role"), &s("user"))
    {
        return base;
    }
    let content = item(&list[1], "content");
    if !py::is_str(content) || str_len(content) > cfg.context_bytes {
        return base;
    }
    let context = match dc::decode_context(content, &cfg.ws) {
        Ok(v) => v,
        Err(e) if matches!(e.kind, "ValueError" | "JSONDecodeError" | "UnicodeDecodeError" | "RecursionError") => return base,
        Err(_) => return base,
    };
    let phase = item(&context, "task_phase");
    if !py::is_dict(&context) || !phase.as_str().is_some_and(|p| ["implement", "repair", "verify"].contains(&p)) {
        return base;
    }
    if system.as_str() == Some(GENERIC_INSTRUCTION) && item(&context, "runtime") != "generic" {
        return base;
    }
    let runtime_known = item(&context, "runtime").as_str().is_some_and(|r| r == "node" || r == "python");
    if (system.as_str() == Some(NON_RUST_INSTRUCTION) || system.as_str() == Some(compact.as_str())) && !runtime_known {
        return base;
    }
    let mut schema = base.clone();
    if py::is_dict(item(&context, "sqlite_migration")) {
        schema["properties"]["checks"]["items"]["properties"]["profile"]["enum"]
            .as_array_mut()
            .expect("enum")
            .push(s(CheckProfile::SqliteMigrate.as_str()));
    }
    let source = item(&context, "source");
    let feedback = item(&context, "last_feedback");
    let source_ok = pyobj::kind(source).is_none()
        && source.as_object().is_some_and(|m| m.values().all(|t| t.is_string()));
    if !source_ok {
        return base;
    }
    let source_empty = source.as_object().is_none_or(|m| m.is_empty());
    if item(&context, "source_readonly") == &json!(true) && !source_empty && runtime_known {
        let mut verification = schema.clone();
        verification["properties"]["files"]["maxItems"] = json!(0);
        verification["properties"]["edits"]["maxItems"] = json!(0);
        return verification;
    }
    if phase.as_str() == Some("verify") {
        return schema;
    }
    if source_empty {
        let mut creation = schema.clone();
        set_key(&mut creation["properties"]["files"], "minItems", json!(1));
        set_key(&mut creation["properties"]["files"]["items"]["properties"]["path"], "minLength", json!(1));
        set_key(&mut creation["properties"]["files"]["items"]["properties"]["content"], "minLength", json!(1));
        creation["properties"]["edits"]["maxItems"] = json!(0);
        return creation;
    }
    let rows = feedback.as_array();
    let current_duplicate_representation = rows.is_some_and(|rows| {
        rows.iter().any(|row| {
            py::is_dict(row)
                && py::eq(item(row, "reason"), &s("invalid_plan"))
                && py::is_dict(item(row, "plan_error"))
                && py::eq(item(item(row, "plan_error"), "reason"), &s("duplicate_path"))
        })
    });
    let failed_checks = rows.is_some_and(|rows| {
        rows.iter().any(|row| {
            py::is_dict(row)
                && item(row, "profile").as_str().is_some_and(|p| PROFILES.contains(&p))
                && item(row, "ok") == &json!(false)
        })
    });
    let report = item(&context, "model_review");
    if phase.as_str() == Some("repair")
        && item(&context, "source_readonly") != &json!(true)
        && py::is_dict(report)
        && item(report, "finish") == &json!(false)
        && !failed_checks
        && !current_duplicate_representation
    {
        // A static concern is not a failed executed check. Unfinished repair
        // needs source, while finish:true retains bounded critic disagreement.
        let (mut complete, mut full_files, mut edits) = (schema.clone(), schema.clone(), schema.clone());
        set_key(&mut complete["properties"]["finish"], "enum", json!([true]));
        for repair in [&mut full_files, &mut edits] {
            set_key(&mut repair["properties"]["finish"], "enum", json!([false]));
        }
        set_key(&mut full_files["properties"]["files"], "minItems", json!(1));
        edits["required"].as_array_mut().expect("required").push(s("edits"));
        set_key(&mut edits["properties"]["edits"], "minItems", json!(1));
        if item(&context, "repair_representation_xor") == &json!(true) {
            full_files["properties"]["edits"]["maxItems"] = json!(0);
            edits["properties"]["files"]["maxItems"] = json!(0);
        }
        let completion = if item(&context, "review_repair_required") == &json!(true) { vec![] } else { vec![complete] };
        if py::eq(item(&context, "repair_strategy"), &s("complete_files_after_repeated_unchanged_source")) {
            full_files["properties"]["edits"]["maxItems"] = json!(0);
            let mut any = vec![full_files];
            any.extend(completion);
            return json!({"anyOf": any});
        }
        let mut any = vec![full_files, edits];
        any.extend(completion);
        return json!({"anyOf": any});
    }
    if phase.as_str() != Some("repair") || rows.is_none() || !(current_duplicate_representation || failed_checks) {
        return schema;
    }
    let duplicate_representation =
        current_duplicate_representation || item(&context, "repair_representation_xor") == &json!(true);
    let (mut full_files, mut edits) = (schema.clone(), schema.clone());
    set_key(&mut full_files["properties"]["files"], "minItems", json!(1));
    edits["required"].as_array_mut().expect("required").push(s("edits"));
    set_key(&mut edits["properties"]["edits"], "minItems", json!(1));
    if duplicate_representation {
        // Remember this job's collision through subsequent failed checks.
        // Ordinary jobs retain their established valid mixed-batch schema.
        full_files["properties"]["edits"]["maxItems"] = json!(0);
        edits["properties"]["files"]["maxItems"] = json!(0);
    }
    if py::eq(item(&context, "repair_strategy"), &s("complete_files_after_repeated_missing_edit")) {
        return full_files;
    }
    if py::eq(item(&context, "repair_strategy"), &s("complete_files_after_repeated_unchanged_source")) {
        full_files["properties"]["edits"]["maxItems"] = json!(0);
        return full_files;
    }
    // The grammar converter cannot combine properties and anyOf in one node.
    // Complete object branches keep every original bound and required field.
    json!({"anyOf": [full_files, edits]})
}

/// `d[key] = value` on a dict node (insertion order kept for an existing key, appended otherwise).
fn set_key(node: &mut Value, key: &str, value: Value) {
    if let Some(m) = node.as_object_mut() {
        m.insert(key.into(), value);
    }
}

/// Project host-selected tool paths to availability, without granting tools.
///
/// Only the final actor fallback uses this view. Actual executable selection stays with the
/// host; its complete snapshot is retained with generation. Unknown metadata shapes remain
/// unchanged rather than inventing availability.
pub fn compact_actor_prerequisites(prerequisites: &Value) -> Value {
    let mut result = prerequisites.clone();
    let tools = get(prerequisites, "tools");
    let tools_ok = pyobj::kind(tools).is_none()
        && tools.as_object().is_some_and(|m| m.values().all(|p| p.is_null() || p.is_string()));
    if !tools_ok || py::has(prerequisites, "tools_available") {
        return result;
    }
    let available: Map<String, Value> =
        tools.as_object().expect("dict").iter().map(|(k, v)| (k.clone(), json!(py::truthy(v)))).collect();
    let map = result.as_object_mut().expect("dict");
    map.insert("tools_available".into(), Value::Object(available));
    map.shift_remove("tools");
    result
}

fn same_type_eq(a: &Value, b: &Value) -> bool {
    let same = match (a, b) {
        (Value::Bool(_), Value::Bool(_)) | (Value::String(_), Value::String(_)) => true,
        (Value::Number(_), Value::Number(_)) => pyobj::is_int(a) == pyobj::is_int(b),
        _ => false,
    };
    same && py::eq(a, b)
}

/// Actor-only semantic fallback; the complete check/history stays untouched.
pub fn compact_migration_feedback(entry: &Value, bounded: &Value, binding: &Value, source_hashes: &Map<String, Value>) -> (Value, bool) {
    let profile = get(entry, "profile");
    if binding.is_null()
        || !profile.as_str().is_some_and(|p| PROFILES.contains(&p))
        || get(entry, "ok") != &json!(true)
        || !pyobj::is_int(get(entry, "exit_code"))
        || !py::eq(get(entry, "exit_code"), &json!(0))
        || get(entry, "timed_out") != &json!(false)
        || get(entry, "cancelled") != &json!(false)
    {
        return (bounded.clone(), false);
    }
    let mut result = bounded.as_object().cloned().unwrap_or_default();
    match profile.as_str().and_then(CheckProfile::from_name) {
        Some(CheckProfile::SqliteMigrate) => {
            let proof = get(entry, "migration_proof");
            let fields = ["name", "type", "not_null", "primary_key"];
            let path_hash = get(entry, "path").as_str().and_then(|p| source_hashes.get(p)).cloned().unwrap_or(Value::Null);
            if !keys_equal(proof, &["data_id", "base_version", "input_sha256", "sql_sha256", "runner_sha256", "candidate"])
                || pyobj::kind(proof).is_some()
                || !py::eq(&proof["data_id"], &binding["data_id"])
                || !py::eq(&proof["base_version"], &binding["current"]["user_version"])
                || !py::eq(&proof["input_sha256"], &binding["current"]["sha256"])
                || !py::eq(&proof["sql_sha256"], &path_hash)
            {
                return (bounded.clone(), false);
            }
            let candidate = &proof["candidate"];
            let next_version = py::num(&proof["base_version"]).map(|n| n + 1.0);
            let tables_ok = candidate["tables"].as_array().is_some_and(|tables| {
                tables.iter().all(|table| {
                    py::is_dict(table)
                        && keys_equal(table, &["name", "row_count", "columns"])
                        && table["columns"].as_array().is_some_and(|cols| {
                            cols.iter().all(|c| py::is_dict(c) && keys_equal(c, &fields))
                        })
                })
            });
            if !py::is_dict(candidate)
                || !keys_equal(candidate, &["sha256", "size", "user_version", "schema_sha256", "tables"])
                || py::num(&candidate["user_version"]) != next_version
                || !tables_ok
            {
                return (bounded.clone(), false);
            }
            let stdout = if py::has(entry, "stdout") { get(entry, "stdout").clone() } else { s("") };
            let observed = match stdout.as_str() {
                Some(text_value) => match pyobj::loads(&s(text_value), &pyobj::Loads::default()) {
                    Ok(v) => v,
                    Err(_) => return (bounded.clone(), false),
                },
                None if pyobj::bytes_of(&stdout).is_some() => {
                    match pyobj::loads_bytes(&pyobj::bytes_of(&stdout).unwrap_or_default(), &pyobj::Loads::default()) {
                        Ok(v) => v,
                        Err(_) => return (bounded.clone(), false),
                    }
                }
                None => return (bounded.clone(), false),
            };
            let expected = dict(vec![
                ("ok", json!(true)),
                ("input_sha256", proof["input_sha256"].clone()),
                ("sql_sha256", proof["sql_sha256"].clone()),
                ("output_sha256", candidate["sha256"].clone()),
                ("user_version", candidate["user_version"].clone()),
            ]);
            if !py::eq(&observed, &expected) {
                return (bounded.clone(), false);
            }
            // Input data/version and SQL hash are already present exactly once in
            // the full selected_data and source_sha256 dictionaries. References do
            // not grant authority; constructor/check/commit still validate the host.
            let tables: Vec<Value> = candidate["tables"]
                .as_array()
                .expect("tables")
                .iter()
                .map(|table| {
                    let columns: Vec<Value> = table["columns"]
                        .as_array()
                        .expect("columns")
                        .iter()
                        .map(|c| Value::Array(fields.iter().map(|k| c[*k].clone()).collect()))
                        .collect();
                    json!([table["name"].clone(), table["row_count"].clone(), columns])
                })
                .collect();
            let path_text = py::dumps_default(get(entry, "path")).unwrap_or_default();
            let mut proof_view = dict(vec![
                ("input_ref", s("sqlite_migration.selected_data")),
                ("sql_sha256_ref", s(&format!("source_sha256[{path_text}]"))),
                ("runner_sha256", proof["runner_sha256"].clone()),
                (
                    "candidate",
                    dict(["sha256", "size", "user_version", "schema_sha256"].iter().map(|k| (*k, candidate[*k].clone())).collect()),
                ),
                ("table_fields", json!(["name", "row_count", "columns"])),
                ("column_fields", json!(fields)),
                ("tables", Value::Array(tables)),
            ]);
            let base_tables = &binding["current"]["tables"];
            let candidate_tables = candidate["tables"].as_array().expect("tables");
            if let Some(base_tables) = base_tables.as_array().filter(|b| b.len() == candidate_tables.len()) {
                let mut additions = Map::new();
                let mut lossless = true;
                for (index, (base, table)) in base_tables.iter().zip(candidate_tables).enumerate() {
                    let base_cols = base["columns"].as_array();
                    let table_cols = table["columns"].as_array().expect("columns");
                    let prefix_ok = base_cols.is_some_and(|b| b.len() <= table_cols.len() && py::eq(&json!(table_cols[..b.len()]), &json!(b)))
                        || base_cols.is_some_and(|b| b.len() > table_cols.len() && false);
                    if !py::is_dict(base)
                        || !keys_equal(base, &["name", "row_count", "columns"])
                        || base_cols.is_none()
                        || !py::eq(&base["name"], &table["name"])
                        || !py::eq(&base["row_count"], &table["row_count"])
                        || !prefix_ok
                    {
                        lossless = false;
                        break;
                    }
                    let base_len = base_cols.expect("columns").len();
                    if table_cols.len() > base_len {
                        additions.insert(index.to_string(), Value::Array(table_cols[base_len..].to_vec()));
                    }
                }
                if lossless {
                    // An exact schema prefix and unchanged table/row identities can
                    // be represented losslessly by the existing full input schema.
                    let m = proof_view.as_object_mut().expect("dict");
                    m.shift_remove("column_fields");
                    m.shift_remove("table_fields");
                    m.shift_remove("tables");
                    m.insert("tables_ref".into(), s("sqlite_migration.selected_data.current.tables"));
                    m.insert("append_columns".into(), Value::Object(additions));
                }
            }
            result.insert("migration_proof".into(), proof_view);
            // The successful runner JSON is a byte-proven duplicate of these same
            // identities/outcome. Its raw bytes remain in the original feedback.
            let keys: Vec<String> = result.keys().cloned().collect();
            for key in keys {
                if key == "stdout" || key.starts_with("stdout_") {
                    result.shift_remove(&key);
                }
            }
            result.insert("stdout_ref".into(), s("migration_proof"));
        }
        Some(CheckProfile::NodeTest) => {
            let output = if py::has(entry, "stdout") { get(entry, "stdout").clone() } else { s("") };
            let Some(output) = output.as_str().map(String::from) else {
                return (bounded.clone(), false);
            };
            let mut counts = Map::new();
            for key in ["tests", "suites", "pass", "fail", "cancelled", "skipped", "todo"] {
                // Node's TAP and default spec reporters use different fixed marks.
                let pattern = format!("^(?:# |\u{2139} ){key} ([0-9]+)\\s*$");
                let re = pycompat::re::Re::compile(&pattern, pycompat::re::M);
                let found = re.findall(&output);
                if found.len() != 1 {
                    return (bounded.clone(), false);
                }
                counts.insert(key.into(), json!(found[0].one().parse::<i128>().unwrap_or(0)));
            }
            let n = |k: &str| counts[k].as_i64().unwrap_or(0);
            if n("tests") <= 0 || n("fail") != 0 || n("cancelled") != 0 || n("pass") + n("skipped") + n("todo") != n("tests") {
                return (bounded.clone(), false);
            }
            for key in ["stdout", "stdout_omitted_bytes", "stdout_same_as_sha256"] {
                result.shift_remove(key);
            }
            result.insert("stdout_counts".into(), Value::Object(counts));
            result.insert("stdout_sha256".into(), s(&py::sha256_hex(output.as_bytes())));
        }
        Some(CheckProfile::PythonTest) => {
            let output = get(entry, "stderr");
            let Some(output) = output.as_str().map(String::from) else {
                return (bounded.clone(), false);
            };
            if get(entry, "stdout") != &s("") {
                return (bounded.clone(), false);
            }
            // Only the complete successful stdlib verbose report has this view.
            // Unknown output, skips, subtests and failures retain their excerpts.
            let re = pyre!(r"((?:test_[A-Za-z0-9_]+ \([^\r\n]+\) \.\.\. ok\n)+)\n-{70}\nRan ([1-9][0-9]*) tests? in ([0-9]+(?:\.[0-9]+)?)s\n\nOK\n");
            let Some(found) = re.fullmatch(&output) else {
                return (bounded.clone(), false);
            };
            let ran = found.group(2).unwrap_or("");
            let lines = py::splitlines(found.group(1).unwrap_or("")).len();
            if ran.len() > 9
                || ran.parse::<usize>().ok() != Some(lines)
                || !found.group(3).unwrap_or("").parse::<f64>().is_ok_and(f64::is_finite)
            {
                return (bounded.clone(), false);
            }
            for key in ["stderr", "stderr_omitted_bytes", "stderr_same_as_sha256"] {
                result.shift_remove(key);
            }
            let n: i64 = ran.parse().unwrap_or(0);
            result.insert("stderr_counts".into(), json!({"tests": n, "pass": n, "skipped": 0}));
            result.insert("stderr_raw_bytes".into(), json!(output.len()));
            result.insert("stderr_sha256".into(), s(&py::sha256_hex(output.as_bytes())));
        }
        _ => {}
    }
    for (key, value) in success_feedback_defaults().as_object().expect("dict") {
        if result.get(key).is_some_and(|v| same_type_eq(v, value)) {
            result.shift_remove(key);
        }
    }
    (Value::Object(result), true)
}

/// `int(text)` for a run of Python `\d` digits (any Unicode decimal digit).
fn py_int(digits: &str) -> i128 {
    let mut n: i128 = 0;
    for c in digits.chars() {
        let d = pycompat::decimal::digit_value(c).unwrap_or(0) as i128;
        n = n.saturating_mul(10).saturating_add(d);
    }
    n
}

/// (tests run, tests failed) read from the runner's own summary, or None when there is none.
///
/// A test check is evidence only when its runner says how many tests ran. Exit code 0 with no
/// summary is not a pass: on 2026-10-19 a suite whose setup never finished exited 0 through a
/// forced process.exit(0) with empty output, and the host counted it as passing (LEARNINGS).
pub fn test_evidence(profile: &str, output: &str) -> Option<(i128, i128)> {
    match CheckProfile::from_name(profile)? {
        CheckProfile::RustTest | CheckProfile::CargoTest => {
            let rows = pyre!(r"test result: \w+\. (\d+) passed; (\d+) failed").findall(output);
            if rows.is_empty() {
                return None;
            }
            let mut ran = 0;
            let mut failed = 0;
            for row in rows {
                if let pycompat::re::Found::Many(groups) = row {
                    ran += py_int(&groups[0]);
                    failed += py_int(&groups[1]);
                }
            }
            Some((ran, failed))
        }
        CheckProfile::PythonTest => {
            let runs = pyre!(r"^Ran (\d+) tests?\b", pycompat::re::M).findall(output);
            if runs.is_empty() {
                // pytest's own summary: «3 passed in 0.02s», «1 failed, 2 passed in 0.10s», «2 errors in …».
                let summary = pyre!(r"^=*\s*((?:\d+ [a-z]+(?:, )?)+) in [\d.]+s", pycompat::re::M).findall(output);
                let line = summary.last()?.one().to_string();
                let count = |word: &str| -> i128 {
                    pyre!(r"(\d+) ([a-z]+)").findall(&line).iter().filter_map(|f| match f {
                        pycompat::re::Found::Many(g) if g[1].starts_with(word) => Some(py_int(&g[0])),
                        _ => None,
                    }).sum()
                };
                let bad = count("failed") + count("error");
                return Some((count("passed") + bad, bad));
            }
            let total = runs.iter().map(|r| py_int(r.one())).sum();
            let mut bad = 0;
            for failure in pyre!(r"^FAILED \(([^)]*)\)", pycompat::re::M).findall(output) {
                for n in pyre!(r"(?:failures|errors)=(\d+)").findall(failure.one()) {
                    bad += py_int(n.one());
                }
            }
            Some((total, bad))
        }
        CheckProfile::NodeTest => {
            let runs = pyre!("^[\u{2139}#] tests (\\d+)$", pycompat::re::M).findall(output);
            if runs.is_empty() {
                // `npm test` at the open level runs the project's own runner: jest's «Tests: 1 failed,
                // 2 passed, 3 total», vitest's «Tests  1 failed | 2 passed (3)», mocha's «2 passing».
                return runner_evidence(output);
            }
            let total: i128 = runs.iter().map(|r| py_int(r.one())).sum();
            let fails = pyre!("^[\u{2139}#] fail (\\d+)$", pycompat::re::M).findall(output);
            Some((total, if fails.is_empty() { 0 } else { fails.iter().map(|r| py_int(r.one())).sum() }))
        }
        // Shell tests have no runner of their own: the host runs each tests/*.sh and prints its name
        // («== tests/x.sh»), and a script's exit code is its verdict. The files that ran are the
        // evidence (collaudo 2026-11-26: a passing shell_test, «10 passed, 0 failed», exit 0, was
        // answered `no_test_summary` for 25 minutes, whatever summary the script printed).
        CheckProfile::ShellTest => {
            let files = pyre!(r"^== \S+\.(?:sh|bash|zsh)\s*$", pycompat::re::M).findall(output);
            (!files.is_empty()).then_some((files.len() as i128, 0))
        }
        CheckProfile::NodeCheck | CheckProfile::PythonCheck | CheckProfile::RustBuild | CheckProfile::CargoBuild | CheckProfile::ShellCheck | CheckProfile::Diagnose | CheckProfile::LaunchGui | CheckProfile::LaunchCli
        | CheckProfile::ScriptSyntax | CheckProfile::CheckWeb | CheckProfile::CheckStaticFile | CheckProfile::CheckMedia | CheckProfile::Recipe | CheckProfile::SqliteMigrate => None,
    }
}

/// The summary of jest, vitest or mocha as `npm test` prints it: (tests, failed).
fn runner_evidence(output: &str) -> Option<(i128, i128)> {
    let failed = |line: &str| pyre!(r"(\d+) fail").findall(line).iter().map(|f| py_int(f.one())).sum::<i128>();
    if let Some(line) = pyre!(r"^Tests:\s+(.*\d+ total)", pycompat::re::M).findall(output).last() {
        let total = pyre!(r"(\d+) total").findall(line.one()).last().map(|f| py_int(f.one()))?;
        return Some((total, failed(line.one())));
    }
    if let Some(line) = pyre!(r"^\s*Tests\s+(.*\(\d+\))\s*$", pycompat::re::M).findall(output).last() {
        let total = pyre!(r"\((\d+)\)").findall(line.one()).last().map(|f| py_int(f.one()))?;
        return Some((total, failed(line.one())));
    }
    let passing: i128 = pyre!(r"^\s*(\d+) passing\b", pycompat::re::M).findall(output).iter().map(|f| py_int(f.one())).sum();
    let failing: i128 = pyre!(r"^\s*(\d+) failing\b", pycompat::re::M).findall(output).iter().map(|f| py_int(f.one())).sum();
    (passing + failing > 0).then_some((passing + failing, failing))
}

/// A passing test check must show the runner's summary: tests ran, none failed.
pub fn guard_test_result(profile: &Value, result: &Value) -> Value {
    if !py::str_of(profile).ends_with("_test") || !py::truthy(get(result, "ok")) {
        return result.clone();
    }
    let part = |key: &str| if py::has(result, key) { py::str_of(get(result, key)) } else { String::new() };
    let output = format!("{}{}", part("stdout"), part("stderr"));
    let with = |reason: &str| {
        let mut out = result.as_object().cloned().unwrap_or_default();
        out.insert("ok".into(), json!(false));
        out.insert("reason".into(), s(reason));
        Value::Object(out)
    };
    match test_evidence(&py::str_of(profile), &output) {
        None => with("no_test_summary"),
        Some((0, _)) => with("no_tests_executed"),
        Some((_, failed)) if failed != 0 => with("tests_failed_despite_exit_0"),
        Some(_) => result.clone(),
    }
}

/// The bounded phase identifiers emitted by a project job.
pub const JOB_PHASES: &[&str] = &[
    "preparing", "brief", "checking_brief", "first_action", "preparing_file", "preparing_edit",
    "generation", "generating_content", "check", "review", "export",
];

/// `clean_job_progress` (runtime_diagnostics): a separate bounded metadata schema, never model
/// text, paths or identifiers.
pub fn clean_job_progress(value: &Value) -> Value {
    let counts: [(&str, i128); 8] = [
        // The tool loop allows 80 turns (MAX_TURNS); 12 hid "di 80" and the counter after round 12.
        ("round", 1000),
        ("round_limit", 1000),
        ("output_bytes", 64 * 1024 * 1024),
        ("thinking_bytes", 64 * 1024 * 1024),
        ("checks_started", 1_000_000),
        ("checks_completed", 1_000_000),
        ("checks_passed", 1_000_000),
        ("checks_failed", 1_000_000),
    ];
    let ages = ["phase_elapsed_ms", "last_event_age_ms", "last_fragment_age_ms"];
    let phase = get(value, "phase");
    if !phase.as_str().is_some_and(|p| JOB_PHASES.contains(&p)) {
        return json!({});
    }
    let mut result = Map::new();
    result.insert("phase".into(), phase.clone());
    for (key, limit) in counts.iter().copied().chain(ages.iter().map(|k| (*k, 3_600_000))) {
        let number = get(value, key);
        match pyobj::int_i128(number) {
            Some(n) if (0..=limit).contains(&n) => {
                result.insert(key.into(), number.clone());
            }
            _ if key == "last_fragment_age_ms" && number.is_null() && py::has(value, key) => {
                result.insert(key.into(), Value::Null);
            }
            _ if key == "last_fragment_age_ms" && !py::has(value, key) => {
                // value.get(key) is None for a missing key too.
                result.insert(key.into(), Value::Null);
            }
            _ => {}
        }
    }
    Value::Object(result)
}

/// `from chat_commands import safe_name`: a plain file name for the sandbox (letters, digits,
/// dot, dash, underscore), unique among `taken`.
pub fn safe_name(name: &Value, taken: &[String]) -> String {
    let raw = if py::truthy(name) { py::str_of(name) } else { "file".into() };
    // Path(str(name)).name: the last non-empty component.
    let base = raw.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
    let base = if raw.chars().all(|c| c == '/') { String::new() } else { base };
    let (stem, suffix) = splitext(&base);
    let stem = pyre!(r"[^A-Za-z0-9._-]+").sub("_", stem, 0);
    let stem = text::head(text::strip_chars(&stem, "._-"), 60).to_string();
    let stem = if stem.is_empty() { "file".to_string() } else { stem };
    let suffix = text::head(&pyre!(r"[^A-Za-z0-9.]+").sub("", suffix, 0), 10).to_string();
    let mut candidate = format!("{stem}{suffix}");
    let mut index = 2;
    while taken.contains(&candidate) {
        candidate = format!("{stem}-{index}{suffix}");
        index += 1;
    }
    candidate
}

/// `os.path.splitext` of a base name: leading dots are not a suffix.
fn splitext(base: &str) -> (&str, &str) {
    let first = base.len() - base.trim_start_matches('.').len();
    match base[first..].rfind('.') {
        Some(dot) => (&base[..first + dot], &base[first + dot..]),
        None => (base, ""),
    }
}

#[cfg(test)]
mod name_rule_tests {
    /// The framed context (earendel-core) mirrors the sandbox's name rule: a source the sandbox
    /// lists must never be refused when it is framed (audit 2026-11-29, ordinary dotfiles).
    #[test]
    fn the_framed_context_and_the_sandbox_agree_on_names() {
        let (jobs, _) = crate::job_runner::configs(std::path::Path::new("scripts"));
        for path in [
            ".gitignore", ".github/workflows/ci.yml", ".eslintrc.json", ".prettierrc", ".env.example", "secrets.py",
            "app/credentials.js", "main.rs", ".env", ".env.local", ".npmrc", ".git/config", "credentials.json",
            "secrets.yaml", "id_rsa", "ID_RSA.pub", "server.key", "build/x", "node_modules/a", ".earendel/x",
            "secrets.sh", "credentials.sh", "secrets.php", "deploy.sh", "index.php",
        ] {
            let sandbox = earendel_sandbox::paths::parts(path, false).map(|p| p.len()).map_err(|e| e.code());
            let framed = jobs.ws.parts(path).map(|p| p.len());
            assert_eq!(sandbox, framed, "{path}");
        }
    }
}
