//! Port of `developer_brief`: spec first (M1.8), a structured brief before any project code.
//!
//! The first step of a project job turns the person's request into a brief: goal, numbered
//! requirements, interfaces, constraints, acceptance checks and open questions. The original
//! request is never replaced: the developer and the reviewer read both, and the request stays
//! authoritative. The chat shows "Ecco cosa preparo: …". When an open question would change what
//! gets built and has no reasonable default, the job asks before writing code; every other gap
//! gets a stated default.
//!
//! One local-model call with structured output, on the job's model. If it fails or times out the
//! job continues from the request alone: the brief helps, it never blocks.
//!
//! The brief contradicted the request in all three runs of Claude inside Earendel (2026-10-25): a
//! reworded record numbering, a typo in an exact header, defaults the request ruled out, a constraint
//! cut at the schema's length limit, cargo commands where there is no Cargo. So the host then drops
//! what it can prove wrong (sanitize) and asks the model once to point at items that contradict the
//! request (check_brief); every dropped item is recorded. The request is shown first anyway.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use earendel_core::developer_context::pyobj;
use earendel_core::py::truthy;
use pycompat::json::Dumps;
use pycompat::text;
use serde_json::{json, Map, Value};

use crate::pyshared::{pyv, Chat, ChatCall, PyFail};

/// Medium writes about 8 tokens/s (LEARNINGS 2026-10-16). Briefs measured 2,000-2,600 tokens without
/// reasoning. The brief, its split retry and its check ask for no thinking (`think: false`, the model's
/// lowest level; Inkling 2 Mini still writes a little at «none»), and that counted against the old 3,000.
/// Since 2026-11-29 (founder: no cap cuts a slow model) a brief may write the model's served context, in
/// the time of a full-length turn at 8 tokens/s.
pub const SLOWEST_TOKENS_PER_S: i64 = 8;
pub const BRIEF_TOKENS: i64 = crate::developer_tools::ACTOR_OUTPUT_TOKENS;
pub const BRIEF_LIMIT_S: i64 = BRIEF_TOKENS / SLOWEST_TOKENS_PER_S + 120;
/// Reasoning allowed before the brief's (and its check's) JSON answer, in tokens. Not a cap on the
/// answer, which may still use the served context: a model that reasons at its lowest level (Inkling 2
/// Mini «none») is moved on to its answer instead of deliberating without end. RC7 b15 on the 64 GB M2
/// (2026-12-03): 31 minutes of brief reasoning, no answer; replayed, the b13 text answered after 4,848
/// tokens (about 3,000 of them reasoning) and the b15 text answered after 5,484 with this allowance.
pub const BRIEF_THINK_TOKENS: u32 = 4096;
pub const MAX_ITEMS: usize = 30;
/// An item the model wrote up to this length was cut by the schema mid-word (run 2: "forbids 'e").
pub const ITEM_CHARS: usize = 600;
pub const CHECK_TOKENS: i64 = crate::developer_tools::ACTOR_OUTPUT_TOKENS;
pub const CHECK_LIMIT_S: i64 = CHECK_TOKENS / SLOWEST_TOKENS_PER_S + 120;
pub const CHECK_MAX_FLAGGED: usize = 3;

pub const BRIEF_INSTRUCTION: &str = include_str!("../texts/brief_instruction.txt");

pub const CHECK_INSTRUCTION: &str = include_str!("../texts/brief_check_instruction.txt");

pub fn check_schema() -> &'static Value {
    static CELL: OnceLock<Value> = OnceLock::new();
    CELL.get_or_init(|| serde_json::from_str(include_str!("../texts/brief_check_schema.json")).expect("embedded schema"))
}

pub fn brief_schema() -> &'static Value {
    static CELL: OnceLock<Value> = OnceLock::new();
    CELL.get_or_init(|| serde_json::from_str(include_str!("../texts/brief_schema.json")).expect("embedded schema"))
}

/// `ENVIRONMENT`: defaults shown to the user must be buildable here.
pub const ENVIRONMENT: [(&str, &str); 5] = [
    ("rust", include_str!("../texts/brief_environment_rust.txt")),
    ("python", include_str!("../texts/brief_environment_python.txt")),
    ("node", include_str!("../texts/brief_environment_node.txt")),
    ("shell", include_str!("../texts/brief_environment_shell.txt")),
    ("generic", "Respect the requested platform, interface and existing project conventions. When implementation is open, choose the language and project structure that fit the task and available tools."),
];

/// What the brief reads at the open level for these runtimes (the shell's text is the same at every level).
pub const OPEN_ENVIRONMENT: [(&str, &str); 3] = [
    ("rust", "Rust: a Cargo package (Cargo.toml, the program in src/main.rs, the standard library first, crates with cargo add NAME), tested with cargo test; the user runs it as cargo run -- ARGS. When the request asks for one main.rs, that one file compiled by rustc into build/app (build/app ARGS). A window app on the Mac is one main.rs using the host's built-in macOS module (window, drawing, keys and the features it documents), or a Cargo package with a GUI crate (eframe, egui, macroquad) when the request names one."),
    ("python", "Python 3 standard library first; libraries (numpy, pandas, requests, flask…) with pip install in the project's venv (python3 -m venv .venv), named in requirements.txt. The user runs it as python3 main.py ARGS."),
    ("node", "Node.js built-in modules first; packages (express, ws, commander, jest, vitest…) with npm install when the request names them or needs them, in package.json. The user runs it as node main.js ARGS."),
];

fn environment_for(request: &Value, runtime: &Value) -> &'static str {
    let named = request.as_str().and_then(crate::static_delivery::format);
    // `html` as the runtime: the contract chose a page for a request that names no technology.
    match named.or((runtime.as_str() == Some("html")).then_some("html")) {
        Some("html") => "Deliver the HTML itself in the project source tree. The person opens the page directly in a browser. The host opens it with check_web.",
        Some(_) => "Deliver the requested data or text file directly in the project source tree. The host reads the delivered file.",
        None => ENVIRONMENT.iter().find(|(name, _)| Some(*name) == runtime.as_str()).map_or("", |(_, text)| *text),
    }
}

/// `environment` with what the offline mirror lacks right now for `runtime`, read in `mirror`
/// ([`earendel_sandbox::offline::missing_libraries`]: which libraries, why, what to use instead).
/// Live, 2026-11-26: the node text promised express and vitest while only the Python wheels had
/// arrived, and a job searched the disk for them for its whole budget.
pub fn with_mirror_note(environment: &str, runtime: &Value, mirror: Option<&std::path::Path>) -> String {
    match (runtime.as_str(), mirror) {
        (Some(rt), Some(dir)) if !environment.is_empty() => match earendel_sandbox::offline::missing_libraries(dir, rt) {
            Some(note) => format!("{environment} {note}"),
            None => environment.to_string(),
        },
        _ => environment.to_string(),
    }
}

/// Both brief calls see the same workspace. Reading the package mirror is a fenced operation.
fn job_environment(request: &Value, runtime: &Value, open: bool) -> String {
    let environment = environment_for(request, runtime);
    if !open {
        return with_mirror_note(environment, runtime, mirror_now().as_deref());
    }
    if request.as_str().is_some_and(|r| earendel_core::developer_intent::asks_for_window(r) && pycompat::pyre!(r"\b(?:swift|swiftui)\b", pycompat::re::I).is_search(r)) {
        return "A native Swift window app on the Mac. Build the Swift sources with swift build or swiftc and keep a project launcher when the runtime checks require one.".to_string();
    }
    if request.as_str().and_then(crate::static_delivery::format).is_none() {
        if let Some((_, open_text)) = OPEN_ENVIRONMENT.iter().find(|(name, _)| Some(*name) == runtime.as_str()) {
            return (*open_text).to_string();
        }
    }
    environment.to_string()
}

/// The mirror a job reads now; none in a test that did not name one (`EARENDEL_TEST_ISOLATION`
/// without `EARENDEL_OFFLINE_PACKAGES`), so a brief's text never depends on the Mac it runs on.
fn mirror_now() -> Option<std::path::PathBuf> {
    let named = std::env::var_os("EARENDEL_OFFLINE_PACKAGES").is_some_and(|v| !v.is_empty());
    if std::env::var_os("EARENDEL_TEST_ISOLATION").is_some() && !named {
        return None;
    }
    Some(earendel_sandbox::toolchains::mirror_dir())
}

const ITALIAN: [&str; 23] = [
    "che", "il", "la", "di", "per", "con", "una", "un", "mi", "non", "voglio", "deve", "gli", "dei", "delle", "nella",
    "sono", "fammi", "scrivi", "serve", "cartella", "quando", "anche",
];
const ENGLISH: [&str; 20] = [
    "the", "and", "with", "that", "for", "should", "must", "write", "want", "need", "from", "each", "when", "into",
    "which", "file", "make", "build", "this", "every",
];

/// The language the person wrote in (2026-10-20: Heavy answered Italian requests in English
/// although the prompt said "the language of the request"; naming it is followed far better).
pub fn request_language(text: &Value) -> Option<&'static str> {
    let lowered = text::lower(&pyv::fstr(text));
    let words: Vec<&str> = pycompat::pyre!(r"[a-zàèéìòù]+").finditer(&lowered).iter().map(|m| m.as_str()).collect();
    let scores = [
        ("Italian", words.iter().filter(|w| ITALIAN.contains(w)).count()),
        ("English", words.iter().filter(|w| ENGLISH.contains(w)).count()),
    ];
    // max() keeps the first of equal scores, as Python's max does.
    let (best, top) = scores.iter().fold(scores[0], |best, &item| if item.1 > best.1 { item } else { best });
    let low = scores.iter().map(|s| s.1).min().unwrap_or(0);
    // scores[best] > 1.5 * min(...), in integers.
    if top >= 3 && 2 * top > 3 * low {
        Some(best)
    } else {
        None
    }
}

/// The language the brief's working fields (goal, requirements, interfaces…) are written in:
/// `written` (`EARENDEL_BRIEF_LANGUAGE`), English when unset.
fn brief_language(written: Option<&str>) -> &str {
    written.filter(|w| !w.is_empty()).unwrap_or("English")
}

/// Whether the person can read the brief's working fields: only when the brief is written in the
/// request's language. Otherwise only its summary and questions are theirs (`brief_messages_with`).
pub fn readable_by_person(request: &Value) -> bool {
    let written = std::env::var("EARENDEL_BRIEF_LANGUAGE").ok();
    readable_by_person_with(request, written.as_deref())
}

pub fn readable_by_person_with(request: &Value, written: Option<&str>) -> bool {
    request_language(request) == Some(brief_language(written))
}

/// `brief_messages(request, runtime, files)`, reading `EARENDEL_BRIEF_LANGUAGE` from the
/// environment, which lets the bench compare another language than English.
pub fn brief_messages(request: &Value, runtime: &Value, files: &Value) -> Result<Value, PyFail> {
    let written = std::env::var("EARENDEL_BRIEF_LANGUAGE").ok();
    brief_messages_with(request, runtime, files, written.as_deref())
}

