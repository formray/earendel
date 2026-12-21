//! «Cosa ho imparato»: every native job leaves something for the next one, from signals that
//! exist without asking anyone (founder, 2026-11-25: the host no longer judges a delivery; the
//! person does, in the chat).
//!
//! 1. **Outcome.** When a native chat job ends ([`after_job`]) the host keeps a record: the
//!    request, its type ([`Kind`]: runtime, the person's language, generic domains), the facts it
//!    observed in the job's journal (commands and checks that passed or failed, files written,
//!    how the job ended) and whether it iterates an earlier job of the same chat. The outcome
//!    stays `pending` until the person says something: their next message in that chat
//!    ([`on_message`], [`classify`]: «funziona», «ok» confirm; «non funziona», «manca X» correct;
//!    «aggiungi anche…» iterates) or a thumb in Open WebUI ([`apply_ratings`], read-only from its
//!    `feedback` table).
//! 2. **Lesson from a failure.** A correction creates a lesson at once, written by the host from
//!    the person's words; when a later job of the same chat is confirmed, the lesson gains what
//!    worked in that iteration. The loaded model rewrites it into a short general rule later,
//!    only while the person has nothing active ([`write_pending`]), never blocking a delivery.
//! 3. **Recipe from a success.** A confirmed job becomes a recipe: the files, the commands and
//!    checks that passed.
//! 4. **Use.** A native job's context lines get at most [`BRIEF_ITEMS`] lessons and recipes
//!    ([`brief_block`]): same runtime and, when the item has domains, a shared domain (a hard
//!    gate), then similarity (embeddings when on, [`ENV_EMBED`], and the model answers; words otherwise),
//!    times a weight that falls when a job that was shown the item is corrected and rises when it
//!    is confirmed. Nothing task-specific enters a fixed prompt: the block is data, with sources.
//! 5. **Visibility.** The Memoria page lists them and deletes one ([`answer`], [`ROUTE`]).
//!
//! Only native chat jobs (a chat id: bench cases have none) with learning on
//! (`developer_skill_learning::enabled`, which the human test gate turns off, since it runs through
//! real chats) are recorded or shown anything, and only jobs that delivered something to judge. One file per person,
//! `learned/<key>.json` (0600) in the support folder, the key of their Projects folder.

use crate::language::{tr, trf};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const DIR: &str = "learned";
/// The folder of the files, when set (tests).
pub const ENV: &str = "EARENDEL_LEARNED_DIR";
/// `1` turns embeddings on (off by default: not tried live yet, and a second model to load).
pub const ENV_EMBED: &str = "EARENDEL_LESSON_EMBED";
/// The Memoria page's routes: `GET` lists, `DELETE <ROUTE>/<id>` removes one.
pub const ROUTE: &str = "/earendel/memory/learned";
pub const EMBED_MODEL: &str = "qwen3-embedding:4b";
/// Lessons and recipes in one job's context, at most.
pub const BRIEF_ITEMS: usize = 3;
/// One lesson or recipe, in characters (what the job reads).
pub const TEXT_CHARS: usize = 360;
/// The person's words kept with a correction.
pub const SIGNAL_CHARS: usize = 300;
const MAX_JOBS: usize = 200;
const MAX_ITEMS: usize = 120;
/// Below this score an item is not shown.
const MIN_SCORE: f64 = 0.34;
/// Writer call: tokens and seconds (a short rule on a loaded model).
const WRITER_TOKENS: i64 = 160;
const WRITER_TIMEOUT_S: f64 = 30.0;

/// One writer of the files at a time (the job's end, the chat, the page, the writer thread).
static LOCK: Mutex<()> = Mutex::new(());

fn locked() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn now_s() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The folder of the files in this Mac's support folder, or [`ENV`].
pub fn dir() -> PathBuf {
    match std::env::var_os(ENV).filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => crate::resident_model::io::support_dir().join(DIR),
    }
}

/// The file of an Open WebUI user (the Memoria page's caller).
pub fn path_for_user(user: &str) -> PathBuf {
    dir().join(format!("{}.json", crate::personal_memory::key(user)))
}

/// The file of a job's owner: its workspace is `Projects/<key>/<slug>`.
pub fn path_for_workspace(root: &Path) -> Option<PathBuf> {
    crate::personal_memory::path_for_workspace(&dir(), root)
}

// Type of a request ---------------------------------------------------------

/// Generic classes of request (never a task's content): a lesson learned in one is offered only
/// to requests of a class it shares.
const DOMAINS: [(&str, &[&str]); 11] = [
    ("game", &["gioco", "giochi", "game", "giocatore", "player", "punteggio", "score", "livello", "level", "nemici", "enemy"]),
    ("audio", &["suono", "suoni", "sonori", "sonoro", "audio", "musica", "music", "sound", "sounds", "beep", "melodia"]),
    ("graphics", &["grafica", "canvas", "disegna", "disegno", "animazione", "animation", "webgl", "sprite", "3d", "shader", "grafico", "chart"]),
    ("page", &["pagina", "html", "sito", "browser", "page", "website", "css"]),
    ("cli", &["terminale", "riga", "cli", "command", "argomenti", "arguments", "stdin", "stdout"]),
    ("data", &["csv", "json", "tabella", "excel", "dati", "database", "sqlite", "xlsx", "spreadsheet"]),
    ("network", &["http", "server", "api", "rete", "socket", "tcp", "udp", "network", "endpoint", "rest"]),
    ("systems", &["kernel", "driver", "firmware", "thread", "concorrenza", "concurrency", "allocatore", "allocator", "syscall"]),
    ("ml", &["neurale", "neural", "training", "addestra", "addestramento", "dataset", "classificatore", "classifier", "tensor"]),
    ("hardware", &["seriale", "serial", "gpio", "i2c", "spi", "usb", "sensore", "sensor", "arduino", "microcontrollore"]),
    ("gui", &["finestra", "window", "interfaccia", "swiftui", "bottone", "button", "desktop", "macos"]),
];

/// What a request is: its runtime, the person's language and its domains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kind {
    pub runtime: String,
    pub language: String,
    pub domains: Vec<String>,
}

impl Kind {
    pub fn to_value(&self) -> Value {
        json!({"runtime": self.runtime, "language": self.language, "domains": self.domains})
    }

