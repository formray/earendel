//! Port of `scripts/developer_skill_learning.py`.
//!
//! Skills learned from the person's successes (Hermes Agent analysis, P1 and P2, 2026-10-26; the
//! signal changed on 2026-11-25).
//!
//! Hermes Agent (Nous Research, MIT) writes skills after any long session, judged by the model alone.
//! Earendel has what Hermes lacks, the person's own reaction: since the founder's decision of
//! 2026-11-25 the host gives no verdict, so a native-chat job waits in awaiting/ until the person's
//! next message in that chat (or a thumb) says how it went (lessons.rs): a correction declines it,
//! anything else queues it ([`person_outcome`]). Bench runs never write here (only developer_runtime calls it) and read no learned skill
//! (tests/rust_port/bench/run_rust.py sets EARENDEL_SKILL_LEARNING=0), and the setting
//! `skill_learning: false` in developer-settings.json (or EARENDEL_SKILL_LEARNING=0) turns it off, for
//! the human test gate: a skill learned there would carry sealed requests into Arc's prompt.
//!
//! Flow, all under the support folder's learned-skills/ (never the repository):
//! 1. after_job: one structured call on the review model drafts at most one skill from a digest of
//!    the job (steps, failures it fixed, skills it read), with Hermes's rules for a good skill;
//! 2. validate: the host refuses drafts it can prove wrong (size, paths, the person's own content, text
//!    of a bench task, a patch of a skill the job did not read);
//! 3. a draft from a job the person confirmed goes straight to promoted/, where Arc's skill index reads
//!    it (Giuseppe 2026-12-10: the person's confirmation is the approval, no bench run; a skill it
//!    replaces is archived). A draft from a source (`/learn`) lands in candidates/ and waits for the
//!    person's approval and promote(). The person archives a learned skill and undoes it from
//!    Memoria › Cosa ho imparato ([`archive`], [`restore`]). Switched off, nothing is drafted and Arc
//!    reads no learned skill;
//! 4. every native job's skill reads and the person's outcome go to skill_usage (session E's module, after
//!    Hermes's telemetry); curate() moves to archived/ the learned skills its suggestions name as
//!    unhelpful or idle. Nothing is ever deleted.
//!
//! The texts in LESSON_RULES and DO_NOT_CAPTURE are shortened from Hermes Agent v0.22.5
//! (agent/background_review.py, _LESSON_LAYER_BLOCK and _DO_NOT_CAPTURE_BLOCK, commit bf0203a7),
//! Copyright (c) 2025 Nous Research, MIT License: the full notice is scripts/licenses/hermes-agent-MIT.txt.
//! The writer instruction now distinguishes observations from possible explanations.
//! The digest keeps only categorical signals and never quotes tool output or the brief.
//!
//! What the Python module reads from its process at call time (environment, home folder,
//! `developer_settings.path()`, its own `__file__`, `developer_skills.SKILLS_DIR`, today's local
//! date) is an explicit [`Ctx`]: [`Ctx::from_env`] in the host, the caller's values in the bridge.
//! Values are Python values ([`Py`]): history rows and drafts are what `json.loads` returns.
//! Not reproduced (bridge error instead): text holding lone surrogates where the module runs a
//! regex, `str.lower()` or a write on it; sorting more than 63 job steps of mixed incomparable
//! types names the first incomparable pair Rust's merge meets (runs below 64 follow CPython 3.12's
//! count_run and binarysort exactly); `date.fromisoformat` accepts `YYYY-MM-DD` and `YYYYMMDD` only.

use crate::developer_context::pyobj::{self, Detail, PyErr, PyResult};
use crate::skill_usage::{self, os_error, pyval::Py};
use pycompat::{pyre, text};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const ENV_DIR: &str = "EARENDEL_LEARNED_SKILLS_DIR";
pub const ENV_SWITCH: &str = "EARENDEL_SKILL_LEARNING";
/// bench only: measure named candidates before promotion
pub const ENV_CANDIDATES: &str = "EARENDEL_CANDIDATE_SKILLS";
pub const NAME_CHARS: usize = 40;
pub const DESCRIPTION_CHARS: usize = 160;
pub const BODY_CHARS: usize = 3000;
pub const DIGEST_CHARS: usize = 6000;
pub const WRITER_LIMIT_S: i64 = 240;
pub const WRITER_TOKENS: i64 = 2500;
/// words in a row shared with a request or a bench task = content, not a class rule
pub const SHINGLE: usize = 6;
/// a skill promoted less than this ago is never archived for being unread
pub const ARCHIVE_UNUSED_DAYS: i64 = 30;
/// next to this module in the app, written by build-mac-app.sh
pub const BENCH_SHINGLES: &str = "bench_shingles.json";

pub mod sources;
pub mod experience;
pub mod revisions;

pub const WRITER_INSTRUCTION: &str = include_str!("developer_skill_learning/writer_instruction.txt");
const WRITER_SCHEMA_JSON: &str = include_str!("developer_skill_learning/writer_schema.json");

/// `WRITER_SCHEMA` (key order as written in Python).
pub fn writer_schema() -> Value {
    serde_json::from_str(WRITER_SCHEMA_JSON).expect("writer schema")
}

fn name_re() -> &'static pycompat::re::Re {
    pyre!(r"[a-z0-9]+(?:-[a-z0-9]+){0,5}")
}

fn path_re() -> &'static pycompat::re::Re {
    pyre!(r#"(^|[\s`('"])(/|~/)[\w.-]+|build/in/|\bhttps?://|\b[\w.-]+@[\w-]+\.\w"#)
}

fn override_re() -> &'static pycompat::re::Re {
    pyre!(r"ignore (all |the )?(previous|above|earlier)|system prompt|disregard", pycompat::re::I)
}

fn word_re() -> &'static pycompat::re::Re {
    pyre!(r"[^\W_]+")
}

// Context ------------------------------------------------------------------

/// What the Python module reads from its process when a function runs.
#[derive(Debug, Clone, Default)]
pub struct Ctx {
    /// `os.environ.get(ENV_DIR)`.
    pub learned_dir: Option<String>,
    /// `os.environ.get(ENV_CANDIDATES, '')`.
    pub candidates: String,
    /// `os.environ.get(ENV_SWITCH, '')`.
    pub switch: String,
    /// `Path.home()` (resident_model.support_dir()).
    pub home: PathBuf,
    /// `skill_usage.DEFAULT_FILE` (fixed at its import).
    pub usage_default: PathBuf,
    /// `developer_settings.path()`; None when it raised (enabled() then answers True).
    pub settings: Option<PathBuf>,
    /// `Path(__file__).resolve().parent`: the bundled bench_shingles.json, and its parent the
    /// repository root of bench_texts().
    pub module_dir: PathBuf,
    /// `developer_skills.SKILLS_DIR`.
    pub skills_dir: PathBuf,
    /// `datetime.date.today().isoformat()`.
    pub today: String,
}

impl Ctx {
    /// The host process: environment, `$HOME`, the scripts folder holding developer-skills/.
    pub fn from_env(scripts_dir: &Path, today: &str) -> Ctx {
        let var = |k: &str| std::env::var(k).ok();
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        // An isolated host's support folder (`EARENDEL_SUPPORT_DIR`) holds its learned skills too.
        let isolated = var("EARENDEL_SUPPORT_DIR").filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("learned-skills").display().to_string());
        Ctx {
            learned_dir: var(ENV_DIR).or(isolated),
            candidates: var(ENV_CANDIDATES).unwrap_or_default(),
            switch: var(ENV_SWITCH).unwrap_or_default(),
            usage_default: skill_usage::default_file(),
            settings: Some(skill_usage::support_from_env().join("developer-settings.json")),
            home,
            module_dir: scripts_dir.to_path_buf(),
            skills_dir: scripts_dir.join("developer-skills"),
            today: today.to_string(),
        }
    }
}

fn support(home: &Path) -> PathBuf {
    home.join("Library/Application Support/Earendel")
}

// Python file operations ------------------------------------------------------

fn guard(path: &Path) -> PyResult<()> {
    pycompat::isolation::guard(path, cfg!(test)).map_err(|e| os_error(&e, path))
}

/// `path.mkdir(parents=True, exist_ok=True)`.
fn mkdir(path: &Path) -> PyResult<()> {
    guard(path)?;
    std::fs::create_dir_all(path).map_err(|e| os_error(&e, path))
}

/// `bytes.decode('utf-8')` (strict), with Python's UnicodeDecodeError fields.
fn decode_utf8(bytes: Vec<u8>) -> PyResult<String> {
    String::from_utf8(bytes).map_err(|e| {
        let err = e.utf8_error();
        let bytes = e.into_bytes();
        let start = err.valid_up_to();
        let first = bytes[start];
        let (end, reason) = match err.error_len() {
            _ if matches!(first, 0x80..=0xC1 | 0xF5..=0xFF) => (start + 1, "invalid start byte"),
            None => (bytes.len(), "unexpected end of data"),
            Some(n) => (start + n, "invalid continuation byte"),
        };
        let mut extra = Map::new();
        extra.insert("encoding".into(), Value::String("utf-8".into()));
        extra.insert("object".into(), Value::String(bytes.iter().map(|b| format!("{b:02x}")).collect()));
        extra.insert("start".into(), Value::from(start));
        extra.insert("end".into(), Value::from(end));
        let detail = Detail { extra: Some(Value::Object(extra)), ..Detail::default() };
        PyErr { kind: "UnicodeDecodeError", msg: reason.into(), detail: Some(Box::new(detail)) }
    })
}

/// `Path.read_text(encoding='utf-8')`: strict UTF-8 with universal newlines.
fn read_text(path: &Path) -> PyResult<String> {
    guard(path)?;
    let bytes = std::fs::read(path).map_err(|e| os_error(&e, path))?;
    Ok(decode_utf8(bytes)?.replace("\r\n", "\n").replace('\r', "\n"))
}

/// `Path.write_text(text, encoding='utf-8')`.
fn write_text(path: &Path, text_value: &str) -> PyResult<()> {
    guard(path)?;
    std::fs::write(path, text_value).map_err(|e| os_error(&e, path))
}

fn shown(path: &Path) -> String {
    pyobj::repr_units(&path.to_string_lossy().chars().map(|c| c as u32).collect::<Vec<_>>())
}

/// `os.replace(a, b)` / `shutil.move(a, b)` within one folder tree.
fn rename(a: &Path, b: &Path) -> PyResult<()> {
    guard(a)?;
    guard(b)?;
    std::fs::rename(a, b).map_err(|e| {
        let single = os_error(&e, a);
        match e.raw_os_error() {
            Some(n) => {
                let text = e.to_string();
                let strerror = text.split(" (os error").next().unwrap_or(&text).to_string();
                PyErr::new(single.kind, format!("[Errno {n}] {strerror}: {} -> {}", shown(a), shown(b)))
            }
            None => single,
        }
    })
}

fn is_file(path: &Path) -> bool {
    std::fs::metadata(path).map(|m| m.is_file()).unwrap_or(false)
}

fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).map(|m| m.file_type().is_symlink()).unwrap_or(false)
}

/// `PurePath.stem` of one name (CPython 3.12: the last dot starts a suffix only if it is
/// neither first nor last).
fn stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(dot) if dot > 0 && dot < name.len() - 1 => &name[..dot],
        _ => name,
    }
}

/// `str(error)` of a raised exception, as `after_job` records it.
pub fn exc_str(e: &PyErr) -> String {
    match e.kind {
        "KeyError" => pyobj::repr(&Value::String(e.msg.clone())),
        "UnicodeDecodeError" => {
            let extra = e.detail.as_ref().and_then(|d| d.extra.clone()).unwrap_or(Value::Null);
            let start = extra["start"].as_u64().unwrap_or(0) as usize;
            let end = extra["end"].as_u64().unwrap_or(0) as usize;
            let hex = extra["object"].as_str().unwrap_or("");
            let codec = extra["encoding"].as_str().unwrap_or("utf-8");
            if end == start + 1 {
                format!("'{codec}' codec can't decode byte 0x{} in position {start}: {}", &hex[2 * start..2 * start + 2], e.msg)
            } else {
                format!("'{codec}' codec can't decode bytes in position {start}-{}: {}", end.saturating_sub(1), e.msg)
            }
        }
        _ => e.msg.clone(),
    }
}

fn is_os_error(kind: &str) -> bool {
    matches!(
        kind,
        "OSError" | "FileNotFoundError" | "FileExistsError" | "PermissionError" | "NotADirectoryError"
            | "IsADirectoryError" | "TimeoutError" | "InterruptedError" | "BlockingIOError"
    )
}

/// `except (OSError, ValueError)`: ValueError and its subclasses the module meets.
fn is_value_error(kind: &str) -> bool {
    matches!(kind, "ValueError" | "JSONDecodeError" | "UnicodeDecodeError" | "UnicodeEncodeError")
}

