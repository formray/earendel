use super::*;

pub(super) fn render_state(t: &ToolState) -> Vec<Value> {
    render_with(t, t.compacted, t.compact_note.as_deref())
}

/// The view with the first `folded` exchanges replaced by `note`.
pub(super) fn render_with(t: &ToolState, folded: usize, note: Option<&str>) -> Vec<Value> {
    let mut view: Vec<Value> = t.opening.iter().take(2).cloned().collect();
    if let Some(note) = note.filter(|_| folded > 0) {
        view.push(json!({"role": "user", "content": note}));
    }
    view.extend(t.exchanges.iter().skip(folded).flatten().cloned());
    view
}

/// Folded text is cut to this many characters in the compact state.
const NOTE_CHARS: usize = 600;

/// The compact state that stands for the first `folded` exchanges: built from what the host knows,
/// without a model call. The files on disk stay authoritative.
pub(super) fn compact_state(t: &ToolState, folded: usize) -> String {
    let mut note = format!(
        "[host] {folded} earlier steps were compacted to fit the context; this is their state. The files on disk are current: read again what you need."
    );
    if !t.written_files.is_empty() {
        let files: Vec<&str> = t.written_files.iter().map(String::as_str).take(60).collect();
        let more = t.written_files.len().saturating_sub(files.len());
        note.push_str(&format!("\nFiles you wrote in this job: {}{}", files.join(", "), if more > 0 { format!(" and {more} more") } else { String::new() }));
    }
    if !t.ran.is_empty() {
        note.push_str("\nThe last runs (newest last):");
        for r in &t.ran {
            let outcome = match (r["ok"].as_bool(), r["exit_code"].as_i64()) {
                (Some(true), _) => "passed".to_string(),
                (_, Some(code)) => format!("failed, exit code {code}"),
                _ => "failed".to_string(),
            };
            let excerpt = text::head(&py::str_or_empty(&r["excerpt"]), 200).replace('\n', " ");
            note.push_str(&format!("\n- {}: {outcome}{}", py::str_or_empty(&r["what"]), if excerpt.is_empty() { String::new() } else { format!(": {excerpt}") }));
        }
    }
    if t.plan_exchange < folded {
        if let Some(lines) = plan_lines(&t.plan) {
            note.push_str(&format!("\nYour current plan (keep it current with update_plan):\n{lines}"));
        }
    }
    let corrections: Vec<&String> = t.delivered_corrections.iter().take_while(|(exchange, _)| *exchange < folded).map(|(_, c)| c).collect();
    if !corrections.is_empty() {
        note.push_str("\nThe person's corrections, in order:");
        for c in corrections {
            note.push('\n');
            note.push_str(c);
        }
    }
    let last_words = t.exchanges[..folded.min(t.exchanges.len())].iter().rev().flatten()
        .filter(|m| m["role"] == "assistant")
        .map(|m| text::strip(&py::str_of(&m["content"])).to_string())
        .find(|c| !c.is_empty());
    if let Some(words) = last_words {
        note.push_str(&format!("\nYour last note before this point: {}", text::head(&words, NOTE_CHARS)));
    }
    note
}

/// A step's diff in the chat is cut here; the whole one is in Rivedi o annulla.
pub const STEP_DIFF_BYTES: usize = 3000;

pub const PLAN_STATUSES: [&str; 3] = ["todo", "doing", "done"];

