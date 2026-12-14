//! Port of `scripts/runtime_diagnostics.py`: bounded, local-only runtime evidence. No free-form
//! user/service strings on disk.
//!
//! The native exporter is a separate bundled process, so it works when chat is down.
//! Only this allowlisted event store is exported; legacy/setup logs are never copied.
//!
//! Values are Python values ([`Val`]): events arrive from callers and from `events.jsonl` with
//! ints, floats, NaN and other types, and [`clean`] keeps exactly what Python keeps. The store's
//! clock, its HTTP reads (`sample`) and `ZipFile.writestr` are seams ([`Seams`]).
//!
//! Test isolation (LEARNINGS 2026-10-27): under [`test_isolation`] the store refuses the
//! account's real `~/Library/Application Support/Earendel`, whatever `$HOME` says, before it
//! reads or writes anything ([`refuse_real_support`]).

pub(crate) mod zip;

use crate::language::{tr, trf};
use crate::resident_model::io::{self, HttpRequest, Overrides, PyExc, PyResult, Val};
use earendel_job::developer_jobs::JOB_PHASES;
use serde_json::json;
use std::path::{Path, PathBuf};

pub const AGE: f64 = 24.0 * 3600.0;
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_LINE: usize = 4096;

pub const CHAT_MODELS: [&str; 3] = crate::chat_context::CHAT_MODELS;

const EVENTS: &[&str] = &[
    "request", "phase", "first_content", "tool", "artifact", "forward", "terminal", "duplicate", "stop", "sample", "runtime", "error",
    "step", "route",
];

/// `ENUMS[key]`; `model` is `set(CHAT_MODELS) | {'other', 'unknown'}`.
fn enum_values(key: &str) -> Option<&'static [&'static str]> {
    Some(match key {
        "event" => EVENTS,
        "phase" => &["forwarding", "waiting", "thinking", "tool", "calculation", "streaming", "response"],
        "job_phase" => JOB_PHASES,
        "operation" => &["chat", "calculation", "tool", "developer", "extraction", "writing", "reasoning", "analysis", "file", "unknown"],
        "outcome" => &["succeeded", "failed", "cancelled", "timed_out", "partial", "unobservable", "replayed"],
        "tool" => &["write_file", "see_image", "project_runner", "rea_static", "other"],
        "tool_outcome" => &["started", "completed", "failed", "verified", "unobservable"],
        "error" => &["io", "timeout", "upstream", "invalid_request", "verification", "internal"],
        "model" => &["qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding", "other", "unknown"],
        "runtime" => &["python"],
        "skill_id" => &["document.text.export", "frontend.prototype.create", "developer.project", "rea.static.feature"],
        "skill_version" => &["1.0.0"],
        "route" => &["develop", "file", "chat", "command"],
        "route_source" => &["model", "rule", "unavailable", "project", "project_unavailable", "clarification", "cloud", "keyword"],
        "keyword_route" => &["develop", "file", "chat"],
        "file_reason" => &[
            "write_refused",
            "no_receipt", "skill_mismatch", "wrong_suffix", "metadata_unavailable", "metadata_mismatch", "content_mismatch", "not_a_pdf",
            "more_than_one",
        ],
        "skill_reason" => &[
            "input_invalid", "prerequisite_unavailable", "permission_denied", "input_mismatch", "missing_artifact", "storage_failed",
            "invalid_design", "verification_failed", "publication_failed", "interrupted",
        ],
        _ => return None,
    })
}

const BOOLS: &[&str] = &["service_available", "model_downloaded", "model_resident", "response_verified", "stop_acknowledged"];
const NUMBERS: &[&str] = &[
    "timestamp", "elapsed_ms", "http_status", "step", "context_tokens", "rss_peak_bytes", "process_cpu_seconds", "disk_free_bytes",
    "model_memory_bytes", "model_context_tokens", "round", "round_limit", "output_bytes", "thinking_bytes", "checks_started",
    "checks_completed", "checks_passed", "checks_failed", "phase_elapsed_ms", "last_event_age_ms", "last_fragment_age_ms",
];
const IDS: &[&str] = &["request_id", "session_id", "validation_run_id"];
const VERSIONS: &[&str] = &["app_version", "python_version", "os_version"];

const JOB_COUNTS: &[(&str, i128)] = &[
    // The tool loop allows 80 turns (MAX_TURNS); 12 hid "di 80" and the counter after round 12.
    ("round", 1000),
    ("round_limit", 1000),
    ("output_bytes", 64 * 1024 * 1024),
    ("thinking_bytes", 64 * 1024 * 1024),
    ("checks_started", 1000000),
    ("checks_completed", 1000000),
    ("checks_passed", 1000000),
    ("checks_failed", 1000000),
];
/// `JOB_AGES` is a set in Python: the order of these keys in `clean_job_progress`'s result
/// follows string hashing there (random per process); here it is fixed.
const JOB_AGES: &[&str] = &["phase_elapsed_ms", "last_event_age_ms", "last_fragment_age_ms"];

fn job_limit(key: &str) -> Option<i128> {
    JOB_COUNTS.iter().find(|(k, _)| *k == key).map(|(_, l)| *l).or_else(|| JOB_AGES.contains(&key).then_some(3600000))
}

/// `type(v) is int` (bool excluded) as an i128 (huge ints saturate: they fail every bound).
fn exact_int(v: &Val) -> Option<i128> {
    match v {
        Val::Int(i) => Some(i128::try_from(i).unwrap_or(if i.to_string().starts_with('-') { i128::MIN } else { i128::MAX })),
        _ => None,
    }
}

fn dict_get<'a>(pairs: &'a [(String, Val)], key: &str) -> Option<&'a Val> {
    pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn set(pairs: &mut Vec<(String, Val)>, key: &str, value: Val) {
    match pairs.iter_mut().find(|(k, _)| k == key) {
        Some(slot) => slot.1 = value,
        None => pairs.push((key.to_string(), value)),
    }
}

/// A separate bounded metadata schema, never model text, paths or identifiers.
pub fn clean_job_progress(value: &Val) -> Val {
    let Val::Dict(pairs) = value else { return Val::Dict(vec![]) };
    let phase = match dict_get(pairs, "phase") {
        Some(Val::Str(p)) if JOB_PHASES.contains(&p.as_str()) => p.clone(),
        _ => return Val::Dict(vec![]),
    };
    let mut result = vec![("phase".to_string(), Val::Str(phase))];
    let keys = JOB_COUNTS.iter().map(|(k, _)| *k).chain(JOB_AGES.iter().copied());
    for key in keys {
        let limit = job_limit(key).unwrap_or(0);
        let number = dict_get(pairs, key);
        match number.and_then(exact_int) {
            Some(n) if (0..=limit).contains(&n) => result.push((key.to_string(), number.cloned().unwrap_or(Val::Null))),
            _ if key == "last_fragment_age_ms" && number.is_none_or(Val::is_none) => result.push((key.to_string(), Val::Null)),
            _ => {}
        }
    }
    Val::Dict(result)
}

fn hex_id(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `0 <= value <= 1e18 and math.isfinite(value)` for an int or float.
fn bounded_number(v: &Val) -> bool {
    match v {
        Val::Int(_) => exact_int(v).is_some_and(|n| (0..=1_000_000_000_000_000_000).contains(&n)),
        Val::Float(f) => *f >= 0.0 && *f <= 1e18 && f.is_finite(),
        _ => false,
    }
}

/// Reject unknown keys AND values, at ingestion and export. No regex redaction of prose.
pub fn clean(event: &[(String, Val)]) -> Vec<(String, Val)> {
    let mut result = Vec::new();
    for (key, value) in event {
        let k = key.as_str();
        let keep = if let Some(values) = enum_values(k).filter(|_| matches!(value, Val::Str(_))) {
            matches!(value, Val::Str(s) if values.contains(&s.as_str()))
        } else if BOOLS.contains(&k) && matches!(value, Val::Bool(_) | Val::Null) {
            true
        } else if let Some(limit) = job_limit(k) {
            exact_int(value).is_some_and(|n| (0..=limit).contains(&n))
        } else if NUMBERS.contains(&k) && matches!(value, Val::Int(_) | Val::Float(_)) {
            bounded_number(value)
        } else if IDS.contains(&k) && matches!(value, Val::Str(_)) {
            matches!(value, Val::Str(s) if hex_id(s, 32))
        } else if VERSIONS.contains(&k) && matches!(value, Val::Str(_)) {
            matches!(value, Val::Str(s) if pycompat::pyre!(r"\d{1,4}(?:\.\d{1,4}){1,3}").is_fullmatch(s))
        } else if k == "build" {
            matches!(value, Val::Str(s) if hex_id(s, 64))
        } else {
            false
        };
        if keep {
            set(&mut result, k, value.clone());
        }
    }
    result
}

// The branch order above follows Python's `if/elif` chain: an ENUMS key whose value is not a
// str falls through to the later branches (none of which name an ENUMS key), as in Python.

// ----------------------------------------------------------------------------- JSON text

/// `json.dumps(value, …)` for Python values: separators, indent, ensure_ascii; NaN as `NaN`.
fn dumps(v: &Val, ascii: bool, indent: Option<usize>, item: &str, key: &str) -> String {
    let mut out = String::new();
    write_val(&mut out, v, ascii, indent, item, key, 0);
    out
}

fn newline(out: &mut String, indent: Option<usize>, level: usize) {
    if let Some(n) = indent {
        out.push('\n');
        out.push_str(&" ".repeat(n * level));
    }
}

fn write_val(out: &mut String, v: &Val, ascii: bool, indent: Option<usize>, item: &str, key: &str, level: usize) {
    match v {
        Val::Null => out.push_str("null"),
        Val::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Val::Int(i) => out.push_str(&i.to_string()),
        Val::Float(f) => out.push_str(&pycompat::json::float_repr(*f, true)),
        Val::Str(s) => pycompat::json::write_str(out, s, ascii),
        Val::List(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            newline(out, indent, level + 1);
            for (i, x) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(item);
                    newline(out, indent, level + 1);
                }
                write_val(out, x, ascii, indent, item, key, level + 1);
            }
            newline(out, indent, level);
            out.push(']');
        }
        Val::Dict(pairs) => {
            if pairs.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            newline(out, indent, level + 1);
            for (i, (k, x)) in pairs.iter().enumerate() {
                if i > 0 {
                    out.push_str(item);
                    newline(out, indent, level + 1);
                }
                pycompat::json::write_str(out, k, ascii);
                out.push_str(key);
                write_val(out, x, ascii, indent, item, key, level + 1);
            }
            newline(out, indent, level);
            out.push('}');
        }
    }
}