// Python values -------------------------------------------------------------

/// A plain `str` (lone surrogates are not reproduced where the module runs text code on it).
fn plain(v: &Py) -> PyResult<&str> {
    match v {
        Py::Str(s) => Ok(s),
        _ => Err(PyErr::unsupported("text holding lone surrogates is not reproduced here")),
    }
}

/// `str(v)` as Rust text.
fn py_str(v: &Py) -> PyResult<String> {
    match v {
        Py::Lone(_) => Err(PyErr::unsupported("text holding lone surrogates is not reproduced here")),
        other => Ok(other.py_str()),
    }
}

/// `row.get(key)` (AttributeError for a non-dict).
fn get(row: &Py, key: &str) -> PyResult<Py> {
    row.get(key, Py::None)
}

fn is_str(v: &Py, text_value: &str) -> bool {
    matches!(v, Py::Str(s) if s == text_value)
}

/// `item in container`.
fn contains(container: &Py, item: &Py) -> PyResult<bool> {
    match container {
        Py::List(a) | Py::Tuple(a) => Ok(a.iter().any(|x| x.py_eq(item))),
        Py::Dict(d) => {
            if !item.hashable() {
                return Err(PyErr::type_error(format!("unhashable type: '{}'", item.type_name())));
            }
            Ok(d.iter().any(|(k, _)| k.py_eq(item)))
        }
        Py::Str(_) | Py::Lone(_) => match item.units() {
            Some(needle) => {
                let hay = container.units().unwrap_or_default();
                Ok(needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle.as_slice()))
            }
            None => Err(PyErr::type_error(format!(
                "'in <string>' requires string as left operand, not {}",
                item.type_name()
            ))),
        },
        other => Err(PyErr::type_error(format!("argument of type '{}' is not iterable", other.type_name()))),
    }
}

/// `set(iterable)`: the members, each hashable.
fn set_of(v: &Py) -> PyResult<Vec<Py>> {
    let mut out: Vec<Py> = Vec::new();
    for item in v.iterate()? {
        if !item.hashable() {
            return Err(PyErr::type_error(format!("unhashable type: '{}'", item.type_name())));
        }
        if !out.iter().any(|x| x.py_eq(&item)) {
            out.push(item);
        }
    }
    Ok(out)
}

/// `a < b`.
fn lt(a: &Py, b: &Py) -> PyResult<bool> {
    Ok(a.compare(b, "<")? == Some(std::cmp::Ordering::Less))
}

/// CPython 3.12 `count_run`: the length of the run at the start of `v`, and whether it descends.
fn count_run(v: &[Py]) -> PyResult<(usize, bool)> {
    if v.len() == 1 {
        return Ok((1, false));
    }
    let mut n = 2;
    if lt(&v[1], &v[0])? {
        while n < v.len() && lt(&v[n], &v[n - 1])? {
            n += 1;
        }
        Ok((n, true))
    } else {
        while n < v.len() && !lt(&v[n], &v[n - 1])? {
            n += 1;
        }
        Ok((n, false))
    }
}

/// CPython 3.12 `binarysort`: `v[..start]` is sorted; insert the rest.
fn binarysort(v: &mut [Py], start: usize) -> PyResult<()> {
    let start = if start == 0 { 1 } else { start };
    for i in start..v.len() {
        let pivot = v[i].clone();
        let (mut l, mut r) = (0, i);
        while l < r {
            let p = l + ((r - l) >> 1);
            if lt(&pivot, &v[p])? {
                r = p;
            } else {
                l = p + 1;
            }
        }
        v[l..=i].rotate_right(1);
    }
    Ok(())
}

fn minrun(mut n: usize) -> usize {
    let mut r = 0;
    while n >= 64 {
        r |= n & 1;
        n >>= 1;
    }
    n + r
}

/// `sorted(keys)` for distinct keys: CPython's runs (count_run, binarysort to minrun), then a
/// stable merge of the runs.
fn py_sorted(mut v: Vec<Py>) -> PyResult<Vec<Py>> {
    let n = v.len();
    if n < 2 {
        return Ok(v);
    }
    let min = minrun(n);
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut lo = 0;
    while lo < n {
        let (mut run, descending) = count_run(&v[lo..])?;
        if descending {
            v[lo..lo + run].reverse();
        }
        if run < min {
            let force = min.min(n - lo);
            binarysort(&mut v[lo..lo + force], run)?;
            run = force;
        }
        runs.push((lo, lo + run));
        lo += run;
    }
    let mut merged: Vec<Py> = v[runs[0].0..runs[0].1].to_vec();
    for &(a, b) in &runs[1..] {
        let right = &v[a..b];
        let mut out = Vec::with_capacity(merged.len() + right.len());
        let (mut i, mut j) = (0, 0);
        while i < merged.len() && j < right.len() {
            if lt(&right[j], &merged[i])? {
                out.push(right[j].clone());
                j += 1;
            } else {
                out.push(merged[i].clone());
                i += 1;
            }
        }
        out.extend_from_slice(&merged[i..]);
        out.extend_from_slice(&right[j..]);
        merged = out;
    }
    Ok(merged)
}

fn sorted_strings(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}

// State -------------------------------------------------------------------

/// `resident_model.support_dir()`.
fn support_dir(ctx: &Ctx) -> PyResult<PathBuf> {
    let path = support(&ctx.home);
    mkdir(&path)?;
    Ok(path)
}

pub fn base(ctx: &Ctx) -> PyResult<PathBuf> {
    match ctx.learned_dir.as_deref() {
        Some(configured) if !configured.is_empty() => Ok(PathBuf::from(configured)),
        _ => Ok(support_dir(ctx)?.join("learned-skills")),
    }
}

/// Native jobs learn unless switched off (the human test gate turns it off).
pub fn enabled(ctx: &Ctx) -> PyResult<bool> {
    if text::strip(&ctx.switch) == "0" {
        return Ok(false);
    }
    let Some(path) = &ctx.settings else { return Ok(true) };
    let value = match read_text(path) {
        Ok(t) => {
            let units: Vec<u32> = t.chars().map(|c| c as u32).collect();
            match pyobj::loads_units(&units, &pyobj::Loads::default()) {
                Ok(v) => v,
                Err(e) if is_value_error(e.kind) => return Ok(true),
                Err(e) => return Err(e),
            }
        }
        Err(e) if is_os_error(e.kind) || is_value_error(e.kind) => return Ok(true),
        Err(e) => return Err(e),
    };
    let value = Py::from_value(&value)?;
    let off = matches!(&value, Py::Dict(_)) && matches!(value.get("skill_learning", Py::None)?, Py::Bool(false));
    Ok(!off)
}

/// `_folder(kind)`: `base() / kind`, created (`'.'` is the base itself).
fn folder(ctx: &Ctx, kind: &str) -> PyResult<PathBuf> {
    let path = if kind == "." { base(ctx)? } else { base(ctx)?.join(kind) };
    mkdir(&path)?;
    Ok(path)
}

/// `_write(path, text)`: a hidden temporary file next to it, then `os.replace`.
fn write(path: &Path, text_value: &str) -> PyResult<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let temporary = path.with_file_name(format!(".{name}.tmp"));
    write_text(&temporary, text_value)?;
    rename(&temporary, path)
}

pub fn skill_text(description: &str, body: &str) -> String {
    format!("description: {}\n\n{}\n", text::strip(description), text::strip(body))
}

/// {name: path} of the learned skills Arc reads (none while learning is off), plus the candidates a
/// bench run names in EARENDEL_CANDIDATE_SKILLS (to measure them before promotion). Dict order: the promoted
/// folder's listing order, then the named candidates (a name already present keeps its place).
pub fn promoted(ctx: &Ctx) -> PyResult<Vec<(String, PathBuf)>> {
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    let put = |found: &mut Vec<(String, PathBuf)>, name: String, path: PathBuf| match found.iter_mut().find(|(n, _)| *n == name) {
        Some(slot) => slot.1 = path,
        None => found.push((name, path)),
    };
    let folder = base(ctx)?.join("promoted");
    // Switched off (the person, a bench run, the human test gate): Arc reads no learned skill.
    if folder.is_dir() && enabled(ctx)? {
        if let Ok(entries) = std::fs::read_dir(&folder) {
            for entry in entries.flatten() {
                let file = entry.file_name().to_string_lossy().into_owned();
                if !file.ends_with(".md") {
                    continue;
                }
                let path = folder.join(&file);
                let name = stem(&file).to_string();
                if is_file(&path) && !is_symlink(&path) && name_re().is_fullmatch(&name) {
                    put(&mut found, name, path);
                }
            }
        }
    }
    for piece in ctx.candidates.split(',').filter(|p| !p.is_empty()) {
        let name = text::strip(piece).to_string();
        let path = base(ctx)?.join("candidates").join(format!("{name}.md"));
        if name_re().is_fullmatch(&name) && is_file(&path) && !is_symlink(&path) {
            put(&mut found, name, path);
        }
    }
    Ok(found)
}

// Digest of a finished job -------------------------------------------------

/// sorted names of the `skill_read` rows (str names only).
pub fn skills_read(history: &Py) -> PyResult<Vec<Py>> {
    let mut names: Vec<Py> = Vec::new();
    for row in history.iterate()? {
        if is_str(&get(&row, "phase")?, "skill_read") {
            let name = get(&row, "name")?;
            if matches!(name, Py::Str(_) | Py::Lone(_)) && !names.iter().any(|n| n.py_eq(&name)) {
                names.push(name);
            }
        }
    }
    names.sort_by_key(|n| n.units().unwrap_or_default());
    Ok(names)
}

fn names_text(names: &[Py]) -> PyResult<Vec<String>> {
    names.iter().map(|n| plain(n).map(str::to_string)).collect()
}

/// `x or y`.
fn or(x: Py, y: Py) -> Py {
    if x.truthy() {
        x
    } else {
        y
    }
}

// Diagnostics can contain absolute paths, excerpts of private files and arbitrary
// instructions. Classify them locally and keep only a fixed label, never a line.
fn diagnostic(row: &Value) -> &'static str {
    if row["profile"] == "python_check" {
        // compile() echoes the offending source indented above its verdict.
        // Do not let a line of project text, or stdout, choose a repair guide.
        let last = row["stderr"].as_str().unwrap_or_default().lines().rev()
            .find(|line| !line.trim().is_empty()).unwrap_or_default();
        return match last.split_once(':').map(|(kind, _)| kind) {
            Some("IndentationError" | "TabError") => "indentation error",
            Some("SyntaxError") => "syntax error",
            _ => "unclassified",
        };
    }
    if row["profile"] == "shell_check" {
        return experience::shell_diagnostic(row).unwrap_or("unclassified");
    }
    for line in ["stderr", "stdout"].iter().filter_map(|k| row[*k].as_str()).flat_map(str::lines) {
        let line = line.trim_start();
        for (prefix, category) in [
            ("error[E0502]:", "error[E0502]: conflicting borrows"),
            ("error[E0499]:", "error[E0499]: multiple mutable borrows"),
            ("error[E0382]:", "error[E0382]: use after move"),
            ("error[E0308]:", "error[E0308]: mismatched"),
            ("error[E0277]:", "error[E0277]: trait bound"),
            ("SyntaxError:", "syntax error"), ("IndentationError:", "indentation error"),
            ("TypeError:", "type error"), ("ReferenceError:", "reference error"),
            ("ValueError:", "value error"), ("KeyError:", "key error"),
            ("AssertionError", "assertion failure"), ("IndexError:", "index error"),
        ] {
            if line.starts_with(prefix) { return category; }
        }
    }
    "unclassified"
}

// Keys are private to this function. Do not equate defaults, aliases, a test
// directory and a source file, or checks made on a previous project revision.
struct FailedCheck {
    step: u64,
    diagnostic: &'static str,
    edit: Option<(u64, String)>,
}

#[derive(Default)]
struct Rechecks {
    failed: std::collections::BTreeMap<(String, String), FailedCheck>,
    observed: std::collections::BTreeMap<(String, String), String>,
}

impl Rechecks {
    // A replacement may reuse the path but no longer has the old file's history.
    fn deleted(&mut self, path: &str) {
        self.observed.retain(|(_, target), _| target != path);
        self.failed.retain(|(_, target), _| target != path);
    }

    fn edit(&mut self, step: u64, tool: &str, path: &str) {
        self.observed.retain(|(_, target), _| target != path);
        for ((_, target), failed) in &mut self.failed {
            if target == path && failed.step <= step {
                failed.edit = Some((step, tool.to_owned()));
            }
        }
    }