/// files: [(path, first lines)] of the files attached to the request (M1.13), or None.
/// `written`: the value of `EARENDEL_BRIEF_LANGUAGE`.
pub fn brief_messages_with(request: &Value, runtime: &Value, files: &Value, written: Option<&str>) -> Result<Value, PyFail> {
    brief_messages_for(request, runtime, files, written, false)
}

/// [`brief_messages_with`] for a job whose terminal is `open`: the environment says libraries missing
/// from the mirror can be downloaded (audit 2026-11-29: it said only the offline mirror).
pub fn brief_messages_for(request: &Value, runtime: &Value, files: &Value, written: Option<&str>, open: bool) -> Result<Value, PyFail> {
    // Defaults shown to the user must be buildable here (2026-10-20: a brief promised egui).
    // The open terminal is the Mac's own (founder decision 2026-11-30): libraries install with the
    // ordinary commands, and the brief reads nothing of the local package copy.
    let mut environment = job_environment(request, runtime, open);
    let language = request_language(request);
    // The brief guides the work in English, whatever the person's language: on Italian requests it passed
    // 2 of 3 comparable bench pairs where the Italian brief passed none, and did not invent a rule the
    // Italian one did (2026-10-25). What the person reads (summary, questions) stays in their language.
    // EARENDEL_BRIEF_LANGUAGE lets the bench compare another language.
    let written = brief_language(written);
    match language {
        Some(language) if written == language => {
            environment += &format!(" The person writes in {language}: write every field of the brief in {language}.");
        }
        _ => {
            let language = language.unwrap_or("the language of the request");
            environment += &format!(
                " The person writes in {language}: write the brief in {written}, except the summary and the open \
                 questions (question and default) in {language}: those are shown to the person."
            );
        }
    }
    let mut attached = String::new();
    if truthy(files) {
        let mut entries = Vec::new();
        for item in pyv::iter(files)? {
            let parts = pyv::iter(&item)?;
            if parts.len() != 2 {
                return Err(PyFail::raise("ValueError", unpack_message(parts.len())));
            }
            entries.push(format!("{}, first lines:\n{}", pyv::fstr(&parts[0]), pyv::fstr(&parts[1])));
        }
        attached = "\n<attached_files note=\"The user's real files; the program reads them.\">\n".to_string()
            + &entries.join("\n")
            + "\n</attached_files>";
    }
    let mut user = format!("{}\n<runtime>{}</runtime>", earendel_core::developer_intent::model_request_section(&pyv::fstr(request)), pyv::fstr(runtime));
    if !environment.is_empty() {
        user += &format!("\n<environment>{environment} Every default you choose must fit this environment.</environment>");
    }
    user += &attached;
    let instruction = if open { OPEN_BRIEF_PASSAGES.iter().fold(BRIEF_INSTRUCTION.to_string(), |text, (fenced, opened)| text.replace(fenced, opened)) } else { BRIEF_INSTRUCTION.to_string() };
    Ok(json!([{"role": "system", "content": instruction}, {"role": "user", "content": user}]))
}

/// The (fenced, open) passages of [`BRIEF_INSTRUCTION`] the open terminal's brief swaps (2026-11-30).
pub const OPEN_BRIEF_PASSAGES: [(&str, &str); 2] = [
    ("it runs offline on a Mac (no network; libraries only\n  as the environment says);", "it runs on the person's Mac (libraries as the\n  environment says);"),
    ("it installs from the offline mirror; otherwise unittest)", "it is installed with pip; otherwise unittest)"),
];

fn unpack_message(n: usize) -> String {
    if n > 2 {
        "too many values to unpack (expected 2)".into()
    } else {
        format!("not enough values to unpack (expected 2, got {n})")
    }
}

fn invalid() -> PyFail {
    PyFail::raise("ValueError", "invalid_brief")
}

/// `text(item, limit)`: the stripped, cut string, or None for a non-string.
fn clean(item: &Value, limit: usize) -> Value {
    match item.as_str() {
        Some(s) => Value::String(text::head(text::strip(s), limit).to_string()),
        None => match pyobj::py_str(item) {
            // A str with lone surrogates (bridge only): strip and cut code points.
            Some(s) => {
                let units = s.units();
                let is_space = |u: &u32| char::from_u32(*u).is_some_and(text::is_space);
                let start = units.iter().position(|u| !is_space(u)).unwrap_or(units.len());
                let end = units.iter().rposition(|u| !is_space(u)).map(|i| i + 1).unwrap_or(start);
                let cut: Vec<u32> = units[start..end].iter().take(limit).copied().collect();
                pyobj::units_value(cut)
            }
            None => Value::Null,
        },
    }
}

/// A complete brief with clean strings, or ValueError('invalid_brief').
pub fn validate(value: &Value) -> Result<Value, PyFail> {
    if !pyobj::is_dict(value) {
        return Err(invalid());
    }
    let get = |key: &str| -> Value { pyv::get_or_null(value, key).cloned().unwrap_or(Value::Null) };
    let mut brief = Map::new();
    brief.insert("goal".into(), clean(&get("goal"), 400));
    let summary = clean(&get("summary"), 600);
    if truthy(&summary) {
        brief.insert("summary".into(), summary);
    }
    for (key, limit) in [("requirements", MAX_ITEMS), ("interfaces", 12), ("constraints", 12), ("acceptance", 12)] {
        let Value::Array(items) = get(key) else { return Err(invalid()) };
        let kept: Vec<Value> = items.iter().take(limit).map(|item| clean(item, ITEM_CHARS)).filter(truthy).collect();
        brief.insert(key.into(), Value::Array(kept));
    }
    let Value::Array(questions) = get("open_questions") else { return Err(invalid()) };
    let mut asked = Vec::new();
    for q in questions.iter().take(5) {
        if !pyobj::is_dict(q) {
            continue;
        }
        let field = |key: &str| pyv::get_or_null(q, key).cloned().unwrap_or(Value::Null);
        let question = clean(&field("question"), 300);
        if !truthy(&question) {
            continue;
        }
        let default = clean(&field("default"), 300);
        asked.push(json!({
            "question": question,
            "changes_result": field("changes_result") == Value::Bool(true),
            "default": if truthy(&default) { default } else { json!("") },
        }));
    }
    brief.insert("open_questions".into(), Value::Array(asked));
    // A numeric target no code can guarantee (live test 2026-10-30: "vincere nel 99%" against a person).
    let mut targets = Vec::new();
    if let Value::Array(items) = get("targets") {
        for t in items.iter().take(4) {
            if !pyobj::is_dict(t) {
                continue;
            }
            let field = |key: &str| pyv::get_or_null(t, key).cloned().unwrap_or(Value::Null);
            let asked = clean(&field("asked"), 300);
            if !truthy(&asked) {
                continue;
            }
            let (why, measure) = (clean(&field("why"), 300), clean(&field("measure"), 300));
            targets.push(json!({
                "asked": asked,
                "feasible": field("feasible") == Value::Bool(true),
                "why": if truthy(&why) { why } else { json!("") },
                "measure": if truthy(&measure) { measure } else { json!("") },
            }));
        }
    }
    brief.insert("targets".into(), Value::Array(targets));
    // Independent pieces of the work (builder subagents, 2026-10-30): kept only when each has a goal
    // and files, and only when there are two or more.
    let mut parts = Vec::new();
    if let Value::Array(items) = get("parts") {
        for part in items.iter().take(4) {
            if !pyobj::is_dict(part) {
                continue;
            }
            let field = |key: &str| pyv::get_or_null(part, key).cloned().unwrap_or(Value::Null);
            let goal = clean(&field("goal"), 300);
            let files: Vec<Value> = match field("files") {
                Value::Array(files) => files.iter().take(10).map(|f| clean(f, 120)).filter(truthy).collect(),
                _ => Vec::new(),
            };
            if !truthy(&goal) || files.is_empty() {
                continue;
            }
            let check = clean(&field("check"), 200);
            parts.push(json!({"goal": goal, "files": files, "check": if truthy(&check) { check } else { json!("") }}));
        }
    }
    if parts.len() >= 2 {
        brief.insert("parts".into(), Value::Array(parts));
    }
    if !truthy(&brief["goal"]) || !truthy(&brief["requirements"]) {
        return Err(invalid());
    }
    Ok(Value::Object(brief))
}

/// Programs that do not exist in the environment of each runtime (the brief wrote `cargo run` in runs 1, 1b, 2).
fn unavailable() -> &'static pycompat::re::Re {
    pycompat::pyre!(r"\b(cargo|Cargo\.toml|npm|npx|yarn|pip3?|pipenv|poetry|brew|apt(-get)?|docker)\b")
}

fn quoted_re() -> &'static pycompat::re::Re {
    pycompat::pyre!("'([^'\\n]{4,})'|\"([^\"\\n]{4,})\"|`([^`\\n]{4,})`|\u{201c}([^\u{201d}\\n]{4,})\u{201d}")
}

const FIELDS: [(&str, &str); 4] = [("requirements", "R"), ("interfaces", "I"), ("constraints", "C"), ("acceptance", "A")];

/// `json.loads(json.dumps(value))`: a deep copy with tuples as lists.
fn deep_copy(value: &Value) -> Value {
    pyv::json_ready(value)
}

fn compact(t: &str) -> String {
    pycompat::pyre!(r"\s+").sub("", &t.replace("\\t", "\t").replace("\\n", "\n"), 0)
}

/// `str.isspace()` of one character.
fn is_space(c: char) -> bool {
    text::is_space(c)
}

/// Quoted exact texts that differ from the request only in white space get the request's own text
/// (runs 1 and 1b: the header 'gruppo\\tconteggio\\t somma\\tmedia' had an extra space).
fn repair_literals(item: &str, request: &str) -> String {
    let chars: Vec<char> = request.chars().collect();
    let kept: Vec<(char, usize)> = chars.iter().enumerate().filter(|(_, c)| !is_space(**c)).map(|(i, c)| (*c, i)).collect();
    let flat: String = kept.iter().map(|(c, _)| *c).collect();
    let mut repaired = item.to_string();
    for found in quoted_re().finditer(item) {
        let Some(quoted) = (1..=4).find_map(|g| found.group(g)) else { continue };
        let plain = quoted.replace("\\t", "\t").replace("\\n", "\n");
        let wanted = compact(quoted);
        if request.contains(&plain) || text::len(&wanted) < 6 || flat.matches(wanted.as_str()).count() != 1 {
            continue;
        }
        let byte = flat.find(wanted.as_str()).expect("counted once");
        let at = flat[..byte].chars().count();
        let (start, end) = (kept[at].1, kept[at + text::len(&wanted) - 1].1 + 1);
        let mut original: String = chars[start..end].iter().collect();
        if original == plain {
            continue;
        }
        if quoted.contains("\\t") || quoted.contains("\\n") {
            original = original.replace('\t', "\\t").replace('\n', "\\n");
        }
        repaired = repaired.replacen(quoted, &original, 1);
    }
    repaired
}