/// `json.dumps(e, separators=(',', ':'))` (ASCII).
fn compact(v: &Val) -> String {
    dumps(v, true, None, ",", ":")
}

/// `json.dumps(v, ensure_ascii=False, indent=2)`.
fn pretty(v: &Val) -> String {
    dumps(v, false, Some(2), ",", ": ")
}

fn num_f64(v: &Val) -> Option<f64> {
    match v {
        Val::Int(i) => i.to_string().parse::<f64>().ok(),
        Val::Float(f) => Some(*f),
        Val::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

// ----------------------------------------------------------------------------- seams

/// The I/O around the store: its clock, `urlopen` for `sample`, `ZipFile.writestr`.
pub trait Seams {
    /// `self.clock()`.
    fn clock(&self) -> PyResult<Val> {
        Ok(Val::Float(io::now()))
    }
    fn urlopen(&self, request: &HttpRequest) -> PyResult<Vec<u8>> {
        io::native_urlopen(request)
    }
    /// `Some(result)` when `ZipFile.writestr` is replaced: the replacement receives the entry
    /// instead of the archive.
    fn writestr(&self, name: &str, data: &str) -> Option<PyResult<()>> {
        let _ = (name, data);
        None
    }
    /// `time.time()` for the archive's entry times.
    fn zip_time(&self) -> f64 {
        io::now()
    }
    /// `identifiers()`.
    fn identifiers(&self, build: &Build) -> PyResult<Vec<(String, Val)>> {
        Ok(identifiers(build))
    }
    /// `account_home()` (tests answer with a stand-in).
    fn account_home(&self) -> PyResult<Option<PathBuf>> {
        Ok(account_home())
    }
}

pub struct NativeSeams;
impl Seams for NativeSeams {}

/// The test bridge: `_clock` (unless the store's clock is `time.time`), patched `urlopen`,
/// patched `ZipFile.writestr`, and `_zip_time` (differential runs pin the entry times).
pub struct BridgeSeams<'a> {
    pub over: &'a Overrides,
    pub zip_time: Option<f64>,
}

impl Seams for BridgeSeams<'_> {
    fn clock(&self) -> PyResult<Val> {
        match self.over.call("clock", vec![]) {
            Some(r) => Ok(io::value_to_val(&r?)),
            None => Ok(Val::Float(io::now())),
        }
    }
    fn urlopen(&self, request: &HttpRequest) -> PyResult<Vec<u8>> {
        io::urlopen(self.over, request)
    }
    fn writestr(&self, name: &str, data: &str) -> Option<PyResult<()>> {
        self.over.call("writestr", vec![json!(name), json!(data)]).map(|r| r.map(|_| ()))
    }
    fn zip_time(&self) -> f64 {
        self.zip_time.unwrap_or_else(io::now)
    }
    fn identifiers(&self, build: &Build) -> PyResult<Vec<(String, Val)>> {
        match self.over.call("identifiers", vec![]) {
            Some(r) => Ok(pairs(&io::value_to_val(&r?))),
            None => Ok(identifiers(build)),
        }
    }
    fn account_home(&self) -> PyResult<Option<PathBuf>> {
        match self.over.call("account_home", vec![]) {
            Some(r) => Ok(r?.as_str().map(PathBuf::from)),
            None => Ok(account_home()),
        }
    }
}

// ----------------------------------------------------------------------------- identifiers, sample

/// What `identifiers()` reads: the folder holding the host sources (`Path(__file__).parent`),
/// the interpreter version it reports and `CHAT_NUM_CTX`.
#[derive(Debug, Clone)]
pub struct Build {
    pub here: PathBuf,
    pub python_version: String,
    pub context_tokens: Val,
}

const SOURCES: &[&str] = &crate::task_loop::REVISION_SOURCES;

/// The `<string>` after `<key>{key}</key>` in an XML property list, entities decoded.
fn plist_string(xml: &str, key: &str) -> Option<String> {
    let marker = format!("<key>{key}</key>");
    let rest = &xml[xml.find(&marker)? + marker.len()..];
    let rest = rest.trim_start();
    let body = rest.strip_prefix("<string>")?;
    let text = &body[..body.find("</string>")?];
    Some(text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"))
}

/// `platform.mac_ver()[0]`.
pub fn mac_ver() -> String {
    std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist")
        .ok()
        .and_then(|xml| plist_string(&xml, "ProductVersion"))
        .unwrap_or_default()
}

fn str_val(s: &str) -> Val {
    Val::Str(s.to_string())
}

pub fn identifiers(build: &Build) -> Vec<(String, Val)> {
    let here = &build.here;
    let plist = here.parent().unwrap_or(here).join("Info.plist");
    let version = (|| -> Option<String> {
        if plist.exists() {
            plist_string(&std::fs::read_to_string(&plist).ok()?, "CFBundleShortVersionString")
        } else {
            let text = io::read_text(&here.parent().unwrap_or(here).join("VERSION")).ok()?;
            Some(pycompat::text::strip(&text).to_string())
        }
    })()
    .unwrap_or_else(|| "0.0".into());
    let mut digest = Vec::new();
    for name in SOURCES {
        if let Ok(bytes) = std::fs::read(here.join(name)) {
            digest.extend_from_slice(&bytes);
        }
    }
    clean(&[
        ("app_version".into(), Val::Str(version)),
        ("build".into(), Val::Str(pycompat::text::sha256_hex(&digest))),
        ("runtime".into(), str_val("python")),
        ("python_version".into(), Val::Str(build.python_version.clone())),
        ("os_version".into(), Val::Str(mac_ver())),
        ("context_tokens".into(), build.context_tokens.clone()),
    ])
}

/// `round(x, 6)`.
fn round_to(x: f64, digits: usize) -> f64 {
    format!("{x:.digits$}").parse().unwrap_or(x)
}

/// Only loopback reads; downloaded/resident/available are independent observations.
pub fn sample(model: &Val, seams: &dyn Seams) -> PyResult<Vec<(String, Val)>> {
    let mut data: Vec<(String, Val)> = vec![
        ("event".into(), str_val("sample")),
        ("model".into(), model.clone()),
        ("service_available".into(), Val::Bool(false)),
        ("model_downloaded".into(), Val::Null),
        ("model_resident".into(), Val::Null),
    ];
    let chat_model = matches!(model, Val::Str(m) if CHAT_MODELS.contains(&m.as_str()));
    for (endpoint, field) in [("version", "service_available"), ("tags", "model_downloaded"), ("ps", "model_resident")] {
        let mut request = HttpRequest::get(format!("{}/api/{endpoint}", earendel_address::url()), 0.7);
        request.read_limit = Some(1024 * 1024);
        let outcome = (|| -> PyResult<()> {
            let payload = io::loads_bytes(&seams.urlopen(&request)?)?;
            if endpoint == "version" {
                let ok = matches!(&payload, Val::Dict(p) if matches!(dict_get(p, "version"), Some(Val::Str(_))));
                set(&mut data, field, Val::Bool(ok));
            } else if chat_model {
                let models = match &payload {
                    Val::Dict(p) => dict_get(p, "models").ok_or_else(|| PyExc::new("KeyError", "'models'"))?,
                    _ => return Err(PyExc::new("TypeError", "not subscriptable")),
                };
                let Val::List(models) = models else { return Ok(()) };
                let matches: Vec<&Vec<(String, Val)>> = models
                    .iter()
                    .filter_map(|m| match m {
                        Val::Dict(p) if matches!(dict_get(p, "name"), Some(n) if earendel_data::pyjson::py_eq(n, model)) => Some(p),
                        _ => None,
                    })
                    .collect();
                // The engine lists a catalog model whose file is not on the Mac at size 0 (rc.12: Inkling 2 Mini).
                let present = |p: &&Vec<(String, Val)>| endpoint != "tags" || !matches!(dict_get(p, "size"), Some(Val::Int(n)) if *n == 0.into());
                set(&mut data, field, Val::Bool(matches.iter().any(present)));
                if endpoint == "ps" && !matches.is_empty() {
                    set(&mut data, "model_memory_bytes", dict_get(matches[0], "size_vram").cloned().unwrap_or(Val::Null));
                    set(&mut data, "model_context_tokens", dict_get(matches[0], "context_length").cloned().unwrap_or(Val::Null));
                }
            }
            Ok(())
        })();
        match outcome {
            Ok(()) => {}
            Err(e) if e.is("OSError") || e.is("ValueError") || e.is("KeyError") || e.is("TypeError") => {}
            Err(e) => return Err(e),
        }
    }
    // SAFETY: getrusage fills the zeroed struct.
    let usage = unsafe {
        let mut u: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut u);
        u
    };
    let seconds = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
    set(&mut data, "rss_peak_bytes", Val::Int((usage.ru_maxrss as i64).into()));
    set(&mut data, "process_cpu_seconds", Val::Float(round_to(seconds(usage.ru_utime) + seconds(usage.ru_stime), 6)));
    if let Ok(free) = io::disk_free(&io::home()) {
        set(&mut data, "disk_free_bytes", Val::Int(free.into()));
    }
    Ok(clean(&data))
}