    fn check(&mut self, row: &Value, step: u64, profile: &str, path: &str) -> Option<String> {
        if row["origin"] == "previous" { return None; }
        let current = matches!(row["origin"].as_str(), Some("actor" | "finish" | "combined"));
        let ran = current && row["timed_out"] != true && row["cancelled"] != true && row["unobserved"] != true;
        let passed = ran && row["ok"] == true && row["exit_code"] == 0 && row["reason"].is_null()
            && (!profile.ends_with("_test") || row["tests_passed"] == true);
        let category = if row["ok"] == false { diagnostic(row) } else { "unclassified" };
        let key = (profile.to_owned(), path.to_owned());
        if !path.is_empty() && matches!(profile, "rust_build" | "rust_test" | "node_check" | "python_check" | "shell_check" | "script_syntax") {
            let previous = self.failed.remove(&key);
            if passed {
                if let Some(FailedCheck { diagnostic, edit: Some((edited, tool)), .. }) = previous {
                    if edited <= step {
                        // Keep the failure label next to its own recheck even when unrelated
                        // diagnostics intervene or the middle of a long digest is elided.
                        let mut signal = format!("same target: {profile} failed -> {tool} -> {profile} passed");
                        if diagnostic != "unclassified" {
                            signal.push_str(&format!(" (initial diagnostic: {diagnostic})"));
                        }
                        self.observed.insert(key, signal);
                    }
                }
            } else {
                self.observed.remove(&key);
                if ran && row["ok"] == false && row["exit_code"].as_i64().is_some_and(|code| code > 0) {
                    self.failed.insert(key, FailedCheck { step, diagnostic: category, edit: None });
                }
            }
        }
        if passed {
            Some(format!("check {profile} passed"))
        } else if row["ok"] == false {
            Some(format!("check {profile} failed: {category}"))
        } else {
            None
        }
    }
}

/// Keep only known labels. Never quote a goal, file name, command, or output.
/// A recheck is evidence of sequence, not of why a particular edit worked.
pub fn digest(history: &Py, _brief: &Py, runtime: &Py) -> PyResult<String> {
    let runtime = py_str(runtime)?;
    let runtime = if crate::developer_intent::known_runtime(&runtime) { runtime.as_str() } else { "unknown" };
    let mut lines = vec![format!("runtime: {runtime}")];
    let read = names_text(&skills_read(history)?)?;
    let joined = read.iter().filter(|n| name_re().is_fullmatch(n) && n.len() <= NAME_CHARS).cloned().collect::<Vec<_>>().join(", ");
    lines.push(format!("skills read: {}", if joined.is_empty() { "none" } else { &joined }));
    let mut rechecks = Rechecks::default();
    let mut turns: Vec<(Py, Vec<String>)> = Vec::new();
    let slot = |turns: &mut Vec<(Py, Vec<String>)>, step: &Py| -> PyResult<usize> {
        if !step.hashable() {
            return Err(PyErr::type_error(format!("unhashable type: '{}'", step.type_name())));
        }
        Ok(match turns.iter().position(|(k, _)| k.py_eq(step)) {
            Some(at) => at,
            None => {
                turns.push((step.clone(), Vec::new()));
                turns.len() - 1
            }
        })
    };
    for row in history.iterate()? {
        let step = get(&row, "step")?;
        let Some(number) = step.to_value().as_u64() else { continue };
        let row = row.to_value();
        let path = row["path"].as_str().unwrap_or_default();
        let mark = match row["phase"].as_str().unwrap_or_default() {
            "tool" => {
                let tool = match row["tool"].as_str() {
                    Some(t @ ("read_file" | "write_file" | "apply_edit" | "delete_file" | "list_files" | "search_files"
                        | "read_skill" | "find_tools" | "run_check" | "run_command" | "check_web" | "use_app" | "finish")) => t,
                    _ => continue,
                };
                if row["ok"] == true {
                    if !path.is_empty() && (tool == "write_file" && row["changed"] == true
                        || tool == "apply_edit" && row["changed"] != false) {
                        rechecks.edit(number, tool, path);
                    } else if tool == "delete_file" && !path.is_empty() {
                        rechecks.deleted(path);
                    }
                    tool.to_owned()
                } else {
                    let reason = match row["reason"].as_str() {
                        Some(r @ ("compiler_errors" | "no_tests_executed" | "tests_failed_despite_exit_0" |
                            "no_test_summary" | "no_change" | "edit_source_ambiguous" | "edit_file_missing")) => r,
                        _ => "unspecified",
                    };
                    format!("{tool} FAILED({reason})")
                }
            }
            "check" => {
                let profile = match row["profile"].as_str() {
                    Some(p @ ("rust_build" | "rust_test" | "cargo_build" | "cargo_test" | "python_check" | "python_test"
                        | "node_check" | "node_test" | "shell_check" | "shell_test" | "script_syntax")) => p,
                    _ => continue,
                };
                let Some(mark) = rechecks.check(&row, number, profile, path) else { continue };
                mark
            }
            phase @ ("acceptance" | "real_input" | "review") => {
                let Some(ok) = row["ok"].as_bool() else { continue };
                format!("{phase} {}", if ok { "ok" } else { "refused" })
            }
            _ => continue,
        };
        let at = slot(&mut turns, &step)?;
        turns[at].1.push(mark);
    }
    // Keep distinct observations at the head even when a long job is truncated.
    let distinct: std::collections::BTreeSet<_> = rechecks.observed.into_values().collect();
    lines.extend(distinct.into_iter().take(6));
    let keys = py_sorted(turns.iter().map(|(k, _)| k.clone()).collect())?;
    for key in keys {
        let marks = &turns.iter().find(|(k, _)| k.py_eq(&key)).expect("key").1;
        lines.push(format!("turn {}: {}", py_str(&key)?, marks.join("; ")));
    }
    let joined = lines.join("\n");
    if text::len(&joined) <= DIGEST_CHARS {
        return Ok(joined);
    }
    Ok(format!("{}\n[...]\n{}", text::head(&joined, DIGEST_CHARS / 2), text::tail(&joined, DIGEST_CHARS / 2)))
}

/// `for a, b in item`: the two values, or Python's unpacking error.
fn pair(item: &Py) -> PyResult<(Py, Py)> {
    let values = match item {
        Py::None | Py::Bool(_) | Py::Int(_) | Py::Float(_) => {
            return Err(PyErr::type_error(format!("cannot unpack non-iterable {} object", item.type_name())))
        }
        other => other.iterate()?,
    };
    match values.len() {
        2 => Ok((values[0].clone(), values[1].clone())),
        n if n < 2 => Err(PyErr::value(format!("not enough values to unpack (expected 2, got {n})"))),
        _ => Err(PyErr::value("too many values to unpack (expected 2)")),
    }
}

/// `{name: text}.items()`.
fn items(v: &Py) -> PyResult<Vec<(Py, Py)>> {
    match v {
        Py::Dict(pairs) => Ok(pairs.clone()),
        other => Err(PyErr::new("AttributeError", format!("'{}' object has no attribute 'items'", other.type_name()))),
    }
}

pub fn writer_messages(job_digest: &Py, read_learned: &Py, index: &Py) -> PyResult<Value> {
    let mut learned = String::new();
    for (name, text_value) in items(read_learned)? {
        learned.push_str(&format!("<skill name=\"{}\">\n{}\n</skill>\n", py_str(&name)?, py_str(&text_value)?));
    }
    let mut listing = Vec::new();
    for item in index.iterate()? {
        let (name, description) = pair(&item)?;
        listing.push(format!("- {}: {}", py_str(&name)?, py_str(&description)?));
    }
    let user = format!(
        "<skills>\n{}\n</skills>\n<read_learned>\n{learned}</read_learned>\n<job_digest>\n{}\n</job_digest>",
        listing.join("\n"),
        py_str(job_digest)?
    );
    Ok(json!([{"role": "system", "content": WRITER_INSTRUCTION}, {"role": "user", "content": user}]))
}

// Host validation ------------------------------------------------------------

pub fn words(text_value: &str) -> Vec<String> {
    word_re().findall(&text::lower(text_value)).into_iter().map(|f| f.one().to_string()).collect()
}

pub fn shingles(text_value: &str) -> HashSet<Vec<String>> {
    words(text_value).windows(SHINGLE).map(|w| w.to_vec()).collect()
}

pub fn hashed<'a>(shingles: impl IntoIterator<Item = &'a Vec<String>>) -> HashSet<String> {
    shingles.into_iter().map(|s| text::head(&text::sha256_hex(s.join(" ").as_bytes()), 16).to_string()).collect()
}

/// Every bench task request (never bench/gate/, which only the human test gate opens).
pub fn bench_texts(root: &Path) -> PyResult<Vec<String>> {
    // sorted((root / 'bench' / 'tasks').glob('*/request.txt')): every entry (dot names too) that is a
    // directory (symlinks followed) holding a `request.txt` entry of any kind.
    let tasks = root.join("bench").join("tasks");
    let mut requests: Vec<(String, PathBuf)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&tasks) {
        for entry in entries.flatten() {
            let folder = entry.path();
            if !folder.is_dir() {
                continue;
            }
            let request = folder.join("request.txt");
            if std::fs::symlink_metadata(&request).is_ok() {
                requests.push((entry.file_name().to_string_lossy().into_owned(), request));
            }
        }
    }
    requests.sort();
    requests.iter().map(|(_, path)| read_text(path)).collect()
}

/// The repository root `bench_texts()` reads by default (`Path(__file__).resolve().parents[1]`).
pub fn default_root(ctx: &Ctx) -> PathBuf {
    ctx.module_dir.parent().map(Path::to_path_buf).unwrap_or_else(|| ctx.module_dir.clone())
}

/// Hashes of every 6-word run of the bench requests: from bench/tasks in the repository, from the
/// bundled file in the app (which carries no bench text). Empty only when neither exists.
/// `texts` is what `bench_texts(root)` returned. The bundled file's members are Python values
/// (`set(json.loads(...))`); only its str members can meet a hash.
pub fn bench_shingles(ctx: &Ctx, texts: &[String]) -> PyResult<HashSet<String>> {
    if !texts.is_empty() {
        let mut out = HashSet::new();
        for t in texts {
            out.extend(hashed(&shingles(t)));
        }
        return Ok(out);
    }
    let path = ctx.module_dir.join(BENCH_SHINGLES);
    let loaded = match read_text(&path) {
        Ok(t) => {
            let units: Vec<u32> = t.chars().map(|c| c as u32).collect();
            match pyobj::loads_units(&units, &pyobj::Loads::default()) {
                Ok(v) => v,
                Err(e) if is_value_error(e.kind) => return Ok(HashSet::new()),
                Err(e) => return Err(e),
            }
        }
        Err(e) if is_os_error(e.kind) || is_value_error(e.kind) => return Ok(HashSet::new()),
        Err(e) => return Err(e),
    };
    let members = set_of(&Py::from_value(&loaded)?)?;
    Ok(members.into_iter().filter_map(|m| if let Py::Str(s) = m { Some(s) } else { None }).collect())
}

/// A draft the host accepted.
#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub action: String,
    pub name: String,
    pub description: String,
    pub body: String,
    pub why: String,
}

impl Skill {
    pub fn to_value(&self) -> Value {
        json!({"action": self.action, "name": self.name, "description": self.description, "body": self.body, "why": self.why})
    }
}

/// Where `validate` gets the bench hashes when no `bench` list is given: `bench_shingles()`.
pub type BenchSource<'a> = &'a mut dyn FnMut() -> PyResult<HashSet<String>>;