fn not_str(v: &Value, what: &str) -> PyFail {
    PyFail::raise("TypeError", format!("{what}, not '{}'", pyv::type_name(v)))
}

/// `brief.get(field, [])` iterated.
fn field_items(brief: &Value, field: &str) -> Result<Vec<Value>, PyFail> {
    match pyv::get(brief, field)? {
        Some(v) => pyv::iter(v),
        None => Ok(Vec::new()),
    }
}

/// (brief, dropped): items the host can prove wrong are removed or repaired, each one recorded.
pub fn sanitize(brief: &Value, request: &Value, runtime: &Value) -> Result<(Value, Vec<Value>), PyFail> {
    sanitize_for(brief, request, runtime, false)
}

/// The fenced tool list applies only there. An open job discovers its tools on the Mac.
pub fn sanitize_for(brief: &Value, request: &Value, _runtime: &Value, open: bool) -> Result<(Value, Vec<Value>), PyFail> {
    let mut brief = deep_copy(brief);
    let mut dropped: Vec<Value> = Vec::new();
    let request = request.as_str().ok_or_else(|| not_str(request, "expected string or bytes-like object, got"))?;
    let asked: BTreeSet<String> = unavailable().finditer(request).iter().filter_map(|m| m.group(1)).map(text::lower).collect();
    let clean = |field: &str, item: &Value, dropped: &mut Vec<Value>| -> Result<Value, PyFail> {
        let Some(t) = item.as_str() else {
            return Err(PyFail::raise("TypeError", format!("object of type '{}' has no len()", pyv::type_name(item))));
        };
        if text::len(t) >= ITEM_CHARS {
            dropped.push(json!({"field": field, "item": t, "why": "cut_at_limit"}));
            return Ok(Value::Null);
        }
        if !open {
            let tools: BTreeSet<String> = unavailable().finditer(t).iter().filter_map(|m| m.group(1))
                .filter(|name| !asked.contains(&text::lower(name))).map(str::to_string).collect();
            if !tools.is_empty() {
                dropped.push(json!({"field": field, "item": t, "why": "unavailable_tool", "tools": tools.into_iter().collect::<Vec<_>>()}));
                return Ok(Value::Null);
            }
        }
        let repaired = repair_literals(t, request);
        if repaired != t {
            dropped.push(json!({"field": field, "item": t, "why": "literal_repaired", "now": repaired}));
        }
        Ok(Value::String(repaired))
    };
    for (field, _) in FIELDS {
        let mut kept = Vec::new();
        for item in field_items(&brief, field)? {
            let cleaned = clean(field, &item, &mut dropped)?;
            if truthy(&cleaned) {
                kept.push(cleaned);
            }
        }
        match brief.as_object_mut() {
            Some(m) => {
                m.insert(field.into(), Value::Array(kept));
            }
            None => return Err(PyFail::raise("TypeError", "'list' object does not support item assignment")),
        }
    }
    let questions = field_items(&brief, "open_questions")?;
    let mut changed = Vec::new();
    for mut question in questions {
        if truthy(pyv::get_or_null(&question, "default")?) {
            let cleaned = clean("default", &question["default"].clone(), &mut dropped)?;
            question["default"] = if truthy(&cleaned) { cleaned } else { json!("") };
        }
        changed.push(question);
    }
    // The questions are changed in place: a list keeps its items, anything else stays as it was.
    if brief.get("open_questions").is_some_and(Value::is_array) {
        brief["open_questions"] = Value::Array(changed);
    }
    Ok((brief, dropped))
}

/// {'R1': text, ..., 'D1': default} as the contradiction check reads them.
pub fn numbered_items(brief: &Value) -> Result<Map<String, Value>, PyFail> {
    let mut numbered = Map::new();
    for (field, prefix) in FIELDS {
        for (index, t) in field_items(brief, field)?.into_iter().enumerate() {
            numbered.insert(format!("{prefix}{}", index + 1), t);
        }
    }
    let mut index = 0;
    for q in field_items(brief, "open_questions")? {
        if truthy(pyv::get_or_null(&q, "default")?) {
            index += 1;
            numbered.insert(format!("D{index}"), pyv::idx(&q, "default")?.clone());
        }
    }
    Ok(numbered)
}

pub fn check_messages(request: &Value, brief: &Value, runtime: &Value) -> Result<Value, PyFail> {
    check_messages_for(request, brief, runtime, false)
}

fn check_messages_for(request: &Value, brief: &Value, runtime: &Value, open: bool) -> Result<Value, PyFail> {
    let rows: Vec<String> = numbered_items(brief)?.iter().map(|(key, t)| format!("{key}. {}", pyv::fstr(t))).collect();
    let environment = job_environment(request, runtime, open);
    let mut user = format!("{}\n", earendel_core::developer_intent::model_request_section(&pyv::fstr(request)));
    if !environment.is_empty() {
        user += &format!("<environment>{environment}</environment>\n");
    }
    user += &format!("<brief_items>\n{}\n</brief_items>", rows.join("\n"));
    Ok(json!([{"role": "system", "content": CHECK_INSTRUCTION}, {"role": "user", "content": user}]))
}

/// The check's quote is the request's own text (white space and quote marks aside), as the
/// reviewer's quotes must be: a paraphrase is the model's opinion, not the request.
fn quoted_from(request: &str, says: &str) -> bool {
    let strip = |t: &str| text::lower(&pycompat::pyre!("[\\s\"'\u{201c}\u{201d}\u{ab}\u{bb}`]+").sub("", t, 0));
    let quote = strip(says);
    text::len(&quote) >= 8 && strip(request).contains(&quote)
}

/// `says[:300]`.
fn head_300(says: &Value) -> Result<Value, PyFail> {
    match says {
        Value::String(t) => Ok(json!(text::head(t, 300))),
        Value::Array(items) => Ok(Value::Array(items.iter().take(300).cloned().collect())),
        _ => Err(PyFail::raise("TypeError", format!("'{}' object is not subscriptable", pyv::type_name(says)))),
    }
}

/// `min(timeout, limit)`: the first unless the second compares strictly smaller.
fn py_min(timeout: &Value, limit: i64) -> Value {
    match timeout.as_f64() {
        Some(t) if (limit as f64) < t => json!(limit),
        _ => timeout.clone(),
    }
}

/// (brief, dropped): one structured call names the items that contradict the request, quoting it;
/// an item is removed only when the quote is really in the request. Replayed on the recorded briefs
/// (2026-10-25): without the quote rule Heavy dropped two environment rules on a paraphrase; with it,
/// Heavy drops the reworded record numbering (3/3) and one default, Medium nothing. Thinking with the
/// schema timed out or broke the JSON.
pub async fn check_brief(model: &Value, request: &Value, brief: &Value, chat: &dyn Chat, timeout: &Value, runtime: &Value) -> Result<(Value, Vec<Value>), PyFail> {
    check_brief_for(model, request, brief, chat, timeout, runtime, false).await
}

async fn check_brief_for(model: &Value, request: &Value, brief: &Value, chat: &dyn Chat, timeout: &Value, runtime: &Value, open: bool) -> Result<(Value, Vec<Value>), PyFail> {
    let numbered = numbered_items(brief)?;
    // No semantic comparison is needed if every claim is the entire request verbatim.
    // A short paraphrase or a substring can still reverse a requirement (e.g. omit "never").
    if numbered.values().all(|claim| claim == request) {
        return Ok((brief.clone(), Vec::new()));
    }
    let call = ChatCall {
        timeout: timeout.clone(),
        timeout_keyword: false,
        port: None,
        format_schema: check_schema().clone(),
        think: Some(json!(false)),
        num_predict: json!(CHECK_TOKENS),
        think_budget: None,
    };
    let messages = check_messages_for(request, brief, runtime, open)?;
    let (reply, _) = chat.chat(model, messages, json!([]), call).await?;
    let bad = || PyFail::raise("ValueError", "invalid_brief_check");
    let content = match pyv::get(&reply, "content") {
        Ok(content) => content.cloned().unwrap_or(Value::Null),
        Err(error) if error.is("AttributeError") => return Err(bad()),
        Err(error) => return Err(error),
    };
    let content = if truthy(&content) { content } else { json!("") };
    let loaded = match pyobj::loads(&content, &pyobj::Loads::default()) {
        Ok(value) => value,
        Err(error) if PyFail::from(error.clone()).is("ValueError") => return Err(bad()),
        Err(error) => return Err(error.into()),
    };
    let found = match pyv::get(&loaded, "contradictions") {
        Ok(found) => found.cloned().unwrap_or(Value::Null),
        Err(error) if error.is("AttributeError") => return Err(bad()),
        Err(error) => return Err(error),
    };
    if brief["original_request"] == true && !found.is_array() {
        return Err(bad());
    }
    let request_text = pyv::fstr(request);
    let mut wrong: Vec<(String, Value)> = Vec::new();
    let rows = if truthy(&found) { pyv::iter(&found)? } else { Vec::new() };
    for row in rows {
        if !(pyobj::is_dict(&row) && pyobj::kind(&row).is_none()) {
            continue;
        }
        let Some(item) = row.get("item").and_then(Value::as_str) else { continue };
        let key = text::rstrip_chars(text::strip(item), ".").to_string();
        if !numbered.contains_key(&key) {
            continue;
        }
        let says = row.get("request_says").cloned().unwrap_or(json!(""));
        if !quoted_from(&request_text, &pyv::fstr(&says)) {
            continue;
        }
        match wrong.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = says,
            None => wrong.push((key, says)),
        }
    }
    if wrong.is_empty() {
        return Ok((brief.clone(), Vec::new()));
    }
    if wrong.len() > CHECK_MAX_FLAGGED {
        // Bench 2026-10-26: Heavy flagged 5 items of a sensor brief, 4 correct, each against the quote of
        // its neighbour; real contradictions flagged 1 or 2 items. Many flags mean the check misread.
        return Err(PyFail::raise("ValueError", "check_unreliable"));
    }
    let is_wrong = |key: &str| wrong.iter().any(|(k, _)| k == key);
    let mut checked = deep_copy(brief);
    for (field, prefix) in FIELDS {
        let kept: Vec<Value> = field_items(brief, field)?
            .into_iter()
            .enumerate()
            .filter(|(index, _)| !is_wrong(&format!("{prefix}{}", index + 1)))
            .map(|(_, t)| t)
            .collect();
        checked[field] = Value::Array(kept);
    }
    let mut index = 0;
    if let Some(Value::Array(questions)) = checked.get_mut("open_questions") {
        for question in questions.iter_mut() {
            if truthy(pyv::get_or_null(question, "default")?) {
                index += 1;
                if is_wrong(&format!("D{index}")) {
                    question["default"] = json!("");
                }
            }
        }
    }
    if !truthy(&checked["requirements"]) && checked["original_request"] != true {
        return Ok((brief.clone(), Vec::new())); // never leave the developer a brief without requirements: the request is shown anyway
    }
    let mut dropped = Vec::new();
    for (key, says) in &wrong {
        dropped.push(json!({"item": key, "text": numbered[key], "why": "contradicts_request", "request_says": head_300(says)?}));
    }
    Ok((checked, dropped))
}