// ----------------------------------------------------------------------------- test isolation

/// `account_home()`: the account's real home from the password database, whatever `$HOME` says.
pub fn account_home() -> Option<PathBuf> {
    pycompat::isolation::account_home()
}

/// `test_isolation()`: this process is test tooling, so the store refuses the real support folder.
///
/// Python also counts any process that imported unittest or pytest. Rust cannot see a test
/// runner: in the shipped host `EARENDEL_TEST_ISOLATION=1` is the only trigger. scripts/check.sh
/// sets it (the Python harnesses that once drove this code, removed on 2026-11-29, did too; the
/// bridge inherits it). Test tooling has two more triggers the app never has: a
/// bridge entry point ran (bridge mode), or this crate's own `cargo test` (`cfg!(test)`).
/// `EARENDEL_BRIDGE_ALLOW_HOME=1` lifts all of them.
pub fn test_isolation() -> bool {
    io::test_isolation()
}

/// `in_real_support(path)`: `path` is the account's real Earendel support folder or inside it,
/// in any spelling (upper case on the case-insensitive volume, `..`, a link into it).
pub fn in_real_support(path: &Path, seams: &dyn Seams) -> PyResult<bool> {
    Ok(seams.account_home()?.is_some_and(|home| pycompat::isolation::in_support_of(&home, path)))
}

/// `refuse_real_support(path)`: under test isolation, never read or write the founder's data.
pub fn refuse_real_support(path: &Path, seams: &dyn Seams) -> PyResult<()> {
    if test_isolation() && in_real_support(path, seams)? {
        return Err(PyExc::new("PermissionError", format!("Test isolation: refusing the real Earendel support folder ({})", path.display())));
    }
    Ok(())
}

// ----------------------------------------------------------------------------- the store

/// `Store`: the directory, bounds and the two counters Python keeps on the instance.
#[derive(Debug, Clone)]
pub struct Store {
    pub directory: PathBuf,
    pub max_bytes: u64,
    /// Python's value (an int or a float), kept for `retention_bytes`.
    pub max_bytes_value: Val,
    pub age: f64,
    pub errors: i64,
    pub last_prune: f64,
}

/// `RuntimeDiagnostics` in Earendel's support folder ([`io::support_dir`]).
pub fn default_directory() -> PathBuf {
    io::support_dir().join("RuntimeDiagnostics")
}

/// The default directory under `home` (the bridge passes the caller's `Path.home()`).
pub fn default_directory_in(home: &Path) -> PathBuf {
    home.join("Library/Application Support/Earendel/RuntimeDiagnostics")
}

/// The open `store.lock`; the flock goes with the descriptor.
pub struct Locked {
    _file: std::fs::File,
}

fn cpath(path: &Path) -> PyResult<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| PyExc::new("ValueError", "embedded null byte"))
}

/// `os.open(path, flags, mode)` (CPython adds O_CLOEXEC).
fn os_open(path: &Path, flags: i32, mode: u32) -> PyResult<std::fs::File> {
    use std::os::fd::FromRawFd;
    let c = cpath(path)?;
    // SAFETY: open with a NUL-terminated path; the descriptor is owned by the File.
    let fd = unsafe { libc::open(c.as_ptr(), flags | libc::O_CLOEXEC, mode as libc::c_uint) };
    if fd < 0 {
        return Err(PyExc::last_os(Some(path)));
    }
    Ok(unsafe { std::fs::File::from_raw_fd(fd) })
}

/// `tempfile.mkstemp(dir=directory, prefix=prefix)`: the open file and its path.
fn mkstemp(directory: &Path, prefix: &str) -> PyResult<(std::fs::File, PathBuf)> {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
    for _ in 0..10000 {
        let random = io::uuid4_hex();
        let name: String = random.as_bytes().chunks(2).take(8).map(|pair| CHARS[usize::from(pair[0] ^ pair[1]) % CHARS.len()] as char).collect();
        let path = directory.join(format!("{prefix}{name}"));
        match os_open(&path, libc::O_RDWR | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW, 0o600) {
            Ok(f) => return Ok((f, path)),
            Err(e) if e.is("FileExistsError") => continue,
            Err(e) => return Err(e),
        }
    }
    Err(PyExc::os(libc::EEXIST as i64, Some(directory)))
}

fn lstat_size(path: &Path) -> PyResult<u64> {
    std::fs::symlink_metadata(path).map(|m| m.len()).map_err(|e| PyExc::from_io(&e, Some(path)))
}

/// `readline(limit)` over a buffer: up to `limit` bytes, through the first newline.
fn readline<'a>(data: &'a [u8], pos: &mut usize, limit: usize) -> &'a [u8] {
    let rest = &data[*pos..];
    let window = &rest[..rest.len().min(limit)];
    let end = window.iter().position(|&b| b == b'\n').map(|i| i + 1).unwrap_or(window.len());
    *pos += end;
    &rest[..end]
}

/// Events in store order, each a dict in insertion order.
type Events = Vec<Vec<(String, Val)>>;

/// `request_id` → its correlated row (insertion order kept).
type Rows = Vec<(String, Vec<(String, Val)>)>;

impl Store {
    pub fn new(directory: Option<PathBuf>, max_bytes: Val, age: f64) -> Store {
        Store {
            directory: directory.unwrap_or_else(default_directory),
            max_bytes: num_f64(&max_bytes).map(|n| n.max(0.0) as u64).unwrap_or(MAX_BYTES),
            max_bytes_value: max_bytes,
            age,
            errors: 0,
            last_prune: 0.0,
        }
    }

    pub fn locked(&self) -> PyResult<Locked> {
        self.locked_with(&NativeSeams)
    }

