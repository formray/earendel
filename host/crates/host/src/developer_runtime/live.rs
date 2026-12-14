//! `LiveView`: what the person sees while a project job works (founder, 2026-10-20): the actor's
//! reasoning streaming in a reasoning block (animated while it thinks), the actions it took, and
//! the current phase with its clocks. Posted at most once a second, and only when it changed;
//! failures never touch the job.
//!
//! The state lives here; the loop, the turn and the pending flush task belong to the host (the
//! Python proxy object in the bridge), so every method takes the [`Rt`] and the view's handle.

use crate::language::{pick, tr, trf};
use super::py;
use super::{Rt, RtErr, R};
use crate::chat_agent::support::monotonic;
use earendel_job::jobs_py as jp;
use pycompat::text;
use serde_json::{json, Value};
use std::sync::Mutex;

pub const LIVE_ROWS: usize = 60;
/// What a change's row opens on: its output and diffs, cut here (the job cuts each diff first).
pub const STEP_DIFF_CHARS: usize = 4000;
/// A file's card in the message: at most this much of its diff (the rest is in Rivedi o annulla).
pub const CARD_DIFF_CHARS: usize = 8000;
/// At most this many cards and this much diff in one message; the others are counted.
pub const CARDS: usize = 12;
pub const CARDS_CHARS: usize = 40_000;
/// The path EarendelWindow intercepts to open Annulla questo lavoro on the chat's project.
pub const UNDO_LINK: &str = "/earendel/open-undo";

