//! The suites, the report allowlist (`clean_report`), timing groups, the readable summary and the
//! small helpers of `scripts/portable_verification.py` (EAR-003/004). Synthetic inputs only; no
//! automatic remote transfer.

use crate::stats::{extreme, median, stdev};
use crate::val::{self, dict, eq, get, get_or, in_set, in_tuple, int, item, items, iterate, number, s};
use earendel_data::pyjson::{self, Val};
use earendel_host::resident_model::io::{self, PyExc, PyResult};
use earendel_host::runtime_diagnostics;
use pycompat::pyre;
use pycompat::re::S;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// `scripts/verification-fixtures/*.json`, the shared inputs (embedded unchanged).
pub const QUICK_JSON: &str = include_str!("../../../../scripts/verification-fixtures/quick-v1.json");
pub const EXTENDED_JSON: &str = include_str!("../../../../scripts/verification-fixtures/extended-v1.json");

pub const CHAT_MODELS: [&str; 3] = earendel_host::chat_context::CHAT_MODELS;

pub const OUTCOMES: [&str; 6] = ["passed", "failed", "skipped", "cancelled", "timed_out", "unobservable"];
pub const LIMITS: [&str; 8] = [
    "backend integration only",
    "native rendering unobservable",
    "native download dialogs unobservable",
    "other Mac unobservable",
    "background startup blank window not diagnosed",
    "sleep/restart/login not tested",
    "idle samples establish only the observed intervals, not sleep/wake",
    "external Ollama clients are not observable by the Earendel task registry",
];

const REASONS: [&str; 28] = [
    "deterministic_match", "stop", "user_activity", "window_closed", "run_budget", "case_timeout", "backend_error",
    "runner_error", "cleanup_error", "stop_unacknowledged", "interrupted", "not_completed_at_export",
    "memory_unavailable", "model_unavailable", "model_not_downloaded", "tool_unavailable", "residency_unavailable", "completed_before_stop",
    "message_unavailable", "backend_not_succeeded", "artifact_receipt_or_bytes", "artifact_retrieval",
    "artifact_changed", "artifact_content", "pdf_without_text", "duplicate_replay", "deterministic_mismatch", "resource_release_failed",
];

/// `SUITES`: `{'quick': SUITE, 'extended': ...}` (parsed once).
pub fn suites() -> &'static [(&'static str, Val); 2] {
    static SUITES: OnceLock<[(&'static str, Val); 2]> = OnceLock::new();
    SUITES.get_or_init(|| {
        let load = |text: &str| pyjson::loads_str(text).expect("verification fixture");
        [("quick", load(QUICK_JSON)), ("extended", load(EXTENDED_JSON))]
    })
}

/// `SUITE` (quick-v1).
pub fn suite() -> &'static Val {
    &suites()[0].1
}

pub fn profile_suite(profile: &str) -> Option<&'static Val> {
    suites().iter().find(|(name, _)| *name == profile).map(|(_, v)| v)
}

pub fn list_of(v: &Val) -> Vec<Val> {
    match v {
        Val::List(items) => items.clone(),
        _ => vec![],
    }
}

/// `Verification` in the host's support folder (`EARENDEL_SUPPORT_DIR`, else
/// `~/Library/Application Support/Earendel`).
pub fn directory() -> PathBuf {
    let dir = io::support_dir().join("Verification");
    // Test isolation: never the founder's verification reports.
    io::guard_support(&dir);
    dir
}

fn mkstemp_name(dir: &Path, prefix: &str) -> PathBuf {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
    let hex = io::uuid4_hex();
    let tail: String = hex.as_bytes().chunks(2).take(8).map(|p| ALPHABET[(u16::from_str_radix(std::str::from_utf8(p).unwrap_or("0"), 16).unwrap_or(0) as usize) % ALPHABET.len()] as char).collect();
    dir.join(format!("{prefix}{tail}"))
}

/// `tempfile.mkstemp(dir=..., prefix=...)`: an exclusive 0600 file.
fn mkstemp(dir: &Path, prefix: &str) -> PyResult<(std::fs::File, PathBuf)> {
    use std::os::unix::fs::OpenOptionsExt;
    for _ in 0..100 {
        let path = mkstemp_name(dir, prefix);
        match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
            Ok(f) => return Ok((f, path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(PyExc::from_io(&e, Some(&path))),
        }
    }
    Err(PyExc::new("FileExistsError", "No usable temporary file name found"))
}

fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).map(|m| m.file_type().is_symlink()).unwrap_or(false)
}