/// update_plan's steps checked: 1 to 30 steps, each a text and one of the three statuses (todo when
/// left out), at most one step doing. Later steps marked doing become todo, and the note says so.
pub fn checked_plan(steps: &Value) -> Result<(Value, Option<&'static str>), &'static str> {
    let Some(list) = steps.as_array().filter(|l| !l.is_empty() && l.len() <= 30) else {
        return Err("steps must be a list of 1 to 30 steps");
    };
    let mut plan = Vec::new();
    let mut doing = false;
    let mut demoted = false;
    for x in list {
        if !py::is_dict(x) || !py::is_str(get(x, "step")) {
            return Err("each step needs a step text");
        }
        let status = if py::has(x, "status") { get(x, "status").as_str() } else { Some("todo") };
        let Some(mut status) = status.filter(|v| PLAN_STATUSES.contains(v)) else {
            return Err("status must be todo, doing or done");
        };
        if status == "doing" {
            if doing {
                status = "todo";
                demoted = true;
            }
            doing = true;
        }
        plan.push(Value::from_iter([("step", s(text::head(&py::str_of(get(x, "step")), 200))), ("status", s(status))]));
    }
    let open = plan.iter().any(|x| get(x, "status").as_str() == Some("todo"));
    let note = if demoted {
        Some("Only one step can be doing: the later ones are todo.")
    } else if !doing && open {
        // Prova guidata 2026-11-27: a plan of six todo steps stayed «0 of 6 done» to the end.
        Some("Mark the step you start now as doing, and each finished step as done, with update_plan.")
    } else {
        None
    };
    Ok((Value::Array(plan), note))
}

/// Tool calls without an update after which the plan is shown again.
pub const PLAN_REMINDER_CALLS: u32 = 3;

/// The plan shown again in a tool result when `calls` calls went by without updating it and a step
/// is still open: the person reads the plan in the chat, and it ticks only when the model updates it.
pub fn plan_reminder(plan: &Value, calls: u32) -> Option<String> {
    let steps = plan.as_array()?;
    if calls < PLAN_REMINDER_CALLS || !steps.iter().any(|x| get(x, "status").as_str() != Some("done")) {
        return None;
    }
    Some(format!("Your plan, as the person sees it now:\n{}\nIf a step is finished or another started, send update_plan before the next step.", plan_lines(plan)?))
}

/// The plan as the model reads it again: one `[status] step` line per step.
fn plan_lines(plan: &Value) -> Option<String> {
    let steps = plan.as_array().filter(|l| !l.is_empty())?;
    Some(steps.iter().map(|x| format!("- [{}] {}", py::str_of(get(x, "status")), py::str_of(get(x, "step")))).collect::<Vec<_>>().join("\n"))
}

/// `float(text)` as Python parses it (surrounding whitespace, underscores between digits,
/// inf/nan spellings).
pub(crate) fn parse_float(raw: &str) -> Option<f64> {
    let t = text::strip(raw);
    let lower = t.to_ascii_lowercase();
    let plain = lower.trim_start_matches(['+', '-']);
    if ["inf", "infinity", "nan"].contains(&plain) {
        let negative = lower.starts_with('-');
        let x = if plain == "nan" { f64::NAN } else { f64::INFINITY };
        return Some(if negative { -x } else { x });
    }
    if t.contains("__") || t.starts_with('_') || t.ends_with('_') {
        return None;
    }
    let cleaned = t.replace('_', "");
    if cleaned.is_empty() || !cleaned.chars().all(|c| c.is_ascii_digit() || "+-.eE".contains(c)) {
        return None;
    }
    cleaned.parse::<f64>().ok()
}

/// A regular file's bytes (never through a link), or None.
/// Tags the host frames prompts with (the opening's person_files, the brief's request, runtime,
/// environment and attached_files).
const FRAMES: [&str; 5] = ["person_files", "attached_files", "request", "runtime", "environment"];

/// A preview cannot open or close a block the host frames it in (a file's own text saying
/// `</person_files>` would read as the host's words): the `<` of any such tag, in any case,
/// becomes `&lt;`.
pub(super) fn unframed(preview: &str) -> String {
    let lower = preview.to_ascii_lowercase();
    let mut out = String::with_capacity(preview.len());
    for (i, c) in preview.char_indices() {
        if c == '<' {
            let rest = lower[i + 1..].strip_prefix('/').unwrap_or(&lower[i + 1..]);
            if FRAMES.iter().any(|tag| rest.starts_with(tag)) {
                out.push_str("&lt;");
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// An attached document's summary for the opening (M1.13 rows): its kind and size in pages,
/// whether it has text, and the first lines of its first page. Returns the text, for read_file.
/// What read_file shows of a document from `start`: at most READ_CHARS characters of its pages.
pub(super) fn document_reply(path: &str, sha: &str, doc: &earendel_documents::Document, start: usize, ctx: i64) -> Value {
    let read = doc.excerpt(start, earendel_documents::READ_CHARS).and_then(|excerpt| {
        if excerpt.first < excerpt.last && excerpt.text.len() > (ctx.max(0) as usize) / 2 {
            // Extracted pages are at most PAGE_CHARS Unicode scalars. A dense page stays
            // navigable even on Light; a later call reads the next one by its original number.
            doc.excerpt(start, earendel_documents::PAGE_CHARS)
        } else {
            Ok(excerpt)
        }
    });
    let excerpt = match read {
        Ok(excerpt) => excerpt,
        Err(reason) => return Value::from_iter([("ok", json!(false)), ("path", s(path)), ("reason", s(&reason)), ("pages", json!(doc.pages.len()))]),
    };
    let mut out = Value::from_iter([
        ("ok", json!(true)),
        ("path", s(path)),
        ("document", s(doc.kind.label())),
        ("pages", json!(excerpt.pages)),
        ("first_page", json!(excerpt.first)),
        ("last_page", json!(excerpt.last)),
        ("content", s(&excerpt.text)),
    ]);
    if !sha.is_empty() {
        out["sha256"] = s(sha);
    }
    if excerpt.cut {
        out["truncated"] = json!(true);
    }
    if let Some(next) = excerpt.next() {
        out["next_page"] = json!(next);
    }
    if !doc.has_text() {
        out["note"] = s("No text found: the pages may be scanned images, which read_file cannot read.");
    }
    out
}

pub(super) fn describe_document(item: &mut Value, kind: Option<earendel_documents::Kind>, bytes: &[u8], lines: usize, chars: usize) -> Option<earendel_documents::Document> {
    let kind = kind?;
    py::set(item, "reference", json!(kind.is_reference()));
    match earendel_documents::extract(kind, bytes) {
        Ok(doc) => {
            py::set(item, "document", s(&doc.summary()));
            py::set(item, "has_text", json!(doc.has_text()));
            let first = doc.pages.first().map(|p| p.text.as_str()).unwrap_or("");
            let shown: Vec<&str> = text::splitlines_iter(first, false).take(lines).map(|l| text::head(l, 300)).collect();
            py::set(item, "preview", s(text::head(&shown.join("\n"), chars)));
            Some(doc)
        }
        Err(reason) => {
            py::set(item, "document", s(kind.label()));
            py::set(item, "unreadable", s(&reason));
            None
        }
    }
}

pub(super) fn read_regular(path: &std::path::Path, max: usize) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.file_type().is_file() || meta.len() as usize > max {
        return None;
    }
    let mut data = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut data).ok()?;
    Some(data)
}

/// The member names of a ZIP, from its central directory; empty for anything that is not a whole
/// archive as `export_zip` writes it.
pub(super) fn zip_names(bytes: &[u8]) -> Vec<String> {
    let u16_at = |at: usize| bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let u32_at = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let Some(end) = (0..bytes.len().saturating_sub(21)).rev().find(|&i| bytes[i..].starts_with(b"PK\x05\x06")) else { return Vec::new() };
    let (Some(count), Some(mut at)) = (u16_at(end + 10), u32_at(end + 16)) else { return Vec::new() };
    let mut names = Vec::new();
    for _ in 0..count {
        if !bytes.get(at..).is_some_and(|b| b.starts_with(b"PK\x01\x02")) {
            return Vec::new();
        }
        let (Some(name), Some(extra), Some(comment)) = (u16_at(at + 28), u16_at(at + 30), u16_at(at + 32)) else { return Vec::new() };
        let Some(raw) = bytes.get(at + 46..at + 46 + name) else { return Vec::new() };
        names.push(String::from_utf8_lossy(raw).into_owned());
        at += 46 + name + extra + comment;
    }
    names
}

/// What Arc reads when it may delegate (Rust only; the delegate tool says how).
pub const TEAMWORK: &str = "<teamwork>When the request has parts that do not depend on each other, or the person asks for agents or subagents: give each part to delegate with kind build (its files and its check), all in the same turn so they are built at the same time; then integrate them, run the checks and finish. Small or tightly coupled work you do yourself: a project of a few files is faster built by you alone than handed out.</teamwork>";

/// `date.today().isoformat()` (local time).
pub(super) fn today() -> String {
    // SAFETY: time and localtime_r only write into values we own.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        format!("{:04}-{:02}-{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday)
    }
}

fn cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff)
}