    pub fn from_value(v: &Value) -> Kind {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let domains = v.get("domains").and_then(Value::as_array).map(|d| d.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        Kind { runtime: s("runtime"), language: s("language"), domains }
    }

    /// `html · gioco, audio` for the page.
    pub fn label(&self) -> String {
        if self.domains.is_empty() {
            self.runtime.clone()
        } else {
            let domains: Vec<_> = self.domains.iter().map(|name| match name.as_str() {
                "game" => crate::language::pick("gioco", "game"),
                "graphics" => crate::language::pick("grafica", "graphics"),
                "page" => crate::language::pick("pagina", "page"),
                "data" => crate::language::pick("dati", "data"),
                "network" => crate::language::pick("rete", "network"),
                "systems" => crate::language::pick("sistemi", "systems"),
                other => other,
            }).collect();
            format!("{} · {}", self.runtime, domains.join(", "))
        }
    }
}

/// Lower-case words of at least two letters.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 2).map(str::to_string).collect()
}

const STOP: [&str; 48] = [
    "il", "lo", "la", "le", "gli", "un", "una", "uno", "di", "da", "in", "con", "su", "per", "tra", "fra", "che", "e", "ed", "o",
    "del", "della", "dei", "delle", "al", "alla", "nel", "nella", "mi", "ti", "si", "fammi", "fai", "crea", "scrivi", "voglio",
    "the", "an", "and", "or", "of", "to", "with", "for", "me", "make", "write", "create",
];

/// Words every request of a runtime shares: they say nothing about what it is for.
const BOILERPLATE: [&str; 24] = [
    "script", "programma", "program", "file", "codice", "code", "python", "html", "javascript", "rust", "swift", "pagina",
    "page", "app", "applicazione", "progetto", "project", "funzione", "function", "che", "legge", "stampa", "usa", "uso",
];

/// Content words, cut to their first six letters (gioco/giochi meet).
fn terms(text: &str) -> HashSet<String> {
    words(text)
        .into_iter()
        .filter(|w| !STOP.contains(&w.as_str()) && !BOILERPLATE.contains(&w.as_str()) && w.chars().count() >= 3)
        .map(|w| w.chars().take(6).collect())
        .collect()
}

pub fn kind_of(request: &str, runtime: &str) -> Kind {
    let found: HashSet<String> = words(request).into_iter().collect();
    let mut domains: Vec<String> = DOMAINS.iter().filter(|(_, keys)| keys.iter().any(|k| found.contains(*k))).map(|(name, _)| name.to_string()).collect();
    if runtime == "html" {
        domains.retain(|d| d != "page");
    }
    let language = earendel_job::developer_brief::request_language(&json!(request)).unwrap_or("").to_string();
    Kind { runtime: runtime.to_string(), language, domains }
}

// What the person said ------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// It works: the job is a success.
    Confirm,
    /// Something is wrong or missing in what was delivered.
    Correction,
    /// A next step, not a complaint («aggiungi anche…»).
    Iteration,
    /// Nothing about the delivery (another request, a question).
    Unknown,
}

/// Whole words (or, ending in `*`, word starts) and phrases that say something is wrong.
const NEGATIVE: [&str; 30] = [
    "manca", "mancano", "errore", "errori", "bug", "sbagliat*", "rotto", "rotta", "crash", "invece", "dovrebbe", "blocca",
    "broken", "missing", "wrong", "error", "errors", "should", "fails", "failed", "crashes",
    "si chiude", "schermo nero", "pagina bianca", "ancora niente", "nothing happens", "still not",
    "non va", "non funziona", "doesn't work",
];
const POSITIVE: [&str; 20] = [
    "funziona", "funzionano", "funzionante", "perfetto", "perfetta", "ottimo", "ottima", "benissimo", "grazie", "bravo",
    "esatto", "works", "perfect", "great", "thanks", "va bene", "proprio quello", "thank you", "looks good", "exactly",
];
const ITERATION: [&str; 11] = ["aggiungi", "anche", "adesso", "ora", "poi", "add", "also", "now", "cambia", "modifica", "inoltre"];
/// Negations: in a short reply about a delivery they are a complaint.
const NEGATIONS: [&str; 11] = ["non", "not", "doesn't", "isn't", "don't", "can't", "cannot", "won't", "nothing", "niente", "nulla"];
const POLITE: [&str; 5] = ["non c'è problema", "non c'è di che", "non male", "no problem", "not bad"];

/// Lower-case tokens, apostrophes kept inside a word («doesn't», «c'è»).
fn tokens(text: &str) -> Vec<String> {
    let text = text.to_lowercase().replace(['’', '`'], "'");
    // A code identifier such as error_count is one token, even in a file
    // name. Underscores around a word can still be Markdown emphasis.
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '\'' | '_')))
        .map(|w| w.trim_matches(['\'', '_']))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// A marker in the tokens: a phrase as consecutive words, a word whole, `x*` as a word start.
fn has(tokens: &[String], marker: &str) -> bool {
    let parts: Vec<&str> = marker.split(' ').collect();
    if parts.len() > 1 {
        return tokens.windows(parts.len()).any(|w| w.iter().zip(&parts).all(|(a, b)| a == b));
    }
    match marker.strip_suffix('*') {
        Some(start) => tokens.iter().any(|t| !t.contains('_') && t.starts_with(start)),
        None => tokens.iter().any(|t| t == marker),
    }
}

/// A compliment can be followed by a report of a persisting defect. Keep
/// markers in the same sentence so a later request cannot supply the evidence.
/// A wish ("I still want ...") or praise ("still works") is not a defect.
fn unresolved_contrast(text: &str) -> bool {
    text.split(['.', '!', '?', ';', '\n']).any(|sentence| {
        let words = tokens(sentence);
        let contrast = |word: &String| matches!(word.as_str(), "but" | "however" | "ma" | "però" | "tuttavia");
        let mut clauses = words.split(contrast);
        let opening = clauses.next().unwrap_or_default();
        let follow_up = ITERATION.iter().any(|m| has(opening, m));
        clauses.any(|clause| {
            for (j, token) in clause.iter().enumerate() {
                let next = clause.get(j + 1).map(String::as_str).unwrap_or("");
                match (token.as_str(), next) {
                    ("add" | "aggiungi" | "can" | "could" | "would" | "want" | "vorrei" | "puoi" | "potresti" | "sarebbe" | "while", _) => break,
                    ("you", "removed" | "dropped") | ("hai", "rimosso" | "tolto" | "eliminato") => return true,
                    ("continues", "to") | ("continua" | "continuano", "a" | "ad") if j > 0 || !follow_up => return true,
                    ("still", "want" | "need" | "hope" | "work" | "works" | "correct" | "good" | "better") => break,
                    ("ancora", "meglio" | "più" | "bene") => break,
                    ("still" | "ancora", _) if j > 0 && !next.is_empty() => {
                        return !POSITIVE.iter().any(|p| has(&clause[..j], p));
                    }
                    _ => {}
                }
            }
            false
        })
    })
}