/// `atomic(path, data)`: write a sibling temporary file, then `os.replace` it into place.
pub fn atomic(path: &Path, data: &[u8]) -> PyResult<()> {
    io::guard_path(path)?;
    let parent = path.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    let parent = if parent.as_os_str().is_empty() { PathBuf::from(".") } else { parent };
    io::mkdir_parents(&parent, 0o700)?;
    if is_symlink(&parent) || is_symlink(path) {
        return Err(PyExc::new("OSError", "unsafe destination"));
    }
    let (mut file, temporary) = mkstemp(&parent, ".verification-")?;
    let outcome = (|| {
        use std::io::Write;
        file.write_all(data).map_err(|e| PyExc::from_io(&e, Some(&temporary)))?;
        drop(file);
        std::fs::rename(&temporary, path).map_err(|e| PyExc::from_io(&e, Some(path)))
    })();
    if temporary.exists() {
        let _ = std::fs::remove_file(&temporary);
    }
    outcome
}

/// What a verification needs free before it starts and before each case: 2 GiB, as before.
pub const VERIFICATION_NEED_GB: f64 = 2.0 * 1024.0 * 1024.0 * 1024.0 / 1e9;

/// `memory_admission()`: the engine's own criterion (earendel_engine::memory::room_for) on the
/// number «Questo Mac» shows (the engine's `/earendel/machine`, else this Mac's reading) and on
/// macOS's own estimate, with the engine's swap growth as the stop; fail closed when nothing can be
/// read. No eviction here: «Libera memoria» is the person's choice. final27m: «libera adesso 0,0 GB;
/// lo swap è quasi pieno» with Heavy answering and 15.5 of 16.4 GB of old swap not growing.
pub fn memory_admission() -> Val {
    use earendel_engine::memory;
    let engine = earendel_engine::http::call(earendel_address::port(), "GET", "/earendel/machine", None, Some(std::time::Duration::from_secs(2)))
        .ok()
        .filter(|r| r.status == 200)
        .and_then(|r| r.read_all().ok())
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let (free, swap, growth) = match engine {
        Some(v) => (v["available_gb"].as_f64(), v["swap_used_gb"].as_f64().zip(v["swap_total_gb"].as_f64()), v["swap_growth_gb"].as_f64()),
        None => (memory::available_gb(), memory::swap_gb(), None),
    };
    let mut admission = admission_from(&memory::room_for(VERIFICATION_NEED_GB, free, memory::macos_available_gb(), swap, growth));
    // Recorded in the report, never a reason to refuse.
    let pressure = memory::pressure_level();
    admission.set("pressure_level", pressure.map_or(Val::Null, |p| Val::Int(i128::from(p).into())));
    admission
}

/// The admission dict the runner and the report read, from the engine's [`Room`](earendel_engine::memory::Room).
pub fn admission_from(room: &earendel_engine::memory::Room) -> Val {
    dict(vec![
        ("allowed", Val::Bool(room.allowed)),
        ("pressure_level", Val::Null),
        ("reclaimable_bytes", room.free_gb.map_or(Val::Null, |g| Val::Int(((g * 1e9) as i128).into()))),
        ("swap_almost_full", Val::Bool(room.swap_almost_full)),
        ("reason", s(&room.reason)),
    ])
}

/// `red_png()`: a 128x128 red RGB PNG.
pub fn red_png() -> Vec<u8> {
    fn chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&crate::zlib::crc(&body).to_be_bytes());
        out
    }
    let mut ihdr = 128u32.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&128u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    // (b'\0' + b'\xff\0\0' * 128) * 128
    let mut line = vec![0u8];
    line.extend([0xffu8, 0, 0].repeat(128));
    let raw = line.repeat(128);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(chunk(b"IHDR", &ihdr));
    png.extend(chunk(b"IDAT", &crate::zlib::compress(&raw)));
    png.extend(chunk(b"IEND", b""));
    png
}

