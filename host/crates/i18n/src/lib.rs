//! Earendel's language for the texts the host writes for the person (docs/i18n.md).
//!
//! The app writes "it" or "en" to `language` in the support folder at launch and when
//! Impostazioni › Generale › Lingua changes; anything else, or no file, is Italian. Only a process
//! that calls `install` reads the file (`earendel-host`, and `earendel-setup pin-chat-models` for what
//! it writes into the chat), so tests and the other binaries keep the Italian they assert;
//! `EARENDEL_LANGUAGE` decides when set.
//!
//! Italian is the source: a text is written in Italian at its call site through `tr("…")` (a plain
//! text) or `trf!("… {} …", value)` (a text with values), and its English is in `en.rs`, keyed by
//! the Italian exactly as written. In Italian, or for a key with no English, the call returns the
//! Italian built exactly as before, byte for byte. `tests::every_text_has_english` fails when a key
//! used in `host/crates/*/src` has no English.
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::{Display, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

mod en;

static INSTALLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// A test's language, for this thread only.
    pub static FORCED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// From now on this process follows the app's choice.
pub fn install() {
    INSTALLED.store(true, Ordering::Relaxed);
}

/// `EARENDEL_SUPPORT_DIR`, else the home's `Library/Application Support/Earendel`.
pub fn support_dir() -> PathBuf {
    match std::env::var("EARENDEL_SUPPORT_DIR") {
        Ok(d) if !d.is_empty() => PathBuf::from(d),
        _ => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Library/Application Support/Earendel"),
    }
}

/// The file the app writes.
pub fn file() -> PathBuf {
    support_dir().join("language")
}

/// "en" or "it" as written in a `language` file or `EARENDEL_LANGUAGE`; None for anything else.
pub fn parse(text: &str) -> Option<bool> {
    match text.trim() {
        "en" => Some(true),
        "it" => Some(false),
        _ => None,
    }
}

pub fn english() -> bool {
    if let Some(forced) = FORCED.with(|f| f.get()) {
        return forced;
    }
    if let Ok(forced) = std::env::var("EARENDEL_LANGUAGE") {
        if let Some(english) = parse(&forced) {
            return english;
        }
    }
    INSTALLED.load(Ordering::Relaxed) && std::fs::read_to_string(file()).ok().and_then(|text| parse(&text)).unwrap_or(false)
}

/// `f` in English on this thread, whatever Earendel's language, and the language given back after:
/// for a log line built from a person's text (engine.log is read in English beside its other lines).
pub fn in_english<T>(f: impl FnOnce() -> T) -> T {
    let before = FORCED.with(|c| c.replace(Some(true)));
    let out = f();
    FORCED.with(|c| c.set(before));
    out
}

/// `f` in English (`true`) or Italian on this thread, and the language given back after: for a text
/// written once in both languages, so a reader can pick the one of the app's language later.
pub fn in_language<T>(english: bool, f: impl FnOnce() -> T) -> T {
    let before = FORCED.with(|c| c.replace(Some(english)));
    let out = f();
    FORCED.with(|c| c.set(before));
    out
}

/// The Italian or the English of one text, by Earendel's language (both written at the call site).
pub fn pick(italian: &'static str, english: &'static str) -> &'static str {
    if self::english() {
        english
    } else {
        italian
    }
}

/// The name of a delivered project's archive, by Earendel's language (6a, 2026-12-04). A reader
/// that looks for the archive among delivered files takes either name: `is_project_archive`.
pub fn project_archive() -> &'static str {
    pick("progetto.zip", "project.zip")
}

/// Whether `name` is a project archive's name in either language.
pub fn is_project_archive(name: &str) -> bool {
    name == "progetto.zip" || name == "project.zip"
}

/// The line Arc's Italian system prompt (`chat_context::ARC_SYSTEM`) gets when Earendel is in
/// English, the same as `LANGUAGE_LINES` in scripts/context_budget.py: ARC_SYSTEM already answers
/// in the message's language, this settles the messages that show none. "" in Italian. Written in
/// English (live test 2026-11-29: an Italian line in an English app pulled a small model to Italian).
pub fn answer_language_line() -> &'static str {
    answer_language_line_en()
}

/// The same for an English system prompt (the chat router's).
pub fn answer_language_line_en() -> &'static str {
    if english() {
        "If the language of the request is not clear, answer in English."
    } else {
        ""
    }
}

fn table() -> &'static HashMap<&'static str, &'static str> {
    static TABLE: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    TABLE.get_or_init(|| en::EN.iter().copied().collect())
}

/// The English of an Italian key, if the table has one.
pub fn english_of(italian: &str) -> Option<&'static str> {
    table().get(italian).copied()
}

/// The Italian key of an English text of the table, if it has one.
pub fn italian_of(english: &str) -> Option<&'static str> {
    static REVERSE: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    REVERSE.get_or_init(|| en::EN.iter().map(|(it, en)| (*en, *it)).collect()).get(english).copied()
}

/// `text`, a whole entry of the table in either language, in the language asked; any other text as
/// it is (a text made from a template with values is not an entry).
pub fn said_in(text: &str, english: bool) -> String {
    let other = if english { english_of(text) } else { italian_of(text) };
    other.unwrap_or(text).to_string()
}

/// One text in Earendel's language: the English from the table, else the Italian as given.
pub fn tr(italian: &'static str) -> &'static str {
    if english() {
        english_of(italian).unwrap_or(italian)
    } else {
        italian
    }
}

/// A `trf!` template with its values: `{}` takes the next value, `{0}` a numbered one, `{:.1}` /
/// `{0:.1}` a precision; `{{` and `}}` are braces.
pub fn render(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut next = 0;
    let mut chars = template.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '{' if template[i + 1..].starts_with('{') => {
                chars.next();
                out.push('{');
            }
            '}' if template[i + 1..].starts_with('}') => {
                chars.next();
                out.push('}');
            }
            '{' => {
                let Some(close) = template[i..].find('}') else {
                    out.push_str(&template[i..]);
                    break;
                };
                let spec = &template[i + 1..i + close];
                let (index, precision) = spec.split_once(':').unwrap_or((spec, ""));
                let at = if index.is_empty() {
                    next += 1;
                    next - 1
                } else {
                    index.parse().unwrap_or(usize::MAX)
                };
                match (args.get(at), precision.strip_prefix('.').and_then(|p| p.parse::<usize>().ok())) {
                    (Some(arg), Some(p)) => drop(write!(out, "{arg:.p$}")),
                    (Some(arg), None) => drop(write!(out, "{arg}")),
                    (None, _) => out.push_str(&template[i..=i + close]),
                }
                while chars.peek().is_some_and(|(j, _)| *j <= i + close) {
                    chars.next();
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// `format!` in Earendel's language: `trf!("Il comando `{}` non è riuscito.", shown)`. The Italian
/// literal is the key; only `{}`, `{N}` and a precision are allowed in it (no named values), so the
/// English template from the table can take the same values.
#[macro_export]
macro_rules! trf {
    ($it:literal $(,)?) => {
        if $crate::english() { $crate::render($crate::tr($it), &[]) } else { format!($it) }
    };
    ($it:literal, $($arg:expr),+ $(,)?) => {
        if $crate::english() {
            $crate::render($crate::tr($it), &[$(&$arg as &dyn ::std::fmt::Display),+])
        } else {
            format!($it, $($arg),+)
        }
    };
}

#[cfg(test)]
mod tests;