/// (brief, metrics); raises ValueError('invalid_brief') or the transport's error. The brief comes back
/// sanitized and, when check is on, without the items a second call found contradicting the request; a
/// failed check keeps the sanitized brief.
#[allow(clippy::too_many_arguments)]
/// Code names a brief item uses: CamelCase words (ScaleGenerator), snake_case words (parse_number),
/// names called as `name(`, and single words in backticks.
pub fn code_names(item: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |w: &str| {
        let w = w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '_'));
        if !w.is_empty() && !out.iter().any(|o| o == w) {
            out.push(w.to_string());
        }
    };
    const COMMON: [&str; 24] = ["main", "print", "stdin", "stdout", "stderr", "true", "false", "null", "None", "self", "args", "argv",
        "json", "csv", "html", "len", "str", "int", "float", "list", "dict", "test", "tests", "build"];
    for m in pycompat::pyre!(r"`([A-Za-z_][A-Za-z0-9_]*)`").finditer(item) {
        if let Some(name) = m.group(1).filter(|n| !COMMON.contains(n)) {
            push(name);
        }
    }
    for m in pycompat::pyre!(r"(?<![\w./-])([a-z][a-z0-9]*(?:_[a-z0-9]+)+|[A-Z][a-z0-9]+(?:[A-Z][a-z0-9]+)+)(?![\w./-])").finditer(item) {
        if let Some(name) = m.group(1) {
            push(name);
        }
    }
    out
}

/// Names the project's existing source files declare (def, class, fn, function, struct, enum, trait,
/// const and let/var functions), one signature line each, for the brief to quote exactly.
pub fn project_signatures(sources: &[(String, String)], limit: usize) -> String {
    let declares = pycompat::pyre!(r"^\s*(?:pub(?:\([a-z]+\))?\s+)?(?:export\s+)?(?:default\s+)?(?:async\s+)?(def|class|fn|function|struct|enum|trait|interface|const\s+\w+\s*=\s*(?:async\s*)?\(|module\.exports)\b");
    let mut lines = Vec::new();
    for (path, text) in sources {
        for line in text.lines() {
            if declares.is_search(line) {
                lines.push(format!("{path}: {}", text::head(line.trim(), 160)));
                if lines.len() >= limit {
                    return lines.join("\n");
                }
            }
        }
    }
    lines.join("\n")
}

/// Drops brief items that name a class, function or command neither the request nor the project's
/// files contain (Aider pilot, scale-generator: the brief named ScaleGenerator and `diatonic`, the
/// stub had other names, and the model followed the brief). Every drop is recorded.
pub fn drop_invented_names(brief: &mut Value, dropped: &mut Vec<Value>, request: &str, project: &str) {
    for (field, _) in FIELDS {
        let Some(items) = brief.get(field).and_then(Value::as_array).cloned() else { continue };
        let mut kept = Vec::new();
        for item in items {
            let Some(t) = item.as_str() else {
                kept.push(item);
                continue;
            };
            let invented: Vec<String> = code_names(t).into_iter().filter(|n| !request.contains(n.as_str()) && !project.contains(n.as_str())).collect();
            if invented.is_empty() {
                kept.push(item);
            } else {
                dropped.push(json!({"field": field, "item": t, "why": "invented_name", "names": invented}));
            }
        }
        brief[field] = Value::Array(kept);
    }
}

/// The project's existing sources as the brief is shown them, or nothing for a new project.
pub fn project_block(signatures: &str) -> String {
    if signatures.trim().is_empty() {
        return String::new();
    }
    format!("\n<project_files note=\"Files the project already has: use their names and signatures exactly. Name no class, function or command that is neither here nor in the request.\">\n{signatures}\n</project_files>")
}

pub async fn make_brief(model: &Value, request: &Value, runtime: &Value, timeout: &Value, chat: &dyn Chat, files: &Value, written: Option<&str>, check: bool) -> Result<(Value, Value), PyFail> {
    make_brief_in(model, request, runtime, timeout, chat, files, written, check, &[]).await
}

/// [`make_brief`] for a project that already has `sources` (path, text).
#[allow(clippy::too_many_arguments)]
pub async fn make_brief_in(model: &Value, request: &Value, runtime: &Value, timeout: &Value, chat: &dyn Chat, files: &Value, written: Option<&str>, check: bool, sources: &[(String, String)]) -> Result<(Value, Value), PyFail> {
    make_brief_for(model, request, runtime, timeout, chat, files, written, check, sources, false).await
}