/// `normalized(text)`: strip a fenced block and a final period.
pub fn normalized(text: &str) -> String {
    let mut text = pycompat::text::strip(text).to_string();
    if text.starts_with("```") {
        text = pyre!(r"^```(?:json)?\s*|\s*```$").sub("", &text, 0);
    }
    pycompat::text::rstrip_chars(pycompat::text::strip(&text), ".").to_string()
}

/// `timing(values)`.
pub fn timing(values: &[Val]) -> PyResult<Val> {
    let some = !values.is_empty();
    Ok(dict(vec![
        ("n", int(values.len() as i64)),
        ("median_ms", if some { median(values)? } else { Val::Null }),
        ("min_ms", if some { extreme(values, Ordering::Less)? } else { Val::Null }),
        ("max_ms", if some { extreme(values, Ordering::Greater)? } else { Val::Null }),
        ("stdev_ms", if values.len() > 1 { stdev(values)? } else { Val::Null }),
    ]))
}

/// `suite_for(raw)`: the suite whose version the report names, else quick.
pub fn suite_for(raw: &Val) -> PyResult<&'static Val> {
    let wanted = get(raw, "suite")?;
    for (_, suite) in suites() {
        if eq(&item(suite, "version")?, &wanted) {
            return Ok(suite);
        }
    }
    Ok(suite())
}

/// `a + b` for two Python numbers (bool counts as int).
fn py_add(a: &Val, b: &Val) -> PyResult<Val> {
    let int_of = |v: &Val| match v {
        Val::Int(i) => Some(i.clone()),
        Val::Bool(x) => Some(num_bigint::BigInt::from(*x as i64)),
        _ => None,
    };
    match (int_of(a), int_of(b)) {
        (Some(x), Some(y)) => Ok(Val::Int(x + y)),
        _ if matches!(a, Val::Int(_) | Val::Bool(_) | Val::Float(_)) && matches!(b, Val::Int(_) | Val::Bool(_) | Val::Float(_)) => {
            Ok(Val::Float(val::to_float(a)? + val::to_float(b)?))
        }
        _ => Err(PyExc::new(
            "TypeError",
            format!("unsupported operand type(s) for +: '{}' and '{}'", val::type_name(a), val::type_name(b)),
        )),
    }
}

/// `PyLong_AsLongAndOverflow` for an int or bool that fits a C long.
fn small_int(v: &Val) -> Option<i64> {
    match v {
        Val::Bool(b) => Some(*b as i64),
        Val::Int(i) => num_traits::ToPrimitive::to_i64(i),
        _ => None,
    }
}

/// `sum(values)` as CPython 3.12's `builtin_sum_impl` computes it: a C-long fast path for ints,
/// then Neumaier-compensated float addition (ints added uncompensated), then generic `+`.
fn py_sum(values: &[Val]) -> PyResult<Val> {
    let mut items = values.iter();
    let mut i_result: i64 = 0;
    let mut result = loop {
        match items.next() {
            None => return Ok(int(i_result)),
            Some(item) => {
                if let Some(b) = small_int(item) {
                    if let Some(sum) = i_result.checked_add(b) {
                        i_result = sum;
                        continue;
                    }
                }
                break py_add(&int(i_result), item)?;
            }
        }
    };
    if let Val::Float(start) = result {
        let (mut f_result, mut c) = (start, 0.0f64);
        result = loop {
            match items.next() {
                None => {
                    if c != 0.0 && c.is_finite() {
                        f_result += c;
                    }
                    return Ok(Val::Float(f_result));
                }
                Some(Val::Float(x)) => {
                    let t = f_result + x;
                    if f_result.abs() >= x.abs() {
                        c += (f_result - t) + x;
                    } else {
                        c += (x - t) + f_result;
                    }
                    f_result = t;
                }
                Some(item) if small_int(item).is_some() => f_result += small_int(item).unwrap() as f64,
                Some(item) => {
                    if c != 0.0 && c.is_finite() {
                        f_result += c;
                    }
                    break py_add(&Val::Float(f_result), item)?;
                }
            }
        };
    }
    for item in items {
        result = py_add(&result, item)?;
    }
    Ok(result)
}

/// `len(value)`.
fn py_len(v: &Val) -> PyResult<usize> {
    match v {
        Val::List(items) => Ok(items.len()),
        Val::Dict(pairs) => Ok(pairs.len()),
        Val::Str(text) => Ok(text.chars().count()),
        other => Err(PyExc::new("TypeError", format!("object of type '{}' has no len()", val::type_name(other)))),
    }
}