/// What a message after a delivery says about it, by its words alone (no model call).
pub fn classify(text: &str) -> Signal {
    let t = tokens(text);
    let any = |list: &[&str]| list.iter().any(|m| has(&t, m));
    // A long message is more often a new request than a reaction: only its explicit markers count.
    let short = t.len() <= 30;
    let negated = short && any(&NEGATIONS) && !any(&POLITE);
    if any(&NEGATIVE) || negated || unresolved_contrast(text) {
        return Signal::Correction;
    }
    let short_ok = t.len() <= 3 && t.iter().any(|x| ["ok", "okay", "si", "sì", "yes", "top"].contains(&x.as_str()));
    if any(&POSITIVE) || short_ok {
        return Signal::Confirm;
    }
    if any(&ITERATION) {
        return Signal::Iteration;
    }
    Signal::Unknown
}

// The file ---------------------------------------------------------------

pub fn empty() -> Value {
    json!({"version": 1, "next": 1, "jobs": [], "items": [], "shown": {}, "ratings_seen": []})
}

pub fn load(path: &Path) -> Value {
    let Ok(bytes) = std::fs::read(path) else { return empty() };
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(v) if v.is_object() => {
            let mut v = v;
            for (key, default) in empty().as_object().cloned().unwrap_or_default() {
                if v.get(&key).is_none() {
                    v[key.as_str()] = default;
                }
            }
            v
        }
        _ => empty(),
    }
}

pub fn save(path: &Path, store: &Value) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    file.write_all(serde_json::to_string_pretty(store).unwrap_or_default().as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&tmp, path)
}

/// Load, change, save under the lock; what `change` returns.
pub fn update<T>(path: &Path, change: impl FnOnce(&mut Value) -> T) -> T {
    let _guard = locked();
    let mut store = load(path);
    let out = change(&mut store);
    if let Err(e) = save(path, &store) {
        eprintln!("lessons: cannot save {}: {e}", path.display());
    }
    out
}