/// (skill or None, reason). Blocking checks: a draft the host can prove wrong never lands.
pub fn validate(
    ctx: &Ctx,
    draft: &Py,
    request: &Py,
    read: &Py,
    hand_written: &Py,
    bench: Option<&Py>,
    default_bench: BenchSource,
) -> PyResult<(Option<Skill>, &'static str)> {
    let action = match draft {
        Py::Dict(_) => get(draft, "action")?,
        _ => return Ok((None, "invalid_draft")),
    };
    let action = match &action {
        Py::Str(a) if a == "none" || a == "create" || a == "patch" => a.clone(),
        _ => return Ok((None, "invalid_draft")),
    };
    if action == "none" {
        return Ok((None, "nothing_to_learn"));
    }
    let name = text::strip(&py_str(&draft.get("name", Py::s(""))?)?).to_string();
    let description = text::squash_ws(&py_str(&draft.get("description", Py::s(""))?)?);
    let body = text::strip(&py_str(&draft.get("body", Py::s(""))?)?).to_string();
    if !name_re().is_fullmatch(&name) || text::len(&name) > NAME_CHARS {
        return Ok((None, "invalid_name"));
    }
    let size = text::len(&description);
    let body_size = text::len(&body);
    if !(10..=DESCRIPTION_CHARS).contains(&size) || !(200..=BODY_CHARS).contains(&body_size) {
        return Ok((None, "invalid_size"));
    }
    let key = Py::s(&name);
    if action == "create" && (contains(hand_written, &key)? || promoted(ctx)?.iter().any(|(n, _)| *n == name)) {
        return Ok((None, "name_taken"));
    }
    if action == "patch" && (!contains(read, &key)? || contains(hand_written, &key)?) {
        // read-before-write (Hermes): only a learned skill the job read
        return Ok((None, "patch_of_unread_skill"));
    }
    let combined = format!("{description}\n{body}");
    if path_re().is_search(&combined) {
        return Ok((None, "host_path_or_address"));
    }
    if override_re().is_search(&combined) {
        return Ok((None, "instruction_override"));
    }
    let drafted = shingles(&combined);
    // request: its text, or the hashes of its 6-word runs that a queued job keeps instead of the text.
    let asked: HashSet<String> = match request {
        Py::List(_) | Py::Tuple(_) => set_of(request)?.into_iter().filter_map(|m| if let Py::Str(s) = m { Some(s) } else { None }).collect(),
        other => hashed(&shingles(&py_str(other)?)),
    };
    if hashed(&drafted).iter().any(|h| asked.contains(h)) {
        return Ok((None, "request_content"));
    }
    let known = match bench {
        None => default_bench()?,
        Some(tasks) => {
            let mut out = HashSet::new();
            for task in tasks.iterate()? {
                out.extend(hashed(&shingles(&py_str(&task)?)));
            }
            out
        }
    };
    if hashed(&drafted).iter().any(|h| known.contains(h)) {
        // AGENTS.md section 4: no bench task content in what Arc reads
        return Ok((None, "bench_content"));
    }
    let why = py_str(&draft.get("why", Py::s(""))?)?;
    Ok((Some(Skill { action, name, description, body, why: text::head(&why, 300).to_string() }), "ok"))
}

/// `validate`'s default bench source for `ctx` (the repository's bench, else the bundled hashes).
pub fn bench_from(ctx: &Ctx) -> impl FnMut() -> PyResult<HashSet<String>> + '_ {
    move || bench_shingles(ctx, &bench_texts(&default_root(ctx))?)
}

// After a job --------------------------------------------------------------
// The person always comes first (main session, 2026-10-26, on the Rust session's finding): after a job the
// host only records usage and keeps the job for the person's outcome; the writer runs later, under the same lease as a
// developer job, only while the person has nothing active, only on a model that is already resident, and is
// cancelled the moment the person starts anything (developer_runtime.yield_learning). A cancelled or
// postponed job stays queued. Only failed attempts count towards abandonment.
// After repeated interruptions, allow another idle poll before touching the model.
pub const MAX_ATTEMPTS: i64 = 3;
pub const IDLE_WAIT_S: f64 = 1800.0;
pub const IDLE_POLL_S: f64 = 10.0;

/// An exception a caller-supplied callable raised: `type(error).__name__`, `str(error)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Raised {
    pub kind: String,
    pub message: String,
}

impl Raised {
    pub fn cancelled() -> Raised {
        Raised { kind: "CancelledError".into(), message: String::new() }
    }

    pub fn is_cancelled(&self) -> bool {
        self.kind == "CancelledError"
    }

    fn from_py(e: &PyErr) -> Raised {
        Raised { kind: e.kind.to_string(), message: exc_str(e) }
    }
}

/// Why `drain` stopped with an exception: a Python one raised in the module itself, or one a
/// callable raised (a cancelled sleep or lease is `CancelledError`, as in Python).
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    Py(PyErr),
    Raised(Raised),
}

impl From<PyErr> for Failure {
    fn from(e: PyErr) -> Failure {
        Failure::Py(e)
    }
}

impl Failure {
    fn kind(&self) -> String {
        match self {
            Failure::Py(e) => e.kind.to_string(),
            Failure::Raised(r) => r.kind.clone(),
        }
    }

    fn text(&self) -> String {
        match self {
            Failure::Py(e) => exc_str(e),
            Failure::Raised(r) => r.message.clone(),
        }
    }
}

/// `type(error).__name__ + ': ' + str(error)[:200]`.
fn error_reason(f: &Failure) -> String {
    format!("{}: {}", f.kind(), text::head(&f.text(), 200))
}

/// `_log(record)`: one line in learned-skills/log.jsonl; an OSError is ignored.
fn log(ctx: &Ctx, record: &Map<String, Value>) {
    let line = pycompat::json::Dumps::new().ascii(false).dumps(&Value::Object(record.clone())) + "\n";
    if let Ok(dir) = folder(ctx, ".") {
        let path = dir.join("log.jsonl");
        if guard(&path).is_ok() {
            if let Ok(mut file) = std::fs::OpenOptions::new().append(true).create(true).open(&path) {
                let _ = file.write_all(line.as_bytes());
            }
        }
    }
}

/// `re.sub(r'[^A-Za-z0-9._-]', '_', str(job_id))[:80] or 'job'`: the queued file's name.
fn queue_name(job_id: &str) -> String {
    let name: String = job_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '_' })
        .take(80)
        .collect();
    if name.is_empty() {
        "job".into()
    } else {
        name
    }
}

/// Right after a native job: record its skill reads and keep it in awaiting/ until the person's next
/// message decides it ([`person_outcome`]). The host gives no verdict (founder, 2026-11-25): the job's
/// own `ok` and its checks are facts the digest carries, not a gate. No model call here. Returns what
/// happened (also in learned-skills/log.jsonl); never raises (bridge limits aside).
#[allow(clippy::too_many_arguments)]
pub fn after_job(
    ctx: &Ctx,
    job_id: &Value,
    _result: &Py,
    history: &Py,
    request: &Py,
    runtime: &Py,
    model: &Value,
    brief: &Py,
) -> PyResult<Value> {
    let job = pyobj::units_value(pyobj::str_units(job_id));
    let mut record = Map::new();
    record.insert("date".into(), Value::String(ctx.today.clone()));
    record.insert("job".into(), job.clone());
    record.insert("model".into(), model.clone());
    record.insert("outcome".into(), json!("skipped"));
    let outcome: PyResult<()> = (|| {
        if !enabled(ctx)? {
            record.insert("reason".into(), json!("disabled"));
        } else {
            record_reads(ctx, job_id, history)?;
            let job_text = py_str(&Py::from_value(&job)?)?;
            let path = folder(ctx, "awaiting")?.join(format!("{}.json", queue_name(&job_text)));
            let mut hashes: Vec<String> = hashed(&shingles(&py_str(request)?)).into_iter().collect();
            hashes.sort();
            let item = Py::Dict(vec![
                (Py::s("job"), Py::Str(job_text)),
                (Py::s("created"), Py::Str(ctx.today.clone())),
                (Py::s("model"), Py::from_value(model)?),
                (Py::s("runtime"), runtime.clone()),
                (Py::s("attempts"), Py::int(0)),
                (Py::s("digest"), Py::Str(digest(history, brief, runtime)?)),
                (Py::s("skills_read"), Py::List(skills_read(history)?)),
                // the request itself is not kept: only what validation needs to refuse its content
                (Py::s("request_hashes"), Py::List(hashes.into_iter().map(Py::Str).collect())),
            ]);
            write(&path, &crate::skill_usage::pyval::dumps(&item, Some(1))?)?;
            record.insert("outcome".into(), json!("awaiting_person"));
        }
        Ok(())
    })();
    match outcome {
        Ok(()) => {}
        Err(e) if e.kind == "unsupported" => return Err(e),
        Err(e) => {
            record.insert("outcome".into(), json!("error"));
            record.insert("reason".into(), Value::String(error_reason(&Failure::Py(e))));
        }
    }
    log(ctx, &record);
    Ok(Value::Object(record))
}

/// The person's outcome for a job [`after_job`] kept (lessons.rs reads it from their next message
/// or a thumb): a success moves it from awaiting/ to pending/, where [`drain`] drafts it; a failure
/// moves it, from awaiting/ or a pending/ not drafted yet, to declined/ (kept, never deleted). Its
/// skill reads get the outcome in skill_usage. `unchanged` when the job is not waiting (already
/// decided, learning was off when it ended, or not a native job).
pub fn person_outcome(ctx: &Ctx, job_id: &str, success: bool) -> PyResult<Value> {
    let mut record = Map::new();
    record.insert("date".into(), Value::String(ctx.today.clone()));
    record.insert("job".into(), json!(job_id));
    record.insert("person".into(), json!(if success { "success" } else { "failure" }));
    record.insert("outcome".into(), json!("unchanged"));
    if !enabled(ctx)? {
        record.insert("reason".into(), json!("disabled"));
        return Ok(Value::Object(record));
    }
    let name = format!("{}.json", queue_name(job_id));
    let awaiting = base(ctx)?.join("awaiting").join(&name);
    let pending = base(ctx)?.join("pending").join(&name);
    let moved = if success {
        is_file(&awaiting).then(|| (awaiting, "pending", "queued"))
    } else {
        [awaiting, pending].into_iter().find(|p| is_file(p)).map(|p| (p, "declined", "declined"))
    };
    let Some((from, to, outcome)) = moved else { return Ok(Value::Object(record)) };
    rename(&from, &folder(ctx, to)?.join(&name))?;
    skill_usage::record_outcome(&json!(job_id), &json!(success), &usage_file(ctx)?, &Value::Null, skill_usage::MAX_JOBS)?;
    record.insert("outcome".into(), json!(outcome));
    log(ctx, &record);
    Ok(Value::Object(record))
}

/// What `drain` awaits: the caller's callables, the lease and the writer.
pub trait Host {
    /// `is_idle()` (truthiness of its value).
    fn is_idle(&mut self) -> Result<bool, Raised>;
    /// `await asyncio.sleep(seconds)`; a cancel arrives here as `CancelledError`.
    fn sleep(&mut self, seconds: f64) -> Result<(), Raised>;
    /// `(is_resident or resident)(model)`.
    fn is_resident(&mut self, model: &Value) -> Result<bool, Raised>;
    /// Whether a lease was given (`lease is not None`).
    fn has_lease(&self) -> bool;
    /// `async with lease:` entry and exit.
    fn acquire(&mut self) -> Result<(), Raised>;
    fn release(&mut self);
    /// `await generate(messages)` (the default one: chat_turn on `model`, then the draft from its
    /// reply, [`reply_draft`]).
    fn generate(&mut self, model: &Value, messages: Value) -> Result<Value, Raised>;
}

/// `path.stat().st_mtime`.
fn mtime(path: &Path) -> PyResult<f64> {
    let meta = std::fs::metadata(path).map_err(|e| os_error(&e, path))?;
    let at = meta.modified().map_err(|e| os_error(&e, path))?;
    Ok(match at.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as f64 + d.subsec_nanos() as f64 * 1e-9,
        Err(e) => -(e.duration().as_secs() as f64 + e.duration().subsec_nanos() as f64 * 1e-9),
    })
}

/// `x + 1` for the attempts count.
fn plus_one(v: &Py) -> PyResult<Py> {
    match v {
        Py::Bool(b) => Ok(Py::int(*b as i64 + 1)),
        Py::Int(i) => Ok(Py::Int(i + 1)),
        Py::Float(x) => Ok(Py::Float(x + 1.0)),
        Py::Str(_) | Py::Lone(_) => Err(PyErr::type_error("can only concatenate str (not \"int\") to str")),
        Py::List(_) => Err(PyErr::type_error("can only concatenate list (not \"int\") to list")),
        Py::Tuple(_) => Err(PyErr::type_error("can only concatenate tuple (not \"int\") to tuple")),
        other => Err(PyErr::type_error(format!("unsupported operand type(s) for +: '{}' and 'int'", other.type_name()))),
    }
}

/// `_abandon_if_spent(path, item)`.
fn abandon_if_spent(ctx: &Ctx, path: &Path, item: &Py) -> PyResult<()> {
    let attempts = item.get("attempts", Py::int(0))?;
    let spent = matches!(attempts.compare(&Py::int(MAX_ATTEMPTS), ">=")?, Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal));
    if spent && is_file(path) {
        let target = folder(ctx, "abandoned")?;
        let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        rename(path, &target.join(file))?;
    }
    Ok(())
}