/// `plan(suite)`.
pub fn plan(suite: &Val) -> PyResult<Val> {
    let cases = item(suite, "cases")?;
    let list = iterate(&cases)?;
    let mut timeouts = Vec::new();
    for c in &list {
        timeouts.push(item(c, "timeout")?);
    }
    let mut idle = Vec::new();
    for c in &list {
        if get(c, "idle")?.truthy() {
            idle.push(get_or(c, "idle_seconds", int(3))?);
        }
    }
    Ok(dict(vec![
        ("total_cases", int(py_len(&cases)? as i64)),
        ("repetitions", get_or(suite, "repetitions", int(1))?),
        ("timeout_sum_seconds", py_sum(&timeouts)?),
        ("idle_seconds", Val::List(idle)),
        ("suite_sha256", s(&pycompat::text::sha256_hex(val::dumps_sorted(suite).as_bytes()))),
    ]))
}

/// A component of a tuple dict key: hashable, compared with `==`.
fn hashable(v: &Val) -> PyResult<()> {
    match v {
        Val::List(_) => Err(PyExc::new("TypeError", "unhashable type: 'list'")),
        Val::Dict(_) => Err(PyExc::new("TypeError", "unhashable type: 'dict'")),
        _ => Ok(()),
    }
}

/// `grouped_timings(rows)`: never combine unlike cases, models or outcomes. Each group retains
/// raw samples.
pub fn grouped_timings(rows: &[Val]) -> PyResult<Val> {
    let mut groups: Vec<([Val; 4], Vec<Val>)> = Vec::new();
    for r in rows {
        let id = item(r, "id")?;
        let key = [get_or(r, "case_id", id)?, get_or(r, "model", s("unobservable"))?, item(r, "outcome")?, get_or(r, "planned_idle_seconds", int(0))?];
        for k in &key {
            hashable(k)?;
        }
        let index = match groups.iter().position(|(g, _)| g.iter().zip(key.iter()).all(|(a, b)| eq(a, b))) {
            Some(i) => i,
            None => {
                groups.push((key, Vec::new()));
                groups.len() - 1
            }
        };
        if !get(r, "elapsed_ms")?.is_none() {
            let sample = dict(vec![("repetition", get_or(r, "repetition", int(1))?), ("elapsed_ms", item(r, "elapsed_ms")?)]);
            groups[index].1.push(sample);
        }
    }
    let mut out = Vec::new();
    for ([case_id, model, outcome, idle], samples) in groups {
        let values: Vec<Val> = samples.iter().map(|s| s.get("elapsed_ms").cloned().unwrap_or(Val::Null)).collect();
        let mut group = vec![
            ("case_id".to_string(), case_id),
            ("model".to_string(), model),
            ("outcome".to_string(), outcome),
            ("planned_idle_seconds".to_string(), idle),
            ("samples".to_string(), Val::List(samples)),
        ];
        if let Val::Dict(t) = &timing(&values)? {
            group.extend(t.iter().cloned());
        }
        out.push(Val::Dict(group));
    }
    Ok(Val::List(out))
}

/// `dict(Counter(r['outcome'] for r in rows))`.
pub fn counts(rows: &[Val]) -> PyResult<Val> {
    let mut out: Vec<(Val, i64)> = Vec::new();
    for r in rows {
        let outcome = item(r, "outcome")?;
        hashable(&outcome)?;
        match out.iter_mut().find(|(k, _)| eq(k, &outcome)) {
            Some(slot) => slot.1 += 1,
            None => out.push((outcome, 1)),
        }
    }
    // Counter keys here are the allowlisted outcome strings (report) or the runner's own.
    Ok(Val::Dict(out.into_iter().map(|(k, n)| (key_str(&k), int(n))).collect()))
}

/// A dict key as JSON writes it (`json.dumps` turns int/float/bool/None keys into strings).
fn key_str(k: &Val) -> String {
    match k {
        Val::Str(t) => t.clone(),
        Val::Null => "null".into(),
        Val::Bool(b) => if *b { "true" } else { "false" }.into(),
        Val::Int(i) => i.to_string(),
        Val::Float(f) => pycompat::json::float_repr(*f, true),
        _ => String::new(),
    }
}