/// Sources with Chinese, Japanese or Korean characters when the request has none.
pub fn foreign_script_files(sources: &[(String, String)], request: &str) -> Vec<String> {
    if request.chars().any(cjk) {
        return Vec::new();
    }
    sources.iter().filter(|(_, t)| t.chars().any(cjk)).map(|(p, _)| p.clone()).collect()
}

/// Program files whose regular expressions read words as ASCII letters only (`[a-z]+`,
/// `[A-Za-z']+`, `[^a-zA-Z]+`): on people's text they cut accented letters. Live final26:
/// `re.findall(r"[a-z]+", ...)` counted «città» as «citt» and lost «è», and neither the review nor
/// the model's own tests (ASCII words only) saw it. Live final27d: `[a-zA-Z0-9]+` cut «perché» the
/// same way, so digits and the underscore do not make a class read accents; a class with other
/// letters does. `\w` under `re.ASCII` and `in string.ascii_letters` are the same split.
pub fn ascii_word_files(sources: &[(String, String)]) -> Vec<String> {
    const CODE: [&str; 11] = ["py", "js", "mjs", "cjs", "ts", "rb", "php", "go", "java", "swift", "rs"];
    let code = |path: &str| path.rsplit_once('.').is_some_and(|(_, ext)| CODE.contains(&ext));
    sources.iter().filter(|(p, t)| code(p) && ascii_word_class(t)).map(|(p, _)| p.clone()).collect()
}