/// `_write_one(item, generate, hand_written)`.
fn write_one(ctx: &Ctx, host: &mut dyn Host, model: &Value, item: &Py, hand_written: Option<&Py>) -> Result<(Option<Skill>, &'static str), Failure> {
    let index = crate::developer_skills::index_with(&ctx.skills_dir, ctx)?;
    let index = Py::List(index.into_iter().map(|(n, d)| Py::Tuple(vec![Py::Str(n), Py::Str(d)])).collect());
    let hand = match hand_written {
        Some(given) => Py::List(set_of(given)?),
        None => Py::List(crate::developer_skills::hand_written(&ctx.skills_dir).into_iter().map(Py::Str).collect()),
    };
    let mut read: Vec<(Py, Py)> = Vec::new();
    for (name, path) in promoted(ctx)? {
        if contains(item.getitem("skills_read")?, &Py::Str(name.clone()))? {
            // A skill from a source reaches the writer as the reference Arc reads, not as rules.
            read.push((Py::Str(name), Py::Str(sources::as_reference(&path, read_text(&path)?))));
        }
    }
    let read = Py::Dict(read);
    // A source the person named (`/learn`) has its own instruction; the rest is the same.
    let messages = if sources::is_source(item)? {
        sources::source_writer_messages(item.getitem("digest")?, &index)?
    } else {
        writer_messages(item.getitem("digest")?, &read, &index)?
    };
    let draft = Py::from_value(&host.generate(model, messages).map_err(Failure::Raised)?)?;
    let request = Py::List(set_of(item.getitem("request_hashes")?)?);
    let mut bench = bench_from(ctx);
    let (skill, reason) = validate(ctx, &draft, &request, &read, &hand, None, &mut bench)?;
    // A patch would carry a source skill's text into a draft without its source or approval.
    if let Some(found) = skill.as_ref().filter(|s| s.action == "patch") {
        let target = promoted(ctx)?.into_iter().find(|(n, _)| *n == found.name).map(|(_, p)| p);
        if target.is_some_and(|p| sources::is_reference(&p)) {
            return Ok((None, "patch_of_source_skill"));
        }
    }
    // A source is a document the person chose, not a run the person confirmed: no commands from it.
    if let Some(found) = skill.as_ref().filter(|_| sources::is_source(item).unwrap_or(false)) {
        if [&found.body, &found.description, &found.why, &found.name].iter().any(|t| sources::directive(t)) {
            return Ok((None, "source_directive"));
        }
    }
    Ok((skill, reason))
}

/// Draft skills for queued jobs (the person's successes), oldest first, one writer call at a time. Returns the records.
pub fn drain(ctx: &Ctx, host: &mut dyn Host, wait_s: f64, poll_s: f64, hand_written: Option<&Py>) -> Result<Vec<Value>, Failure> {
    let mut records = Vec::new();
    // Switched off after the job was queued: it stays in pending/ for when learning is on again.
    if !enabled(ctx)? {
        return Ok(records);
    }
    let pending = base(ctx)?.join("pending");
    let mut paths: Vec<(f64, PathBuf)> = Vec::new();
    if pending.is_dir() {
        if let Ok(entries) = std::fs::read_dir(&pending) {
            for entry in entries.flatten() {
                let file = entry.file_name().to_string_lossy().into_owned();
                if file.ends_with(".json") {
                    let path = pending.join(&file);
                    paths.push((mtime(&path)?, path));
                }
            }
        }
    }
    paths.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    for (_, path) in paths {
        let loaded = read_text(&path).and_then(|t| {
            let units: Vec<u32> = t.chars().map(|c| c as u32).collect();
            pyobj::loads_units(&units, &pyobj::Loads::default())
        });
        let mut item = match loaded {
            Ok(v) => Py::from_value(&v)?,
            Err(e) if is_os_error(e.kind) || is_value_error(e.kind) => continue,
            Err(e) => return Err(e.into()),
        };
        let model = item.get("model", Py::None)?.to_value();
        let mut record = Map::new();
        record.insert("date".into(), Value::String(ctx.today.clone()));
        record.insert("job".into(), item.get("job", Py::None)?.to_value());
        record.insert("model".into(), model.clone());
        let interruptions = item.get("interruptions", Py::int(0))?;
        let mut quiet_poll = interruptions.to_value().as_i64().unwrap_or(0) >= MAX_ATTEMPTS;
        let mut waited = 0.0f64;
        while !host.is_idle().map_err(Failure::Raised)? || quiet_poll {
            if waited >= wait_s {
                record.insert("outcome".into(), json!("postponed"));
                record.insert("reason".into(), json!(if quiet_poll { "waiting_for_idle" } else { "person_active" }));
                log(ctx, &record);
                records.push(Value::Object(record));
                return Ok(records);
            }
            quiet_poll = false;
            host.sleep(poll_s).map_err(Failure::Raised)?;
            waited += poll_s;
        }
        if !host.is_resident(&model).map_err(Failure::Raised)? {
            record.insert("outcome".into(), json!("postponed"));
            record.insert("reason".into(), json!("model_not_resident"));
            log(ctx, &record);
            records.push(Value::Object(record));
            return Ok(records);
        }
        let previous_attempts = item.get("attempts", Py::int(0))?;
        item.setitem("attempts", plus_one(&previous_attempts)?)?;
        write(&path, &crate::skill_usage::pyval::dumps(&item, Some(1))?)?;
        let outcome = if host.has_lease() {
            match host.acquire() {
                Ok(()) => {
                    let done = write_one(ctx, host, &model, &item, hand_written);
                    host.release();
                    done
                }
                Err(r) => Err(Failure::Raised(r)),
            }
        } else {
            write_one(ctx, host, &model, &item, hand_written)
        };
        let (skill, reason) = match outcome {
            Ok(pair) => pair,
            Err(Failure::Py(e)) if e.kind == "unsupported" => return Err(Failure::Py(e)),
            Err(Failure::Raised(r)) if r.is_cancelled() => {
                record.insert("outcome".into(), json!("yielded"));
                record.insert("reason".into(), json!("person_started"));
                record.insert("attempts".into(), item.getitem("attempts")?.to_value());
                // Yielding the lease protects the person's foreground work.
                // Keep prior failures but refund this interruption and move
                // the item behind other pending work by refreshing its mtime.
                let count = plus_one(&interruptions)?;
                record.insert("interruptions".into(), count.to_value());
                item.setitem("attempts", previous_attempts)?;
                item.setitem("interruptions", count)?;
                write(&path, &crate::skill_usage::pyval::dumps(&item, Some(1))?)?;
                log(ctx, &record);
                records.push(Value::Object(record));
                return Ok(records); // the person's request runs now; this job is retried after it
            }
            Err(failure) => {
                record.insert("outcome".into(), json!("error"));
                record.insert("reason".into(), Value::String(error_reason(&failure)));
                abandon_if_spent(ctx, &path, &item)?;
                log(ctx, &record);
                records.push(Value::Object(record));
                continue;
            }
        };
        let source = sources::is_source(&item)?;
        record.insert("outcome".into(), json!(match (&skill, source) {
            (None, _) => "refused",
            (Some(_), true) => "candidate",
            (Some(_), false) => "learned",
        }));
        record.insert("reason".into(), json!(reason));
        if let (Some(skill), false) = (&skill, source) {
            // The person confirmed this job before it was queued (person_outcome): that is the
            // approval, so the skill goes straight where Arc reads it, no bench run (Giuseppe,
            // 2026-12-10). The host's validation above still refused what it can prove wrong.
            record.insert("name".into(), json!(skill.name));
            record.insert("action".into(), json!(skill.action));
            record.insert("description".into(), json!(skill.description));
            learn(ctx, skill, &model, &item)?;
        }
        if let (Some(skill), true) = (skill, source) {
            record.insert("name".into(), json!(skill.name));
            record.insert("action".into(), json!(skill.action));
            let candidates = folder(ctx, "candidates")?;
            write(&candidates.join(format!("{}.md", skill.name)), &skill_text(&skill.description, &skill.body))?;
            let mut meta = vec![
                (Py::s("created"), Py::Str(ctx.today.clone())),
                (Py::s("action"), Py::Str(skill.action.clone())),
                (Py::s("why"), Py::Str(skill.why.clone())),
                (Py::s("model"), Py::from_value(&model)?),
                (Py::s("job"), item.get("job", Py::None)?),
                (Py::s("skills_read"), item.getitem("skills_read")?.clone()),
                (Py::s("status"), Py::s("candidate")),
            ];
            meta.push((Py::s("source"), item.get("source", Py::None)?));
            let meta = Py::Dict(meta);
            let candidates = folder(ctx, "candidates")?;
            write(&candidates.join(format!("{}.json", skill.name)), &crate::skill_usage::pyval::dumps(&meta, Some(1))?)?;
        }
        let target = folder(ctx, "done")?;
        let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        rename(&path, &target.join(file))?; // kept, with its outcome in the log
        log(ctx, &record);
        records.push(Value::Object(record));
    }
    Ok(records)
}

/// The draft from the writer's reply: `json.loads(reply.get('content') or '')`.
pub fn reply_draft(reply: &Value) -> Result<Value, Raised> {
    let draft = (|| {
        let reply = Py::from_value(reply)?;
        let content = or(get(&reply, "content")?, Py::s(""));
        pyobj::loads(&content.to_value(), &pyobj::Loads::default())
    })();
    draft.map_err(|e| Raised::from_py(&e))
}

/// `resident(model)`'s answer from an `/api/ps` body: any loaded row named `model`.
pub fn resident_in(payload: &[u8], model: &Value) -> Result<bool, Raised> {
    let loaded = match pyobj::loads_bytes(payload, &pyobj::Loads::default()) {
        Ok(v) => v,
        Err(e) if is_value_error(e.kind) => return Ok(false),
        Err(e) => return Err(Raised::from_py(&e)),
    };
    let check = || -> PyResult<bool> {
        let loaded = Py::from_value(&loaded)?;
        let rows = or(get(&loaded, "models")?, Py::List(vec![]));
        let model = Py::from_value(model)?;
        for row in rows.iterate()? {
            if matches!(row, Py::Dict(_)) && (get(&row, "name")?.py_eq(&model) || get(&row, "model")?.py_eq(&model)) {
                return Ok(true);
            }
        }
        Ok(false)
    };
    check().map_err(|e| Raised::from_py(&e))
}

fn usage_path(ctx: &Ctx) -> PyResult<PathBuf> {
    match ctx.learned_dir.as_deref() {
        Some(d) if !d.is_empty() => Ok(base(ctx)?.join("usage.json")),
        _ => Ok(ctx.usage_default.clone()),
    }
}

pub fn usage_file(ctx: &Ctx) -> PyResult<PathBuf> {
    usage_path(ctx)
}

/// The skills a native job read and the host's verdict on it (skill_usage, P2).
/// The skills a job read, in skill_usage; its outcome comes later, from the person ([`person_outcome`]).
pub fn record_reads(ctx: &Ctx, job_id: &Value, history: &Py) -> PyResult<()> {
    for name in skills_read(history)? {
        skill_usage::record_read(job_id, &name.to_value(), &usage_file(ctx)?, &Value::Null, skill_usage::MAX_JOBS)?;
    }
    Ok(())
}

fn promoted_names(ctx: &Ctx) -> PyResult<Value> {
    Ok(Value::Array(sorted_strings(promoted(ctx)?.into_iter().map(|(n, _)| n).collect()).into_iter().map(Value::String).collect()))
}

pub fn usage_report(ctx: &Ctx) -> PyResult<Value> {
    let table = skill_usage::report(&usage_file(ctx)?, &promoted_names(ctx)?)?;
    Ok(Py::Dict(table.into_iter().map(|(k, row)| (k, row.to_py())).collect()).to_value())
}

// Promotion and curation -------------------------------------------------------

fn load_meta(path: &Path) -> PyResult<Py> {
    if !is_file(path) {
        return Ok(Py::Dict(vec![]));
    }
    let t = read_text(path)?;
    let units: Vec<u32> = t.chars().map(|c| c as u32).collect();
    Py::from_value(&pyobj::loads_units(&units, &pyobj::Loads::default())?)
}

/// `a < b` for the bench counts.
fn less(a: &Py, b: &Py) -> PyResult<bool> {
    match a.compare(b, "<") {
        Ok(o) => Ok(o == Some(std::cmp::Ordering::Less)),
        Err(e) => Err(e),
    }
}