/// `Runner.row(case, outcome, reason, elapsed)`.
pub fn row(case: &Val, outcome: &str, reason: &Val, elapsed: Val) -> PyResult<Val> {
    let id = item(case, "id")?;
    Ok(dict(vec![
        ("id", id.clone()),
        ("case_id", get_or(case, "case_id", id)?),
        ("repetition", get_or(case, "repetition", int(1))?),
        ("planned_idle_seconds", if get(case, "idle")?.truthy() { get_or(case, "idle_seconds", int(3))? } else { int(0) }),
        ("model", s(if get(case, "medium")?.truthy() { CHAT_MODELS[1] } else { CHAT_MODELS[0] })),
        ("outcome", s(outcome)),
        ("reason", reason.clone()),
        ("elapsed_ms", elapsed),
        ("timeout_seconds", item(case, "timeout")?),
    ]))
}

fn hex_of(text: &str, size: usize) -> bool {
    text.chars().count() == size && text.chars().all(|c| matches!(c, 'a'..='f' | '0'..='9'))
}

/// `diagnostics.clean(event)` (AttributeError for a non-dict, as `event.items()`).
pub fn diagnostics_clean(event: &Val) -> PyResult<Val> {
    Ok(Val::Dict(runtime_diagnostics::clean(&items(event)?)))
}