fn ascii_word_class(text: &str) -> bool {
    let ascii_flag = |l: &str| {
        l.contains("re.ASCII") || l.contains("(?a)") || ["re.A)", "re.A,", "re.A |", "re.A|", "|re.A", "| re.A"].iter().any(|f| l.contains(f))
    };
    if text.lines().any(|l| (l.contains("\\w") && ascii_flag(l)) || l.contains("in string.ascii_letters")) {
        return true;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '[' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        if chars.get(j) == Some(&'^') {
            j += 1;
        }
        let start = j;
        while j < chars.len() && chars[j] != ']' && chars[j] != '\n' {
            j += if chars[j] == '\\' { 2 } else { 1 };
        }
        if j >= chars.len() || chars[j] != ']' {
            // Not a class (a list over several lines, a quoted «[»): go on from the line's end.
            i = j;
            continue;
        }
        let class: String = chars[start..j].iter().collect();
        let rest = class.replace("a-z", "").replace("A-Z", "").replace("\\'", "").replace("\\-", "");
        let words = rest.replace("0-9", "").replace("\\d", "").replace('_', "");
        let letters = class.contains("a-z") || class.contains("A-Z");
        let repeated = matches!(chars.get(j + 1), Some('+' | '*' | '{'));
        if letters && repeated && words.chars().all(|c| matches!(c, '\'' | '’' | '-')) {
            // With digits or «_» it may check a code or a name whole ([a-z0-9_]+ in fullmatch,
            // /^[a-z0-9-]+$/): that is not a word split.
            let line_start = chars[..i].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let line: String = chars[line_start..].iter().take_while(|&&c| c != '\n').collect();
            let whole = line.contains("fullmatch") || (i > 0 && chars[i - 1] == '^');
            if words == rest || !whole {
                return true;
            }
        }
        i = j + 1;
    }
    false
}

/// What finish does with the seeded data helper.
#[derive(Debug, PartialEq, Eq)]
pub enum HelperVerdict {
    /// A source uses it.
    Keep,
    /// Unused while a source converts numbers by hand: refuse finish once.
    Block,
    /// Unused: not delivered.
    Remove,
}

pub fn helper_verdict(name: &str, sources: &[(String, String)], blocks: i64) -> HelperVerdict {
    let module = name.trim_end_matches(".py").trim_end_matches(".js");
    let others: Vec<&String> = sources.iter().filter(|(p, _)| p != name).map(|(_, t)| t).collect();
    if others.iter().any(|t| t.contains(module)) {
        return HelperVerdict::Keep;
    }
    let by_hand = if name.ends_with(".js") { ["parseFloat(", "Number("] } else { ["float(", "Decimal("] };
    if blocks < 1 && others.iter().any(|t| by_hand.iter().any(|f| t.contains(f))) {
        HelperVerdict::Block
    } else {
        HelperVerdict::Remove
    }
}