fn arr<'a>(store: &'a mut Value, key: &str) -> &'a mut Vec<Value> {
    if !store[key].is_array() {
        store[key] = json!([]);
    }
    store[key].as_array_mut().expect("array")
}

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn cut(text: &str, limit: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= limit {
        return text;
    }
    let mut out: String = text.chars().take(limit.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn new_id(store: &mut Value, prefix: &str) -> String {
    let n = store["next"].as_u64().unwrap_or(1);
    store["next"] = json!(n + 1);
    format!("{prefix}{n}")
}

// Facts of a job ---------------------------------------------------------

/// What the job's journal says ran: commands and checks that passed or failed, files written,
/// how it ended, and the journal lines of each (`<file>#<seq>`, the evidence).
pub fn facts_of_journal(path: &Path) -> Value {
    let Ok(read) = earendel_job::journal::read(path) else { return json!({}) };
    let (mut passed, mut failed, mut files, mut evidence) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut end = Value::Null;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    for r in &read.records {
        let seq = r["seq"].as_u64().unwrap_or(0);
        match str_of(r, "kind") {
            "command" => {
                let shown = r.get("line").and_then(Value::as_str).map(str::to_string).or_else(|| {
                    r.get("argv").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "))
                });
                let shown = cut(&shown.or_else(|| r.get("profile").and_then(Value::as_str).map(str::to_string)).unwrap_or_default(), 120);
                if shown.is_empty() {
                    continue;
                }
                if r["ok"] == json!(true) { passed.push(shown) } else { failed.push(shown) }
                evidence.push(format!("{name}#{seq}"));
            }
            "check" => {
                let label = format!("{} {}", str_of(r, "stage"), str_of(r, "profile")).trim().to_string();
                if r["ok"] == json!(true) { passed.push(format!("check {label}")) } else if r["ok"] == json!(false) { failed.push(format!("check {label}")) }
                evidence.push(format!("{name}#{seq}"));
            }
            "intent" if matches!(str_of(r, "tool"), "write_file" | "apply_edit") => {
                let file = str_of(&r["args"], "path").to_string();
                if !file.is_empty() && !files.contains(&file) {
                    files.push(file);
                }
            }
            "end" => end = json!({"outcome": r["outcome"], "reason": r["reason"]}),
            _ => {}
        }
    }
    let dedup = |v: Vec<String>| {
        let mut seen = HashSet::new();
        v.into_iter().filter(|x| seen.insert(x.clone())).take(12).collect::<Vec<_>>()
    };
    evidence.truncate(20);
    json!({"passed": dedup(passed), "failed": dedup(failed), "files": dedup(files), "end": end, "evidence": evidence})
}

/// A job that just ended, as the host saw it.
#[derive(Debug, Clone, Default)]
pub struct Finished {
    pub job_id: String,
    pub chat_id: String,
    pub request: String,
    pub runtime: String,
    pub ok: bool,
    pub reason: String,
    pub journal: Option<PathBuf>,
    pub ended_at: i64,
}

/// Keep the record of a native chat job that ended: outcome pending until the person speaks.
/// The job iterates the latest earlier job of its chat (`fix_of` when that one was corrected).
pub fn after_job(store: &mut Value, job: &Finished, facts: Value) {
    if job.chat_id.is_empty() {
        return;
    }
    let previous = store["jobs"].as_array().and_then(|jobs| jobs.iter().rev().find(|j| str_of(j, "chat_id") == job.chat_id).cloned());
    let (iteration, fix_of) = match &previous {
        Some(p) => {
            let n = p["iteration"].as_u64().unwrap_or(0) + 1;
            let fix = (str_of(p, "outcome") == "failure").then(|| str_of(p, "job_id").to_string());
            (n, fix)
        }
        None => (0, None),
    };
    let shown = store["shown"].as_object_mut().and_then(|m| m.remove(&job.chat_id)).unwrap_or(json!([]));
    let record = json!({
        "job_id": job.job_id, "chat_id": job.chat_id, "request": cut(&job.request, 600),
        "kind": kind_of(&job.request, &job.runtime).to_value(), "ok": job.ok, "reason": job.reason,
        "journal": job.journal.as_ref().map(|p| p.display().to_string()), "facts": facts,
        "ended_at": job.ended_at, "outcome": "pending", "signal": null, "iteration": iteration,
        "fix_of": fix_of, "shown": shown,
    });
    let jobs = arr(store, "jobs");
    jobs.push(record);
    let excess = jobs.len().saturating_sub(MAX_JOBS);
    jobs.drain(..excess);
}

/// What changed after a signal, for the caller (and the writer thread).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Changed {
    pub job_id: String,
    pub outcome: String,
    pub created: Vec<String>,
    pub updated: Vec<String>,
}

/// The person's next message in a chat: the latest pending job of that chat gets its outcome.
pub fn on_message(store: &mut Value, chat_id: &str, text: &str, now: i64) -> Option<Changed> {
    if chat_id.is_empty() || text.trim().is_empty() {
        return None;
    }
    let signal = classify(text);
    apply_signal(store, chat_id, signal, "chat", text, now, None)
}

/// What a learned skill takes from the person's next message in a chat (before [`on_message`]
/// records it): the chat's latest job still `pending`, and whether the person let it stand. A
/// correction is a failure; a confirmation, a follow-up or a new request is a success (they went on
/// without correcting it). Later messages do not change it again.
pub fn skill_outcome(store: &Value, chat_id: &str, text: &str) -> Option<(String, bool)> {
    if chat_id.is_empty() || text.trim().is_empty() {
        return None;
    }
    let jobs = store["jobs"].as_array()?;
    let job = jobs.iter().rev().find(|j| str_of(j, "chat_id") == chat_id)?;
    (str_of(job, "outcome") == "pending").then(|| (str_of(job, "job_id").to_string(), classify(text) != Signal::Correction))
}

fn latest_pending(store: &Value, chat_id: &str, after: Option<i64>) -> Option<usize> {
    let jobs = store["jobs"].as_array()?;
    let last = jobs.iter().rposition(|j| str_of(j, "chat_id") == chat_id)?;
    let job = &jobs[last];
    let pending = str_of(job, "outcome") == "pending" || str_of(job, "outcome") == "iterated";
    let in_time = after.is_none_or(|t| t >= job["ended_at"].as_i64().unwrap_or(0));
    (pending && in_time).then_some(last)
}

fn bump(store: &mut Value, ids: &[String], key: &str) {
    for item in arr(store, "items").iter_mut() {
        if ids.iter().any(|id| id == str_of(item, "id")) {
            item[key] = json!(item[key].as_u64().unwrap_or(0) + 1);
        }
    }
}

fn what_ran(facts: &Value) -> String {
    let list = |k: &str| facts[k].as_array().map(|a| a.iter().filter_map(Value::as_str).take(5).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    let mut parts = Vec::new();
    let files = list("files");
    if !files.is_empty() {
        parts.push(format!("file {files}"));
    }
    let passed = list("passed");
    if !passed.is_empty() {
        parts.push(trf!("riusciti: {}", passed));
    }
    parts.join("; ")
}

#[allow(clippy::too_many_arguments)]
fn apply_signal(store: &mut Value, chat_id: &str, signal: Signal, source: &str, text: &str, now: i64, after: Option<i64>) -> Option<Changed> {
    if signal == Signal::Unknown {
        return None;
    }
    let index = latest_pending(store, chat_id, after)?;
    let job = store["jobs"][index].clone();
    let job_id = str_of(&job, "job_id").to_string();
    let shown: Vec<String> = job["shown"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    let kind = job["kind"].clone();
    let mut changed = Changed { job_id: job_id.clone(), ..Changed::default() };
    let words = cut(text, SIGNAL_CHARS);
    match signal {
        Signal::Iteration => {
            store["jobs"][index]["outcome"] = json!("iterated");
            changed.outcome = "iterated".into();
            return Some(changed);
        }
        Signal::Correction => {
            store["jobs"][index]["outcome"] = json!("failure");
            store["jobs"][index]["signal"] = json!({"source": source, "text": words, "at": now});
            changed.outcome = "failure".into();
            bump(store, &shown, "contradictions");
            let class = Kind::from_value(&kind);
            let id = new_id(store, "L");
            let lesson = json!({
                "id": id, "type": "lesson", "kind": kind, "request": str_of(&job, "request"),
                "text": cut(&trf!("Per {}: la persona ha corretto la consegna: «{}».", class.label(), words), TEXT_CHARS),
                "correction": words, "worked": null, "source_job": job_id, "fixed_by": null,
                "evidence": job["facts"]["evidence"], "journal": job["journal"], "created": now,
                "written_by": "host", "needs_writing": true, "confirms": 0, "contradictions": 0,
            });
            push_item(store, lesson);
            changed.created.push(id);
        }
        Signal::Confirm => {
            store["jobs"][index]["outcome"] = json!("success");
            store["jobs"][index]["signal"] = json!({"source": source, "text": words, "at": now});
            changed.outcome = "success".into();
            bump(store, &shown, "confirms");
            let facts = job["facts"].clone();
            let ran = what_ran(&facts);
            let class = Kind::from_value(&kind);
            let id = new_id(store, "R");
            let recipe = json!({
                "id": id, "type": "recipe", "kind": kind, "request": str_of(&job, "request"),
                "text": cut(&trf!("Per {}: consegna confermata dalla persona{}.", class.label(), if ran.is_empty() { String::new() } else { format!(" ({ran})") }), TEXT_CHARS),
                "steps": {"files": facts["files"], "passed": facts["passed"]}, "source_job": job_id,
                "evidence": facts["evidence"], "journal": job["journal"], "created": now,
                "written_by": "host", "needs_writing": true, "confirms": 0, "contradictions": 0,
            });
            push_item(store, recipe);
            changed.created.push(id);
            // The iteration that fixed a corrected job: its lesson learns what worked.
            if let Some(failed) = job["fix_of"].as_str().map(str::to_string) {
                for item in arr(store, "items").iter_mut() {
                    if str_of(item, "type") == "lesson" && str_of(item, "source_job") == failed && item["fixed_by"].is_null() {
                        item["fixed_by"] = json!(job_id);
                        item["worked"] = json!(ran);
                        let base = str_of(item, "text").trim_end_matches('.').to_string();
                        if !ran.is_empty() {
                            item["text"] = json!(cut(&format!("{base}. Nella correzione ha funzionato: {ran}."), TEXT_CHARS));
                        }
                        item["needs_writing"] = json!(true);
                        changed.updated.push(str_of(item, "id").to_string());
                    }
                }
            }
        }
        Signal::Unknown => return None,
    }
    Some(changed)
}

fn push_item(store: &mut Value, item: Value) {
    let items = arr(store, "items");
    items.push(item);
    let excess = items.len().saturating_sub(MAX_ITEMS);
    items.drain(..excess);
}

// Thumbs in Open WebUI --------------------------------------------------

/// Open WebUI's ratings (`feedback` rows of type `rating`) given after a pending job of the same
/// chat ended: 1 confirms, -1 corrects (with its comment or reason). Read-only, each row once.
pub fn apply_ratings(store: &mut Value, webui_db: &Path, now: i64) -> Vec<Changed> {
    let mut out = Vec::new();
    let pending: Vec<String> = store["jobs"]
        .as_array()
        .map(|jobs| jobs.iter().filter(|j| matches!(str_of(j, "outcome"), "pending" | "iterated")).map(|j| str_of(j, "chat_id").to_string()).collect())
        .unwrap_or_default();
    if pending.is_empty() || !webui_db.exists() {
        return out;
    }
    let Ok(db) = rusqlite::Connection::open_with_flags(webui_db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX) else { return out };
    let Ok(mut query) = db.prepare("SELECT id, data, meta, updated_at FROM feedback WHERE type = 'rating' ORDER BY updated_at") else { return out };
    let rows: Vec<(String, String, String, i64)> = match query.query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get::<_, Option<String>>(2)?.unwrap_or_default(), r.get(3)?))) {
        Ok(rows) => rows.flatten().collect(),
        Err(_) => return out,
    };
    for (id, data, meta, at) in rows {
        let seen = store["ratings_seen"].as_array().is_some_and(|s| s.iter().any(|x| x.as_str() == Some(&id)));
        if seen {
            continue;
        }
        let (data, meta): (Value, Value) = (serde_json::from_str(&data).unwrap_or_default(), serde_json::from_str(&meta).unwrap_or_default());
        let chat = str_of(&meta, "chat_id").to_string();
        if !pending.contains(&chat) {
            continue;
        }
        // Open WebUI writes seconds; a millisecond value is read as seconds too.
        let at = if at > 100_000_000_000 { at / 1000 } else { at };
        let rating = data["rating"].as_i64().unwrap_or(0);
        let (signal, text) = match rating {
            1 => (Signal::Confirm, tr("pollice in su").to_string()),
            -1 => {
                let words = [str_of(&data, "comment"), str_of(&data, "reason")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" — ");
                (Signal::Correction, if words.is_empty() { tr("pollice in giù").to_string() } else { words })
            }
            _ => continue,
        };
        if let Some(changed) = apply_signal(store, &chat, signal, "rating", &text, now, Some(at)) {
            arr(store, "ratings_seen").push(json!(id));
            out.push(changed);
        }
    }
    let seen = arr(store, "ratings_seen");
    let excess = seen.len().saturating_sub(500);
    seen.drain(..excess);
    out
}