/// `clean_report(raw)`: second privacy boundary on export: never trust extra fields in a saved file.
pub fn clean_report(raw: &Val) -> PyResult<Val> {
    let suite = suite_for(raw)?;
    let definitions = list_of(&item(suite, "cases")?);
    let allowed: Vec<String> = definitions.iter().filter_map(|c| c.get("id").and_then(Val::as_str).map(str::to_string)).collect();
    let allowed_ids: Vec<&str> = allowed.iter().map(String::as_str).collect();
    let definition = |id: &str| definitions.iter().rev().find(|c| c.get("id").and_then(Val::as_str) == Some(id)).cloned();
    let run = get(raw, "run_id")?;
    match &run {
        Val::Str(text) if hex_of(text, 32) => {}
        _ => return Err(PyExc::new("ValueError", "run")),
    }
    let state = get(raw, "state")?;
    let state = if in_tuple(&state, &["running", "finished", "cancelled", "error"]) { state } else { s("error") };
    let configuration = diagnostics_clean(&get_or(raw, "configuration", Val::Dict(vec![]))?)?;
    let active = get(raw, "active_case")?;
    let active = if in_set(&active, &allowed_ids)? { active } else { Val::Null };
    let cases_total = py_len(&item(suite, "cases")?)?;
    let mut result = vec![
        ("schema".to_string(), int(2)),
        ("suite".to_string(), item(suite, "version")?),
        ("profile".to_string(), get_or(suite, "profile", s("quick"))?),
        ("plan".to_string(), plan(suite)?),
        ("run_id".to_string(), run),
        ("state".to_string(), state),
        ("coverage".to_string(), Val::List(LIMITS.iter().map(|l| s(l)).collect())),
        ("configuration".to_string(), configuration),
        ("budget_seconds".to_string(), item(suite, "budget_seconds")?),
        ("active_case".to_string(), active),
        ("cases".to_string(), Val::List(vec![])),
        ("total_cases".to_string(), int(cases_total as i64)),
    ];
    let mut report = Val::Dict(std::mem::take(&mut result));
    for key in ["started_at", "finished_at", "elapsed_ms"] {
        report.set(key, number(&get(raw, key)?)?);
    }
    let memory = get_or(raw, "memory_admission", Val::Dict(vec![]))?;
    let mut admission = Val::Dict(vec![]);
    for key in ["pressure_level", "reclaimable_bytes"] {
        admission.set(key, number(&get(&memory, key)?)?);
    }
    admission.set("allowed", Val::Bool(matches!(get(&memory, "allowed")?, Val::Bool(true))));
    report.set("memory_admission", admission);
    let cleanup = get(raw, "cleanup")?;
    let cleanup_ok = in_tuple(&cleanup, &["released", "runner_error", "cleanup_error", "stop_unacknowledged", "resource_release_failed"]);
    report.set("cleanup", if cleanup_ok { cleanup } else { s("unobservable") });
    let comparison = get_or(raw, "comparison", Val::Dict(vec![]))?;
    let mut kept = Vec::new();
    for (k, v) in items(&comparison)? {
        let keep = (k == "architecture" && in_tuple(&v, &["arm64", "x86_64"]))
            || ((k == "physical_memory_bytes" || k == "cpu_count") && !number(&v)?.is_none())
            || (k == "ollama_version" && matches!(&v, Val::Str(t) if pyre!(r"\d+(?:\.\d+){1,3}").is_fullmatch(t)));
        if keep {
            kept.push((k, v));
        }
    }
    let mut digests = Vec::new();
    for (k, v) in items(&get_or(&comparison, "model_digests", Val::Dict(vec![]))?)? {
        if CHAT_MODELS[..2].contains(&k.as_str()) && matches!(&v, Val::Str(t) if pyre!(r"(?:sha256:)?[a-f0-9]{64}").is_fullmatch(t)) {
            digests.push((k, v));
        }
    }
    let mut comparison_clean = Val::Dict(kept);
    comparison_clean.set("model_digests", Val::Dict(digests));
    report.set("comparison", comparison_clean);
    let mut cases = Vec::new();
    for r in iterate(&get_or(raw, "cases", Val::List(vec![]))?)? {
        let id = get(&r, "id")?;
        let id = if in_set(&id, &allowed_ids)? { id } else { s("unknown") };
        let outcome = get(&r, "outcome")?;
        let outcome = if in_tuple(&outcome, &OUTCOMES) { outcome } else { s("unobservable") };
        let reason = get(&r, "reason")?;
        let reason = if in_set(&reason, &REASONS)? { reason } else { s("interrupted") };
        let mut case = dict(vec![
            ("id", id.clone()),
            ("outcome", outcome),
            ("reason", reason),
            ("elapsed_ms", number(&get(&r, "elapsed_ms")?)?),
            ("timeout_seconds", number(&get(&r, "timeout_seconds")?)?),
        ]);
        let def = definition(id.as_str().unwrap_or("")).unwrap_or(Val::Dict(vec![]));
        case.set("case_id", get_or(&def, "case_id", id.clone())?);
        case.set("repetition", get_or(&def, "repetition", int(1))?);
        case.set("planned_idle_seconds", if get(&def, "idle")?.truthy() { get_or(&def, "idle_seconds", int(3))? } else { int(0) });
        case.set("model", s(if get(&def, "medium")?.truthy() { CHAT_MODELS[1] } else { CHAT_MODELS[0] }));
        let evidence = get_or(&r, "evidence", Val::Dict(vec![]))?;
        let mut clean = Val::Dict(vec![]);
        for key in ["bytes", "artifacts", "fixture_bytes", "sample_count", "idle_seconds", "stop_ms", "answer_tokens", "reasoning_chars", "load_ms", "load_attempts"] {
            let n = number(&get(&evidence, key)?)?;
            if !n.is_none() {
                clean.set(key, number(&item(&evidence, key)?)?);
            }
        }
        for key in ["matched", "duplicate_replay", "resident_before", "resident_after", "stop_acknowledged"] {
            if let Val::Bool(b) = get(&evidence, key)? {
                clean.set(key, Val::Bool(b));
            }
        }
        for (key, size) in [("sha256", 64), ("fixture_sha256", 64), ("request_id", 32)] {
            if let Val::Str(t) = &get(&evidence, key)? {
                if hex_of(t, size) {
                    clean.set(key, Val::Str(t.clone()));
                }
            }
        }
        // Where the case was: the check's step, the turn's phase and route (short names only, never text).
        for key in ["step", "phase", "route", "model_ready", "load_disk"] {
            if let Val::Str(t) = &get(&evidence, key)? {
                if !t.is_empty() && t.len() <= 32 && t.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
                    clean.set(key, Val::Str(t.clone()));
                }
            }
        }
        let model = get(&evidence, "model")?;
        if in_tuple(&model, &CHAT_MODELS[..2]) {
            clean.set("model", model);
        }
        case.set("evidence", clean);
        let mut samples = Vec::new();
        for sample in iterate(&val::head(&get_or(&r, "resource_samples", Val::List(vec![]))?, 100)?)? {
            samples.push(diagnostics_clean(&sample)?);
        }
        case.set("resource_samples", Val::List(samples));
        cases.push(case);
    }
    report.set("cases", Val::List(cases.clone()));
    let mut active_samples = Vec::new();
    for sample in iterate(&val::head(&get_or(raw, "active_resource_samples", Val::List(vec![]))?, 100)?)? {
        active_samples.push(diagnostics_clean(&sample)?);
    }
    report.set("active_resource_samples", Val::List(active_samples));
    report.set("active_repetition", number(&get(raw, "active_repetition")?)?);
    report.set("timing_groups", grouped_timings(&cases)?);
    report.set("counts", counts(&cases)?);
    Ok(report)
}