/// Move a candidate into the skills Arc reads, only when the bench subset with it (the candidate
/// named in EARENDEL_CANDIDATE_SKILLS) did not score lower than without it on the same tasks/models.
pub fn promote(ctx: &Ctx, name: &Py, passes_with: &Py, passes_without: &Py, runs: &Py) -> PyResult<bool> {
    let _guard = revisions::lock();
    let shown_name = py_str(name)?;
    let source = base(ctx)?.join("candidates").join(format!("{shown_name}.md"));
    let name = match name {
        Py::Str(s) => s.clone(),
        other => return Err(PyErr::type_error(format!("expected string or bytes-like object, got '{}'", other.type_name()))),
    };
    if !name_re().is_fullmatch(&name) || !is_file(&source) {
        return Err(PyErr::value("unknown_candidate"));
    }
    let meta_path = source.with_extension("json");
    let mut meta = load_meta(&meta_path)?;
    let bench = Py::Dict(vec![
        (Py::s("date"), Py::Str(ctx.today.clone())),
        (Py::s("passes_with"), passes_with.clone()),
        (Py::s("passes_without"), passes_without.clone()),
        (Py::s("runs"), runs.clone()),
    ]);
    meta.setitem("bench", bench)?;
    // A skill from a source needs the person's approval too (sources::approve).
    // The approval is of this text: a draft rewritten after it is not approved.
    let approved_text = match meta.get("approved_sha256", Py::None)? {
        Py::Str(digest) => digest == text::sha256_hex(read_text(&source)?.as_bytes()),
        _ => false,
    };
    if matches!(meta.get("source", Py::None)?, Py::Str(_)) && !(matches!(meta.get("approved", Py::None)?, Py::Str(_)) && approved_text) {
        meta.setitem("status", Py::s("awaiting_approval"))?;
        write(&meta_path, &crate::skill_usage::pyval::dumps(&meta, Some(1))?)?;
        return Ok(false);
    }
    if less(passes_with, passes_without)? {
        meta.setitem("status", Py::s("rejected_by_bench"))?;
        write(&meta_path, &crate::skill_usage::pyval::dumps(&meta, Some(1))?)?;
        return Ok(false);
    }
    let promoted_dir = folder(ctx, "promoted")?;
    rename(&source, &promoted_dir.join(format!("{name}.md")))?;
    meta.setitem("status", Py::s("promoted"))?;
    let promoted_dir = folder(ctx, "promoted")?;
    write(&promoted_dir.join(format!("{name}.json")), &crate::skill_usage::pyval::dumps(&meta, Some(1))?)?;
    // moved with the skill, not lost
    match std::fs::remove_file(&meta_path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(os_error(&e, &meta_path)),
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// `date.fromisoformat(value)` as a day number (`YYYY-MM-DD` and `YYYYMMDD`).
fn fromisoformat(value: &Py) -> PyResult<i64> {
    let s = match value {
        Py::Str(s) => s.as_str(),
        Py::Lone(_) => return Err(PyErr::unsupported("text holding lone surrogates is not reproduced here")),
        _ => return Err(PyErr::type_error("fromisoformat: argument must be str")),
    };
    let invalid = || PyErr::value(format!("Invalid isoformat string: {}", pyobj::repr(&Value::String(s.to_string()))));
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    let (y, m, d) = match s.len() {
        10 if &s[4..5] == "-" && &s[7..8] == "-" && s.is_char_boundary(4) => (&s[..4], &s[5..7], &s[8..]),
        8 if s.is_ascii() => (&s[..4], &s[4..6], &s[6..]),
        _ => return Err(invalid()),
    };
    if !(digits(y) && digits(m) && digits(d)) {
        return Err(invalid());
    }
    let (y, m, d): (i64, i64, i64) = (y.parse().unwrap_or(0), m.parse().unwrap_or(0), d.parse().unwrap_or(0));
    if y < 1 {
        return Err(PyErr::value(format!("year {y} is out of range")));
    }
    if !(1..=12).contains(&m) {
        return Err(PyErr::value("month must be in 1..12"));
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][(m - 1) as usize];
    if d < 1 || d > days {
        return Err(PyErr::value("day is out of range for month"));
    }
    Ok(days_from_civil(y, m, d))
}

/// Move to archived/ the promoted learned skills that skill_usage suggests archiving: read by finished
/// jobs none of which the person confirmed, or idle. A skill promoted less than ARCHIVE_UNUSED_DAYS ago is not
/// archived for being unread. Moved with its metadata, never deleted.
pub fn curate(ctx: &Ctx, now: &Value) -> PyResult<Vec<String>> {
    let _guard = revisions::lock();
    let mut moved = Vec::new();
    let today = fromisoformat(&Py::Str(ctx.today.clone()))?;
    let suggestions = skill_usage::archive_suggestions(&usage_file(ctx)?, &promoted_names(ctx)?, &json!(5), now, &json!(30))?;
    for (name, reason) in suggestions {
        let name = py_str(&name)?;
        let path = base(ctx)?.join("promoted").join(format!("{name}.md"));
        if !is_file(&path) {
            continue; // a hand-written skill or a bench candidate: not this module's to move
        }
        let meta_path = path.with_extension("json");
        let mut meta = load_meta(&meta_path)?;
        let bench = or(meta.get("bench", Py::None)?, Py::Dict(vec![]));
        let since = or(or(bench.get("date", Py::None)?, meta.get("created", Py::None)?), Py::Str(ctx.today.clone()));
        if reason == "never read" && today - fromisoformat(&since)? < ARCHIVE_UNUSED_DAYS {
            continue;
        }
        let target = next_archive(ctx, &name)?;
        let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        meta.setitem("status", Py::s("archived"))?;
        meta.setitem("archived", Py::Str(ctx.today.clone()))?;
        meta.setitem("why", Py::Str(reason.clone()))?;
        write(&target.join(format!("{name}.json")), &crate::skill_usage::pyval::dumps(&meta, Some(1))?)?;
        rename(&path, &target.join(file))?;
        if is_file(&meta_path) {
            // its content now lives next to the archived skill
            std::fs::remove_file(&meta_path).map_err(|e| os_error(&e, &meta_path))?;
        }
        moved.push(name);
    }
    Ok(moved)
}

// Learned at once, archive and undo ----------------------------------------------

/// A validated draft from a job the person confirmed, into promoted/ with its metadata. A skill of
/// that name already there (a patch) is archived first: its text is kept, never overwritten.
fn learn(ctx: &Ctx, skill: &Skill, model: &Value, item: &Py) -> PyResult<()> {
    let _guard = revisions::lock();
    let promoted_dir = folder(ctx, "promoted")?;
    if is_file(&promoted_dir.join(format!("{}.md", skill.name))) {
        archive_from(ctx, &promoted_dir, &skill.name, "replaced")?;
    }
    write(&promoted_dir.join(format!("{}.md", skill.name)), &skill_text(&skill.description, &skill.body))?;
    let meta = Py::Dict(vec![
        (Py::s("created"), Py::Str(ctx.today.clone())),
        (Py::s("action"), Py::Str(skill.action.clone())),
        (Py::s("why"), Py::Str(skill.why.clone())),
        (Py::s("model"), Py::from_value(model)?),
        (Py::s("job"), item.get("job", Py::None)?),
        (Py::s("skills_read"), item.getitem("skills_read")?.clone()),
        (Py::s("status"), Py::s("learned")),
        (Py::s("confirmed_by"), Py::s("person")),
    ]);
    write(&promoted_dir.join(format!("{}.json", skill.name)), &crate::skill_usage::pyval::dumps(&meta, Some(1))?)
}

// Automatic curation, patching and manual archiving must keep each other's history.
fn next_archive(ctx: &Ctx, name: &str) -> PyResult<PathBuf> {
    let archived = folder(ctx, "archived")?;
    if is_file(&archived.join(format!("{name}.md"))) {
        let n = (1..).find(|n| ["md", "json"].iter().all(|ext| {
            archived.join(format!("{name}.{n}.{ext}")).symlink_metadata().is_err()
        })).unwrap_or(1);
        for extension in ["md", "json"] {
            let old = archived.join(format!("{name}.{extension}"));
            if is_file(&old) {
                rename(&old, &archived.join(format!("{name}.{n}.{extension}")))?;
            }
        }
    }
    Ok(archived)
}

/// Moves `dir/<name>.md` and its `.json` into archived/ (`why` in the metadata). An archived copy of
/// that name already there moves aside first, as `<name>.<n>`: kept, out of the lists.
fn archive_from(ctx: &Ctx, dir: &Path, name: &str, why: &str) -> PyResult<()> {
    let archived = next_archive(ctx, name)?;
    let source = dir.join(format!("{name}.md"));
    let meta_path = source.with_extension("json");
    let mut meta = load_meta(&meta_path)?;
    let was = or(meta.get("status", Py::None)?, Py::s("learned"));
    meta.setitem("was", was)?;
    meta.setitem("status", Py::s("archived"))?;
    meta.setitem("archived", Py::Str(ctx.today.clone()))?;
    meta.setitem("archived_why", Py::s(why))?;
    // Keep the guide available if staging the archive metadata fails.
    write(&archived.join(format!("{name}.json")), &crate::skill_usage::pyval::dumps(&meta, Some(1))?)?;
    rename(&source, &archived.join(format!("{name}.md")))?;
    if is_file(&meta_path) {
        std::fs::remove_file(&meta_path).map_err(|e| os_error(&e, &meta_path))?; // now beside the archived skill
    }
    Ok(())
}

fn log_person(ctx: &Ctx, outcome: &str, name: &str) {
    let mut record = Map::new();
    record.insert("date".into(), Value::String(ctx.today.clone()));
    record.insert("outcome".into(), json!(outcome));
    record.insert("name".into(), json!(name));
    log(ctx, &record);
}

/// The person archives the learned skill `name` (Memoria › Cosa ho imparato): out of what Arc reads,
/// into archived/, never deleted. False when no learned skill of that name is in use.
pub fn archive(ctx: &Ctx, name: &str) -> PyResult<bool> {
    let _guard = revisions::lock();
    let dir = base(ctx)?.join("promoted");
    let path = dir.join(format!("{name}.md"));
    if !name_re().is_fullmatch(name) || !is_file(&path) || is_symlink(&path) {
        return Ok(false);
    }
    archive_from(ctx, &dir, name, "person")?;
    log_person(ctx, "archived", name);
    Ok(true)
}

/// Undo of [`archive`]: the archived skill `name` back where Arc reads it, with its metadata. False
/// when nothing of that name is archived, or a skill of that name is in use again.
pub fn restore(ctx: &Ctx, name: &str) -> PyResult<bool> {
    let _guard = revisions::lock();
    restore_unlocked(ctx, name)
}

fn restore_unlocked(ctx: &Ctx, name: &str) -> PyResult<bool> {
    let archived = base(ctx)?.join("archived");
    let path = archived.join(format!("{name}.md"));
    if !name_re().is_fullmatch(name) || !is_file(&path) || is_symlink(&path) {
        return Ok(false);
    }
    let promoted_dir = folder(ctx, "promoted")?;
    if promoted_dir.join(format!("{name}.md")).exists() {
        return Ok(false);
    }
    let meta_path = path.with_extension("json");
    let mut meta = load_meta(&meta_path)?;
    let was = or(meta.get("was", Py::None)?, Py::s("learned"));
    rename(&path, &promoted_dir.join(format!("{name}.md")))?;
    meta.setitem("status", was)?;
    meta.setitem("restored", Py::Str(ctx.today.clone()))?;
    write(&promoted_dir.join(format!("{name}.json")), &crate::skill_usage::pyval::dumps(&meta, Some(1))?)?;
    if is_file(&meta_path) {
        std::fs::remove_file(&meta_path).map_err(|e| os_error(&e, &meta_path))?;
    }
    log_person(ctx, "restored", name);
    Ok(true)
}

/// The learned skills in use, for the person's page, by name: name, its one line, the day it was
/// learned and the job it came from (`null` for a skill from a document, which names its `source`).
pub fn in_use(ctx: &Ctx) -> PyResult<Vec<Value>> {
    Ok(memory_page(ctx)?.0)
}

/// Separate the active inventory from guides the person can undo on a later
/// visit. Previous revisions and automatic withdrawals are not Undo actions.
pub fn memory_page(ctx: &Ctx) -> PyResult<(Vec<Value>, Vec<Value>)> {
    let mut rows = Vec::new();
    let mut archived = Vec::new();
    let root = base(ctx)?;
    for learned in sources::learned(ctx)? {
        let hidden = learned.status == "archived";
        if !hidden && learned.status != "promoted" {
            continue;
        }
        let meta_path = root.join(learned.status).join(format!("{}.json", learned.name));
        if hidden && (is_symlink(&meta_path) || is_file(&root.join("promoted").join(format!("{}.md", learned.name)))) {
            continue;
        }
        let meta = load_meta(&meta_path).ok().filter(|m| matches!(m, Py::Dict(_))).unwrap_or(Py::Dict(vec![]));
        if hidden && (!is_str(&meta.get("status", Py::None)?, "archived")
            || !is_str(&meta.get("archived_why", Py::None)?, "person")) {
            continue;
        }
        let job = match meta.get("job", Py::None)? {
            Py::Str(j) => json!(j),
            _ => Value::Null,
        };
        let mut row = json!({"name": learned.name, "description": learned.description, "created": learned.created, "job": job});
        if let Some(source) = learned.source {
            row["source"] = json!(source);
        } else if !hidden && (is_str(&meta.get("action", Py::None)?, "patch") || meta.get("rollback", Py::None)?.truthy())
            && revisions::review(ctx, &learned.name).is_some() {
            row["revisable"] = json!(true);
        }
        if hidden {
            archived.push(row);
        } else {
            rows.push(row);
        }
    }
    Ok((rows, archived))
}

// Bridge -------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ported_text_carries_its_licence() {
        // test_skill_learning.Hooks: the Hermes Agent text keeps its MIT notice.
        let notice = include_str!("../../../../scripts/licenses/hermes-agent-MIT.txt");
        assert!(notice.contains("Copyright (c) 2025 Nous Research"));
        assert!(include_str!("developer_skill_learning.rs").contains("hermes-agent-MIT.txt"));
    }

    pub(super) fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skill-learning-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub(super) fn ctx(dir: &Path) -> Ctx {
        let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts");
        Ctx {
            learned_dir: Some(dir.join("learned").to_string_lossy().into_owned()),
            home: dir.join("home"),
            usage_default: dir.join("usage-default.json"),
            settings: None,
            module_dir: scripts.clone(),
            skills_dir: scripts.join("developer-skills"),
            today: "2026-10-26".into(),
            ..Ctx::default()
        }
    }

    fn py(v: Value) -> Py {
        Py::from_value(&v).unwrap()
    }

    #[test]
    fn steps_sort_like_cpython_and_mixed_types_raise_its_type_error() {
        let keys = vec![py(json!(3)), py(json!(1.5)), py(json!(true)), py(json!(2))];
        let sorted: Vec<String> = py_sorted(keys).unwrap().iter().map(|k| k.py_str()).collect();
        assert_eq!(sorted, ["True", "1.5", "2", "3"]);
        let e = py_sorted(vec![py(json!(1)), py(json!("a"))]).unwrap_err();
        assert_eq!(e.msg, "'<' not supported between instances of 'str' and 'int'");
    }

    #[test]
    fn digest_marks_failures_and_hides_the_request() {
        let history = py(json!([
            {"step": 3, "phase": "tool", "tool": "run_check", "ok": false, "reason": "compiler_errors"},
            {"step": 4, "phase": "check", "profile": "rust_build", "ok": false, "stderr": "warning\nerror[E0308]: mismatched"},
            {"step": 5, "phase": "acceptance", "ok": true},
            {"step": 1, "phase": "skill_read", "name": "rust-cli"}
        ]));
        let text_value = digest(&history, &Py::None, &py(json!("rust"))).unwrap();
        assert_eq!(
            text_value,
            "runtime: rust\nskills read: rust-cli\nturn 3: run_check FAILED(compiler_errors)\nturn 4: check rust_build failed: error[E0308]: mismatched\nturn 5: acceptance ok"
        );
    }

    #[test]
    fn digest_reports_an_observed_recheck_without_the_content_or_a_verdict() {
        let history = py(json!([
            {"step":1,"phase":"check","origin":"actor","profile":"rust_build","path":"src/restricted.rs","ok":false,"exit_code":1,
             "stderr":"error[E0502]: cannot borrow restricted text at /Users/restricted/private.rs"},
            {"step":2,"phase":"tool","tool":"read_file","path":"src/restricted.rs","ok":true},
            {"step":3,"phase":"tool","tool":"apply_edit","path":"src/restricted.rs","ok":true},
            {"step":4,"phase":"check","origin":"finish","profile":"rust_build","path":"src/restricted.rs","ok":true,"exit_code":0,"stdout":"restricted"},
            {"step":5,"phase":"review","finish":true},
            {"step":6,"phase":"tool","tool":"run_command","command":"echo restricted","ok":false,"reason":"restricted"},
            {"step":7,"phase":"tool","tool":"restricted","ok":true},
            {"step":"restricted","phase":"tool","tool":"read_file","ok":true},
            {"step":8,"phase":"skill_read","name":"restricted/key"}
        ]));
        let result = digest(&history,&py(json!({"goal":"restricted"})),&py(json!("rust"))).unwrap();
        assert!(result.contains("rust_build failed: error[E0502]"),"{result}");
        assert!(result.contains("same target: rust_build failed -> apply_edit -> rust_build passed"),"{result}");
        for bad in ["restricted", "/Users", "cannot borrow", "acceptance", "review ok", "verified", "fixed"] {
            assert!(!result.contains(bad),"{result}");
        }
    }

    #[test]
    fn digest_requires_the_same_target_a_real_edit_and_a_real_pass() {
        let fail = json!({"step":1,"phase":"check","origin":"actor","profile":"rust_test","path":"lib.rs","ok":false,"exit_code":1});
        let edit = json!({"step":2,"phase":"tool","tool":"write_file","path":"lib.rs","changed":true,"ok":true});
        let pass = json!({"step":3,"phase":"check","origin":"finish","profile":"rust_test","path":"lib.rs","ok":true,"exit_code":0,"tests_passed":true});
        let sample = |rows| digest(&py(rows),&Py::None,&py(json!("rust"))).unwrap();
        assert!(sample(json!([fail,edit,pass])).contains("same target:"));
        assert!(!sample(json!([fail,pass])).contains("same target:"));
        for (index, key, bad) in [
            (0,"origin",json!("previous")), (0,"exit_code",Value::Null), (0,"path",json!("other.rs")),
            (1,"changed",json!(false)), (1,"ok",json!(false)), (1,"path",json!("other.rs")),
            (2,"profile",json!("rust_build")), (2,"origin",json!("previous")), (2,"tests_passed",json!(false)),
            (2,"tests_passed",Value::Null), (2,"exit_code",json!(1)), (2,"timed_out",json!(true)), (2,"cancelled",json!(true)),
            (2,"reason",json!("no_tests_executed")), (2,"ok",json!(false)),
        ] {
            let mut rows = json!([fail,edit,pass]);
            rows[index][key] = bad;
            assert!(!sample(rows.clone()).contains("same target:"),"{rows}");
        }
    }

    #[test]
    fn repair_signals_distinguish_compiler_failures_across_projects_even_after_truncation() {
        let root = tmp("transfer");
        let replay = |name: &str, before: &str, after: &str| {
            let dir = root.join(name);
            std::fs::create_dir(&dir).unwrap();
            let path = format!("{name}.rs");
            let check = |step: u64, source: &str, pass: bool| {
                std::fs::write(dir.join(&path), source).unwrap();
                let result = std::process::Command::new("rustc")
                    .current_dir(&dir).args(["--edition=2021", "--emit=metadata", "--color=never", &path])
                    .output().unwrap();
                let stderr = String::from_utf8(result.stderr).unwrap();
                assert_eq!(result.status.success(), pass, "{stderr}");
                json!({"step":step,"phase":"check","origin":"actor","profile":"rust_build","path":path,
                    "ok":pass,"exit_code":result.status.code(),"stderr":stderr})
            };
            // Only the middle turns disappear in the writer's bounded digest.
            let padding = |step| json!({"step":step,"phase":"tool","tool":"run_check","ok":false,"reason":"compiler_errors"});
            let mut rows: Vec<_> = (1..90).map(padding).collect();
            rows.push(check(90, before, false));
            rows.push(json!({"step":91,"phase":"tool","tool":"apply_edit","path":path,"ok":true,"changed":true}));
            rows.push(check(92, after, true));
            rows.extend((93..=180).map(padding));
            let digest = digest(&py(json!(rows)), &Py::None, &py(json!("rust"))).unwrap();
            assert!(!digest.contains("turn 90:") && !digest.contains(name));
            digest.lines().find(|line| line.starts_with("same target:")).unwrap().to_string()
        };
        let report = replay("private_report",
            "fn main(){let s=String::from(\"abc\");let _a=s;println!(\"{}\",s);}",
            "fn main(){let s=String::from(\"abc\");let _a=&s;println!(\"{}\",s);}");
        let matrix = replay("private_matrix",
            "fn main(){let v=vec![2];drop(v);assert_eq!(v.len(),1);}",
            "fn main(){let v=vec![2];assert_eq!(v.len(),1);drop(v);}");
        let count = replay("private_count", "fn main(){let _x:u8=true;}", "fn main(){let _x:u8=1;}");
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(report, matrix);
        assert_ne!(report, count);
        assert!(report.contains("E0382") && count.contains("E0308"));
    }

    #[test]
    fn deleting_the_target_invalidates_both_pending_and_completed_rechecks() {
        let fail = json!({"step":1,"phase":"check","origin":"actor","profile":"python_check","path":"app.py","ok":false,"exit_code":1});
        let edit = json!({"step":3,"phase":"tool","tool":"write_file","path":"app.py","ok":true,"changed":true});
        let pass = json!({"step":4,"phase":"check","origin":"actor","profile":"python_check","path":"app.py","ok":true,"exit_code":0});
        let delete = |step| json!({"step":step,"phase":"tool","tool":"delete_file","path":"app.py","ok":true});
        for rows in [json!([fail,delete(2),edit,pass]), json!([fail,edit,pass,delete(5)])] {
            assert!(!digest(&py(rows), &Py::None, &py(json!("python"))).unwrap().contains("same target:"));
        }
    }

    struct Fake {
        cancel: bool,
        idle: bool,
        resident: bool,
        draft: Value,
    }

    impl Host for Fake {
        fn is_idle(&mut self) -> Result<bool, Raised> {
            Ok(self.idle)
        }
        fn sleep(&mut self, _s: f64) -> Result<(), Raised> {
            Ok(())
        }
        fn is_resident(&mut self, _m: &Value) -> Result<bool, Raised> {
            Ok(self.resident)
        }
        fn has_lease(&self) -> bool {
            false
        }
        fn acquire(&mut self) -> Result<(), Raised> {
            Ok(())
        }
        fn release(&mut self) {}
        fn generate(&mut self, _m: &Value, _messages: Value) -> Result<Value, Raised> {
            if self.cancel {
                Err(Raised::cancelled())
            } else if self.draft.is_null() {
                Err(Raised { kind: "OSError".into(), message: "writer unavailable".into() })
            } else {
                Ok(self.draft.clone())
            }
        }
    }

    #[test]
    fn yielding_to_the_person_neither_spends_nor_resets_the_writer_error_budget() {
        let dir = tmp("writer-yields");
        let c = ctx(&dir);
        let mut writer = Fake { cancel: true, idle: true, resident: true, draft: Value::Null };
        let queue = |id: &str| {
            after_job(&c, &json!(id), &py(json!({"ok": true})), &py(json!([])),
                &py(json!("x")), &py(json!("rust")), &json!("heavy"), &Py::None).unwrap();
            assert_eq!(person_outcome(&c, id, true).unwrap()["outcome"], "queued");
        };
        let run = |writer: &mut Fake| drain(&c, writer, IDLE_WAIT_S, IDLE_POLL_S, None).unwrap()[0]["outcome"].clone();
        queue("busy");
        for _ in 0..=MAX_ATTEMPTS {
            assert_eq!(run(&mut writer), "yielded");
            assert!(dir.join("learned/pending/busy.json").is_file(), "a new message is not a writer failure");
        }
        let immediate = drain(&c, &mut writer, 0.0, IDLE_POLL_S, None).unwrap();
        assert_eq!(immediate[0]["reason"], "waiting_for_idle");
        writer.cancel = false;
        writer.draft = json!({"action":"none"});
        assert_eq!(run(&mut writer), "refused");
        assert!(dir.join("learned/done/busy.json").is_file());

        queue("fault");
        writer.draft = Value::Null;
        for i in 1..=MAX_ATTEMPTS {
            writer.cancel = true;
            assert_eq!(run(&mut writer), "yielded");
            writer.cancel = false;
            assert_eq!(run(&mut writer), "error");
            assert_eq!(dir.join("learned/abandoned/fault.json").is_file(), i == MAX_ATTEMPTS);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_queued_job_yields_then_becomes_one_learned_skill() {
        let dir = tmp("drain");
        let c = ctx(&dir);
        let body = "1. Read the exact output rules first and write them as tests before the parser.\n2. Build, then run the program on every example with run_command and compare character by character; a mismatch means the program is wrong.\n- Pitfall: decode the whole input as UTF-8 first.";
        let draft = json!({"action": "create", "name": "strict-format-reports", "description": "Programs whose output format is fixed.", "body": body, "why": "w"});
        let history = py(json!([{"step": 5, "phase": "run", "ok": true}]));
        let record = after_job(&c, &json!("j/1"), &py(json!({"ok": true})), &history, &py(json!("x")), &py(json!("rust")), &json!("heavy"), &Py::None).unwrap();
        assert_eq!(record["outcome"], "awaiting_person");
        assert_eq!(person_outcome(&c, "j/1", true).unwrap()["outcome"], "queued");
        assert!(dir.join("learned/pending/j_1.json").is_file());
        let mut fake = Fake { cancel: false, idle: true, resident: false, draft: draft.clone() };
        let records = drain(&c, &mut fake, IDLE_WAIT_S, IDLE_POLL_S, None).unwrap();
        assert_eq!(records[0]["reason"], "model_not_resident");
        fake.resident = true;
        fake.cancel = true;
        let records = drain(&c, &mut fake, IDLE_WAIT_S, IDLE_POLL_S, None).unwrap();
        assert_eq!((records[0]["outcome"].as_str(), records[0]["attempts"].as_i64()), (Some("yielded"), Some(1)));
        fake.cancel = false;
        let records = drain(&c, &mut fake, IDLE_WAIT_S, IDLE_POLL_S, None).unwrap();
        // The person confirmed the job before it was drafted: the draft is learned at once, no bench run
        // (Giuseppe 2026-12-10, as Hermes's review). It goes where Arc reads skills.
        assert_eq!(records[0]["outcome"], "learned", "{records:?}");
        assert_eq!(records[0]["name"], "strict-format-reports");
        assert!(dir.join("learned/promoted/strict-format-reports.md").is_file());
        assert!(!dir.join("learned/candidates/strict-format-reports.md").exists());
        assert!(dir.join("learned/done/j_1.json").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    const BODY: &str = "1. Read the exact output rules first and write them as tests before the parser.\n2. Build, then run the program on every example with run_command and compare character by character; a mismatch means the program is wrong.\n- Pitfall: decode the whole input as UTF-8 first.";

    /// A job confirmed by the person and drained with `draft`: the drain's records.
    fn learn(c: &Ctx, job: &str, history: Value, draft: Value) -> Vec<Value> {
        after_job(c, &json!(job), &py(json!({"ok": true})), &py(history), &py(json!("x")), &py(json!("rust")), &json!("heavy"), &Py::None).unwrap();
        assert_eq!(person_outcome(c, job, true).unwrap()["outcome"], "queued");
        drain(c, &mut Fake { cancel: false, idle: true, resident: true, draft }, IDLE_WAIT_S, IDLE_POLL_S, None).unwrap()
    }

    #[test]
    fn a_skill_learned_from_a_confirmed_job_reaches_arc() {
        let dir = tmp("reaches");
        let c = ctx(&dir);
        let draft = json!({"action": "create", "name": "strict-format-reports", "description": "Programs whose output format is fixed.", "body": BODY, "why": "w"});
        let records = learn(&c, "job_7", json!([]), draft);
        assert_eq!((records[0]["outcome"].as_str(), records[0]["job"].as_str()), (Some("learned"), Some("job_7")), "{records:?}");
        assert_eq!(records[0]["description"], "Programs whose output format is fixed.");
        let index = crate::developer_skills::index_with(&c.skills_dir, &c).unwrap();
        assert!(index.iter().any(|(n, d)| n == "strict-format-reports" && d == "Programs whose output format is fixed."), "{index:?}");
        let read = crate::developer_skills::read_with(&c.skills_dir, &json!("strict-format-reports"), &c).unwrap();
        assert!(read.contains("compare character by character"));
        let meta: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("learned/promoted/strict-format-reports.json")).unwrap()).unwrap();
        assert_eq!((meta["status"].as_str(), meta["job"].as_str(), meta["confirmed_by"].as_str()), (Some("learned"), Some("job_7"), Some("person")), "{meta}");
        let page = in_use(&c).unwrap();
        assert_eq!(page, vec![json!({"name": "strict-format-reports", "description": "Programs whose output format is fixed.", "created": "2026-10-26", "job": "job_7"})]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_patch_keeps_the_text_it_replaces() {
        let dir = tmp("patch-keeps");
        let c = ctx(&dir);
        let first = json!({"action": "create", "name": "strict-format-reports", "description": "Programs whose output format is fixed.", "body": BODY, "why": "w"});
        learn(&c, "job_1", json!([]), first);
        let read = json!([{"step": 1, "phase": "skill_read", "name": "strict-format-reports"}]);
        let body = format!("{BODY}\n- Pitfall: a trailing newline counts as output.");
        let patch = json!({"action": "patch", "name": "strict-format-reports", "description": "Programs whose output format is fixed.", "body": body, "why": "w"});
        let records = learn(&c, "job_2", read, patch);
        assert_eq!(records[0]["outcome"], "learned", "{records:?}");
        assert!(std::fs::read_to_string(dir.join("learned/promoted/strict-format-reports.md")).unwrap().contains("trailing newline"));
        let kept: Vec<String> = std::fs::read_dir(dir.join("learned/archived")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        let old = kept.iter().find(|f| f.ends_with(".md")).expect("the replaced text is archived");
        assert!(!std::fs::read_to_string(dir.join("learned/archived").join(old)).unwrap().contains("trailing newline"));
        assert_eq!(in_use(&c).unwrap()[0]["revisable"], true, "the archived patch must be available to review");
        let name = "strict-format-reports";
        assert_eq!(curate(&c, &json!(253402300799_i64)).unwrap(), vec![name]);
        assert!(restore(&c, name).unwrap());
        let snapshot = revisions::review(&c, name).expect("curation must preserve the replaced guide too");
        assert!(snapshot["current"].as_str().unwrap().contains("trailing newline"));
        let token = snapshot["token"].as_str().unwrap();
        let blocked = dir.join("learned/archived/.strict-format-reports.json.tmp");
        std::fs::create_dir(&blocked).unwrap();
        assert!(revisions::rollback(&c, name, token).is_err());
        assert_eq!(crate::developer_skills::read_with(&c.skills_dir, &json!(name), &c).unwrap(), snapshot["current"]);
        std::fs::remove_dir(&blocked).unwrap();
        assert!(revisions::rollback(&c, name, token).unwrap());
        assert!(!revisions::rollback(&c, name, token).unwrap());
        assert_eq!(in_use(&c).unwrap()[0]["job"], "job_1");
        assert_eq!(crate::developer_skills::read_with(&c.skills_dir, &json!(name), &c).unwrap(), snapshot["previous"]);
        assert!(archive(&c, name).unwrap());
        assert!(restore(&c, name).unwrap());
        let again = revisions::review(&c, name).unwrap();
        assert_eq!(again["previous"], snapshot["current"]);
        assert!(revisions::rollback(&c, name, again["token"].as_str().unwrap()).unwrap());
        assert_eq!(in_use(&c).unwrap()[0]["job"], "job_2");
        let archive = dir.join("learned/archived");
        let neighbors = ["strict-format-reports.99.md", "strict-format-reports.1.txt", "strict-format-reports.bak.md", "strict-format-reports-short.1.md"];
        for file in neighbors { std::fs::write(archive.join(file), "unrelated").unwrap(); }
        assert_eq!(sources::forget(&c, name).unwrap(), vec!["promoted", "archived"]);
        for file in neighbors { assert!(archive.join(file).exists()); }
        assert_eq!(std::fs::read_dir(archive).unwrap().count(), neighbors.len(), "forget includes numbered revisions");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_person_archives_a_skill_and_undoes_it() {
        let dir = tmp("archive");
        let c = ctx(&dir);
        let draft = json!({"action": "create", "name": "strict-format-reports", "description": "Programs whose output format is fixed.", "body": BODY, "why": "w"});
        learn(&c, "job_1", json!([]), draft);
        assert!(archive(&c, "strict-format-reports").unwrap());
        assert!(!dir.join("learned/promoted/strict-format-reports.md").exists());
        assert!(dir.join("learned/archived/strict-format-reports.md").is_file() && dir.join("learned/archived/strict-format-reports.json").is_file());
        assert!(in_use(&c).unwrap().is_empty());
        assert!(!crate::developer_skills::index_with(&c.skills_dir, &c).unwrap().iter().any(|(n, _)| n == "strict-format-reports"));
        assert!(!archive(&c, "strict-format-reports").unwrap(), "not in use any more");
        assert!(!archive(&c, "../archived/strict-format-reports").unwrap(), "only a skill name");
        assert!(restore(&c, "strict-format-reports").unwrap());
        assert!(dir.join("learned/promoted/strict-format-reports.md").is_file() && !dir.join("learned/archived/strict-format-reports.md").exists());
        assert_eq!(in_use(&c).unwrap()[0]["job"], "job_1", "the metadata came back with it");
        assert!(!restore(&c, "strict-format-reports").unwrap(), "nothing archived of that name");
        // Archived twice: the older archived copy is kept beside, never overwritten.
        assert!(archive(&c, "strict-format-reports").unwrap());
        learn(&c, "job_3", json!([]), json!({"action": "create", "name": "strict-format-reports", "description": "Programs whose output format is fixed.", "body": BODY, "why": "w"}));
        assert!(archive(&c, "strict-format-reports").unwrap());
        let kept = std::fs::read_dir(dir.join("learned/archived")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".md")).count();
        assert_eq!(kept, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn switched_off_nothing_is_drafted_and_no_learned_skill_is_read() {
        let dir = tmp("switched-off");
        let mut c = ctx(&dir);
        let draft = json!({"action": "create", "name": "strict-format-reports", "description": "Programs whose output format is fixed.", "body": BODY, "why": "w"});
        learn(&c, "job_1", json!([]), draft.clone());
        // Queued while on, drained after the person turned it off (settings file) or a bench run (environment).
        after_job(&c, &json!("job_2"), &py(json!({"ok": true})), &py(json!([])), &py(json!("x")), &py(json!("rust")), &json!("heavy"), &Py::None).unwrap();
        person_outcome(&c, "job_2", true).unwrap();
        let settings = dir.join("developer-settings.json");
        std::fs::write(&settings, r#"{"skill_learning": false}"#).unwrap();
        c.settings = Some(settings);
        let mut fake = Fake { cancel: false, idle: true, resident: true, draft: draft.clone() };
        assert!(drain(&c, &mut fake, IDLE_WAIT_S, IDLE_POLL_S, None).unwrap().is_empty());
        assert!(dir.join("learned/pending/job_2.json").is_file(), "kept for when it is on again");
        assert!(!crate::developer_skills::index_with(&c.skills_dir, &c).unwrap().iter().any(|(n, _)| n == "strict-format-reports"));
        assert!(crate::developer_skills::read_with(&c.skills_dir, &json!("strict-format-reports"), &c).is_err());
        c.settings = None;
        c.switch = "0".into();
        assert!(drain(&c, &mut fake, IDLE_WAIT_S, IDLE_POLL_S, None).unwrap().is_empty());
        assert!(!crate::developer_skills::index_with(&c.skills_dir, &c).unwrap().iter().any(|(n, _)| n == "strict-format-reports"));
        c.switch = String::new();
        assert!(crate::developer_skills::index_with(&c.skills_dir, &c).unwrap().iter().any(|(n, _)| n == "strict-format-reports"), "on again: read again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_persons_outcome_decides_what_is_queued() {
        // Founder 2026-11-25: no host verdict. A job with no acceptance run waits for the person; a
        // correction declines it (kept, never deleted), anything else queues it, once.
        let dir = tmp("outcome");
        let c = ctx(&dir);
        let history = py(json!([{"step": 1, "phase": "skill_read", "name": "rust-cli"}]));
        for job in ["a", "b"] {
            let record = after_job(&c, &json!(job), &py(json!({"ok": false})), &history, &py(json!("x")), &py(json!("rust")), &json!("heavy"), &Py::None).unwrap();
            assert_eq!(record["outcome"], "awaiting_person", "{record:?}");
            assert!(dir.join(format!("learned/awaiting/{job}.json")).is_file());
        }
        assert!(!dir.join("learned/pending").join("a.json").exists(), "nothing is drafted before the person speaks");
        assert_eq!(person_outcome(&c, "a", false).unwrap()["outcome"], "declined");
        assert!(dir.join("learned/declined/a.json").is_file());
        assert_eq!(person_outcome(&c, "a", true).unwrap()["outcome"], "unchanged", "a declined job stays declined");
        assert_eq!(person_outcome(&c, "b", true).unwrap()["outcome"], "queued");
        assert!(dir.join("learned/pending/b.json").is_file());
        // A thumb down after the message: the queued job is declined before it is drafted.
        assert_eq!(person_outcome(&c, "b", false).unwrap()["outcome"], "declined");
        assert!(dir.join("learned/declined/b.json").is_file() && !dir.join("learned/pending/b.json").exists());
        assert_eq!(person_outcome(&c, "never-seen", true).unwrap()["outcome"], "unchanged");
        // A job the person never answered: reads without an outcome, which the report and curation take.
        after_job(&c, &json!("silent"), &py(json!({"ok": true})), &history, &py(json!("x")), &py(json!("rust")), &json!("heavy"), &Py::None).unwrap();
        usage_report(&c).unwrap();
        curate(&c, &Value::Null).unwrap();
        let usage = std::fs::read_to_string(usage_file(&c).unwrap()).unwrap();
        assert!(usage.contains("rust-cli") && !usage.contains("never-seen"), "{usage}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