// Retrieval ----------------------------------------------------------------

/// Text vectors (the embedding model), when it answers.
pub trait Embed {
    fn embed(&self, text: &str) -> Option<Vec<f32>>;
}

/// No embeddings: similarity on words.
pub struct NoEmbed;

impl Embed for NoEmbed {
    fn embed(&self, _text: &str) -> Option<Vec<f32>> {
        None
    }
}

/// Ollama's `/api/embed` with [`EMBED_MODEL`], a short wait, nothing when it does not answer.
pub struct OllamaEmbed {
    pub url: String,
    pub timeout_s: f64,
}

impl OllamaEmbed {
    pub fn from_env() -> OllamaEmbed {
        let url = crate::resident_model::Config::from_env().map(|c| c.ollama_url).unwrap_or_else(|_| earendel_address::url());
        OllamaEmbed { url, timeout_s: 4.0 }
    }
}

fn post_json(url: String, body: &Value, timeout: f64) -> Option<Value> {
    use crate::resident_model::io::{urlopen, HttpRequest, Overrides};
    let request = HttpRequest {
        url,
        method: Some("POST".into()),
        data: Some(body.to_string().into_bytes()),
        headers: vec![("Content-Type".into(), "application/json".into())],
        timeout: Some(timeout),
        as_request: false,
        read_limit: None,
    };
    let raw = urlopen(&Overrides::none(), &request).ok()?;
    serde_json::from_slice(&raw).ok()
}

impl Embed for OllamaEmbed {
    fn embed(&self, text: &str) -> Option<Vec<f32>> {
        // Opt-in until tried live: the embedding model is a second model next to the job's.
        if !std::env::var(ENV_EMBED).is_ok_and(|v| v.trim() == "1") {
            return None;
        }
        let reply = post_json(format!("{}/api/embed", self.url), &json!({"model": EMBED_MODEL, "input": cut(text, 2000), "keep_alive": "2m"}), self.timeout_s)?;
        let vector: Vec<f32> = reply["embeddings"][0].as_array()?.iter().filter_map(Value::as_f64).map(|x| x as f32).collect();
        (!vector.is_empty()).then_some(vector)
    }
}

fn cosine(a: &[f32], b: &[f32]) -> Option<f64> {
    if a.len() != b.len() || a.is_empty() {
        return None;
    }
    let (mut dot, mut na, mut nb) = (0f64, 0f64, 0f64);
    for (x, y) in a.iter().zip(b) {
        dot += (*x as f64) * (*y as f64);
        na += (*x as f64).powi(2);
        nb += (*y as f64).powi(2);
    }
    (na > 0.0 && nb > 0.0).then(|| dot / (na.sqrt() * nb.sqrt()))
}

fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    let union = a.union(b).count();
    if union == 0 {
        return 0.0;
    }
    a.intersection(b).count() as f64 / union as f64
}