/// `str(value)` for the f-strings of `readable` (Python repr inside containers).
pub fn py_str(v: &Val) -> String {
    match v {
        Val::Str(t) => t.clone(),
        other => py_repr(other),
    }
}

/// `repr(value)`.
pub fn py_repr(v: &Val) -> String {
    match v {
        Val::Null => "None".into(),
        Val::Bool(b) => if *b { "True" } else { "False" }.into(),
        Val::Int(i) => i.to_string(),
        Val::Float(f) if f.is_nan() => "nan".into(),
        Val::Float(f) if f.is_infinite() => if *f > 0.0 { "inf" } else { "-inf" }.into(),
        Val::Float(f) => pycompat::json::float_repr(*f, true),
        Val::Str(t) => repr_str(t),
        Val::List(items) => format!("[{}]", items.iter().map(py_repr).collect::<Vec<_>>().join(", ")),
        Val::Dict(pairs) => format!("{{{}}}", pairs.iter().map(|(k, v)| format!("{}: {}", repr_str(k), py_repr(v))).collect::<Vec<_>>().join(", ")),
    }
}

fn repr_str(t: &str) -> String {
    let quote = if t.contains('\'') && !t.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for c in t.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if pycompat::text::is_printable(c) => out.push(c),
            c if (c as u32) < 0x100 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push_str(&format!("\\U{:08x}", c as u32)),
        }
    }
    out.push(quote);
    out
}

fn str_operand(v: Val) -> PyResult<String> {
    match &v {
        Val::Str(t) => Ok(t.clone()),
        other => Err(PyExc::new("TypeError", format!("can only concatenate str (not \"{}\") to str", val::type_name(other)))),
    }
}

/// `readable(report)`: LEGGIMI.txt, in Earendel's language.
pub fn readable(report: &Val) -> PyResult<String> {
    let mut out = String::from(earendel_i18n::pick("Verifica Earendel \u{2014} profilo ", "Earendel check \u{2014} profile "));
    out.push_str(&str_operand(get_or(report, "profile", s("quick"))?)?);
    out.push('\n');
    out.push_str(&str_operand(item(report, "suite")?)?);
    out.push('\n');
    out.push_str(&format!("{} {}; run: {}\n", earendel_i18n::pick("Stato:", "State:"), py_str(&item(report, "state")?), py_str(&item(report, "run_id")?)));
    let mut lines = Vec::new();
    for r in iterate(&item(report, "cases")?)? {
        lines.push(format!(
            "{}: {} ({}); ms={}",
            py_str(&item(&r, "id")?),
            py_str(&item(&r, "outcome")?),
            py_str(&item(&r, "reason")?),
            py_str(&get(&r, "elapsed_ms")?)
        ));
    }
    out.push_str(&lines.join("\n"));
    out.push_str(earendel_i18n::pick("\n\nTempi osservati (n, mediana, min, max, deviazione campionaria):\n", "\n\nObserved times (n, median, min, max, sample deviation):\n"));
    out.push_str(&val::dumps_indent(&get_or(report, "timing_groups", Val::List(vec![]))?, 2));
    out.push_str("\n\n");
    out.push_str(&LIMITS.join("\n"));
    out.push_str(earendel_i18n::pick("\nNessun invio automatico. Nessun testo di chat o documento nel report.\n", "\nNothing is sent automatically. No chat or document text in the report.\n"));
    Ok(out)
}