/// `html.escape(value, quote=True)`, with the apostrophe as `&#39;`: Open WebUI's page reverses its
/// own escaping, which writes `&#39;`, and left `&#x27;` on screen (live test final17: "Module
/// &#x27;soci&#x27;" in a step line).
fn attribute(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// `step_blocks(rows, dropped)`: rows as Open WebUI tool-call blocks. Consecutive ones fold into
/// one "N steps" line that opens on a row per step, and each row on its command and output tail
/// (checked in Open WebUI 0.11.4; nested <details> are not: the first inner close ends the outer
/// block).
pub fn step_blocks(rows: &[Value], dropped: usize) -> String {
    step_blocks_from(rows, dropped, 1)
}

/// [`step_blocks`] numbering its rows from `first`: the stream's segments keep distinct ids.
fn step_blocks_from(rows: &[Value], dropped: usize, first: usize) -> String {
    let mut all: Vec<Value> = Vec::new();
    if dropped > 0 {
        all.push(json!({"name": format!("{dropped} {}", pick("passaggi precedenti", "earlier steps"))}));
    }
    all.extend(rows.iter().cloned());
    all.iter()
        .enumerate()
        .map(|(i, row)| {
            // Empty arguments and output are left empty, not «{}» and «""»: Open WebUI shows its
            // «Input» and «Output» boxes for any non-empty attribute (defect 12 c).
            let arguments = match row.get("arguments") {
                Some(v) if py::truthy(v) => pycompat::json::dumps_utf8(v),
                _ => String::new(),
            };
            let output = match row.get("output") {
                Some(v) if py::truthy(v) => pycompat::json::dumps_utf8(v),
                _ => String::new(),
            };
            format!(
                "<details type=\"tool_calls\" done=\"true\" id=\"step-{}\" name=\"{}\" arguments=\"{}\" result=\"{}\">\n<summary>Tool Executed</summary>\n</details>",
                i + first,
                attribute(&py::str_of(row.get("name").unwrap_or(&Value::Null))),
                attribute(&arguments),
                attribute(&output),
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A file's card from a diff event's or the journal review's file: only one with a text diff.
fn card_of(file: &Value) -> Option<Value> {
    let diff = file.get("diff").and_then(Value::as_str).filter(|d| !d.trim().is_empty())?;
    Some(json!({
        "path": file.get("path").cloned().unwrap_or(Value::Null),
        "plus": file.get("plus").cloned().unwrap_or(Value::Null),
        "minus": file.get("minus").cloned().unwrap_or(Value::Null),
        "diff": diff,
        "truncated": file.get("diff_truncated").and_then(Value::as_bool).unwrap_or(false),
    }))
}

/// A step's text as Markdown shows it literally: one line, no HTML, no emphasis or links.
pub(crate) fn plain(value: &str) -> String {
    let line = value.split_whitespace().collect::<Vec<_>>().join(" ").replace('<', "\u{2039}").replace('>', "\u{203a}");
    // Only where Markdown would read markup: an escape is a token of its own, and while the message
    // streams Open WebUI draws the text before it word by word with a space after each (TextToken):
    // «leggi\\_dati.py» read «leggi _dati.py» (live 2026-11-30). A `_` inside a word is never emphasis,
    // a `#` after the first character is no heading, a `|` in one line is no table.
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    for (i, &c) in chars.iter().enumerate() {
        let word = |at: Option<&char>| at.is_some_and(|x| x.is_alphanumeric());
        let literal = match c {
            '_' => i > 0 && word(chars.get(i - 1)) && word(chars.get(i + 1)),
            '#' | '|' => i > 0,
            _ => false,
        };
        if !literal && "\\`*_[]#|~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// What the steps did, by kind, for the one-line summary: how many, how many failed, and for files
/// which ones (each counted once).
#[derive(Debug, Clone, Default)]
pub struct Tally {
    pub counts: std::collections::BTreeMap<&'static str, (usize, usize)>,
    pub read: std::collections::BTreeSet<String>,
    pub changed: std::collections::BTreeSet<String>,
    /// Files the journal marks as added (`op`), so the summary says «ha creato», not «ha modificato».
    pub created: std::collections::BTreeSet<String>,
}

/// The summary's kind of a tool, or None for the ones it leaves out (plan, guides, finish).
fn kind_of(tool: &str) -> Option<&'static str> {
    Some(match tool {
        "read_file" | "list_files" | "search_files" | "query_table" => "read",
        "write_file" | "apply_edit" | "notebook_edit" | "delete_file" => "change",
        "run_command" | "command_status" | "try_input_variants" => "command",
        "run_check" => "check",
        "web_search" => "search",
        "read_web_page" => "page",
        "observe_app" | "check_web" | "view_image" | "use_app" => "app",
        _ => return None,
    })
}

impl Tally {
    fn add(&mut self, row: &Value) {
        let Some(kind) = row.get("tool").and_then(Value::as_str).and_then(kind_of) else { return };
        let ok = row.get("ok").and_then(Value::as_bool).unwrap_or(false);
        let entry = self.counts.entry(kind).or_default();
        entry.0 += 1;
        entry.1 += usize::from(!ok);
        let path = row.get("arguments").and_then(|a| a.get("path")).and_then(Value::as_str).filter(|_| ok);
        match (kind, path) {
            ("read", Some(p)) => {
                self.read.insert(p.to_string());
            }
            ("change", Some(p)) => {
                self.changed.insert(p.to_string());
            }
            _ => {}
        }
    }

    /// The journal's files of a diff event: those it marks as added are created.
    fn note_ops(&mut self, files: &[Value]) {
        for f in files {
            let (Some(path), Some(op)) = (f.get("path").and_then(Value::as_str), f.get("op").and_then(Value::as_str)) else { continue };
            if op == "added" {
                self.created.insert(path.to_string());
            } else {
                self.created.remove(path);
            }
        }
    }

    /// A changed path the journal saw added (paths match whole, or one ends with the other as a part).
    fn was_created(&self, path: &str) -> bool {
        self.created.iter().any(|c| c == path || c.ends_with(&format!("/{path}")) || path.ends_with(&format!("/{c}")))
    }

    /// "ha letto 3 file, ha eseguito 5 comandi (1 fallito)" at the end, "legge 3 file, …" while it
    /// works; empty before any counted step.
    pub fn phrase(&self, past: bool) -> String {
        let count = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let failed = |n: usize, one: &str, many: &str| if n == 0 { String::new() } else { format!(" ({n} {})", if n == 1 { one } else { many }) };
        let mut parts = Vec::new();
        // New files first, as «crea» / «ha creato»; the others stay «modifica».
        let created = self.changed.iter().filter(|p| self.was_created(p)).count();
        if created > 0 {
            parts.push(format!("{} {}", if past { pick("ha creato", "created") } else { pick("crea", "creates") }, count(created, "file", pick("file", "files"))));
        }
        for kind in ["read", "change", "command", "check", "search", "page", "app"] {
            let Some(&(n, bad)) = self.counts.get(kind) else { continue };
            let (now, then, what, fail) = match kind {
                "read" => (pick("legge", "reads"), pick("ha letto", "read"), count(self.read.len(), "file", pick("file", "files")),
                           failed(bad, pick("lettura fallita", "read failed"), pick("letture fallite", "reads failed"))),
                "change" => (pick("modifica", "changes"), pick("ha modificato", "changed"), count(self.changed.len() - created, "file", pick("file", "files")),
                             failed(bad, pick("modifica fallita", "change failed"), pick("modifiche fallite", "changes failed"))),
                "command" => (pick("esegue", "runs"), pick("ha eseguito", "ran"), count(n, pick("comando", "command"), pick("comandi", "commands")),
                              failed(bad, pick("fallito", "failed"), pick("falliti", "failed"))),
                "check" => (pick("fa", "runs"), pick("ha fatto", "ran"), count(n, pick("controllo", "check"), pick("controlli", "checks")),
                            failed(bad, pick("fallito", "failed"), pick("falliti", "failed"))),
                "search" => (pick("fa", "makes"), pick("ha fatto", "made"), count(n, pick("ricerca sul web", "web search"), pick("ricerche sul web", "web searches")),
                             failed(bad, pick("fallita", "failed"), pick("fallite", "failed"))),
                "page" => (pick("legge", "reads"), pick("ha letto", "read"), count(n, pick("pagina web", "web page"), pick("pagine web", "web pages")),
                           failed(bad, pick("fallita", "failed"), pick("fallite", "failed"))),
                _ => (pick("prova", "tries"), pick("ha provato", "tried"), count(n, pick("volta l\u{2019}app", "time the app"), pick("volte l\u{2019}app", "times the app")),
                      failed(bad, pick("non riuscita", "failed"), pick("non riuscite", "failed"))),
            };
            if what.starts_with("0 ") && fail.is_empty() {
                continue;
            }
            parts.push(format!("{} {what}{fail}", if past { then } else { now }));
        }
        let joined = parts.join(", ");
        let mut chars = joined.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().chain(chars).collect(),
            None => String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LiveState {
    pub reasoning: String,
    pub rows: Vec<Value>,
    pub dropped: usize,
    pub thinking: bool,
    pub turn_started: f64,
    pub last_post: f64,
    pub closed: bool,
    pub posted: Option<String>,
    /// The latest plan the job sent (update_plan), and its revision: an older one never replaces it.
    pub plan: Vec<Value>,
    pub plan_revision: u64,
    /// Every counted step since the job began, dropped rows included.
    pub tally: Tally,
    /// When the first step began and the last one ended (monotonic seconds).
    pub first_started: Option<f64>,
    pub last_ended: Option<f64>,
    /// The files the job changed, from its journal once it ended: the card under the answer.
    pub changes: Vec<Value>,
    /// One card per changed file (`path`, `plus`, `minus`, `diff`, `truncated`), in the order the
    /// files were first changed: each edit's diff while Arc works, the job's whole diff per file
    /// once it ended (journal review).
    pub cards: Vec<Value>,
    /// Earlier turns' reasoning, each before the rows its turn added (one stream, prova guidata
    /// 2026-11-27): `at` counts rows from the job's start, dropped ones included.
    pub thoughts: Vec<Thought>,
    /// Person-facing notes at their position between tool rows.
    assistant_notes: Vec<(usize, String)>,
    /// Where the current turn's rows begin, counted the same way.
    pub turn_row: usize,
    /// When the current turn stopped thinking (its folded line's seconds).
    pub thought_until: Option<f64>,
    /// The language the view was made in: the request's (run_owned runs the job in it,
    /// answer::in_request_language). Its posts are written by a task outside that scope, so it is kept
    /// here (live 2026-11-30: «Ran 1 command» over «esegue: …» in an Italian request's job).
    pub english: Option<bool>,
}

/// A finished turn's reasoning, folded in the stream.
#[derive(Debug, Clone)]
pub struct Thought {
    pub at: usize,
    pub text: String,
    pub seconds: i64,
}

/// Earlier reasonings kept, and of each its beginning: the message is posted every second.
pub const THOUGHTS: usize = 24;
pub const THOUGHT_CHARS: usize = 4000;

/// A model's reasoning without its control markers (prova guidata 2026-11-28: Gemma 4 streamed
/// «<|channel>thought» as text, and the block opened on it): `<|name>` with the channel's name after
/// it, `<name|>`, `<|name|>`.
pub fn readable_reasoning(reasoning: &str) -> String {
    let markers = pycompat::pyre!(r"<\|channel>\s*[A-Za-z_]*|<\|[A-Za-z_]{1,30}\|?>|<[A-Za-z_]{1,30}\|>");
    markers.sub("", reasoning, 0).trim().to_string()
}

/// One turn's reasoning as Open WebUI's reasoning block (folded to «Thought for N s» once done);
/// nothing for a reasoning that was only markers.
fn thought_block(reasoning: &str, open: bool, seconds: i64) -> String {
    let reasoning = readable_reasoning(reasoning);
    if reasoning.is_empty() {
        return String::new();
    }
    let safe = reasoning.replace('<', "\u{2039}").replace('>', "\u{203a}");
    let quoted: Vec<String> = jp::splitlines(&safe)
        .into_iter()
        .map(|line| if text::strip(line).is_empty() { ">".to_string() } else { format!("> {line}") })
        .collect();
    let quoted = quoted.join("\n");
    if open {
        format!("<details type=\"reasoning\" done=\"false\">\n<summary>Sta ragionando\u{2026}</summary>\n{quoted}\n</details>")
    } else {
        format!("<details type=\"reasoning\" done=\"true\" duration=\"{}\">\n<summary>Ragionamento</summary>\n{quoted}\n</details>", seconds.max(1))
    }
}

/// A finished turn's reasoning as text for the answer's details: its time, then the reasoning quoted.
fn thought_text(reasoning: &str, seconds: i64) -> String {
    let reasoning = readable_reasoning(reasoning);
    if reasoning.is_empty() {
        return String::new();
    }
    let safe = reasoning.replace('<', "\u{2039}").replace('>', "\u{203a}");
    let quoted: Vec<String> = jp::splitlines(&safe).into_iter().map(|line| if text::strip(line).is_empty() { ">".to_string() } else { format!("> {line}") }).collect();
    format!("*{} \u{b7} {} s*\n\n{}", pick("Ragionamento", "Reasoning"), seconds.max(1), quoted.join("\n"))
}

/// One step as text for the answer's details: its line, then what ran and its output in a code block.
fn step_text(row: &Value) -> String {
    let name = plain(&py::str_of(row.get("name").unwrap_or(&Value::Null)));
    let command = row.get("arguments").and_then(|a| a.get("command")).and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty());
    let output = match row.get("output") {
        Some(Value::String(o)) => o.trim_end().to_string(),
        Some(v) if py::truthy(v) => pycompat::json::dumps_utf8(v),
        _ => String::new(),
    };
    let body = match (command, output.is_empty()) {
        (Some(c), true) => format!("$ {c}"),
        (Some(c), false) => format!("$ {c}\n{output}"),
        (None, false) => output,
        (None, true) => return name,
    };
    let body = text::head(&body, STEP_DIFF_CHARS).to_string();
    let mut longest = 0;
    let mut run = 0;
    for c in body.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{name}\n\n{fence}\n{body}\n{fence}")
}

/// The kind of a step for its grey line in the live message: the summary's kinds, a question to the
/// person, anything else.
fn group_of(row: &Value) -> &'static str {
    match row.get("tool").and_then(Value::as_str) {
        Some("ask_person") => "ask",
        Some("read_skill") => "guide",
        Some("update_plan") => "plan",
        Some("check_web") => "web",
        Some("view_image") => "image",
        Some("install_package") => "package",
        Some("finish") => "finish",
        Some("connector_read" | "connector_write") => "connector",
        Some("delegate") => "delegate",
        Some(tool) => kind_of(tool).unwrap_or("other"),
        None => "other",
    }
}

/// Text that stays text in a `<summary>`: no markup.
fn summary_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ").replace('<', "\u{2039}").replace('>', "\u{203a}")
}

/// One grey line for consecutive steps of one kind, as the person reads them in a desktop coding
/// assistant (founder, 2026-11-30): «Ran 5 commands», «Created main.py +122», «Read 3 files», with how
/// many failed. Past tense: each step is done when it is listed.
fn group_line(kind: &str, rows: &[&Value], tally: &Tally) -> String {
    let n = rows.len();
    let one = n == 1;
    let paths: Vec<String> = {
        let mut seen: Vec<String> = Vec::new();
        for row in rows {
            if let Some(path) = row.get("arguments").and_then(|a| a.get("path")).and_then(Value::as_str).filter(|p| !p.is_empty()) {
                if !seen.iter().any(|p| p == path) {
                    seen.push(path.to_string());
                }
            }
        }
        seen
    };
    let files = |count: usize| if count == 1 { "file".to_string() } else { pick("file", "files").to_string() };
    let line = match kind {
        "read" => match paths.as_slice() {
            [path] => format!("{} {}", pick("Ha letto", "Read"), summary_text(path)),
            _ => format!("{} {} {}", pick("Ha letto", "Read"), paths.len().max(n), files(paths.len().max(n))),
        },
        "change" => {
            let sum = |key: &str| rows.iter().filter_map(|r| r.get(key).and_then(Value::as_u64)).sum::<u64>();
            let counted = rows.iter().any(|r| r.get("plus").is_some());
            let counts = if counted { format!(" +{} \u{2212}{}", sum("plus"), sum("minus")) } else { String::new() };
            match paths.as_slice() {
                [path] if tally.was_created(path) => format!("{} {}{counts}", pick("Ha creato", "Created"), summary_text(path)),
                [path] => format!("{} {}{counts}", pick("Ha modificato", "Edited"), summary_text(path)),
                _ => format!("{} {} {}{counts}", pick("Ha modificato", "Changed"), paths.len().max(n), files(paths.len().max(n))),
            }
        }
        "command" => format!("{} {n} {}", pick("Ha eseguito", "Ran"), if one { pick("comando", "command") } else { pick("comandi", "commands") }),
        "check" => format!("{} {n} {}", pick("Ha fatto", "Ran"), if one { pick("controllo", "check") } else { pick("controlli", "checks") }),
        "search" => format!("{} {n} {}", pick("Ha cercato sul web", "Searched the web"), if one { pick("volta", "time") } else { pick("volte", "times") }),
        "page" => format!("{} {n} {}", pick("Ha letto", "Read"), if one { pick("pagina web", "web page") } else { pick("pagine web", "web pages") }),
        "app" => format!("{} {n} {}", pick("Ha provato l\u{2019}app", "Tried the app"), if one { pick("volta", "time") } else { pick("volte", "times") }),
        "ask" if one => pick("Ti ha fatto una domanda", "Asked you a question").to_string(),
        "ask" => format!("{} {n} {}", pick("Ti ha fatto", "Asked you"), pick("domande", "questions")),
        "guide" => {
            let mut names: Vec<String> = Vec::new();
            for row in rows {
                if let Some(name) = row.get("arguments").and_then(|a| a.get("name")).and_then(Value::as_str).filter(|p| !p.is_empty()) {
                    if !names.iter().any(|x| x == name) {
                        names.push(name.to_string());
                    }
                }
            }
            match names.as_slice() {
                [name] => format!("{} {}", pick("Ha letto la guida", "Read the guide"), summary_text(name)),
                _ => format!("{} {} {}", pick("Ha letto", "Read"), names.len().max(n), pick("guide", "guides")),
            }
        }
        "plan" if one => pick("Ha aggiornato il piano", "Updated the plan").to_string(),
        "plan" => format!("{} {n} {}", pick("Ha aggiornato il piano", "Updated the plan"), pick("volte", "times")),
        "web" if one => pick("Ha controllato la pagina", "Checked the page").to_string(),
        "web" => format!("{} {n} {}", pick("Ha controllato la pagina", "Checked the page"), pick("volte", "times")),
        "image" if one => pick("Ha guardato un\u{2019}immagine", "Looked at an image").to_string(),
        "image" => format!("{} {n} {}", pick("Ha guardato", "Looked at"), pick("immagini", "images")),
        "package" if one => pick("Ha chiesto un pacchetto", "Asked for a package").to_string(),
        "package" => format!("{} {n} {}", pick("Ha chiesto", "Asked for"), pick("pacchetti", "packages")),
        "finish" => pick("Ha consegnato il lavoro", "Delivered the work").to_string(),
        "connector" if one => pick("Ha usato un connettore", "Used a connector").to_string(),
        "connector" => format!("{} {n} {}", pick("Ha usato i connettori", "Used the connectors"), pick("volte", "times")),
        "delegate" if one => pick("Ha affidato un compito a un aiutante", "Gave a helper a task").to_string(),
        "delegate" => format!("{} {n} {}", pick("Ha affidato", "Gave helpers"), pick("compiti", "tasks")),
        _ => format!("{n} {}", if one { pick("passo", "step") } else { pick("passi", "steps") }),
    };
    let failed = rows.iter().filter(|r| r.get("ok") == Some(&json!(false))).count();
    if failed == 0 {
        line
    } else {
        format!("{line} ({failed} {})", if failed == 1 { pick("non riuscito", "failed") } else { pick("non riusciti", "failed") })
    }
}

/// Steps as grey lines: consecutive steps of one kind fold into one closed line that opens on each
/// step's line, command and output as text (never a tool card: founder, 2026-11-30). Plain Markdown in
/// each, never a nested `<details>` (Open WebUI 0.11.4 ends a block at the first inner close).
fn group_blocks(rows: &[Value], tally: &Tally) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        let kind = group_of(&rows[i]);
        let mut j = i + 1;
        while j < rows.len() && group_of(&rows[j]) == kind {
            j += 1;
        }
        let group: Vec<&Value> = rows[i..j].iter().collect();
        let body = group.iter().map(|row| step_text(row)).collect::<Vec<_>>().join("\n\n");
        out.push(format!("<details>\n<summary>{}</summary>\n\n{body}\n</details>", group_line(kind, &group, tally)));
        i = j;
    }
    out.join("\n\n")
}

impl LiveState {
    pub fn new() -> LiveState {
        LiveState {
            reasoning: String::new(),
            rows: Vec::new(),
            dropped: 0,
            thinking: false,
            turn_started: monotonic(),
            last_post: 0.0,
            closed: false,
            posted: None,
            plan: Vec::new(),
            plan_revision: 0,
            tally: Tally::default(),
            first_started: None,
            last_ended: None,
            changes: Vec::new(),
            cards: Vec::new(),
            thoughts: Vec::new(),
            assistant_notes: Vec::new(),
            turn_row: 0,
            thought_until: None,
            english: crate::language::FORCED.with(|f| f.get()),
        }
    }

    /// The current turn's reasoning joins the stream, folded, where its rows begin.
    fn close_thought(&mut self) {
        if readable_reasoning(&self.reasoning).is_empty() {
            return;
        }
        let seconds = (self.thought_until.unwrap_or_else(monotonic) - self.turn_started) as i64;
        let text = text::head(&self.reasoning, THOUGHT_CHARS).to_string();
        self.thoughts.push(Thought { at: self.turn_row, text, seconds: seconds.max(1) });
        if self.thoughts.len() > THOUGHTS {
            let extra = self.thoughts.len() - THOUGHTS;
            self.thoughts.drain(..extra);
        }
    }

    /// The model stopped thinking for this turn: its reasoning's time ends now.
    fn stop_thinking(&mut self) {
        if self.thinking && self.thought_until.is_none() {
            self.thought_until = Some(monotonic());
        }
        self.thinking = false;
    }

    pub fn blocks(&self) -> String {
        step_blocks(&self.rows, self.dropped)
    }

    /// The state change of `sink(kind, text)` (before `schedule()`).
    pub fn take(&mut self, kind: &Value, text: &Value) -> R<()> {
        match kind.as_str() {
            Some("turn") => {
                self.close_thought();
                self.reasoning.clear();
                self.thinking = true;
                self.turn_started = monotonic();
                self.thought_until = None;
                self.turn_row = self.dropped + self.rows.len();
            }
            Some("thinking") => {
                let Some(more) = text.as_str() else {
                    return Err(RtErr::raise("TypeError", format!("can only concatenate str (not \"{}\") to str", py::type_name(text))));
                };
                let joined = format!("{}{more}", self.reasoning);
                self.reasoning = text::tail(&joined, 12000).to_string();
                self.thinking = true;
            }
            Some("text") => self.stop_thinking(),
            Some("assistant_note") => {
                let (body, _) = crate::task_loop::view::visible(text);
                if !body.is_empty() && !self.assistant_notes.iter().any(|(_, seen)| seen == &body) {
                    self.assistant_notes.push((self.dropped + self.rows.len(), body));
                    self.stop_thinking();
                }
            }
            Some("plan") => {
                let revision = text.get("revision").and_then(Value::as_u64).unwrap_or(0);
                if let Some(steps) = text.get("steps").and_then(Value::as_array).filter(|_| revision > self.plan_revision) {
                    self.plan = steps.clone();
                    self.plan_revision = revision;
                }
            }
            Some("diff") => {
                self.tally.note_ops(text.get("files").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default());
                self.attach_diff(text)
            }
            Some("changes") => {
                self.changes = text.get("files").and_then(Value::as_array).cloned().unwrap_or_default();
                let files = self.changes.clone();
                self.tally.note_ops(&files);
                // The job's own diff per file replaces the edits' once the journal has it.
                let whole: Vec<Value> = self.changes.iter().filter_map(card_of).collect();
                if !whole.is_empty() {
                    self.cards = whole;
                }
            }
            Some(kind @ ("step" | "call")) => {
                let mut row = if kind == "call" { text.clone() } else { json!({"name": py::str_of(text)}) };
                // Each row's clock: it ended now, and began its measured seconds ago.
                let ended = monotonic();
                let started = ended - row.get("seconds").and_then(Value::as_f64).unwrap_or(0.0).max(0.0);
                if let Some(map) = row.as_object_mut() {
                    map.insert("started".into(), pycompat::json::float(started));
                    map.insert("ended".into(), pycompat::json::float(ended));
                }
                self.first_started = Some(self.first_started.map_or(started, |f| f.min(started)));
                self.last_ended = Some(ended);
                self.tally.add(&row);
                self.rows.push(row);
                if self.rows.len() > LIVE_ROWS {
                    let drop = self.rows.len() - LIVE_ROWS;
                    self.dropped += drop;
                    self.rows.drain(..drop);
                }
                self.stop_thinking();
            }
            _ => {}
        }
        Ok(())
    }

    /// A change's diff joins its row (by the job's call id): its line counts in the row's name, the
    /// diff in what the row opens on.
    fn attach_diff(&mut self, event: &Value) {
        for card in event.get("files").and_then(Value::as_array).into_iter().flatten().filter_map(card_of) {
            match self.cards.iter_mut().find(|c| c["path"] == card["path"]) {
                Some(old) => *old = card,
                None => self.cards.push(card),
            }
        }
        let Some(id) = event.get("call_id").filter(|v| v.is_string()) else { return };
        let Some(row) = self.rows.iter_mut().rev().find(|r| r.get("call_id") == Some(id)) else { return };
        let files = event.get("files").and_then(Value::as_array).cloned().unwrap_or_default();
        let counted: Vec<(u64, u64)> = files.iter().filter_map(|f| Some((f.get("plus")?.as_u64()?, f.get("minus")?.as_u64()?))).collect();
        let diffs: Vec<String> = files.iter().filter_map(|f| f.get("diff").and_then(Value::as_str)).filter(|d| !d.is_empty()).map(str::to_string).collect();
        let Some(map) = row.as_object_mut() else { return };
        if !counted.is_empty() {
            let (plus, minus) = counted.iter().fold((0, 0), |(p, m), (a, b)| (p + a, m + b));
            map.insert("plus".into(), json!(plus));
            map.insert("minus".into(), json!(minus));
            let name = py::str_of(map.get("name").unwrap_or(&Value::Null));
            let counts = format!("+{plus} \u{2212}{minus}");
            let named = match name.rsplit_once(" \u{b7} ") {
                Some((what, time)) => format!("{what} ({counts}) \u{b7} {time}"),
                None => format!("{name} ({counts})"),
            };
            map.insert("name".into(), json!(named));
        }
        if !diffs.is_empty() {
            let before = map.get("output").and_then(Value::as_str).unwrap_or("").to_string();
            let joined = diffs.join("\n");
            let output = if before.is_empty() { joined } else { format!("{before}\n\n{joined}") };
            map.insert("output".into(), json!(text::head(&output, STEP_DIFF_CHARS)));
        }
    }

    /// The plan at the top of the message: a checklist while Arc works, folded in the final answer.
    pub fn plan_block(&self, finished: bool) -> String {
        if self.plan.is_empty() {
            return String::new();
        }
        let status = |x: &Value| x.get("status").and_then(Value::as_str).unwrap_or("todo").to_string();
        let done = self.plan.iter().filter(|x| status(x) == "done").count();
        let lines: Vec<String> = self
            .plan
            .iter()
            .map(|x| {
                let step = plain(&py::str_of(x.get("step").unwrap_or(&Value::Null)));
                match status(x).as_str() {
                    "done" => format!("- \u{2713} {step}"),
                    "doing" => format!("- \u{25b8} {step} *({})*", pick("in corso", "in progress")),
                    _ => format!("- \u{25cb} {step}"),
                }
            })
            .collect();
        let title = trf!("Piano \u{b7} {} di {} fatti", done, self.plan.len());
        if finished {
            format!("<details>\n<summary>{title}</summary>\n\n{}\n</details>", lines.join("\n"))
        } else {
            format!("**{title}**\n\n{}", lines.join("\n"))
        }
    }

    /// One line over the steps: what they did by kind, in the present while Arc works, in the past
    /// with the time they took once it is done.
    pub fn summary_line(&self, finished: bool) -> String {
        let phrase = self.tally.phrase(finished);
        if phrase.is_empty() {
            return phrase;
        }
        match (finished, self.first_started, self.last_ended) {
            (true, Some(a), Some(b)) => format!("{phrase} \u{b7} {}", earendel_job::developer_tools::duration(b - a)),
            _ => phrase,
        }
    }

    /// The card under the final answer: how many files the job changed, their lines added and
    /// removed, and the link to Rivedi o annulla (EarendelWindow opens UndoJob's flow on it).
    pub fn answer_card(&self) -> String {
        let cards = self.files_block();
        let card = self.undo_card();
        if card.is_empty() { cards } else if cards.is_empty() { card } else { format!("{cards}\n\n{card}") }
    }

    /// The card's one line: how many files changed, their lines, and «Rivedi o annulla»; empty when the
    /// job changed none.
    pub fn undo_card(&self) -> String {
        if self.changes.is_empty() {
            return String::new();
        }
        let n = self.changes.len();
        let sum = |key: &str| self.changes.iter().filter_map(|f| f.get(key).and_then(Value::as_u64)).sum::<u64>();
        let mut names: Vec<String> = self.changes.iter().take(3).map(|f| format!("`{}`", py::str_of(f.get("path").unwrap_or(&Value::Null)).replace('`', "'"))).collect();
        if n > 3 {
            names.push(trf!("e altri {}", n - 3));
        }
        let files = if n == 1 { tr("1 file cambiato").to_string() } else { trf!("{} file cambiati", n) };
        format!("**{files}** \u{b7} +{} \u{2212}{} \u{b7} {} \u{b7} [{}]({UNDO_LINK})", sum("plus"), sum("minus"), names.join(", "), tr("Rivedi o annulla"))
    }

    /// One fenced ```diff block per changed file: a unified diff with its `--- a/` and `+++ b/`
    /// lines and three lines of context. Open WebUI highlights it as it is; in the app, loader.js
    /// turns each into the file's card (name, +N −M, open and close, red and green lines). Long
    /// diffs are cut with a `\` line (unified diff's own remark) that sends to Rivedi o annulla.
    pub fn files_block(&self) -> String {
        let mut blocks = Vec::new();
        let mut used = 0;
        for card in &self.cards {
            let diff = py::str_of(card.get("diff").unwrap_or(&Value::Null));
            if blocks.len() >= CARDS || used + diff.len().min(CARD_DIFF_CHARS) > CARDS_CHARS {
                break;
            }
            let mut body = text::head(&diff, CARD_DIFF_CHARS).trim_end_matches('\n').to_string();
            if diff.len() > CARD_DIFF_CHARS || card.get("truncated").and_then(Value::as_bool) == Some(true) {
                body.push_str(tr("\n\\ Diff accorciato: il resto in Rivedi o annulla"));
            }
            used += body.len();
            // A fence longer than any run of backticks in the diff, so the diff never closes it.
            let mut longest = 0;
            let mut run = 0;
            for c in body.chars() {
                run = if c == '`' { run + 1 } else { 0 };
                longest = longest.max(run);
            }
            let fence = "`".repeat(longest.max(2) + 1);
            blocks.push(format!("{fence}diff\n{body}\n{fence}"));
        }
        let left = self.cards.len() - blocks.len();
        if left > 0 {
            blocks.push(trf!("*{} in Rivedi o annulla.*", if left == 1 { tr("Un altro file").to_string() } else { trf!("Altri {} file", left) }));
        }
        blocks.join("\n\n")
    }

    /// `reasoning_block(finished)`: the current model turn's whole reasoning (the 12,000 characters
    /// kept; S4, 2026-10-28: the live view showed only its last 3,500, so a long one lost its
    /// beginning).
    pub fn reasoning_block(&self, finished: bool) -> String {
        if readable_reasoning(&self.reasoning).is_empty() {
            return String::new();
        }
        let seconds = (self.thought_until.unwrap_or_else(monotonic) - self.turn_started) as i64;
        thought_block(&self.reasoning, self.thinking && !finished, seconds)
    }

    /// Insert prose between step groups. The delivery record keeps every note in full.
    fn add_assistant_notes(&self, marks: &mut Vec<(usize, String)>, record: bool) {
        for (at, body) in &self.assistant_notes {
            if !record && *at < self.dropped {
                continue;
            }
            let shown = if record { body } else { text::head(body, 240) };
            let mut note = plain(shown);
            if shown.len() < body.len() {
                note.push('…');
            }
            marks.push((*at, note));
        }
        marks.sort_by_key(|(at, _)| *at);
    }

    /// The steps and the reasonings in the order they happened: each turn's reasoning, then the
    /// rows that turn added. Rows between two reasonings fold together as before.
    pub fn stream(&self, finished: bool) -> String {
        // Earlier reasonings of dropped rows' turns go with them; the current turn's always shows.
        let mut marks: Vec<(usize, String)> =
            self.thoughts.iter().filter(|t| t.at >= self.dropped).map(|t| (t.at, thought_block(&t.text, false, t.seconds))).filter(|(_, b)| !b.is_empty()).collect();
        let current = self.reasoning_block(finished);
        if !current.is_empty() {
            marks.push((self.turn_row.max(self.dropped), current));
        }
        self.add_assistant_notes(&mut marks, false);
        let mut parts: Vec<String> = Vec::new();
        let mut segment: Vec<Value> = Vec::new();
        let mut next_id = 1;
        let mut dropped = self.dropped;
        let tally = &self.tally;
        let flush = |segment: &mut Vec<Value>, dropped: &mut usize, parts: &mut Vec<String>, next_id: &mut usize| {
            if segment.is_empty() && *dropped == 0 {
                return;
            }
            if *dropped > 0 {
                parts.push(format!("*{} {}*", *dropped, pick("passaggi precedenti", "earlier steps")));
            }
            if !segment.is_empty() {
                parts.push(group_blocks(segment, tally));
            }
            *next_id += segment.len() + usize::from(*dropped > 0);
            *dropped = 0;
            segment.clear();
        };
        let mut marks = marks.into_iter().peekable();
        for (i, row) in self.rows.iter().enumerate() {
            let at = self.dropped + i;
            while marks.peek().is_some_and(|(m, _)| *m <= at) {
                flush(&mut segment, &mut dropped, &mut parts, &mut next_id);
                parts.push(marks.next().unwrap().1);
            }
            segment.push(row.clone());
        }
        flush(&mut segment, &mut dropped, &mut parts, &mut next_id);
        parts.extend(marks.map(|(_, block)| block));
        parts.join("\n\n")
    }

    /// `note(name, text)`: a folded row at the top of the steps (the brief, once the work is done).
    pub fn note(&mut self, name: &Value, text: &Value) {
        self.rows.insert(0, json!({"name": name, "output": text, "note": true}));
        // Every later position moves by the row put first.
        self.thoughts.iter_mut().for_each(|t| t.at += 1);
        self.assistant_notes.iter_mut().for_each(|(at, _)| *at += 1);
        self.turn_row += 1;
    }

    /// `answer_blocks()`: the job's whole story for the final answer's details («What Arc did»): the
    /// plan, the summary, each turn's reasoning and the steps it led to, in the order they happened.
    /// Plain Markdown, never a `<details>` (the details are one already, and Open WebUI 0.11.4 ends a
    /// block at the first inner close), so Open WebUI draws no «Explored» line in the conversation
    /// (founder, 2026-11-30).
    pub fn answer_blocks(&self) -> String {
        // The plan as its checklist: the details are one closed block already.
        let plan = self.plan_block(false);
        let mut parts = vec![plan, self.summary_line(true)];
        let mut marks: Vec<_> = self.thoughts.iter().filter(|t| t.at >= self.dropped)
            .map(|t| (t.at, thought_text(&t.text, t.seconds))).collect();
        if !readable_reasoning(&self.reasoning).is_empty() {
            let seconds = (self.thought_until.unwrap_or_else(monotonic) - self.turn_started) as i64;
            marks.push((self.turn_row.max(self.dropped), thought_text(&self.reasoning, seconds)));
        }
        self.add_assistant_notes(&mut marks, true);
        let mut marks = marks.into_iter().peekable();
        if self.dropped > 0 {
            parts.push(format!("*{} {}*", self.dropped, pick("passaggi precedenti", "earlier steps")));
        }
        for (i, row) in self.rows.iter().enumerate() {
            while marks.peek().is_some_and(|(at, _)| *at <= self.dropped + i) {
                parts.push(marks.next().unwrap().1);
            }
            parts.push(step_text(row));
        }
        parts.extend(marks.map(|(_, text)| text));
        parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n")
    }

    /// The final answer's closed line: what Arc did, how many steps (the brief's note is not one) and
    /// how long they took.
    pub fn job_line(&self) -> String {
        self.job_line_from(None)
    }

    /// [`Self::job_line`] timed from `started`, the request's start (the turn's `started_at`), to now,
    /// the delivery (live 2026-11-30: a 2.7-minute job read «3 s», the time between its first and last
    /// call); without it, from the first step to the last.
    pub fn job_line_from(&self, started: Option<f64>) -> String {
        let steps = self.dropped + self.rows.iter().filter(|r| r.get("note") != Some(&json!(true))).count();
        let seconds = match (started, self.first_started, self.last_ended) {
            (Some(a), _, _) => Some(monotonic() - a),
            (None, Some(a), Some(b)) => Some(b - a),
            _ => None,
        };
        super::answer::job_line(steps, seconds)
    }

    /// `render()` with the turn's current live line.
    pub fn render(&self, line: &str) -> R<String> {
        self.in_own_language(|| self.render_now(line))
    }

    /// `f` in the view's own language ([`Self::english`]), else the ambient one.
    pub fn in_own_language<T>(&self, f: impl FnOnce() -> T) -> T {
        match self.english {
            Some(english) => earendel_i18n::in_language(english, f),
            None => f(),
        }
    }

    fn render_now(&self, line: &str) -> R<String> {
        let mut parts = Vec::new();
        // The grey lines say what the steps did: no tally line over them (founder, 2026-11-30).
        for part in [self.plan_block(false), self.stream(false)] {
            if !part.is_empty() {
                parts.push(part);
            }
        }
        let cards = self.files_block();
        if !cards.is_empty() {
            parts.push(cards);
        }
        if !line.is_empty() {
            parts.push(format!("*{line}*"));
        }
        Ok(parts.join("\n\n"))
    }

    /// Attributes the Python object exposes.
    pub fn attribute(&self, name: &str) -> Option<Value> {
        Some(match name {
            "reasoning" => json!(self.reasoning),
            "rows" => Value::Array(self.rows.clone()),
            "dropped" => json!(self.dropped),
            "posted" => self.posted.clone().map(Value::String).unwrap_or(Value::Null),
            "thinking" => json!(self.thinking),
            "turn_started" => pycompat::json::float(self.turn_started),
            "last_post" => pycompat::json::float(self.last_post),
            "closed" => json!(self.closed),
            _ => return None,
        })
    }
}

impl Default for LiveState {
    fn default() -> Self {
        LiveState::new()
    }
}

/// One view: its state, shared by the host's calls (never locked across a host call).
pub struct LiveView {
    pub state: Mutex<LiveState>,
}

impl LiveView {
    pub fn new() -> LiveView {
        LiveView { state: Mutex::new(LiveState::new()) }
    }

    fn st(&self) -> std::sync::MutexGuard<'_, LiveState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `close()`: the job ended, no live update may land after (and overwrite) the final message.
    pub fn close(&self, rt: &Rt, view: &Value) -> R<()> {
        self.st().closed = true;
        let pending = rt.attr(view, "pending")?;
        if !pending.is_null() && !py::truthy(&rt.sync(&pending, Some("done"), vec![])?) {
            rt.sync(&pending, Some("cancel"), vec![])?;
        }
        Ok(())
    }

    /// `sink(kind, text)`.
    pub fn sink(&self, rt: &Rt, view: &Value, kind: &Value, text: &Value) -> R<()> {
        self.st().take(kind, text)?;
        self.schedule(rt, view)
    }

    /// `schedule()`: one flush at most a second after the previous post.
    pub fn schedule(&self, rt: &Rt, view: &Value) -> R<()> {
        if self.st().closed {
            return Ok(());
        }
        let turn = rt.attr(view, "turn")?;
        if py::truthy(&rt.get(&turn, "cancelled")?) {
            return Ok(());
        }
        let pending = rt.attr(view, "pending")?;
        if !pending.is_null() && !py::truthy(&rt.sync(&pending, Some("done"), vec![])?) {
            return Ok(());
        }
        let delay = (1.0 - (monotonic() - self.st().last_post)).max(0.0);
        let flush = rt.attr(view, "flush")?;
        let task = rt.env.create_task(&flush, vec![pycompat::json::float(delay)], Default::default())?;
        rt.set_attr(view, "pending", task)
    }

    /// `flush(delay)`.
    pub fn flush(&self, rt: &Rt, view: &Value, delay: &Value) -> R<()> {
        rt.sleep(delay)?;
        if self.st().closed {
            return Ok(());
        }
        self.st().last_post = monotonic();
        let content = self.render(rt, view)?;
        if self.st().posted.as_deref() != Some(content.as_str()) {
            let attempt = (|| -> R<()> {
                let lp = rt.attr(view, "loop")?;
                let turn = rt.attr(view, "turn")?;
                rt.post_live(&lp, &turn, &json!(content))?;
                self.st().posted = Some(content.clone());
                Ok(())
            })();
            match attempt {
                Err(e) if e.caught() => {}
                other => other?,
            }
        }
        // The clock keeps moving between steps.
        rt.set_attr(view, "pending", Value::Null)?;
        let turn = rt.attr(view, "turn")?;
        if !rt.get(&turn, "started_at")?.is_null() {
            self.schedule(rt, view)?;
        }
        Ok(())
    }

    /// `render()`.
    pub fn render(&self, rt: &Rt, view: &Value) -> R<String> {
        let turn = rt.attr(view, "turn")?;
        let mut state = self.st().clone();
        // The turn names its request's language (run_owned): one source with the stack's words.
        if let Some(english) = rt.get(&turn, "english").ok().and_then(|v| v.as_bool()) {
            state.english = Some(english);
        }
        let line = state.in_own_language(|| rt.live_line(&turn, monotonic()))?;
        let shown = state.render(&line)?;
        // The job's model still downloading: the stand-in working says so first, the whole time.
        Ok(match rt.get(&turn, "developer_stand_in_note")?.as_str().filter(|n| !n.is_empty()) {
            Some(note) if shown.is_empty() => format!("_{note}_"),
            Some(note) => format!("_{note}_\n\n{shown}"),
            None => shown,
        })
    }

    /// `blocks()`.
    pub fn blocks(&self) -> String {
        self.st().blocks()
    }

    /// `answer_blocks()`.
    pub fn answer_blocks(&self) -> String {
        self.st().answer_blocks()
    }

    /// `answer_card()`.
    pub fn answer_card(&self) -> String {
        self.st().answer_card()
    }

    /// `job_line(started)`: [`LiveState::job_line_from`].
    pub fn job_line(&self, started: Option<f64>) -> String {
        self.st().job_line_from(started)
    }

    /// `files_block()`: the diffs alone.
    pub fn files_block(&self) -> String {
        self.st().files_block()
    }

    /// `undo_card()`.
    pub fn undo_card(&self) -> String {
        self.st().undo_card()
    }

    /// `note(name, text)`.
    pub fn note(&self, name: &Value, text: &Value) {
        self.st().note(name, text);
    }
}

impl Default for LiveView {
    fn default() -> Self {
        LiveView::new()
    }
}