/// The item's weight: the person's confirmations after it was shown raise it, corrections lower it.
pub fn weight(item: &Value) -> f64 {
    let c = item["confirms"].as_u64().unwrap_or(0) as f64;
    let x = item["contradictions"].as_u64().unwrap_or(0) as f64;
    (1.0 + c) / (1.0 + c + 2.0 * x)
}

/// How well an item fits a request: None when its type does not (another runtime, no shared
/// domain), else the domain share and the similarity of the requests, times the weight.
pub fn score(item: &Value, kind: &Kind, request_terms: &HashSet<String>, request_vector: Option<&[f32]>) -> Option<f64> {
    let class = Kind::from_value(&item["kind"]);
    if class.runtime != kind.runtime {
        return None;
    }
    let shared = class.domains.iter().filter(|d| kind.domains.contains(d)).count();
    if !class.domains.is_empty() && shared == 0 {
        return None;
    }
    let domain = if class.domains.is_empty() { 0.5 } else { shared as f64 / class.domains.len() as f64 };
    let item_vector: Option<Vec<f32>> = item["embedding"].as_array().map(|a| a.iter().filter_map(Value::as_f64).map(|x| x as f32).collect());
    let similarity = match (request_vector, item_vector.as_deref()) {
        (Some(a), Some(b)) => cosine(a, b).map(|c| ((c - 0.3) / 0.5).clamp(0.0, 1.0)),
        _ => None,
    }
    .unwrap_or_else(|| (jaccard(request_terms, &terms(str_of(item, "request"))) * 2.5).min(1.0));
    // Without a domain the requests themselves must be alike; one generic domain needs some likeness too.
    let fit = if class.domains.is_empty() {
        if similarity < 0.35 { 0.0 } else { similarity }
    } else if shared == 1 && class.domains.len() == 1 && similarity < 0.15 {
        0.0
    } else {
        0.6 * domain + 0.4 * similarity
    };
    Some(fit * weight(item))
}

/// The `<learned>` block for a job's context (at most [`BRIEF_ITEMS`]) and the ids it shows.
pub fn select(store: &Value, request: &str, runtime: &str, embed: &dyn Embed) -> (String, Vec<String>) {
    let kind = kind_of(request, runtime);
    let request_terms = terms(request);
    let items = store["items"].as_array().cloned().unwrap_or_default();
    // The type gate first: no embedding call when nothing could be shown.
    let gated: Vec<&Value> = items.iter().filter(|i| score(i, &kind, &request_terms, None).is_some()).collect();
    if gated.is_empty() {
        return (String::new(), Vec::new());
    }
    let vector = if gated.iter().any(|i| i["embedding"].is_array()) { embed.embed(request) } else { None };
    let mut scored: Vec<(f64, &Value)> =
        gated.into_iter().filter_map(|i| score(i, &kind, &request_terms, vector.as_deref()).map(|s| (s, i))).filter(|(s, _)| *s >= MIN_SCORE).collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(BRIEF_ITEMS);
    if scored.is_empty() {
        return (String::new(), Vec::new());
    }
    let mut lines = vec!["<learned note=\"What earlier jobs on this Mac taught, from the person's own feedback in the chat. Hints, not requirements: the request is authoritative.\">".to_string()];
    let mut ids = Vec::new();
    for (_, item) in scored {
        let label = if str_of(item, "type") == "lesson" { "lesson" } else { "recipe" };
        let date = day(item["created"].as_i64().unwrap_or(0));
        lines.push(format!("- {label} (job {}, {date}): {}", str_of(item, "source_job"), cut(str_of(item, "text"), TEXT_CHARS)));
        ids.push(str_of(item, "id").to_string());
    }
    lines.push("</learned>".into());
    (lines.join("\n"), ids)
}