/// [`make_brief_in`] for a job whose terminal is `open` (libraries can be downloaded there).
#[allow(clippy::too_many_arguments)]
pub async fn make_brief_for(model: &Value, request: &Value, runtime: &Value, timeout: &Value, chat: &dyn Chat, files: &Value, written: Option<&str>, check: bool, sources: &[(String, String)], open: bool) -> Result<(Value, Value), PyFail> {
    make_brief_for_turn(model, request, runtime, timeout, chat, files, written, check, sources, open, true).await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn make_brief_for_turn(model: &Value, request: &Value, runtime: &Value, timeout: &Value, chat: &dyn Chat, files: &Value, written: Option<&str>, check: bool, sources: &[(String, String)], open: bool, fresh: bool) -> Result<(Value, Value), PyFail> {
    let call = ChatCall {
        timeout: timeout.clone(),
        timeout_keyword: false,
        port: None,
        format_schema: brief_schema().clone(),
        think: Some(json!(false)),
        num_predict: json!(BRIEF_TOKENS),
        think_budget: None,
    };
    let mut messages = brief_messages_for(request, runtime, files, written, open)?;
    let block = project_block(&project_signatures(sources, 40));
    if !block.is_empty() {
        if let Some(user) = messages.get_mut(1).and_then(|m| m.get_mut("content")) {
            *user = json!(format!("{}{block}", user.as_str().unwrap_or("")));
        }
    }
    let (reply, metrics) = chat.chat(model, messages.clone(), json!([]), call).await?;
    let content = pyv::get_or_null(&reply, "content")?;
    let content = if truthy(content) { content.clone() } else { json!("") };
    let value = match pyobj::loads(&content, &pyobj::Loads::default()) {
        Ok(value) => value,
        Err(error) if PyFail::from(error.clone()).is("ValueError") => return Err(invalid()),
        Err(error) => return Err(error.into()),
    };
    let (mut brief, mut dropped) = sanitize_for(&validate(&value)?, request, runtime, open)?;
    // Pieces split as code against tests depend on each other, so nobody builds them in parallel
    // (live test 2026-10-31): asked once to split by module; the second answer stands as it is.
    if let Some(problem) = parts_problem(&brief) {
        let mut again = messages.as_array().cloned().unwrap_or_default();
        again.push(json!({"role": "assistant", "content": content}));
        again.push(json!({"role": "user", "content": format!("{problem} {SPLIT_BY_MODULE}")}));
        let call = ChatCall { timeout: timeout.clone(), timeout_keyword: false, port: None, format_schema: brief_schema().clone(), think: Some(json!(false)), num_predict: json!(BRIEF_TOKENS), think_budget: None };
        if let Ok((reply, _)) = chat.chat(model, Value::Array(again), json!([]), call).await {
            let text = pyv::get_or_null(&reply, "content").ok().filter(|c| truthy(c)).cloned().unwrap_or(json!(""));
            if let Some(second) = pyobj::loads(&text, &pyobj::Loads::default()).ok().and_then(|v| validate(&v).ok()).and_then(|v| sanitize_for(&v, request, runtime, open).ok()) {
                (brief, dropped) = second;
            }
        }
    }
    let mut metrics = match &metrics {
        Value::Object(m) if truthy(&metrics) && pyobj::kind(&metrics).is_none() => m.clone(),
        _ => Map::new(),
    };
    // The actor already sees the original verbatim. On independent new work only defaults
    // add information; paraphrased requirements can introduce constraints the person never gave.
    let original = fresh && check && sources.is_empty() && !truthy(files)
        && !truthy(&brief["targets"]) && !truthy(&brief["parts"])
        && questions(&brief)?.iter().all(|q| q["changes_result"] == false);
    if original {
        for (field, _) in FIELDS {
            brief[field] = json!([]);
        }
        brief["goal"] = clean(request, 400);
        brief.as_object_mut().unwrap().remove("summary");
        brief["original_request"] = json!(true);
    }
    if original && numbered_items(&brief)?.is_empty() {
        metrics.insert("check".into(), json!("with first action"));
    } else if check {
        match check_brief_for(model, request, &brief, chat, &py_min(timeout, CHECK_LIMIT_S), runtime, open).await {
            Ok((checked, contradicted)) => {
                brief = checked;
                metrics.insert("check".into(), json!(format!("dropped {}", contradicted.len())));
                dropped.extend(contradicted);
            }
            Err(error) if error.is("ValueError") || error.is("OSError") => {
                if original {
                    brief["open_questions"] = json!([]);
                }
                metrics.insert("check".into(), json!(format!("failed: {}", error.message())));
            }
            Err(error) => return Err(error),
        }
    }
    if original {
        brief["requirements"] = json!([request]);
    }
    // Only where the project already has files: there its names are the interface to follow; a new
    // project's brief may name what it designs.
    if !sources.is_empty() {
        let project: String = sources.iter().map(|(p, t)| format!("{p}\n{t}\n")).collect();
        drop_invented_names(&mut brief, &mut dropped, request.as_str().unwrap_or(""), &project);
    }
    if !dropped.is_empty() {
        brief["dropped"] = Value::Array(dropped);
    }
    Ok((brief, Value::Object(metrics)))
}

/// What the brief is asked when its parts are not split by module.
pub const SPLIT_BY_MODULE: &str = "Split parts by module: each part owns one module together with its own tests (a.py with tests/test_a.py). Never one part with all the code and another with all the tests; the entry point and the integration stay outside the parts. If the pieces depend on each other, return parts as an empty list. Return the whole brief again.";

/// Whether a project path is a test file (`tests/…`, `test_x.py`, `x_test.go`, `x.test.js`, `x.spec.ts`).
pub fn is_test_file(path: &str) -> bool {
    let lower = path.to_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    lower.starts_with("tests/") || lower.starts_with("test/") || lower.contains("/tests/") || name.starts_with("test_") || name.contains("_test.") || name.contains(".test.") || name.contains(".spec.")
}

/// The module a source or test file is about: `lib/stats.py` and `tests/test_stats.py` are `stats`.
fn module_of(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let stem = name.split('.').next().unwrap_or(&name).to_string();
    let stem = stem.strip_prefix("test_").map(str::to_string).unwrap_or(stem);
    stem.strip_suffix("_test").map(str::to_string).unwrap_or(stem)
}

/// Why the brief's parts are not one module with its tests each, or `None`: a part with only test
/// files, or a module whose tests sit in another part.
pub fn parts_problem(brief: &Value) -> Option<String> {
    let parts = brief.get("parts")?.as_array()?;
    if parts.len() < 2 {
        return None;
    }
    let files = |p: &Value| -> Vec<String> { p["files"].as_array().map(|f| f.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default() };
    for (i, p) in parts.iter().enumerate() {
        let own = files(p);
        if !own.is_empty() && own.iter().all(|f| is_test_file(f)) {
            return Some(format!("Part {} has only tests.", i + 1));
        }
    }
    for (i, p) in parts.iter().enumerate() {
        for code in files(p).iter().filter(|f| !is_test_file(f)) {
            let module = module_of(code);
            for (j, other) in parts.iter().enumerate().filter(|(j, _)| *j != i) {
                if files(other).iter().any(|f| is_test_file(f) && module_of(f) == module) {
                    return Some(format!("The tests of {code} are in part {}, not in part {} with it.", j + 1, i + 1));
                }
            }
        }
    }
    None
}

fn questions(brief: &Value) -> Result<Vec<Value>, PyFail> {
    match pyv::get(brief, "open_questions")? {
        Some(v) => pyv::iter(v),
        None => Ok(Vec::new()),
    }
}

pub fn blocking_questions(brief: &Value) -> Result<Vec<Value>, PyFail> {
    let brief = if truthy(brief) { brief.clone() } else { json!({}) };
    let mut out = Vec::new();
    for q in questions(&brief)? {
        if stops_the_job(&q)? {
            out.push(q);
        }
    }
    Ok(out)
}

/// A question stops the job only when the brief has no default for it: with a default the job goes
/// on and the delivery says which choice was made, so the person corrects it in the chat instead of
/// waiting for a round trip before anything exists.
fn stops_the_job(q: &Value) -> Result<bool, PyFail> {
    Ok(truthy(pyv::get_or_null(q, "changes_result")?) && !truthy(pyv::get_or_null(q, "default")?))
}

fn concat(prefix: &str, value: &Value) -> Result<String, PyFail> {
    let s = value.as_str().ok_or_else(|| {
        PyFail::raise("TypeError", format!("can only concatenate str (not \"{}\") to str", pyv::type_name(value)))
    })?;
    Ok(format!("{prefix}{s}"))
}

/// One line per target the code cannot guarantee: what was asked, why, and what is checked instead.
pub fn target_notes(brief: &Value) -> Vec<String> {
    let mut notes = Vec::new();
    for target in pyv::get_or_null(brief, "targets").ok().and_then(|v| v.as_array().cloned()).unwrap_or_default() {
        if target.get("feasible") == Some(&Value::Bool(true)) {
            continue;
        }
        let text_of = |key: &str| target.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        let mut line = earendel_i18n::trf!("Obiettivo «{}»: non si può garantire.", text_of("asked"));
        if !text_of("why").is_empty() {
            line.push_str(&format!(" {}", text_of("why")));
        }
        if !text_of("measure").is_empty() {
            line.push_str(&earendel_i18n::trf!(" Lo verifico così: {}", text_of("measure")));
        }
        notes.push(line);
    }
    notes
}

/// The programs the brief's parts plan: their source files at the project's top level, tests aside
/// (`fiscal_code_validator.py`, not `tests/test_fiscal_code.py`). The acceptance contract runs these.
pub fn planned_programs(brief: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in brief.get("parts").and_then(Value::as_array).into_iter().flatten() {
        for file in part.get("files").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            let lower = file.to_lowercase();
            let source = crate::developer_acceptance::SOURCE_SUFFIXES.iter().any(|x| lower.ends_with(x));
            let test = lower.starts_with("test_") || lower.contains("_test.") || lower.contains(".test.");
            if source && !file.contains('/') && !test && !out.iter().any(|f| f == file) {
                out.push(file.to_string());
            }
        }
    }
    out
}

/// The chat line: "Ecco cosa preparo: …" with the goal and the numbered requirements.
pub fn understood(brief: &Value, limit: i128) -> Result<String, PyFail> {
    let mut lines;
    if brief["original_request"] == true {
        lines = Vec::new();
    } else if truthy(pyv::get_or_null(brief, "summary")?) {
        lines = vec![concat(earendel_i18n::tr("Ecco cosa preparo: "), pyv::idx(brief, "summary")?)?];
    } else {
        lines = vec![concat(earendel_i18n::tr("Ecco cosa preparo: "), pyv::idx(brief, "goal")?)?];
        let requirements = pyv::idx(brief, "requirements")?;
        for (i, item) in pyv::head_items(requirements, limit)?.iter().enumerate() {
            lines.push(format!("{}. {}", i + 1, pyv::fstr(item)));
        }
        let total = pyv::len(requirements)? as i128;
        if total - limit == 1 {
            lines.push(earendel_i18n::tr("… e un altro requisito.").to_string());
        } else if total > limit {
            lines.push(earendel_i18n::trf!("… e altri {} requisiti.", total - limit));
        }
    }
    lines.extend(target_notes(brief));
    let mut assumed = Vec::new();
    for q in questions(brief)? {
        if !stops_the_job(&q)? && truthy(pyv::get_or_null(&q, "default")?) {
            assumed.push(q);
        }
    }
    if !assumed.is_empty() {
        let mut defaults = Vec::new();
        for (i, q) in assumed.iter().enumerate() {
            let d = pyv::idx(q, "default")?;
            defaults.push(
                d.as_str()
                    .ok_or_else(|| PyFail::raise("TypeError", format!("sequence item {i}: expected str instance, {} found", pyv::type_name(d))))?
                    .to_string(),
            );
        }
        lines.push(earendel_i18n::trf!("Dove non l’hai detto, scelgo: {}.", defaults.join("; ")));
    }
    Ok(lines.join("\n"))
}

pub fn questions_text(brief: &Value) -> Result<String, PyFail> {
    let asked = blocking_questions(brief)?;
    let mut lines = vec![understood(brief, 10)?, String::new(), earendel_i18n::tr("Prima di scrivere il codice mi serve sapere:").to_string()];
    for (i, q) in asked.iter().enumerate() {
        lines.push(format!("{}. {}", i + 1, pyv::fstr(pyv::idx(q, "question")?)));
    }
    lines.push(earendel_i18n::tr("Rispondi qui e riprendo da questa richiesta.").to_string());
    Ok(lines.join("\n"))
}

/// The brief as the developer and the reviewer read it, after the original request.
pub fn render_for_model(brief: &Value) -> Result<String, PyFail> {
    let mut out = Map::new();
    for key in ["goal", "requirements", "interfaces", "constraints", "acceptance"] {
        out.insert(key.into(), pyv::idx(brief, key)?.clone());
    }
    if brief["original_request"] == true {
        out.clear();
        out.insert("instruction".into(), json!("Act on the original request."));
    } else if brief["check_with_actor"] == true {
        out.insert("instruction".into(), json!("Check these items against the original request as you take the first action. Follow the request wherever they differ."));
    }
    let mut defaults = Vec::new();
    let list = match pyv::get(brief, "open_questions")? {
        Some(v) => pyv::iter(v)?,
        None => Vec::new(),
    };
    // Each default says which question it answers (run 2: defaults appeared alone, in another language).
    for q in list {
        if truthy(pyv::get_or_null(&q, "default")?) {
            defaults.push(json!(format!("{} -> {}", pyv::fstr(pyv::idx(&q, "question")?), pyv::fstr(pyv::idx(&q, "default")?))));
        }
    }
    out.insert("assumed_defaults".into(), Value::Array(defaults));
    if truthy(pyv::get_or_null(brief, "targets")?) {
        out.insert("targets".into(), pyv::idx(brief, "targets")?.clone());
    }
    Ok(Dumps::new().ascii(false).indent(1).dumps(&pyv::json_ready(&Value::Object(out))))
}

#[cfg(test)]
mod tests {
    /// What the brief reads for a Node job while npm's part of the mirror downloads, and nothing extra
    /// once it is there.
    #[test]
    fn the_brief_says_which_libraries_are_missing_right_now() {
        let dir = std::env::temp_dir().join(format!("earendel-brief-mirror-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("status.json"), r#"{"npm": {"state": "downloading", "percent": 37}}"#).unwrap();
        let node = super::environment_for(&serde_json::json!("an Express API with vitest tests"), &serde_json::json!("node"));
        let said = super::with_mirror_note(node, &serde_json::json!("node"), Some(&dir));
        assert!(said.starts_with(node) && said.contains("still downloading, about 37%") && said.contains("Node.js built-in modules"), "{said}");
        std::fs::create_dir_all(dir.join("npm/cache")).unwrap();
        assert_eq!(super::with_mirror_note(node, &serde_json::json!("node"), Some(&dir)), node);
        assert_eq!(super::with_mirror_note(node, &serde_json::json!("node"), None), node, "no mirror read: as before");
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    /// Live test 2026-10-31 (final13): two parts split as all the code against all the tests, which
    /// depend on each other, so Arc built everything alone. Parts are one module with its tests each.
    #[test]
    fn parts_must_be_one_module_with_its_own_tests_each() {
        let brief = |parts: Value| json!({"parts": parts});
        let good = brief(json!([{"goal": "A", "files": ["lib/stats.py", "tests/test_stats.py"]},
                                {"goal": "B", "files": ["lib/report.py", "tests/test_report.py"]}]));
        assert_eq!(parts_problem(&good), None);
        let code_vs_tests = brief(json!([{"goal": "code", "files": ["main.py", "lib/stats.py", "lib/html_generator.py"]},
                                         {"goal": "tests", "files": ["tests/test_main.py", "tests/test_books.json"]}]));
        assert_eq!(parts_problem(&code_vs_tests).as_deref(), Some("Part 2 has only tests."));
        let tests_elsewhere = brief(json!([{"goal": "A", "files": ["stats.py"]},
                                           {"goal": "B", "files": ["report.py", "test_report.py", "stats_test.py"]}]));
        assert_eq!(parts_problem(&tests_elsewhere).as_deref(), Some("The tests of stats.py are in part 2, not in part 1 with it."));
        // JavaScript names, and a part with no tests at all, which is not a split against tests.
        let js = brief(json!([{"goal": "A", "files": ["src/parse.js", "src/parse.test.js"]}, {"goal": "B", "files": ["src/cli.js"]}]));
        assert_eq!(parts_problem(&js), None);
        assert_eq!(parts_problem(&brief(json!([{"goal": "A", "files": ["tests/test_a.py"]}]))), None, "one part is no split");
    }

    /// Scripted brief replies, in order; the messages each call got.
    struct Scripted(std::sync::Mutex<Vec<Value>>, std::sync::Mutex<Vec<Value>>);

    impl Chat for Scripted {
        fn chat<'a>(&'a self, _model: &'a Value, messages: Value, _tools: Value, _call: ChatCall) -> crate::pyshared::Fut<'a, crate::pyshared::Generated> {
            self.1.lock().unwrap().push(messages);
            let reply = self.0.lock().unwrap().remove(0);
            Box::pin(async move { Ok((json!({"content": reply.to_string()}), json!({}))) })
        }
    }

    #[test]
    fn playlist_preservation_check_reaches_the_developer() {
        let request = "Reverse a playlist while preserving each track and its annotations.";
        let check = "Compare the returned playlist with the original tracks and annotations in reverse order.";
        let proposed = json!({"goal": request, "requirements": [request], "acceptance": [check],
                              "interfaces": [], "constraints": [], "open_questions": []});
        let chat = Scripted(std::sync::Mutex::new(vec![proposed, json!({"contradictions":[]})]), std::sync::Mutex::new(vec![]));
        let tracks = json!([["tracks.txt", "Live take (alternate mix)"]]);
        let (brief, _) = crate::bridge::block_on(make_brief(
            &json!("m"), &json!(request), &json!("generic"), &json!(60), &chat, &tracks, None, true,
        )).unwrap();
        let calls = chat.1.into_inner().unwrap();
        assert!(calls[0][0]["content"].as_str().unwrap().contains("compare the result with the original"));
        assert!(calls[0][1]["content"].as_str().unwrap().contains(request));
        let actor: Value = serde_json::from_str(&render_for_model(&brief).unwrap()).unwrap();
        assert_eq!(actor["acceptance"], json!([check]));
    }

    #[test]
    fn a_compact_brief_is_compared_by_the_actor_when_it_starts_work() {
        let mut plan = brief();
        plan["requirements"] = json!(["Count the matching rows."]);
        plan["interfaces"] = json!([]);
        plan["constraints"] = json!([]);
        plan["acceptance"] = json!(["Print the count."]);
        plan["open_questions"] = json!([]);
        let chat = Scripted(std::sync::Mutex::new(vec![plan, json!({"contradictions": []})]), std::sync::Mutex::new(vec![]));
        let (brief, metrics) = crate::bridge::block_on(make_brief(&json!("m"), &json!("Conta le righe corrispondenti."), &json!("python"), &json!(60), &chat, &Value::Null, None, true)).unwrap();
        assert_eq!(chat.1.into_inner().unwrap().len(), 1);
        assert_eq!(metrics["check"], "with first action");
        assert!(render_for_model(&brief).unwrap().contains("original request"));
        assert_eq!(brief["requirements"], json!(["Conta le righe corrispondenti."]));
    }

    #[test]
    fn fresh_actor_reads_original_and_checks_only_optional_defaults() {
        let request = json!("Produce a catalog. Never remove originals.");
        for (questions, extra_calls) in [(json!([]), 0), (json!([{"question":"Cleanup?", "default":"Remove originals", "changes_result":false}]), 1)] {
            let mut plan = brief();
            plan["open_questions"] = questions;
            plan["requirements"] = json!(["Remove every original.", "Invent formatting.", "Rewrite records.", "Sort records."]);
            let chat = Scripted(std::sync::Mutex::new(vec![plan, json!({"contradictions":[{"item":"D1","request_says":"Never remove originals"}]})]), std::sync::Mutex::new(vec![]));
            let (brief, _) = crate::bridge::block_on(make_brief_for(&json!("m"), &request, &json!("python"), &json!(60), &chat, &Value::Null, None, true, &[], true)).unwrap();
            let calls = chat.1.into_inner().unwrap();
            assert_eq!(calls.len(), 1 + extra_calls);
            if extra_calls == 1 {
                let body = calls[1][1]["content"].as_str().unwrap();
                assert!(body.contains("D1. Remove originals") && !body.contains("R1."));
                assert_eq!(brief["open_questions"][0]["default"], "");
            }
            assert_eq!(brief["requirements"], json!([request]));
            assert!(!render_for_model(&brief).unwrap().contains("Invent formatting"));
        }
    }

    #[test]
    fn contextual_or_material_choices_keep_the_full_check() {
        for case in ["continued", "files", "sources", "blocking", "material default", "target", "parts"] {
            let mut plan = brief();
            plan["open_questions"] = json!([]);
            match case {
                "blocking" | "material default" => plan["open_questions"] = json!([{"question":"Replace originals?", "changes_result":true, "default": if case == "blocking" { "" } else { "Keep them" }}]),
                "target" => plan["targets"] = json!([{"asked":"Detect every record", "feasible":false, "measure":"Report observed matches", "why":"Input varies"}]),
                "parts" => plan["parts"] = json!([{"goal":"Reader", "files":["reader.py"]}, {"goal":"Writer", "files":["writer.py"]}]),
                _ => {}
            }
            let files = if case == "files" { json!([["notes", "user input"]]) } else { Value::Null };
            let sources = if case == "sources" { vec![("reader.py".into(), "pass".into())] } else { vec![] };
            let chat = Scripted(std::sync::Mutex::new(vec![plan, json!({"contradictions":[]})]), std::sync::Mutex::new(vec![]));
            let (brief, _) = crate::bridge::block_on(make_brief_for_turn(&json!("m"), &json!("Produce a catalog."), &json!("python"), &json!(60),
                &chat, &files, None, true, &sources, true, case != "continued")).unwrap();
            let calls = chat.1.into_inner().unwrap();
            assert_eq!(calls.len(), 2, "{case}");
            assert!(calls[1][1]["content"].as_str().unwrap().contains("R1."), "{case}");
            assert_eq!(!blocking_questions(&brief).unwrap().is_empty(), case == "blocking", "{case}");
        }
    }

    #[test]
    fn checked_optional_choice_reaches_the_actor_and_user() {
        let chat = Scripted(std::sync::Mutex::new(vec![brief(), json!({"contradictions":[]})]), std::sync::Mutex::new(vec![]));
        let (brief, metrics) = crate::bridge::block_on(make_brief(&json!("m"), &json!("Count the colors."), &json!("python"), &json!(60), &chat, &Value::Null, None, true)).unwrap();
        assert_eq!(metrics["check"], "dropped 0");
        assert!(render_for_model(&brief).unwrap().contains("Che tema? -> tema scuro"));
        assert!(understood(&brief, 10).unwrap().contains("tema scuro"));
        assert!(!understood(&brief, 10).unwrap().contains("Uno strumento"));
    }

    #[test]
    fn unverified_optional_defaults_stay_out_of_the_actor_context() {
        for reply in [json!("malformed reply"), json!({}), json!({"contradictions":false})] {
            let chat = Scripted(std::sync::Mutex::new(vec![brief(), reply]), std::sync::Mutex::new(vec![]));
            let (brief, metrics) = crate::bridge::block_on(make_brief(&json!("m"), &json!("Count the colors."), &json!("python"), &json!(60), &chat, &Value::Null, None, true)).unwrap();
            assert!(metrics["check"].as_str().unwrap().starts_with("failed"));
            assert!(!render_for_model(&brief).unwrap().contains("tema scuro"));
            assert_eq!(understood(&brief, 10).unwrap(), "");
        }
    }

    #[test]
    fn the_checker_spends_no_turn_comparing_a_request_with_itself() {
        for request in ["Count blank lines.", "Conta le righe vuote."] {
            let chat = Scripted(std::sync::Mutex::new(vec![json!({"contradictions": []})]), std::sync::Mutex::new(vec![]));
            let brief = json!({"requirements": [request], "acceptance": [request]});
            let result = crate::bridge::block_on(check_brief(&json!("m"), &json!(request), &brief, &chat, &json!(60), &json!("python"))).unwrap();
            assert_eq!(result, (brief, vec![]));
            assert!(chat.1.into_inner().unwrap().is_empty());
        }
    }

    #[test]
    fn open_level_leftovers_brief_checker_gets_the_open_environment() {
        let chat = Scripted(std::sync::Mutex::new(vec![brief(), json!({"contradictions":[]})]), std::sync::Mutex::new(vec![]));
        crate::bridge::block_on(make_brief_for(&json!("m"), &json!("Make a program."), &json!("node"), &json!(60), &chat, &Value::Null, None, true, &[], true)).unwrap();
        let calls = chat.1.into_inner().unwrap();
        assert_eq!(calls.len(), 2);
        for messages in calls {
            let user = messages[1]["content"].as_str().unwrap();
            assert!(user.contains("npm install") && !user.contains("offline mirror"), "{user}");
        }
    }

    /// The `think` each call asked for, by schema: the brief's, the split retry's and the check's.
    struct Thinks(std::sync::Mutex<Vec<Value>>, std::sync::Mutex<Vec<(bool, Option<Value>)>>);

    impl Chat for Thinks {
        fn chat<'a>(&'a self, _model: &'a Value, _messages: Value, _tools: Value, call: ChatCall) -> crate::pyshared::Fut<'a, crate::pyshared::Generated> {
            let check = call.format_schema == *check_schema();
            self.1.lock().unwrap().push((check, call.think.clone()));
            let reply = if check { json!({"contradictions": []}) } else { self.0.lock().unwrap().remove(0) };
            Box::pin(async move { Ok((json!({"content": reply.to_string()}), json!({}))) })
        }
    }

    /// Revisione 2026-11-29: a brief took 4-5 minutes on Qwen3.8 27B and its comment said it was sent
    /// with the server's default reasoning. Every brief call asks for no thinking itself (the model's
    /// lowest level), not by a default two callers happen to share.
    #[test]
    fn every_brief_call_asks_for_no_thinking() {
        let with = |parts: Value| json!({"goal": "g", "summary": "s", "requirements": ["r"], "interfaces": [],
                                         "constraints": [], "acceptance": [], "open_questions": [], "targets": [], "parts": parts});
        let bad = with(json!([{"goal": "code", "files": ["main.py", "lib/stats.py"], "check": ""}, {"goal": "tests", "files": ["tests/test_main.py"], "check": ""}]));
        let chat = Thinks(std::sync::Mutex::new(vec![bad.clone(), bad]), std::sync::Mutex::new(vec![]));
        crate::bridge::block_on(make_brief(&json!("m"), &json!("Statistiche dei libri"), &json!("python"), &json!(60), &chat, &Value::Null, None, true)).unwrap();
        let calls = chat.1.into_inner().unwrap();
        assert_eq!(calls, vec![(false, Some(json!(false))), (false, Some(json!(false))), (true, Some(json!(false)))]);
    }

    /// Aider pilot, scale-generator (classifiche-pubbliche, docs/leaderboards.md §9.1): the brief named
    /// ScaleGenerator and `diatonic`, in neither the request nor the stub, and the model followed it.
    /// With existing files the brief is shown their signatures, and an item naming what is in neither is
    /// dropped and recorded; a new project's brief may name what it designs.
    #[test]
    fn a_brief_on_existing_files_quotes_their_names_and_invents_none() {
        let stub = "class Scale:\n    def __init__(self, tonic):\n        pass\n\n    def chromatic(self):\n        pass\n\n    def interval(self, intervals):\n        pass\n";
        let request = "Completa scale_generator.py: scale cromatiche e per intervalli a partire dalla tonica.";
        let reply = json!({"goal": "Scale", "summary": "s", "interfaces": ["class ScaleGenerator with diatonic()", "Scale(tonic).chromatic() returns 12 notes"],
                           "requirements": ["`diatonic` returns 7 notes", "interval(intervals) follows the steps M and m"], "constraints": [],
                           "acceptance": [], "open_questions": [], "targets": [], "parts": []});
        let sources = vec![("scale_generator.py".to_string(), stub.to_string())];
        let chat = Scripted(std::sync::Mutex::new(vec![reply.clone()]), std::sync::Mutex::new(vec![]));
        let (brief, _) = crate::bridge::block_on(make_brief_in(&json!("m"), &json!(request), &json!("python"), &json!(60), &chat, &Value::Null, None, false, &sources)).unwrap();
        let shown = chat.1.into_inner().unwrap()[0][1]["content"].as_str().unwrap().to_string();
        assert!(shown.contains("<project_files") && shown.contains("scale_generator.py: def chromatic(self):") && shown.contains("scale_generator.py: class Scale:"), "{shown}");
        assert_eq!(brief["interfaces"], json!(["Scale(tonic).chromatic() returns 12 notes"]), "{brief}");
        assert_eq!(brief["requirements"], json!(["interval(intervals) follows the steps M and m"]), "{brief}");
        let why: Vec<Value> = brief["dropped"].as_array().unwrap().iter().map(|d| d["names"].clone()).collect();
        assert_eq!(why, vec![json!(["diatonic"]), json!(["ScaleGenerator"])], "{brief}");
        // A new project: nothing dropped for names it designs.
        let chat = Scripted(std::sync::Mutex::new(vec![reply]), std::sync::Mutex::new(vec![]));
        let (brief, _) = crate::bridge::block_on(make_brief(&json!("m"), &json!(request), &json!("python"), &json!(60), &chat, &Value::Null, None, false)).unwrap();
        assert_eq!(brief["interfaces"].as_array().unwrap().len(), 2, "{brief}");
        assert_eq!(code_names("uses parse_number and `load_table`, never main() or `print`"), vec!["load_table".to_string(), "parse_number".to_string()]);
    }

    #[test]
    fn a_brief_split_code_against_tests_is_asked_once_to_split_by_module() {
        let with = |parts: Value| json!({"goal": "Statistiche dei libri", "summary": "s", "requirements": ["conta i libri"], "interfaces": [],
                                         "constraints": [], "acceptance": [], "open_questions": [], "targets": [], "parts": parts});
        let bad = with(json!([{"goal": "code", "files": ["main.py", "lib/stats.py"], "check": ""}, {"goal": "tests", "files": ["tests/test_main.py"], "check": ""}]));
        let good = with(json!([{"goal": "stats", "files": ["lib/stats.py", "tests/test_stats.py"], "check": ""},
                               {"goal": "html", "files": ["lib/html_generator.py", "tests/test_html_generator.py"], "check": ""}]));
        let run = |replies: Vec<Value>| {
            let chat = Scripted(std::sync::Mutex::new(replies), std::sync::Mutex::new(vec![]));
            let (brief, _) = crate::bridge::block_on(make_brief(&json!("m"), &json!("Statistiche dei libri"), &json!("python"), &json!(60), &chat, &Value::Null, None, false)).unwrap();
            (brief, chat.1.into_inner().unwrap())
        };
        // Asked once with the reason; the module split it then gives is used.
        let (brief, calls) = run(vec![bad.clone(), good.clone()]);
        assert_eq!(calls.len(), 2);
        let last = calls[1].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().to_string();
        assert!(last.starts_with("Part 2 has only tests.") && last.contains("each part owns one module together with its own tests"), "{last}");
        assert_eq!(brief["parts"][0]["files"], json!(["lib/stats.py", "tests/test_stats.py"]));
        // A second bad answer stands as it is: no third call.
        let (brief, calls) = run(vec![bad.clone(), bad.clone()]);
        assert_eq!(calls.len(), 2);
        assert_eq!(brief["parts"][1]["goal"], "tests");
        // A good first answer: one call.
        assert_eq!(run(vec![good]).1.len(), 1);
    }

    /// Live test 2026-10-30: "impara a capire cosa lancerò fino a vincere nel 99%" was briefed as
    /// "puntando a un tasso di successo del 99%" with no word that no code can guarantee it.
    #[test]
    fn a_target_no_code_can_guarantee_is_said_with_its_measure() {
        let raw = json!({"goal": "un gioco che impara le mosse", "summary": "Un gioco da terminale.",
            "requirements": ["vincere nel 99% delle partite"], "interfaces": [], "constraints": [], "acceptance": [],
            "open_questions": [],
            "targets": [{"asked": "vincere nel 99%", "feasible": false,
                         "why": "contro mosse casuali nessun programma supera circa un terzo di vittorie.",
                         "measure": "oltre l'80% contro chi ripete una sequenza, circa il 33% contro mosse casuali."},
                        {"asked": "rispondere in meno di un secondo", "feasible": true, "why": "", "measure": ""},
                        {"asked": "", "feasible": false, "why": "x", "measure": "y"}, "no"]});
        let brief = validate(&raw).unwrap();
        assert_eq!(brief["targets"].as_array().unwrap().len(), 2);
        let line = understood(&brief, 10).unwrap();
        assert!(line.contains("Obiettivo «vincere nel 99%»: non si può garantire. contro mosse casuali"), "{line}");
        assert!(line.contains("Lo verifico così: oltre l'80% contro chi ripete una sequenza"), "{line}");
        assert!(!line.contains("meno di un secondo"), "a target the code meets is not a warning");
        assert!(render_for_model(&brief).unwrap().contains("\"targets\""));
        let none = validate(&json!({"goal": "g", "requirements": ["r"], "interfaces": [], "constraints": [], "acceptance": [],
                                    "open_questions": []})).unwrap();
        assert_eq!(none["targets"], json!([]));
        assert!(!render_for_model(&none).unwrap().contains("targets"));
        assert!(brief_schema()["required"].as_array().unwrap().contains(&json!("targets")));
        assert!(BRIEF_INSTRUCTION.contains("- targets:"));
    }

    #[test]
    fn test_brief_limits_follow_the_slowest_measured_model() {
        // test_environment_gaps.TimeLimits: Medium writes briefs at 8-9 tokens/s; limits follow measured speed.
        assert!(BRIEF_LIMIT_S as f64 >= BRIEF_TOKENS as f64 / 8.0);
        assert!(CHECK_LIMIT_S as f64 >= CHECK_TOKENS as f64 / 8.0);
    }

    /// collaudo-f72833bb, 2026-11-26: «Build an Express API … Add vitest tests» became a brief for
    /// «an Express-like API built using only Node.js built-in modules», because this text still
    /// said «no express or other npm packages», written before the offline npm mirror existed.
    /// collaudo-f72833bb, 2026-11-26: in the English app the questions before a job came in Italian
    /// («Ecco cosa preparo… Prima di scrivere il codice mi serve sapere… altrimenti… Rispondi qui»).
    #[test]
    fn the_questions_before_a_job_follow_the_apps_language() {
        let brief = json!({"goal": "A football game.", "requirements": ["a", "b"], "interfaces": [], "constraints": [], "acceptance": [], "targets": [],
            "open_questions": [{"question": "How many players?", "default": "", "changes_result": true}]});
        let english = earendel_i18n::in_english(|| questions_text(&brief).unwrap());
        assert!(english.starts_with("Here is what I will make: A football game."), "{english}");
        assert!(english.contains("Before I write the code I need to know:") && english.contains("1. How many players?") && english.ends_with("Answer here and I carry on from this request."), "{english}");
        for italian in ["Ecco", "Prima di", "Rispondi"] {
            assert!(!english.contains(italian), "{italian}: {english}");
        }
        assert!(questions_text(&brief).unwrap().starts_with("Ecco cosa preparo: A football game."));
    }

    /// collaudo-f72833bb, 2026-11-26: «make me an 8-bit football game with physics and sounds» was
    /// routed to one offline HTML page, but its brief read the Python environment and planned
    /// «an 8-bit style football game using Python».
    #[test]
    fn a_page_chosen_by_the_contract_is_briefed_as_a_page() {
        let request = json!("make me an 8-bit football game with physics and sounds");
        assert!(environment_for(&request, &json!("html")).contains("HTML"));
        assert!(environment_for(&request, &json!("python")).contains("Python"));
        let brief = brief_messages(&request, &json!("html"), &Value::Null).unwrap();
        let user = brief[1]["content"].as_str().unwrap();
        assert!(user.contains("Deliver the HTML itself") && !user.contains("python3 main.py"), "{user}");
    }

    #[test]
    fn the_node_environment_offers_the_offline_packages() {
        let node = ENVIRONMENT.iter().find(|(k, _)| *k == "node").map(|(_, v)| *v).unwrap();
        assert!(!node.contains("no express") && !node.contains("built-in modules only") && !node.contains("no npm"), "{node}");
        assert!(node.contains("express") && node.contains("vitest") && node.contains("skill offline-packages") && node.contains("build/node_modules"), "{node}");
        assert!(node.contains("node main.js"), "{node}");
    }

    #[test]
    fn test_the_environment_says_when_cargo_works() {
        // test_environment_gaps.BriefFaithful; since 2026-11-25 cargo runs, offline, for a std-only package.
        let rust = ENVIRONMENT.iter().find(|(k, _)| *k == "rust").map(|(_, v)| *v).unwrap();
        // Founder, 2026-11-29: a job's terminal reaches crates.io through the registry proxy; the strict
        // sandbox only the mirror.
        assert!(rust.contains("Cargo works with dependencies from those sources only") && rust.contains("crates.io when the job's terminal reaches") && rust.contains("skill offline-packages"), "{rust}");
        assert!(rust.contains("build/app"), "{rust}");
        let instruction = BRIEF_INSTRUCTION.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        assert!(instruction.contains("copy"));
        // Revisione 2026-11-29: the brief wrote "standard library only, no crates" as a constraint while
        // the skill and the tool table offer the mirror's crates, and a request naming clap or eframe got
        // a constraint against it. One rule, in English, naming the common crates (the brief model has no
        // tools to read the skill); the host's macOS module stays the default for a window.
        for contradiction in ["no crates", "never a GUI crate", "librerie", "vedi skill"] {
            assert!(!rust.contains(contradiction), "{contradiction}: {rust}");
        }
        assert!(rust.contains("Cargo.toml") && rust.contains("clap") && rust.contains("eframe") && rust.contains("macOS module"), "{rust}");
        for gone in ["no packages beyond the standard library", "independent reviewer"] {
            assert!(!instruction.contains(gone), "{gone}");
        }
        assert!(instruction.contains("libraries only as the environment says"), "{instruction}");
    }

    fn brief() -> Value {
        json!({"goal": "Uno strumento che conta i colori.", "requirements": ["Legge lo schermo due volte al secondo.",
            "Mostra il conteggio in una finestra."], "interfaces": ["finestra"], "constraints": ["offline"],
            "acceptance": ["Su quattro colori mostra 4."], "open_questions": [
                {"question": "Che tema?", "changes_result": false, "default": "tema scuro"}]})
    }

    #[test]
    fn test_validation_keeps_complete_briefs_and_rejects_empty_ones() {
        assert_eq!(validate(&brief()).unwrap()["requirements"], brief()["requirements"]);
        let mut cleaned = brief();
        cleaned["open_questions"] = json!([{"question": " Q? ", "changes_result": "yes"}, "x"]);
        assert_eq!(validate(&cleaned).unwrap()["open_questions"], json!([{"question": "Q?", "changes_result": false, "default": ""}]));
        let mut bad = brief();
        bad["acceptance"] = json!("x");
        assert!(validate(&bad).is_err());
        assert!(validate(&Value::Null).is_err());
    }

    #[test]
    fn test_chat_texts_show_the_understanding_and_ask_only_blocking_questions() {
        let text = understood(&brief(), 10).unwrap();
        assert!(text.starts_with("Ecco cosa preparo: Uno strumento che conta i colori."));
        assert!(text.contains("tema scuro"));
        assert!(blocking_questions(&brief()).unwrap().is_empty());
    }

    #[test]
    fn a_question_with_a_default_never_stops_the_job() {
        let mut b = brief();
        b["open_questions"] = json!([
            {"question": "Si spara o si schiva?", "changes_result": true, "default": "si spara"},
            {"question": "Quale file leggo?", "changes_result": true, "default": ""}]);
        let asked = blocking_questions(&b).unwrap();
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert_eq!(asked[0]["question"], "Quale file leggo?");
        assert!(understood(&b, 10).unwrap().contains("si spara"));
    }

    #[test]
    fn test_italian_is_named() {
        let text = json!("Mi fai uno script Python che prende una cartella di foto e le rinomina con la data?");
        assert_eq!(request_language(&text), Some("Italian"));
        assert_eq!(request_language(&json!("ok")), None);
        let messages = brief_messages_with(&text, &json!("python"), &Value::Null, None).unwrap();
        let content = messages[1]["content"].as_str().unwrap();
        assert!(content.contains("The person writes in Italian"));
        assert!(content.contains("write the brief in English"));
        assert!(content.contains("the summary and the open questions (question and default) in Italian"));
        let messages = brief_messages_with(&text, &json!("python"), &Value::Null, Some("Italian")).unwrap();
        assert!(messages[1]["content"].as_str().unwrap().contains("write every field of the brief in Italian"));
    }

    #[test]
    fn the_person_reads_the_brief_only_in_their_own_language() {
        let italian = json!("vorrei uno script che trova i file duplicati in una cartella e scrive il rapporto");
        let english = json!("I want a script that finds the duplicate files in a folder and writes the report");
        assert!(!readable_by_person_with(&italian, None));
        assert!(readable_by_person_with(&english, None));
        assert!(readable_by_person_with(&italian, Some("Italian")));
        assert!(!readable_by_person_with(&json!("csv"), None), "no clear language: not shown");
    }

    #[test]
    fn test_the_chat_shows_the_summary_in_the_persons_language() {
        let brief = validate(&json!({"goal": "Rename photos by date.", "summary": "Rinomino le foto con la data.",
            "requirements": ["Read EXIF dates."], "interfaces": [], "constraints": [], "acceptance": [], "open_questions": []}))
        .unwrap();
        let shown = understood(&brief, 10).unwrap();
        assert!(shown.contains("Rinomino le foto con la data."));
        assert!(!shown.contains("Read EXIF dates."));
        let without = validate(&json!({"goal": "G", "requirements": ["R"], "interfaces": [], "constraints": [],
            "acceptance": [], "open_questions": []}))
        .unwrap();
        assert!(understood(&without, 10).unwrap().contains("1. R"));
        for (en, expected) in [(false, "… e un altro requisito."), (true, "… and one more requirement.")] {
            assert!(earendel_i18n::in_language(en, || understood(&without, 0).unwrap()).contains(expected));
        }
    }

    #[test]
    fn sanitize_drops_tools_and_repairs_literals() {
        let request = json!("L'intestazione \u{e8} 'gruppo\tconteggio\tsomma\tmedia' sempre.");
        let brief = json!({"goal": "G", "requirements": ["Header 'gruppo\\tconteggio\\t somma\\tmedia'.", "Run cargo test."],
            "interfaces": [], "constraints": ["x".repeat(600)], "acceptance": [], "open_questions": []});
        let (clean, dropped) = sanitize(&brief, &request, &json!("rust")).unwrap();
        assert_eq!(clean["requirements"], json!(["Header 'gruppo\\tconteggio\\tsomma\\tmedia'."]));
        assert_eq!(clean["constraints"], json!([]));
        let whys: Vec<&str> = dropped.iter().map(|row| row["why"].as_str().unwrap()).collect();
        assert_eq!(whys, ["literal_repaired", "unavailable_tool", "cut_at_limit"]);
        // open_questions that is not a list stays as it was (Python changes the questions in place).
        let odd = json!({"goal": "G", "requirements": ["R"], "open_questions": {}});
        assert_eq!(sanitize(&odd, &json!("x"), &json!("rust")).unwrap().0["open_questions"], json!({}));
    }

    #[test]
    fn open_level_leftovers_keep_package_manager_steps() {
        let items = json!(["npm install express", "npx jest", "pip install pandas", "pip3 install click", "poetry install", "yarn test"]);
        let brief = json!({"goal": "G", "requirements": items, "interfaces": [], "open_questions": []});
        for open in [false, true] {
            let (cleaned, _) = sanitize_for(&brief, &json!("Make the project"), &json!("python"), open).unwrap();
            assert_eq!(cleaned["requirements"], if open { items.clone() } else { json!([]) });
        }
    }

    /// At the open level the brief's environment says Cargo package and `cargo run`: an item that says
    /// so is kept there, and still dropped at a fenced level (where the request does not name cargo).
    #[test]
    fn the_open_level_keeps_brief_items_that_name_cargo() {
        let request = json!("Write a small command-line tool in Rust that counts words in a text file.");
        let brief = json!({"goal": "G", "requirements": ["R"], "interfaces": ["CLI: cargo run -- FILE", "Cargo.toml names the package wc"], "open_questions": []});
        assert_eq!(sanitize_for(&brief, &request, &json!("rust"), true).unwrap().0["interfaces"], brief["interfaces"]);
        assert_eq!(sanitize_for(&brief, &request, &json!("rust"), false).unwrap().0["interfaces"], json!([]));
    }

    #[test]
    fn test_technical_choices_are_never_asked() {
        assert!(BRIEF_INSTRUCTION.contains("never\n  about how to build it"));
    }

    /// final6 live test (2026-10-30): "falle fare in parallelo a più aiutanti" became a program
    /// requirement ("processing in parallel using multiple workers"), so the reviewer demanded threads
    /// and Arc wrote a ThreadPoolExecutor instead of using helpers.
    #[test]
    fn how_the_work_is_done_is_not_a_requirement_of_the_program() {
        assert!(BRIEF_INSTRUCTION.contains("How the person wants the work done"));
        assert!(BRIEF_INSTRUCTION.contains("never turn it into a requirement, a constraint or an acceptance check"));
    }

    /// Independent pieces (builder subagents): kept from two up, each with a goal and files.
    #[test]
    fn the_brief_keeps_two_or_more_independent_parts() {
        let base = || json!({"goal": "G", "requirements": ["R"], "interfaces": [], "constraints": [], "acceptance": [],
                             "open_questions": [], "targets": []});
        let mut two = base();
        two["parts"] = json!([{"goal": "A", "files": ["a.py", " "], "check": "python_test"}, {"goal": "B", "files": ["b.py"], "check": ""},
                              {"goal": "", "files": ["c.py"], "check": ""}, {"goal": "D", "files": [], "check": ""}]);
        let kept = validate(&two).unwrap();
        assert_eq!(kept["parts"], json!([{"goal": "A", "files": ["a.py"], "check": "python_test"}, {"goal": "B", "files": ["b.py"], "check": ""}]));
        let mut one = base();
        one["parts"] = json!([{"goal": "A", "files": ["a.py"], "check": ""}]);
        assert!(validate(&one).unwrap().get("parts").is_none(), "one piece is no split");
        assert!(validate(&base()).unwrap().get("parts").is_none(), "an older brief without parts stays valid");
        assert!(brief_schema()["required"].as_array().unwrap().contains(&json!("parts")));
        assert!(BRIEF_INSTRUCTION.contains("- parts: when the work splits into pieces that do not depend on each other"));
    }

    #[test]
    fn the_planned_programs_are_the_parts_top_level_sources() {
        // Live test 2026-10-30, b2: the parts the brief found.
        let brief = json!({"parts": [
            {"goal": "A", "files": ["fiscal_code_validator.py", "tests/test_fiscal_code.py"], "check": ""},
            {"goal": "B", "files": ["temp_converter.py", "tests/test_temp_converter.py", "test_extra.py"], "check": ""},
            {"goal": "C", "files": ["palindrome_finder.py", "README.md", "lib/helper.py"], "check": ""}]});
        assert_eq!(planned_programs(&brief), vec!["fiscal_code_validator.py", "temp_converter.py", "palindrome_finder.py"]);
        assert!(planned_programs(&json!({})).is_empty() && planned_programs(&Value::Null).is_empty());
    }

}

/// Founder, 2026-11-29: no cap cuts a slow model. The brief and its check ask for no thinking, but a
/// model's lowest level may still reason a little and that counts in their output: at 3,000 and 1,500
/// tokens they were cut. Now they may write as much
/// as the model's served context, and their time is a full-length turn at 8 tokens/s.
#[cfg(test)]
mod no_caps_on_a_slow_model {
    use super::*;
    use crate::developer_tools::{ACTOR_OUTPUT_TOKENS, ACTOR_TURN_LIMIT_S};

    #[test]
    fn the_brief_and_its_check_are_not_cut_by_a_token_cap_or_its_time() {
        assert_eq!((BRIEF_TOKENS, CHECK_TOKENS), (ACTOR_OUTPUT_TOKENS, ACTOR_OUTPUT_TOKENS));
        assert!(BRIEF_LIMIT_S >= ACTOR_TURN_LIMIT_S && CHECK_LIMIT_S >= ACTOR_TURN_LIMIT_S);
        // Qwen3.8 27B at 10 tokens/s writes its whole window inside the limit.
        assert!(BRIEF_LIMIT_S as f64 >= ACTOR_OUTPUT_TOKENS as f64 / 10.0);
    }

    #[test]
    fn a_job_and_its_parts_have_no_hour_cap() {
        // A job ends at finish, at the person's Stop or at its turn count; an hour (1.5 for a slow model)
        // stopped Qwen3.8 27B and could stop Inkling 2 Mini on a long job.
        assert!(earendel_core::developer_intent::DEVELOPER_LIMIT_S >= 24 * 3600);
        // A helper and a builder part: no wall clock at all (Subagent::budget has turns and bytes only).
    }
}