    pub fn locked_with(&self, seams: &dyn Seams) -> PyResult<Locked> {
        refuse_real_support(&self.directory, seams)?;
        io::mkdir_parents(&self.directory, 0o700)?;
        if std::fs::symlink_metadata(&self.directory).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
            return Err(PyExc::new("OSError", "Unsafe diagnostics directory"));
        }
        io::chmod(&self.directory, 0o700)?;
        let file = os_open(&self.directory.join("store.lock"), libc::O_CREAT | libc::O_RDWR | libc::O_NOFOLLOW, 0o600)?;
        use std::os::fd::AsRawFd;
        io::flock_wait(file.as_raw_fd())?;
        Ok(Locked { _file: file })
    }

    pub fn read(&self, seams: &dyn Seams) -> PyResult<(Events, i64)> {
        refuse_real_support(&self.directory, seams)?;
        let path = self.directory.join("events.jsonl");
        if !path.exists() {
            return Ok((vec![], 0));
        }
        let source = os_open(&path, libc::O_RDONLY | libc::O_NOFOLLOW, 0)?;
        let mut events = Vec::new();
        let mut invalid = 0;
        // Bound reads even if another program corrupts/enlarges the file.
        let size = source.metadata().map_err(|e| PyExc::from_io(&e, Some(&path)))?.len();
        let mut data = Vec::new();
        {
            use std::io::{Read, Seek, SeekFrom};
            let mut source = source;
            if size > self.max_bytes {
                source.seek(SeekFrom::Start(size - self.max_bytes)).map_err(|e| PyExc::from_io(&e, Some(&path)))?;
            }
            source.read_to_end(&mut data).map_err(|e| PyExc::from_io(&e, Some(&path)))?;
        }
        let mut pos = 0;
        if size > self.max_bytes {
            readline(&data, &mut pos, MAX_LINE);
            invalid += 1;
        }
        loop {
            let line = readline(&data, &mut pos, MAX_LINE + 1);
            if line.is_empty() {
                break;
            }
            let outcome = (|| -> PyResult<Option<Vec<(String, Val)>>> {
                if line.len() > MAX_LINE {
                    return Err(PyExc::new("ValueError", ""));
                }
                let raw = io::loads_bytes(line)?;
                let Val::Dict(raw) = &raw else {
                    return Err(PyExc::new("AttributeError", "'list' object has no attribute 'items'"));
                };
                let event = clean(raw);
                let named = dict_get(&event, "event").is_some_and(Val::truthy);
                let Some(timestamp) = dict_get(&event, "timestamp").and_then(num_f64).filter(|_| named) else {
                    return Err(PyExc::new("ValueError", ""));
                };
                if event.len() != raw.len() {
                    invalid += 1;
                }
                let now = seams.clock().map(|c| num_f64(&c).unwrap_or(f64::NAN))?;
                if now - self.age <= timestamp {
                    let now = seams.clock().map(|c| num_f64(&c).unwrap_or(f64::NAN))?;
                    if timestamp <= now {
                        return Ok(Some(event));
                    }
                }
                Ok(None)
            })();
            match outcome {
                Ok(Some(event)) => events.push(event),
                Ok(None) => {}
                Err(e) if e.is("ValueError") || e.is("TypeError") || e.is("AttributeError") => invalid += 1,
                Err(e) => return Err(e),
            }
        }
        Ok((events, invalid))
    }

    pub fn rewrite(&self, events: &[Vec<(String, Val)>]) -> PyResult<()> {
        let lines: Vec<String> = events.iter().map(|e| format!("{}\n", compact(&Val::Dict(e.clone())))).collect();
        let mut total = 0u64;
        let mut kept = Vec::new();
        for line in lines.iter().rev() {
            if total + line.len() as u64 > self.max_bytes {
                break;
            }
            kept.push(line);
            total += line.len() as u64;
        }
        let (mut out, temporary) = mkstemp(&self.directory, ".rotate-")?;
        let result = (|| -> PyResult<()> {
            use std::io::Write;
            for line in kept.iter().rev() {
                out.write_all(line.as_bytes()).map_err(|e| PyExc::from_io(&e, Some(&temporary)))?;
            }
            drop(out);
            std::fs::rename(&temporary, self.directory.join("events.jsonl")).map_err(|e| PyExc::from_io(&e, Some(&temporary)))
        })();
        if temporary.exists() {
            let _ = std::fs::remove_file(&temporary);
        }
        result
    }

    fn emit_inner(&mut self, event: &[(String, Val)], seams: &dyn Seams) -> PyResult<bool> {
        let mut merged = event.to_vec();
        set(&mut merged, "timestamp", seams.clock()?);
        let event = clean(&merged);
        if !dict_get(&event, "event").is_some_and(Val::truthy) {
            return Ok(false);
        }
        let line = format!("{}\n", compact(&Val::Dict(event.clone())));
        let _lock = self.locked_with(seams)?;
        let path = self.directory.join("events.jsonl");
        let size = if path.exists() { lstat_size(&path)? } else { 0 };
        let now = num_f64(&seams.clock()?).unwrap_or(f64::NAN);
        if now - self.last_prune >= 60.0 || size + line.len() as u64 > self.max_bytes {
            let (mut events, _) = self.read(seams)?;
            events.push(event);
            self.rewrite(&events)?;
            self.last_prune = num_f64(&seams.clock()?).unwrap_or(f64::NAN);
        } else {
            use std::io::Write;
            let mut out = os_open(&path, libc::O_WRONLY | libc::O_APPEND | libc::O_CREAT | libc::O_NOFOLLOW, 0o600)?;
            out.write_all(line.as_bytes()).map_err(|e| PyExc::from_io(&e, Some(&path)))?;
        }
        Ok(true)
    }

    pub fn emit(&mut self, event: &[(String, Val)], seams: &dyn Seams) -> PyResult<bool> {
        match self.emit_inner(event, seams) {
            Ok(done) => Ok(done),
            Err(e) if e.is("OSError") || e.is("ValueError") => {
                self.errors += 1;
                Ok(false) // Diagnostics failures must never fail chat.
            }
            Err(e) => Err(e),
        }
    }

    pub fn prune(&mut self, seams: &dyn Seams) -> PyResult<bool> {
        let outcome = (|| {
            let _lock = self.locked_with(seams)?;
            let (events, _) = self.read(seams)?;
            self.rewrite(&events)
        })();
        match outcome {
            Ok(()) => Ok(true),
            Err(e) if e.is("OSError") => {
                self.errors += 1;
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    /// Read errors are explicit; do not manufacture an empty successful report.
    pub fn export(&mut self, destination: &Path, validation_run_id: &Val, build: &Build, seams: &dyn Seams) -> PyResult<PathBuf> {
        let (mut events, invalid) = {
            let _lock = self.locked_with(seams)?;
            let (events, invalid) = self.read(seams)?;
            self.rewrite(&events)?;
            (events, invalid)
        };
        if validation_run_id.truthy() {
            let Val::Str(id) = validation_run_id else {
                return Err(PyExc::new("TypeError", "expected string or bytes-like object"));
            };
            if !hex_id(id, 32) {
                return Err(PyExc::new("ValueError", "Invalid validation ID"));
            }
            events.retain(|e| matches!(dict_get(e, "validation_run_id"), Some(Val::Str(v)) if v == id));
        }
        let mut requests: Rows = Vec::new();
        for e in &events {
            let Some(id) = dict_get(e, "request_id").filter(|v| v.truthy()) else { continue };
            let Val::Str(id) = id else { continue };
            let index = match requests.iter().position(|(k, _)| k == id) {
                Some(i) => i,
                None => {
                    requests.push((
                        id.clone(),
                        vec![
                            ("request_id".into(), Val::Str(id.clone())),
                            ("outcome".into(), str_val("partial")),
                            ("response_verified".into(), Val::Bool(false)),
                            ("start_observed".into(), Val::Bool(false)),
                        ],
                    ));
                    requests.len() - 1
                }
            };
            let row = &mut requests[index].1;
            let kind = dict_get(e, "event");
            if matches!(kind, Some(Val::Str(k)) if k == "request") {
                set(row, "start_observed", Val::Bool(true));
            }
            if matches!(kind, Some(Val::Str(k)) if k == "terminal") {
                let outcome = dict_get(e, "outcome").cloned().ok_or_else(|| PyExc::new("KeyError", "'outcome'"))?;
                set(row, "outcome", outcome);
                set(row, "response_verified", dict_get(e, "response_verified").cloned().unwrap_or(Val::Bool(false)));
                set(row, "elapsed_ms", dict_get(e, "elapsed_ms").cloned().unwrap_or(Val::Null));
            }
        }
        let mut counts: Vec<(String, i64)> = Vec::new();
        for (_, row) in &requests {
            let outcome = match dict_get(row, "outcome") {
                Some(Val::Str(s)) => s.clone(),
                _ => continue,
            };
            match counts.iter_mut().find(|(k, _)| *k == outcome) {
                Some(slot) => slot.1 += 1,
                None => counts.push((outcome, 1)),
            }
        }
        let counts_val = Val::Dict(counts.iter().map(|(k, n)| (k.clone(), Val::Int((*n).into()))).collect());
        let mut sorted_counts = counts.clone();
        sorted_counts.sort();
        let sorted_counts = Val::Dict(sorted_counts.iter().map(|(k, n)| (k.clone(), Val::Int((*n).into()))).collect());
        let sample_count = events.iter().filter(|e| matches!(dict_get(e, "event"), Some(Val::Str(k)) if k == "sample")).count();
        let summary = Val::Dict(vec![
            ("schema".into(), Val::Int(1.into())),
            ("exported_at".into(), seams.clock()?),
            ("window_hours".into(), Val::Int(24.into())),
            ("retention_bytes".into(), self.max_bytes_value.clone()),
            ("configuration".into(), Val::Dict(seams.identifiers(build)?)),
            ("event_count".into(), Val::Int((events.len() as i64).into())),
            ("request_count".into(), Val::Int((requests.len() as i64).into())),
            ("sample_count".into(), Val::Int((sample_count as i64).into())),
            ("outcomes".into(), counts_val),
            ("invalid_records".into(), Val::Int(invalid.into())),
            ("exporter_storage_errors".into(), Val::Int(self.errors.into())),
            ("validation_run_id".into(), validation_run_id.clone()),
            ("coverage".into(), str_val("Observed runtime events only; no automated validation suite was executed by export.")),
            (
                "unobservable".into(),
                Val::List(
                    ["native_rendered_content_ms", "token_count", "reasoning_tokens", "tokens_per_second", "semantic_answer_correctness"]
                        .iter()
                        .map(|s| str_val(s))
                        .collect(),
                ),
            ),
            (
                "limits".into(),
                str_val("Size/age rotation or interrupted sessions can omit starts/ends. Partial is not success. Empty is not a passed test. Legacy/setup logs excluded."),
            ),
        ]);
        let readable = trf!(
            "Earendel — diagnostica runtime locale, ultime 24 ore\n\n\
             Eventi: {}; richieste: {}; campioni: {}\n\
             Esiti osservati: {}\n\
             Record invalidi/scartati: {}\n\n\
             events.json e events.csv: campi ammessi, senza conversazioni, documenti, percorsi, account o credenziali.\n\
             requests.json: richieste correlate, incluse parziali e annullate.\n\
             summary.json: configurazione, conteggi e limiti. Nessun invio automatico.\n\
             Tempi: millisecondi monotoni dalla ricezione nel modulo. first_content = prima osservazione nel polling backend, non rendering nativo.\n\
             service_available = endpoint versione Ollama raggiunto; downloaded = elenco modelli; resident = api/ps.\n\
             response_verified = risposta conclusa con un risultato controllato (artifact verified: file, comando o progetto); una risposta solo testo non lo è mai.\n\
             Strumenti: completed/failed sono stati strutturati; artifact verified richiede metadati e byte verificati.\n\
             Risorse: RSS di picco e CPU cumulativa del processo campionante; non RAM/CPU totali del Mac.\n\
             Non osservabili: rendering nativo, conteggi token/ragionamento, token/s, correttezza semantica.\n\
             Non è una suite di test: nessun caso è implicitamente passed o skipped. Run non eseguiti sono non osservati.\n\
             La rotazione (24 ore, massimo 4 MiB) può troncare una richiesta; partial non significa riuscita.\n",
            events.len(),
            requests.len(),
            sample_count,
            dumps(&sorted_counts, true, None, ", ", ": "),
            invalid,
        );
        let mut columns: Vec<String> = if events.is_empty() {
            vec!["event".into(), "timestamp".into()]
        } else {
            let mut keys: Vec<String> = events.iter().flat_map(|e| e.iter().map(|(k, _)| k.clone())).collect();
            keys.sort();
            keys.dedup();
            keys
        };
        columns.dedup();
        let mut csv_out = String::new();
        let dialect = pycompat::csv::Dialect::default();
        pycompat::csv::write_row(&mut csv_out, &columns, &dialect).map_err(|e| PyExc::new("Error", e.to_string()))?;
        for e in &events {
            let row: Vec<String> = columns.iter().map(|c| csv_field(dict_get(e, c))).collect();
            pycompat::csv::write_row(&mut csv_out, &row, &dialect).map_err(|e| PyExc::new("Error", e.to_string()))?;
        }
        // The native save panel chooses the exact target. Atomic replacement preserves
        // an existing file on failure and never follows a destination symlink.
        if std::fs::symlink_metadata(destination).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
            return Err(PyExc::new("OSError", "Unsafe export destination"));
        }
        let parent = match destination.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let (file, temporary) = mkstemp(&parent, ".earendel-diagnostics-")?;
        drop(file);
        let outcome = (|| -> PyResult<()> {
            let mut bundle = zip::ZipWriter::default();
            let request_rows = Val::List(requests.iter().map(|(_, row)| Val::Dict(row.clone())).collect());
            let event_rows = Val::List(events.iter().map(|e| Val::Dict(e.clone())).collect());
            let entries: [(&str, String); 5] = [
                ("events.json", pretty(&event_rows)),
                ("requests.json", pretty(&request_rows)),
                ("summary.json", pretty(&summary)),
                ("events.csv", csv_out.clone()),
                ("LEGGIMI.txt", readable.clone()),
            ];
            for (name, text) in entries.iter() {
                match seams.writestr(name, text) {
                    Some(r) => r?,
                    None => bundle.writestr(name, text.as_bytes(), io::local_time(seams.zip_time())),
                }
            }
            std::fs::write(&temporary, bundle.finish()).map_err(|e| PyExc::from_io(&e, Some(&temporary)))?;
            std::fs::rename(&temporary, destination).map_err(|e| PyExc::from_io(&e, Some(&temporary)))
        })();
        if temporary.exists() {
            let _ = std::fs::remove_file(&temporary);
        }
        outcome?;
        Ok(destination.to_path_buf())
    }
}

/// `csv` writes `str(value)`; a missing key or None is `''`.
fn csv_field(v: Option<&Val>) -> String {
    match v {
        None | Some(Val::Null) => String::new(),
        Some(Val::Bool(b)) => if *b { "True" } else { "False" }.into(),
        Some(Val::Int(i)) => i.to_string(),
        Some(Val::Float(f)) => match f {
            f if f.is_nan() => "nan".into(),
            f if f.is_infinite() => if *f > 0.0 { "inf" } else { "-inf" }.into(),
            f => pycompat::json::float_repr(*f, true),
        },
        Some(Val::Str(s)) => s.clone(),
        Some(other) => compact(other),
    }
}

// ----------------------------------------------------------------------------- traces

/// Where a trace's events go: the store (`store.emit(event)`).
pub trait Sink {
    fn emit(&self, event: Vec<(String, Val)>) -> PyResult<()>;
}

/// `Trace`: one request's events.
#[derive(Debug, Clone)]
pub struct Trace {
    pub validation_run_id: Val,
    pub request_id: String,
    pub started: f64,
    pub ended: bool,
    pub first: bool,
    pub phase: Option<String>,
    pub tools: Vec<(String, String)>,
    pub skill: Vec<(String, Val)>,
    pub model: String,
    pub session: String,
    /// An `artifact` event said `verified`: something checked what the response delivered.
    pub checked: bool,
}

impl Trace {
    pub fn new(body: &Val, validation_run_id: Val, session: &str, ids: Vec<(String, Val)>, sink: &dyn Sink) -> PyResult<Trace> {
        let model = match body {
            Val::Dict(p) => match dict_get(p, "model") {
                Some(Val::Str(m)) if CHAT_MODELS.contains(&m.as_str()) => m.clone(),
                _ => "other".into(),
            },
            Val::Null => "other".into(),
            _ if !body.truthy() => "other".into(),
            other => return Err(PyExc::new("AttributeError", format!("'{}' object has no attribute 'get'", io::val_type(other)))),
        };
        let mut trace = Trace {
            validation_run_id,
            request_id: io::uuid4_hex(),
            started: io::monotonic(),
            ended: false,
            first: false,
            phase: None,
            tools: vec![],
            skill: vec![],
            model: model.clone(),
            session: session.to_string(),
            checked: false,
        };
        let mut fields = ids;
        set(&mut fields, "model", Val::Str(model));
        trace.emit("request", fields, sink)?;
        Ok(trace)
    }

    pub fn emit(&mut self, event: &str, fields: Vec<(String, Val)>, sink: &dyn Sink) -> PyResult<()> {
        if event == "artifact" && fields.iter().any(|(k, v)| k == "tool_outcome" && matches!(v, Val::Str(o) if o == "verified")) {
            self.checked = true;
        }
        let mut all = self.skill.clone();
        for (k, v) in fields {
            set(&mut all, &k, v);
        }
        set(&mut all, "event", Val::Str(event.into()));
        set(&mut all, "request_id", Val::Str(self.request_id.clone()));
        set(&mut all, "session_id", Val::Str(self.session.clone()));
        set(&mut all, "validation_run_id", self.validation_run_id.clone());
        set(&mut all, "elapsed_ms", Val::Float(round_to((io::monotonic() - self.started) * 1000.0, 3)));
        sink.emit(all)
    }

    pub fn finish(&mut self, outcome: &Val, fields: Vec<(String, Val)>, sink: &dyn Sink) -> PyResult<()> {
        if self.ended {
            return Ok(());
        }
        self.ended = true;
        let mut all = vec![
            ("outcome".to_string(), outcome.clone()),
            // Live final27g: hand-added CSV totals, all wrong, were `true` when this only meant
            // "succeeded". A model's prose is never verified by itself.
            ("response_verified".to_string(), Val::Bool(self.checked && matches!(outcome, Val::Str(o) if o == "succeeded"))),
        ];
        for (k, v) in fields {
            if all.iter().any(|(key, _)| *key == k) {
                return Err(PyExc::new("TypeError", format!("emit() got multiple values for keyword argument '{k}'")));
            }
            all.push((k, v));
        }
        self.emit("terminal", all, sink)
    }

    pub fn observe(&mut self, phase: &Val, message: &Val, prose: &Val, sink: &dyn Sink) -> PyResult<()> {
        let mapped = match phase {
            Val::Str(p) => match p.as_str() {
                "inoltro" => "forwarding",
                "attesa" => "waiting",
                "pensiero" => "thinking",
                "strumento" => "tool",
                "calcolo" => "calculation",
                "scrittura" => "streaming",
                "risposta" => "response",
                _ => "waiting",
            },
            _ => "waiting",
        };
        if self.phase.as_deref() != Some(mapped) {
            self.phase = Some(mapped.into());
            self.emit("phase", vec![("phase".into(), str_val(mapped))], sink)?;
        }
        if prose.truthy() && !self.first {
            self.first = true;
            self.emit("first_content", vec![], sink)?;
        }
        let output = match message {
            Val::Dict(p) => dict_get(p, "output").filter(|o| o.truthy()).cloned().unwrap_or(Val::List(vec![])),
            other => return Err(PyExc::new("AttributeError", format!("'{}' object has no attribute 'get'", io::val_type(other)))),
        };
        let items: Vec<Val> = match &output {
            Val::List(items) => items.clone(),
            Val::Str(s) => s.chars().map(|c| Val::Str(c.to_string())).collect(),
            Val::Dict(pairs) => pairs.iter().map(|(k, _)| Val::Str(k.clone())).collect(),
            other => return Err(PyExc::new("TypeError", format!("'{}' object is not iterable", io::val_type(other)))),
        };
        let mut calls: Vec<(Val, Val)> = Vec::new();
        for item in &items {
            let Val::Dict(p) = item else { continue };
            if !matches!(dict_get(p, "type"), Some(Val::Str(t)) if t == "function_call") {
                continue;
            }
            let call = dict_get(p, "call_id").cloned().unwrap_or(Val::Null);
            if matches!(call, Val::List(_) | Val::Dict(_)) {
                return Err(PyExc::new("TypeError", format!("unhashable type: '{}'", io::val_type(&call))));
            }
            let name = dict_get(p, "name").cloned().unwrap_or(Val::Null);
            match calls.iter_mut().find(|(k, _)| earendel_data::pyjson::py_eq(k, &call)) {
                Some(slot) => slot.1 = name,
                None => calls.push((call, name)),
            }
        }
        for item in &items {
            let Val::Dict(p) = item else { continue };
            let kind = dict_get(p, "type");
            let Some(Val::Str(call)) = dict_get(p, "call_id") else { continue };
            let status = match kind {
                Some(Val::Str(k)) if k == "function_call" => Some("started".to_string()),
                _ => match dict_get(p, "status") {
                    Some(Val::Str(s)) => Some(s.clone()),
                    _ => None,
                },
            };
            let call_kind = matches!(kind, Some(Val::Str(k)) if k == "function_call" || k == "function_call_output");
            let Some(status) = status.filter(|s| call_kind && ["started", "completed", "failed"].contains(&s.as_str())) else { continue };
            let key = (call.clone(), status.clone());
            if self.tools.contains(&key) {
                continue;
            }
            self.tools.push(key);
            let name = calls.iter().find(|(k, _)| matches!(k, Val::Str(c) if c == call)).map(|(_, n)| n.clone());
            let tool = match &name {
                Some(Val::Str(n)) if n == "write_file" || n == "see_image" => n.clone(),
                _ => "other".into(),
            };
            self.emit("tool", vec![("tool".into(), Val::Str(tool)), ("tool_outcome".into(), Val::Str(status))], sink)?;
        }
        Ok(())
    }
}

/// The Rust store as a trace's sink (production).
pub struct StoreSink<'a> {
    pub store: std::cell::RefCell<&'a mut Store>,
    pub seams: &'a dyn Seams,
}