fn day(epoch: i64) -> String {
    // Civil date from days since 1970-01-01 (UTC), Howard Hinnant's algorithm.
    let z = epoch.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// [`select`] on a person's file, remembering for the chat which items its job was shown.
pub fn brief_block(path: &Path, chat_id: &str, request: &str, runtime: &str, embed: &dyn Embed) -> String {
    if chat_id.is_empty() {
        return String::new();
    }
    let store = {
        let _guard = locked();
        load(path)
    };
    let (block, ids) = select(&store, request, runtime, embed);
    if !ids.is_empty() {
        update(path, |s| {
            if !s["shown"].is_object() {
                s["shown"] = json!({});
            }
            s["shown"][chat_id] = json!(ids);
        });
    }
    block
}

// The writer: the loaded model makes a short general rule ------------------

/// One short call on a model already loaded.
pub trait Writer {
    fn write(&self, prompt: &str) -> Option<String>;
}

pub const WRITER_INSTRUCTION: &str = "Trasforma il resoconto di un lavoro di programmazione in una regola breve e generale per richieste simili. \
Scrivi una o due frasi, al massimo 300 caratteri, nella lingua usata dalla persona. Inizia con il tipo di richiesta \
(per esempio «Per un gioco HTML con suoni:»). Indica cosa è andato storto e cosa ha funzionato, come regola applicabile da uno sviluppatore. \
Ometti nomi dei file del progetto, percorsi, dati personali e citazioni della richiesta. Rispondi solo con la regola.";
/// [`WRITER_INSTRUCTION`] in the English app: the same, with an English example.
pub const WRITER_INSTRUCTION_EN: &str = "You turn one record of a coding job into a short, general rule for similar future requests. \
Write one or two sentences, at most 300 characters, in the language of the person's words. Start with the type of request \
(for example «For an HTML game with sounds:»). Say what went wrong and what worked, as a rule a developer can apply. \
No file names of the project, no paths, no personal data, no quotes of the request. Reply with the rule only.";

fn writer_prompt(item: &Value) -> String {
    let class = Kind::from_value(&item["kind"]);
    let mut lines = vec![trf!("Tipo: {}", class.label())];
    if str_of(item, "type") == "lesson" {
        lines.push(trf!("La persona ha corretto la consegna: {}", str_of(item, "correction")));
        let worked = str_of(item, "worked");
        lines.push(if worked.is_empty() { tr("Nessuna correzione successiva è stata ancora confermata.").to_string() } else { trf!("La modifica confermata dalla persona: {}", worked) });
    } else {
        lines.push(tr("La persona ha confermato che la consegna funziona.").into());
        lines.push(trf!("Cosa è stato eseguito: {}", what_ran(&json!({"files": item["steps"]["files"], "passed": item["steps"]["passed"]}))));
    }
    lines.join("\n")
}

/// A rule the host refuses: empty, too long, a path or an address, or six words in a row of the
/// person's request (content, not a class rule).
pub fn refused(rule: &str, request: &str) -> bool {
    let rule = rule.trim();
    if rule.is_empty() || rule.chars().count() > TEXT_CHARS || rule.contains("://") || rule.contains("~/") || rule.split_whitespace().any(|w| w.starts_with('/') && w.len() > 1) {
        return true;
    }
    let shingles = |t: &str| words(t).windows(6).map(|w| w.join(" ")).collect::<HashSet<_>>();
    !shingles(rule).is_disjoint(&shingles(request))
}

/// Rewrite the items that wait for it, one model call each, while `idle()` holds. Each call holds
/// `lease` (the developer job's admission, as the skill drafts do): no job starts under it.
pub fn write_pending(path: &Path, writer: &dyn Writer, embed: &dyn Embed, idle: &dyn Fn() -> bool, lease: Option<&std::sync::Arc<tokio::sync::Mutex<()>>>) -> usize {
    let mut written = 0;
    loop {
        if !idle() {
            return written;
        }
        let _held = match lease.map(|l| l.clone().try_lock_owned()) {
            Some(Ok(guard)) => Some(guard),
            Some(Err(_)) => return written,
            None => None,
        };
        let next = {
            let _guard = locked();
            let store = load(path);
            store["items"].as_array().and_then(|items| items.iter().find(|i| i["needs_writing"] == json!(true)).cloned())
        };
        let Some(item) = next else { return written };
        let id = str_of(&item, "id").to_string();
        let rule = writer.write(&writer_prompt(&item)).map(|r| r.trim().trim_matches('"').to_string());
        let vector = embed.embed(&format!("{} {}", str_of(&item, "request"), rule.as_deref().unwrap_or(str_of(&item, "text"))));
        update(path, |s| {
            for i in arr(s, "items").iter_mut().filter(|i| str_of(i, "id") == id) {
                i["needs_writing"] = json!(false);
                if let Some(rule) = rule.as_deref().filter(|r| !refused(r, str_of(&item, "request"))) {
                    i["text"] = json!(rule);
                    i["written_by"] = json!("model");
                }
                if let Some(v) = &vector {
                    i["embedding"] = json!(v);
                }
            }
        });
        written += 1;
    }
}

/// [`Writer`] on the model Ollama holds now (never loads one): no thinking, few tokens.
pub struct LoadedModel {
    pub url: String,
}

impl Writer for LoadedModel {
    fn write(&self, prompt: &str) -> Option<String> {
        use crate::resident_model::io::{urlopen, HttpRequest, Overrides};
        let ps = urlopen(&Overrides::none(), &HttpRequest::get(format!("{}/api/ps", self.url), 3.0)).ok()?;
        let ps: Value = serde_json::from_slice(&ps).ok()?;
        let model = ps["models"].as_array()?.iter().filter_map(|m| m["name"].as_str()).find(|n| !n.contains("embed"))?.to_string();
        let body = json!({
            "model": model, "stream": false, "think": false,
            "messages": [{"role": "system", "content": crate::language::pick(WRITER_INSTRUCTION, WRITER_INSTRUCTION_EN)}, {"role": "user", "content": prompt}],
            "options": {"num_predict": WRITER_TOKENS, "temperature": 0.2},
        });
        let reply = post_json(format!("{}/api/chat", self.url), &body, WRITER_TIMEOUT_S)?;
        reply["message"]["content"].as_str().map(str::to_string)
    }
}

/// One writer thread at a time.
static WRITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Set by a new chat request or job ([`yield_writer`]): the writer stops before its next call.
static YIELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The person is back: the writer makes no further call (one in flight ends within its timeout).
pub fn yield_writer() {
    YIELD.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Start the writer on its own thread: waits up to ten minutes for the person to have nothing
/// active, then writes what waits. Never blocks the caller.
pub fn spawn_writer(path: PathBuf, idle: Box<dyn Fn() -> bool + Send>, lease: Option<std::sync::Arc<tokio::sync::Mutex<()>>>) {
    use std::sync::atomic::Ordering;
    if WRITING.swap(true, Ordering::SeqCst) {
        return;
    }
    let idle = move || !YIELD.load(Ordering::SeqCst) && idle();
    std::thread::spawn(move || {
        let url = crate::resident_model::Config::from_env().map(|c| c.ollama_url).unwrap_or_else(|_| earendel_address::url());
        let writer = LoadedModel { url };
        let embed = OllamaEmbed::from_env();
        let start = std::time::Instant::now();
        YIELD.store(false, Ordering::SeqCst);
        while start.elapsed().as_secs() < 600 {
            if idle() {
                // Settle a little: the person may send the next message right away.
                std::thread::sleep(std::time::Duration::from_secs(20));
                if idle() {
                    write_pending(&path, &writer, &embed, &idle, lease.as_ref());
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
        WRITING.store(false, Ordering::SeqCst);
    });
}

// The Memoria page ----------------------------------------------------------

fn page_item(item: &Value) -> Value {
    let class = Kind::from_value(&item["kind"]);
    json!({
        "id": item["id"], "type": item["type"], "text": item["text"], "kind": class.label(),
        "source_job": item["source_job"], "fixed_by": item["fixed_by"], "created": item["created"],
        "confirms": item["confirms"], "contradictions": item["contradictions"], "written_by": item["written_by"],
        "evidence": item["evidence"],
    })
}

fn page(store: &Value) -> Value {
    let items: Vec<Value> = store["items"].as_array().map(|a| a.iter().rev().map(page_item).collect()).unwrap_or_default();
    let jobs = store["jobs"].as_array().cloned().unwrap_or_default();
    let count = |o: &str| jobs.iter().filter(|j| str_of(j, "outcome") == o).count();
    json!({"items": items, "jobs": {"total": jobs.len(), "success": count("success"), "failure": count("failure"), "pending": count("pending") + count("iterated")}})
}

/// `GET ROUTE` and `DELETE ROUTE/<id>` for the signed-in person's file.
pub fn answer(path: &Path, method: &str, route: &str) -> (i64, Value) {
    let rest = route.strip_prefix(ROUTE).unwrap_or(route);
    match (method, rest) {
        ("GET", "") | ("GET", "/") => {
            let _guard = locked();
            (200, page(&load(path)))
        }
        ("DELETE", id) if id.starts_with('/') && id.len() > 1 => {
            let id = id[1..].to_string();
            let removed = update(path, |s| {
                let items = arr(s, "items");
                let before = items.len();
                items.retain(|i| str_of(i, "id") != id);
                let removed = items.len() != before;
                if let Some(shown) = s["shown"].as_object_mut() {
                    for ids in shown.values_mut() {
                        if let Some(a) = ids.as_array_mut() {
                            a.retain(|x| x.as_str() != Some(&id));
                        }
                    }
                }
                removed
            });
            if removed {
                let _guard = locked();
                (200, page(&load(path)))
            } else {
                (404, json!({"reason": "not_found"}))
            }
        }
        _ => (404, json!({"reason": "not_found"})),
    }
}

/// Whether a route is this page's.
pub fn is_route(route: &str) -> bool {
    route == ROUTE || route.starts_with(&format!("{ROUTE}/"))
}

// The host's hooks ------------------------------------------------------------

/// Learning is on unless the person or the human test gate turned it off (the same switch as the
/// learned skills: `skill_learning: false`, `EARENDEL_SKILL_LEARNING=0`).
pub fn enabled(scripts: &Path) -> bool {
    let ctx = crate::developer_runtime::learn::native::ctx(scripts);
    earendel_core::developer_skill_learning::enabled(&ctx).unwrap_or(false)
}

/// The file that holds a chat's jobs (each person's file names the chats of their jobs).
pub fn path_for_chat(chat_id: &str) -> Option<PathBuf> {
    if chat_id.is_empty() {
        return None;
    }
    let _guard = locked();
    let entries = std::fs::read_dir(dir()).ok()?;
    entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).find(|p| {
        load(p)["jobs"].as_array().is_some_and(|jobs| jobs.iter().any(|j| str_of(j, "chat_id") == chat_id))
    })
}

/// At a native job's end: its record, with the facts of its journal. Never fails the job.
pub fn record_finished(scripts: &Path, root: &Path, job: Finished, idle: Box<dyn Fn() -> bool + Send>, lease: Option<std::sync::Arc<tokio::sync::Mutex<()>>>) {
    if job.chat_id.is_empty() || !delivered(&job) || !enabled(scripts) {
        return;
    }
    let Some(path) = path_for_workspace(root) else { return };
    let facts = job.journal.as_deref().map(facts_of_journal).unwrap_or_else(|| json!({}));
    let waiting = update(&path, |s| {
        after_job(s, &job, facts);
        s["items"].as_array().is_some_and(|items| items.iter().any(|i| i["needs_writing"] == json!(true)))
    });
    // Rules the person's last signal left to write: now, while nothing of theirs runs.
    if waiting {
        spawn_writer(path, idle, lease);
    }
}

/// A job that delivered something the person can judge: not a clarifying question, not cancelled,
/// not an internal error (the person's answer to those is about something else).
pub fn delivered(job: &Finished) -> bool {
    !matches!(job.reason.as_str(), "needs_clarification" | "cancelled" | "error")
}

/// The job's `<learned>` context block ("" when nothing fits or learning is off).
pub fn job_context(scripts: &Path, root: &Path, chat_id: &str, request: &str, runtime: &str) -> String {
    if chat_id.is_empty() || !enabled(scripts) {
        return String::new();
    }
    let Some(path) = path_for_workspace(root) else { return String::new() };
    brief_block(&path, chat_id, request, runtime, &OllamaEmbed::from_env())
}

/// The Open WebUI database the host reads (read-only), as session search does.
pub fn webui_db() -> PathBuf {
    crate::session_search::Sources::from_env().webui_db
}

/// The person wrote in a chat (or rated in it): the outcome of that chat's last job, and the
/// writer started for what it created. `idle` says the person has nothing active.
pub fn person_spoke(scripts: &Path, chat_id: &str, text: &str, idle: Box<dyn Fn() -> bool + Send>, lease: Option<std::sync::Arc<tokio::sync::Mutex<()>>>) -> Spoke {
    if chat_id.is_empty() || !enabled(scripts) {
        return Spoke::default();
    }
    let Some(path) = path_for_chat(chat_id) else { return Spoke::default() };
    let ctx = crate::developer_runtime::learn::native::ctx(scripts);
    let spoke = spoke_at(&path, &ctx, &webui_db(), chat_id, text, now_s());
    if spoke.changed.iter().any(|c| !c.created.is_empty() || !c.updated.is_empty()) {
        spawn_writer(path, idle, lease);
    }
    spoke
}

/// [`person_spoke`] on the person's file `path` and the learned skills of `ctx`: the outcomes, and
/// each job the person decided passed to `developer_skill_learning::person_outcome`.
pub fn spoke_at(path: &Path, ctx: &earendel_core::developer_skill_learning::Ctx, webui_db: &Path, chat_id: &str, text: &str, now: i64) -> Spoke {
    let (changed, skills) = update(path, |s| {
        let mut changed = apply_ratings(s, webui_db, now);
        let mut skills: Vec<(String, bool)> = changed.iter().filter(|c| matches!(c.outcome.as_str(), "success" | "failure")).map(|c| (c.job_id.clone(), c.outcome == "success")).collect();
        skills.extend(skill_outcome(s, chat_id, text));
        changed.extend(on_message(s, chat_id, text, now));
        (changed, skills)
    });
    let skills_queued = skills
        .iter()
        .filter(|(job, ok)| earendel_core::developer_skill_learning::person_outcome(ctx, job, *ok).is_ok_and(|r| r["outcome"] == "queued"))
        .count();
    Spoke { changed, skills_queued }
}

/// What [`person_spoke`] did: the outcomes recorded, and how many jobs it queued for a learned skill
/// (the caller starts the skill drain for them).
#[derive(Debug, Default)]
pub struct Spoke {
    pub changed: Vec<Changed>,
    pub skills_queued: usize,
}

/// The page's answer, after reading the thumbs given since the last look.
pub fn page_answer(path: &Path, method: &str, route: &str) -> (i64, Value) {
    if method == "GET" && path.exists() {
        let db = webui_db();
        update(path, |s| apply_ratings(s, &db, now_s()));
    }
    answer(path, method, route)
}

#[cfg(test)]
#[path = "lessons_tests.rs"]
mod tests;