/// `prototype_fixture_matches(payload, contract, expected)`: independent semantic oracle for
/// frozen synthetic frontend briefs.
pub fn prototype_fixture_matches(payload: Option<&[u8]>, contract: &serde_json::Value, expected: &Val) -> bool {
    if !earendel_core::frontend_prototype::verify_prototype(payload, contract) || !matches!(expected, Val::Dict(_)) {
        return false;
    }
    let check = || -> PyResult<bool> {
        let text = std::str::from_utf8(payload.unwrap_or(b"")).map_err(|_| PyExc::new("UnicodeDecodeError", ""))?;
        let found = pyre!(r#"<script id="earendel-prototype" type="application/json">(.*?)</script>"#, S)
            .search(text)
            .ok_or_else(|| PyExc::new("AttributeError", "'NoneType' object has no attribute 'group'"))?;
        let data = pyjson::loads_str(found.group(1).unwrap_or("")).map_err(|_| PyExc::new("ValueError", "json"))?;
        let data = item(&data, "spec")?;
        if !eq(&item(&data, "title")?, &item(expected, "title")?) || !eq(&item(&data, "layout")?, &item(expected, "layout")?) {
            return Ok(false);
        }
        let (actual_items, wanted_items) = (item(&data, "items")?, item(expected, "items")?);
        if py_len(&actual_items)? != py_len(&wanted_items)? {
            return Ok(false);
        }
        for (actual, wanted) in iterate(&actual_items)?.iter().zip(iterate(&wanted_items)?.iter()) {
            for (key, value) in items(wanted)? {
                if !eq(&get(actual, &key)?, &value) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    };
    // except (ValueError, TypeError, KeyError, AttributeError, UnicodeError): False
    check().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixtures_and_timing() {
        assert!(matches!(&item(suite(), "budget_seconds").unwrap(), Val::Int(i) if *i == 600.into()));
        assert_eq!(list_of(&item(suite(), "cases").unwrap()).len(), 15);
        assert!(red_png().starts_with(b"\x89PNG"));
        let t = timing(&[]).unwrap();
        assert!(t.get("median_ms").unwrap().is_none());
        assert!(timing(&[int(20)]).unwrap().get("stdev_ms").unwrap().is_none());
        assert_eq!(normalized(" ```json\n{\"a\": 1}\n``` "), "{\"a\": 1}");
        assert_eq!(normalized("PRONTO."), "PRONTO");
    }

    /// final26 live: Fornitori › Arc said «Libera adesso 44,0 GB» (swap 31.8 of 32.8 GB) while
    /// Verifica refused with «memoria insufficiente o pressione di memoria elevata». One criterion
    /// now, the engine's, on the page's number, with its reason in words.
    #[test]
    fn verification_admits_on_the_engines_criterion_and_says_why_not() {
        use earendel_engine::memory::room_for;
        let page = admission_from(&room_for(VERIFICATION_NEED_GB, Some(44.0), None, Some((31.8, 32.8)), None));
        assert!(matches!(item(&page, "allowed").unwrap(), Val::Bool(true)), "the page's 44 GB are enough");
        let low = admission_from(&room_for(VERIFICATION_NEED_GB, Some(1.2), Some(0.8), Some((31.8, 32.8)), None));
        assert!(matches!(item(&low, "allowed").unwrap(), Val::Bool(false)));
        assert_eq!(item(&low, "reason").unwrap().as_str(), Some("libera adesso 1,2 GB, ne servono 2,1"));
        // final27m: Heavy resident, the strict reading 0,0, macOS «65 % free», swap 15.5 of 16.4 GB
        // and steady. Old swap is not a stop; swap growing now is.
        let steady = admission_from(&room_for(VERIFICATION_NEED_GB, Some(0.0), Some(44.6), Some((15.5, 16.4)), None));
        assert!(matches!(item(&steady, "allowed").unwrap(), Val::Bool(true)), "{steady:?}");
        let growing = admission_from(&room_for(VERIFICATION_NEED_GB, Some(0.0), Some(44.6), Some((15.5, 16.4)), Some(1.2)));
        assert!(matches!(item(&growing, "allowed").unwrap(), Val::Bool(false)));
        let blind = admission_from(&room_for(VERIFICATION_NEED_GB, None, None, None, None));
        assert!(matches!(item(&blind, "allowed").unwrap(), Val::Bool(false)), "fail closed");
    }
}