impl Sink for StoreSink<'_> {
    fn emit(&self, event: Vec<(String, Val)>) -> PyResult<()> {
        self.store.borrow_mut().emit(&event, self.seams).map(|_| ())
    }
}

/// `python3 runtime_diagnostics.py export --destination D [--validation-run-id ID]`: the exit code.
pub fn main(destination: &Path, validation_run_id: Option<&str>, build: &Build) -> i32 {
    let directory = std::env::var_os("EARENDEL_DIAGNOSTICS_DIR").filter(|d| !d.is_empty()).map(PathBuf::from);
    let mut store = Store::new(directory, Val::Int((MAX_BYTES as i64).into()), AGE);
    let id = validation_run_id.map(str_val).unwrap_or(Val::Null);
    match store.export(destination, &id, build, &NativeSeams) {
        Ok(_) => 0,
        Err(e) if e.is("OSError") || e.is("ValueError") => {
            eprintln!("{}", tr("Impossibile esportare la diagnostica locale. Scegli una cartella scrivibile e riprova."));
            1
        }
        Err(e) => {
            eprintln!("{}: {}", e.kind(), e.message);
            1
        }
    }
}

// ----------------------------------------------------------------------------- bridge

fn pairs(v: &Val) -> Vec<(String, Val)> {
    match v {
        Val::Dict(p) => p.clone(),
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(pairs: &[(&str, Val)]) -> Vec<(String, Val)> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }

    /// test_runtime_diagnostics.StoreTests.test_job_progress_schema_bounds_and_export_privacy (schema half)
    #[test]
    fn job_progress_schema_bounds() {
        let unsafe_ = Val::Dict(d(&[
            ("phase", str_val("generation")),
            ("round", Val::Int(2.into())),
            ("round_limit", Val::Int(12.into())),
            ("output_bytes", Val::Int(64.into())),
            ("thinking_bytes", Val::Int(24.into())),
            ("last_fragment_age_ms", Val::Null),
            ("prompt", str_val("PRIVATE")),
            ("rounds", Val::Int(9999.into())),
            ("checks_started", Val::Bool(true)),
            ("checks_failed", Val::Int((-1).into())),
            ("checks_completed", Val::Float(f64::INFINITY)),
            ("phase_elapsed_ms", Val::Float(f64::NAN)),
        ]));
        let safe = clean_job_progress(&unsafe_);
        assert_eq!(compact(&safe), r#"{"phase":"generation","round":2,"round_limit":12,"output_bytes":64,"thinking_bytes":24,"last_fragment_age_ms":null}"#);
        assert_eq!(compact(&clean_job_progress(&Val::Dict(d(&[("phase", str_val("PRIVATE"))])))), "{}");
    }

    #[test]
    fn startup_job_progress_reaches_the_live_snapshot_and_diagnostics() {
        for phase in ["brief", "checking_brief", "first_action"] {
            let safe = crate::developer_runtime::clean_progress(&json!({"phase": phase, "prompt": "private"}));
            assert_eq!(safe["phase"], phase);
            assert!(safe.get("prompt").is_none());
            let fields = d(&[("event", str_val("step")), ("job_phase", str_val(phase))]);
            assert_eq!(compact(&Val::Dict(clean(&fields))), compact(&Val::Dict(fields)));
        }
    }

    /// test_runtime_diagnostics.StoreTests.test_job_progress_keeps_the_tool_loops_round_and_limit
    #[test]
    fn job_progress_keeps_the_tool_loops_round_and_limit() {
        let progress = |round: i64, limit: i64| {
            Val::Dict(d(&[("phase", str_val("generation")), ("round", Val::Int(round.into())), ("round_limit", Val::Int(limit.into()))]))
        };
        let safe = compact(&clean_job_progress(&progress(13, 80)));
        assert!(safe.contains(r#""round":13,"round_limit":80"#), "{safe}");
        assert!(!compact(&clean_job_progress(&progress(1_000_000_000, 80))).contains(r#""round":"#));
    }

    #[test]
    fn clean_keeps_only_allowlisted_values() {
        let e = d(&[
            ("event", str_val("request")),
            ("model", str_val("/Users/private")),
            ("request_id", str_val(&"a".repeat(32))),
            ("timestamp", Val::Float(1.5)),
            ("elapsed_ms", Val::Bool(true)),
            ("app_version", str_val("1.2.3")),
            ("os_version", str_val("1.2.3.4.5")),
            ("service_available", Val::Null),
        ]);
        assert_eq!(
            compact(&Val::Dict(clean(&e))),
            format!(r#"{{"event":"request","request_id":"{}","timestamp":1.5,"app_version":"1.2.3","service_available":null}}"#, "a".repeat(32))
        );
    }

    struct Clock(std::cell::Cell<f64>);
    impl Seams for Clock {
        fn clock(&self) -> PyResult<Val> {
            Ok(Val::Float(self.0.get()))
        }
        fn zip_time(&self) -> f64 {
            1_800_000_000.0
        }
    }

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-diag-{}", io::uuid4_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    /// test_runtime_diagnostics.StoreTests.test_age_size_and_idle_rotation
    #[test]
    fn age_size_and_idle_rotation() {
        let root = scratch();
        let clock = Clock(std::cell::Cell::new(200000.0));
        let mut store = Store::new(Some(root.join("store")), Val::Int(4096.into()), AGE);
        store.emit(&d(&[("event", str_val("request")), ("request_id", str_val(&"a".repeat(32)))]), &clock).unwrap();
        clock.0.set(clock.0.get() + AGE + 1.0);
        store.prune(&clock).unwrap();
        assert!(store.read(&clock).unwrap().0.is_empty());
        for i in 0..150 {
            clock.0.set(clock.0.get() + 0.1);
            assert!(store.emit(&d(&[("event", str_val("step")), ("step", Val::Int(i.into()))]), &clock).unwrap());
        }
        assert!(std::fs::metadata(root.join("store/events.jsonl")).unwrap().len() <= 4096);
        let events = store.read(&clock).unwrap().0;
        assert_eq!(compact(&events.last().unwrap()[1].1), "149");
        assert_ne!(compact(&events[0][1].1), "0");
        std::fs::remove_dir_all(&root).unwrap();
    }

    struct Rows(std::cell::RefCell<Vec<Vec<(String, Val)>>>);
    impl Sink for Rows {
        fn emit(&self, event: Vec<(String, Val)>) -> PyResult<()> {
            self.0.borrow_mut().push(event);
            Ok(())
        }
    }

    /// test_runtime_diagnostics.StoreTests.test_trace_timing_tools_terminal_once (trace half)
    #[test]
    fn trace_tools_terminal_once() {
        let sink = Rows(Default::default());
        let body = Val::Dict(d(&[("model", str_val("qwen3.5:9b"))]));
        let mut trace = Trace::new(&body, Val::Null, "s", vec![], &sink).unwrap();
        let message = io::value_to_val(&json!({"output": [
            {"type": "function_call", "call_id": "private", "name": "write_file"},
            {"type": "function_call_output", "call_id": "private", "status": "failed", "output": "secret"}]}));
        trace.observe(&str_val("strumento"), &message, &str_val("private prose"), &sink).unwrap();
        trace.observe(&str_val("strumento"), &message, &str_val("private prose"), &sink).unwrap();
        trace.finish(&str_val("cancelled"), vec![], &sink).unwrap();
        trace.finish(&str_val("succeeded"), vec![], &sink).unwrap();
        let events = sink.0.borrow();
        let kinds: Vec<String> = events.iter().map(|e| compact(dict_get(e, "event").unwrap())).collect();
        assert_eq!(kinds, ["\"request\"", "\"phase\"", "\"first_content\"", "\"tool\"", "\"tool\"", "\"terminal\""]);
    }

    // ------------------------------------------------------------------ export (the app's "export diagnostics")
    // Moved from tests/test_runtime_diagnostics.py when the Python store left the repository
    // (2026-11-29): the shipped export is `earendel-host diagnostics export`, this code.

    fn store_in(root: &Path) -> Store {
        Store::new(Some(root.join("store")), Val::Int(4096.into()), AGE)
    }

    fn build_in(root: &Path) -> Build {
        Build { here: root.to_path_buf(), python_version: "3.12.14".into(), context_tokens: Val::Null }
    }

    /// The archive's entries as (name, bytes), read with the zip crate.
    fn entries(archive: &Path) -> Vec<(String, Vec<u8>)> {
        use std::io::Read;
        let mut zip = ::zip::ZipArchive::new(std::fs::File::open(archive).unwrap()).unwrap();
        (0..zip.len())
            .map(|i| {
                let mut entry = zip.by_index(i).unwrap();
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes).unwrap();
                (entry.name().to_string(), bytes)
            })
            .collect()
    }

    fn entry_json(archive: &Path, name: &str) -> serde_json::Value {
        let (_, bytes) = entries(archive).into_iter().find(|(n, _)| n == name).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack.windows(needle.len()).any(|w| w == needle)
    }

    /// test_runtime_diagnostics.StoreTests.test_privacy_ingestion_and_export
    #[test]
    fn privacy_ingestion_and_export() {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch();
        let clock = Clock(std::cell::Cell::new(200000.0));
        let mut store = store_in(&root);
        let secret = "/Users/private/Documents/password-secret alice@example.com Bearer credential";
        let mut first = d(&[("event", str_val("request")), ("request_id", str_val(&"a".repeat(32)))]);
        for key in ["model", "prompt", "response", "path", "error", "tool", "account"] {
            first.push((key.into(), str_val(secret)));
        }
        store.emit(&first, &clock).unwrap();
        store.emit(&d(&[("event", str_val("terminal")), ("request_id", str_val(&"a".repeat(32))), ("outcome", str_val("cancelled"))]), &clock).unwrap();
        store.emit(&d(&[("event", str_val("request")), ("request_id", str_val(&"b".repeat(32)))]), &clock).unwrap();
        let archive = store.export(&root.join("report.zip"), &Val::Null, &build_in(&root), &clock).unwrap();
        let all = entries(&archive);
        let mut names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
        names.sort();
        assert_eq!(names, ["LEGGIMI.txt", "events.csv", "events.json", "requests.json", "summary.json"]);
        for (name, bytes) in &all {
            assert!(!contains(bytes, secret.as_bytes()), "{name}");
        }
        assert_eq!(entry_json(&archive, "summary.json")["outcomes"], json!({"cancelled": 1, "partial": 1}));
        assert!(!std::fs::read_to_string(store.directory.join("events.jsonl")).unwrap().contains(secret));
        assert_eq!(std::fs::metadata(&archive).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(&store.directory).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// test_runtime_diagnostics.StoreTests.test_corrupt_oversized_and_export_resanitizes
    #[test]
    fn corrupt_oversized_and_export_resanitizes() {
        use std::io::Write;
        let root = scratch();
        let clock = Clock(std::cell::Cell::new(200000.0));
        let mut store = store_in(&root);
        store.emit(&runtime(), &clock).unwrap();
        let events = store.directory.join("events.jsonl");
        let mut file = std::fs::OpenOptions::new().append(true).open(&events).unwrap();
        file.write_all(b"not JSON\n").unwrap();
        let private = json!({"event": "request", "timestamp": 200000.0, "prompt": "PRIVATE", "request_id": "a".repeat(32)});
        file.write_all(format!("{private}\n").as_bytes()).unwrap();
        drop(file);
        let archive = store.export(&root.join("report.zip"), &Val::Null, &build_in(&root), &clock).unwrap();
        let (_, events_json) = entries(&archive).into_iter().find(|(n, _)| n == "events.json").unwrap();
        assert!(!contains(&events_json, b"PRIVATE"));
        assert_eq!(entry_json(&archive, "summary.json")["invalid_records"], json!(2));
        std::fs::write(&events, format!("{}\n", "x".repeat(20000))).unwrap();
        store.prune(&clock).unwrap();
        assert!(std::fs::metadata(&events).unwrap().len() <= 4096);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// `ZipFile.writestr` replaced by a failing one (the Python test's `patch.object`).
    struct DiskFull;
    impl Seams for DiskFull {
        fn writestr(&self, _name: &str, _data: &str) -> Option<PyResult<()>> {
            Some(Err(PyExc::new("OSError", "disk full")))
        }
    }

    /// test_runtime_diagnostics.StoreTests.test_failure_isolated_and_destination_preserved
    #[test]
    fn failure_isolated_and_destination_preserved() {
        let root = scratch();
        let clock = Clock(std::cell::Cell::new(200000.0));
        let build = build_in(&root);
        let blocked = root.join("blocked");
        std::fs::write(&blocked, "existing").unwrap();
        let mut broken = Store::new(Some(blocked.clone()), Val::Int(4096.into()), AGE);
        assert!(!broken.emit(&d(&[("event", str_val("request"))]), &clock).unwrap());
        assert_eq!(broken.errors, 1);
        assert!(broken.export(&root.join("no.zip"), &Val::Null, &build, &clock).unwrap_err().is("OSError"));
        assert!(!root.join("no.zip").exists());
        let mut store = store_in(&root);
        store.emit(&runtime(), &clock).unwrap();
        assert!(store.export(&blocked.join("report.zip"), &Val::Null, &build, &clock).unwrap_err().is("OSError"));
        assert!(store.export(&blocked, &Val::Null, &build, &DiskFull).unwrap_err().is("OSError"));
        assert_eq!(std::fs::read_to_string(&blocked).unwrap(), "existing");
        let leftovers: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(".earendel-diagnostics-"))
            .collect();
        assert!(leftovers.is_empty());
        let link = root.join("link.zip");
        std::os::unix::fs::symlink(&blocked, &link).unwrap();
        assert!(store.export(&link, &Val::Null, &build, &clock).unwrap_err().is("OSError"));
        let events = store.directory.join("events.jsonl");
        std::fs::remove_file(&events).unwrap();
        std::os::unix::fs::symlink(&blocked, &events).unwrap();
        assert!(!store.emit(&runtime(), &clock).unwrap());
        assert_eq!(std::fs::read_to_string(&blocked).unwrap(), "existing");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// test_runtime_diagnostics.StoreTests.test_empty_and_validation_filter
    #[test]
    fn empty_and_validation_filter() {
        let root = scratch();
        let clock = Clock(std::cell::Cell::new(200000.0));
        let build = build_in(&root);
        let mut store = store_in(&root);
        let empty = store.export(&root.join("empty.zip"), &Val::Null, &build, &clock).unwrap();
        assert_eq!(entry_json(&empty, "summary.json")["request_count"], json!(0));
        store.emit(&d(&[("event", str_val("request")), ("request_id", str_val(&"a".repeat(32))), ("validation_run_id", str_val(&"b".repeat(32)))]), &clock).unwrap();
        store.emit(&d(&[("event", str_val("request")), ("request_id", str_val(&"c".repeat(32)))]), &clock).unwrap();
        let run = store.export(&root.join("run.zip"), &str_val(&"b".repeat(32)), &build, &clock).unwrap();
        assert_eq!(entry_json(&run, "events.json").as_array().unwrap().len(), 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Ollama's answers, one per `urlopen` call (the Python test's `patch.object(urlopen)`).
    struct Answers(std::cell::RefCell<Vec<PyResult<Vec<u8>>>>);
    impl Seams for Answers {
        fn urlopen(&self, _request: &HttpRequest) -> PyResult<Vec<u8>> {
            let mut queue = self.0.borrow_mut();
            if queue.is_empty() { Err(PyExc::new("OSError", "")) } else { queue.remove(0) }
        }
    }

    /// test_runtime_diagnostics.StoreTests.test_service_not_residency_or_response
    #[test]
    fn service_not_residency_or_response() {
        let model = str_val("qwen3.5:9b");
        let answers = Answers(std::cell::RefCell::new(
            [json!({"version": "1.0"}), json!({"models": [{"name": "qwen3.5:9b"}]}), json!({"models": []})]
                .iter()
                .map(|v| Ok(v.to_string().into_bytes()))
                .collect(),
        ));
        let sample = sample(&model, &answers).unwrap();
        assert_eq!(compact(dict_get(&sample, "service_available").unwrap()), "true");
        assert_eq!(compact(dict_get(&sample, "model_downloaded").unwrap()), "true");
        assert_eq!(compact(dict_get(&sample, "model_resident").unwrap()), "false");
        assert!(dict_get(&sample, "response_verified").is_none());
        let down = Answers(std::cell::RefCell::new(vec![]));
        let sample = sample_of(&model, &down);
        assert_eq!(compact(dict_get(&sample, "service_available").unwrap()), "false");
        assert_eq!(compact(dict_get(&sample, "model_resident").unwrap()), "null");
    }

    /// rc.12 quick check: Inkling 2 Mini was not on the Mac, the engine listed qwen3.8:27b at size 0, and the case
    /// counted as failed instead of skipped. A model listed at size 0 is not downloaded.
    #[test]
    fn a_model_listed_at_size_zero_is_not_downloaded() {
        let model = str_val("qwen3.8:27b");
        for (size, downloaded) in [(0, "false"), (41_000_000_000i64, "true")] {
            let answers = Answers(std::cell::RefCell::new(
                [json!({"version": "1.0"}), json!({"models": [{"name": "qwen3.8:27b", "size": size}]}), json!({"models": []})]
                    .iter()
                    .map(|v| Ok(v.to_string().into_bytes()))
                    .collect(),
            ));
            let sample = sample_of(&model, &answers);
            assert_eq!(compact(dict_get(&sample, "model_downloaded").unwrap()), downloaded, "size {size}");
        }
    }

    fn sample_of(model: &Val, seams: &dyn Seams) -> Vec<(String, Val)> {
        sample(model, seams).unwrap()
    }

    // ------------------------------------------------------------------ IsolationTests (2026-10-27)
    // Tests wrote fake events into the founder's real diagnostics. Under test isolation the store
    // refuses the account's real support folder, whatever HOME says. Like the Python tests, these
    // never use the real home: a stand-in answers `account_home`, as `patch.object` does there.

    struct StandIn(PathBuf);
    impl Seams for StandIn {
        fn account_home(&self) -> PyResult<Option<PathBuf>> {
            Ok(Some(self.0.clone()))
        }
    }

    fn max() -> Val {
        Val::Int((MAX_BYTES as i64).into())
    }

    fn runtime() -> Vec<(String, Val)> {
        d(&[("event", str_val("runtime"))])
    }

    fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string())
    }

    /// test_runtime_diagnostics.IsolationTests.test_isolation_is_on_in_unittest_and_lifted_only_explicitly
    #[test]
    fn test_isolation_is_on_in_unittest_and_lifted_only_explicitly() {
        // This crate's own tests are test tooling (`cfg!(test)`), as a unittest process is in Python.
        if !pycompat::isolation::allow_home() {
            assert!(test_isolation());
        }
        let on = [("EARENDEL_TEST_ISOLATION", "1")];
        let lifted = [("EARENDEL_TEST_ISOLATION", "1"), ("EARENDEL_BRIDGE_ALLOW_HOME", "1")];
        assert!(pycompat::isolation::test_isolation_with(env_of(&on)));
        assert!(!pycompat::isolation::test_isolation_with(env_of(&lifted)));
        assert!(!pycompat::isolation::test_isolation_with(env_of(&[("EARENDEL_BRIDGE_ALLOW_HOME", "1")])));
    }

    /// test_runtime_diagnostics.IsolationTests.test_store_refuses_the_real_folder_in_every_spelling
    #[test]
    fn test_store_refuses_the_real_folder_in_every_spelling() {
        if pycompat::isolation::allow_home() {
            return;
        }
        let tmp = scratch();
        let account = tmp.join("account");
        let seams = StandIn(account.clone());
        let real = account.join("Library/Application Support/Earendel/RuntimeDiagnostics");
        let link = tmp.join("link");
        std::fs::create_dir_all(&account).unwrap();
        std::os::unix::fs::symlink(&account, &link).unwrap();
        let build = Build { here: tmp.clone(), python_version: "3.12.14".into(), context_tokens: Val::Null };
        let spellings = [
            real.clone(),
            PathBuf::from(real.to_string_lossy().to_uppercase()),
            real.join("sub").join(".."),
            link.join("Library/Application Support/Earendel/RuntimeDiagnostics"),
            account.join("Library/Application Support/Earendel"),
        ];
        for directory in spellings {
            let mut store = Store::new(Some(directory.clone()), max(), AGE);
            assert!(!store.emit(&runtime(), &seams).unwrap(), "{}", directory.display());
            assert_eq!(store.errors, 1);
            assert!(!store.prune(&seams).unwrap());
            let error = store.export(&tmp.join("x.zip"), &Val::Null, &build, &seams).unwrap_err();
            assert!(error.is("PermissionError") && error.is("OSError"), "{}", directory.display());
            assert!(error.message.starts_with("Test isolation: refusing the real Earendel support folder"));
            assert!(store.read(&seams).unwrap_err().is("PermissionError"));
        }
        assert!(!account.join("Library").exists());
        assert!(!tmp.join("x.zip").exists());
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// test_runtime_diagnostics.IsolationTests.test_default_store_follows_home_but_never_the_account_folder
    #[test]
    fn test_default_store_follows_home_but_never_the_account_folder() {
        if pycompat::isolation::allow_home() {
            return;
        }
        let tmp = scratch();
        let account = tmp.join("account");
        let seams = StandIn(account.clone());
        // `Store()` under HOME=<account>: the default folder follows that home.
        let directory = default_directory_in(&account);
        assert_eq!(directory, account.join("Library/Application Support/Earendel/RuntimeDiagnostics"));
        let mut store = Store::new(Some(directory), max(), AGE);
        assert!(!store.emit(&runtime(), &seams).unwrap());
        assert!(!account.join("Library").exists());
        let mut scratch_store = Store::new(Some(tmp.join("scratch")), max(), AGE);
        assert!(scratch_store.emit(&runtime(), &seams).unwrap());
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// test_runtime_diagnostics.IsolationTests.test_check_script_isolates_home_and_turns_the_guard_on:
    /// Rust cannot see a unittest process, so check.sh must set EARENDEL_TEST_ISOLATION for it.
    #[test]
    fn test_check_script_isolates_home_and_turns_the_guard_on() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();
        let script = read("scripts/check.sh");
        let first_run = script.find("\nrun ").unwrap();
        for line in ["export EARENDEL_TEST_ISOLATION=1", "export HOME="] {
            assert!(script.find(line).is_some_and(|at| at < first_run), "{line}");
        }
    }
}
