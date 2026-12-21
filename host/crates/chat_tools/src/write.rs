//! `write_file`: a file in the chat, ready to open and download, rendered in the real format from
//! the content the model writes (Markdown or text). Port of `Tools.write_file`, `prepare` and
//! `render` in `scripts/write_file_tool.py`, store-agnostic: the host passes where files go.
//!
//! Not ported: the skill-bound turns (exact TXT export, frontend prototype) Open WebUI's router
//! binds through request metadata; the new chat binds no skill yet, so every call is a generic one.

use crate::markdown;
use earendel_i18n::{render, tr};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::{Condvar, Mutex};

pub const MAX_CHARS: usize = 1_500_000;

pub const NOT_SAVED: &str = "Non ho creato il file: il salvataggio nella chat non è riuscito.";
pub const FILE_CONFLICT: &str = "Questo turno ha già creato {}. La seconda scrittura non è stata eseguita.";
pub const UNAVAILABLE_FORMAT: &str = "Non ho creato il file: il formato {} non si può creare qui. Posso crearlo in PDF, Word (.docx), Excel (.xlsx), EPUB, CSV, Markdown (.md) o testo (.txt).";
pub const BINARY_FORMAT: &str = "Non ho creato il file: {} è un formato binario che questo strumento non sa scrivere. Un file così si fa con un piccolo programma che Earendel scrive ed esegue: basta chiederlo così (per esempio «crea un file {}»). Qui posso farlo in PDF, Word (.docx), Excel (.xlsx), PowerPoint (.pptx), EPUB, CSV, Markdown (.md) o testo, compreso il codice sorgente.";
pub const PDF_UNREADABLE: &str = "Non ho creato il file: il PDF prodotto non si riapre con il suo testo.";
pub const CREATED_NOTE: &str = "Il file {} esiste ed è allegato alla risposta: non chiamare di nuovo write_file per questo file. Nella risposta metti questo link, che lo apre: [{}]({})";
pub const REPLACED_NOTE: &str = "Il file {} ha sostituito quello con lo stesso nome già in questa chat: la chat ha un solo {}, questo. Non chiamare di nuovo write_file per questo file. Nella risposta di' che l'hai aggiornato e metti questo link, che lo apre: [{}]({})";
pub const NO_NAME: &str = "Non ho creato niente: serve un nome di file, per esempio nota.txt.";
pub const TOO_LONG: &str = "Non ho creato niente: il testo è troppo lungo.";
pub const NO_CONTENT: &str = "Non ho creato il file: manca il contenuto completo.";

/// Formats with no writer here: a plain answer, never text saved under a binary name.
pub const NOT_MADE_HERE: [&str; 9] = [".doc", ".xls", ".ppt", ".key", ".pages", ".numbers", ".odt", ".ods", ".odp"];
/// Binary formats with no writer here. Every other name is text and is written as given.
pub const BINARY_SUFFIXES: [&str; 67] = [
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".tif", ".tiff", ".heic", ".ico", ".psd", ".ai", ".sketch", ".mp3", ".wav", ".ogg", ".flac", ".m4a", ".aiff",
    ".aif", ".mp4", ".m4v", ".mov", ".webm", ".avi", ".mkv", ".zip", ".tar", ".gz", ".tgz", ".bz2", ".xz", ".7z", ".rar", ".dmg", ".iso", ".pkg",
    ".sqlite", ".sqlite3", ".db", ".mdb", ".accdb", ".parquet", ".feather", ".npy", ".npz", ".pkl", ".pickle", ".h5", ".hdf5", ".mobi", ".azw", ".azw3", ".ttf",
    ".otf", ".woff", ".woff2", ".bin", ".exe", ".dll", ".so", ".dylib", ".o", ".a", ".class", ".jar", ".pyc",
];
const MORE_BINARY: [&str; 2] = [".wasm", ".app"];

/// Why nothing was made.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    /// A format this tool does not write: a final answer the host can show.
    Format(String),
    /// Anything else the model can fix (no name, too long, unreadable PDF).
    Invalid(String),
}

impl Refused {
    pub fn message(&self) -> &str {
        match self {
            Refused::Format(m) | Refused::Invalid(m) => m,
        }
    }
}

pub fn output_name(path: &str) -> String {
    path.trim().replace('\\', "/").rsplit('/').next().unwrap_or("").trim().to_string()
}

fn suffix_of(name: &str) -> String {
    name.rfind('.').map(|i| name[i..].to_lowercase()).unwrap_or_default()
}

fn stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    }
}

/// The file's name and bytes, or why it cannot be made.
pub fn prepare(path: &str, content: &str, picture: Option<&[u8]>) -> Result<(String, Vec<u8>), Refused> {
    let name = output_name(path);
    if name.is_empty() || name == "." || name == ".." || name.contains('\0') || name.chars().count() > 180 {
        return Err(Refused::Invalid(tr(NO_NAME).to_string()));
    }
    if content.chars().count() > MAX_CHARS {
        return Err(Refused::Invalid(tr(TOO_LONG).to_string()));
    }
    let suffix = suffix_of(&name);
    let mut payload = render_format(&suffix, content, &name, picture)?;
    if payload.is_empty() {
        payload = b"\n".to_vec();
    }
    if suffix == ".pdf" && !crate::pdf::readable(&payload, content) {
        return Err(Refused::Invalid(tr(PDF_UNREADABLE).to_string()));
    }
    Ok((name, payload))
}

/// The bytes of `content` in the format `suffix` names.
pub fn render_format(suffix: &str, content: &str, name: &str, picture: Option<&[u8]>) -> Result<Vec<u8>, Refused> {
    match suffix {
        ".pdf" => return Ok(crate::pdf::pdf_bytes(content)),
        ".mid" | ".midi" => return crate::midi::render(content).map_err(|e| Refused::Invalid(e.into())),
        ".docx" => return Ok(crate::docx::docx_bytes(content, stem(name))),
        ".xlsx" => return Ok(crate::xlsx::xlsx_bytes(content, stem(name))),
        ".pptx" => return crate::pptx::pptx_bytes(content, picture),
        ".epub" => return Ok(crate::epub::epub_bytes(content)),
        _ => {}
    }
    if suffix == ".csv" && content.contains('|') && crate::xlsx::delimited_table(content).is_none() {
        // Use the table parser shared by XLSX. The simple PDF renderer splits
        // escaped pipes and transliterates Unicode symbols into ASCII.
        let mut rows = Vec::new();
        for block in markdown::md_document(content) {
            if let markdown::Doc::Table(table, _) = block {
                for row in table {
                    rows.push(row.into_iter().map(|cell| {
                        if cell.starts_with('=') { cell }
                        else if cell.contains("](") { markdown::inline(&cell) }
                        else { markdown::plain(&markdown::md_runs(&cell)) }
                    }).collect());
                }
            }
        }
        if !rows.is_empty() {
            return Ok(csv_text(&rows).into_bytes());
        }
    }
    if NOT_MADE_HERE.contains(&suffix) {
        return Err(Refused::Format(render(tr(UNAVAILABLE_FORMAT), &[&suffix])));
    }
    if BINARY_SUFFIXES.contains(&suffix) || MORE_BINARY.contains(&suffix) {
        return Err(Refused::Format(render(tr(BINARY_FORMAT), &[&suffix, &suffix])));
    }
    Ok(content.as_bytes().to_vec())
}

/// Rows as Python's `csv.writer(lineterminator="\n")` writes them.
pub fn csv_text(rows: &[Vec<String>]) -> String {
    let dialect = pycompat::csv::Dialect { lineterminator: "\n".into(), ..pycompat::csv::Dialect::default() };
    pycompat::csv::write_rows(rows, &dialect).unwrap_or_default()
}

pub fn content_type(name: &str) -> &'static str {
    match suffix_of(name).as_str() {
        ".pdf" => "application/pdf",
        ".mid" | ".midi" => "audio/midi",
        ".wav" => "audio/wav",
        ".docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ".xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ".pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        ".epub" => "application/epub+zip",
        ".csv" => "text/csv",
        ".txt" | ".log" => "text/plain",
        ".md" => "text/markdown",
        ".html" | ".htm" => "text/html",
        ".css" => "text/css",
        ".js" | ".mjs" => "text/javascript",
        ".json" => "application/json",
        ".xml" => "application/xml",
        ".svg" => "image/svg+xml",
        ".py" => "text/x-python",
        ".tsv" => "text/tab-separated-values",
        ".yaml" | ".yml" => "application/yaml",
        ".ics" => "text/calendar",
        ".vcf" => "text/vcard",
        ".sh" => "application/x-sh",
        _ => "application/octet-stream",
    }
}

/// Where the chat keeps files; the host gives its store, tests a fake.
pub trait Files {
    /// The id of the latest file named `name` this tool wrote in this conversation, if any (never a
    /// person's upload).
    fn earlier(&self, name: &str) -> Option<String>;
    /// The earlier file's bytes replaced; its id stays, so every card of it opens the latest.
    fn replace(&self, id: &str, name: &str, payload: &[u8], content_type: &str) -> Result<(), String>;
    /// A new file attached to the answer; its id.
    fn store(&self, name: &str, payload: &[u8], content_type: &str) -> Result<String, String>;
    /// The link that opens a file.
    fn link(&self, id: &str) -> String;
}

/// What one turn already wrote, so an exact retry replays the receipt instead of writing twice, and
/// a second, different file in the same turn under the same identity is refused.
#[derive(Default)]
pub struct Ledger {
    state: Mutex<(HashMap<Key, Saved>, HashSet<Key>)>,
    changed: Condvar,
}

type Key = (String, String, Vec<u8>);
/// (identity, receipt JSON).
type Saved = Option<(Vec<u8>, String)>;

impl Ledger {
    pub fn shared() -> &'static Ledger {
        static LEDGER: std::sync::OnceLock<Ledger> = std::sync::OnceLock::new();
        LEDGER.get_or_init(Ledger::default)
    }

    pub fn clear(&self) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.0.clear();
        s.1.clear();
    }

    /// `None`: this call owns the write; else what an earlier (or concurrent) call saved.
    fn reserve(&self, key: &Key) -> Option<Saved> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(saved) = s.0.get(key) {
                return Some(saved.clone());
            }
            if !s.1.contains(key) {
                s.1.insert(key.clone());
                return None;
            }
            s = self.changed.wait(s).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn finish(&self, key: &Key, saved: (Vec<u8>, String)) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.1.remove(key);
        s.0.insert(key.clone(), Some(saved));
        self.changed.notify_all();
    }

    fn fail(&self, key: &Key) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.1.remove(key);
        self.changed.notify_all();
    }
}

/// The written file as the answer shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub size: usize,
    pub content_type: String,
}

/// What the tool gives back: the model's text (JSON or a plain refusal), the file when one was
/// made, and whether it was a final format refusal.
pub struct Written {
    pub output: String,
    pub card: Option<Card>,
    pub refused_format: bool,
    pub ok: bool,
}

fn sha(data: &[u8]) -> Vec<u8> {
    Sha256::digest(data).to_vec()
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

/// The tool. `scope` is (conversation, answer message): one turn's writes.
pub fn write_file(ledger: &Ledger, files: &dyn Files, scope: (&str, &str), path: Option<&str>, content: Option<&str>, picture: Option<&[u8]>) -> Written {
    let plain = |text: &str| Written { output: text.to_string(), card: None, refused_format: false, ok: false };
    let (Some(path), Some(content)) = (path, content) else {
        return plain(tr(NO_CONTENT));
    };
    // Reserve before rendering: office formats may embed a creation time, so an exact retry must
    // replay the original bytes instead of rendering a new document to compare them.
    let mut identity = output_name(path).into_bytes();
    identity.push(0);
    identity.extend(sha(content.as_bytes()));
    if let Some(p) = picture {
        identity.extend(sha(p));
    }
    save(ledger, files, scope, identity, || prepare(path, content, picture))
}

/// Store only a successfully patched Word package, using the same receipt and replay rules.
pub fn write_word_edits(
    ledger: &Ledger, files: &dyn Files, scope: (&str, &str), name: &str, original: &[u8], edits: &[(&str, &str)],
) -> Written {
    let identity = serde_json::to_vec(&("word-edits", name, sha(original), edits)).expect("string pairs");
    save(ledger, files, scope, sha(&identity), || {
        crate::docx_edit::patch(original, edits)
            .map(|payload| (name.to_owned(), payload))
            .map_err(|why| Refused::Invalid(why.to_owned()))
    })
}

/// A variation is always a new object. Replaying a successful call reuses its receipt.
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Transposition {
    pub path: String,
    pub channel: u8,
    pub first_bar: u32,
    pub last_bar: u32,
    pub semitones: i16,
}

pub fn write_transposition(
    ledger: &Ledger, files: &dyn Files, scope: (&str, &str), original: &[u8], edit: &Transposition,
) -> Written {
    let identity = serde_json::to_vec(&("transpose", sha(original), edit)).expect("integer parameters");
    save(ledger, files, scope, sha(&identity), || {
        let name = output_name(&edit.path);
        if name != edit.path || name.chars().count() > 180 || name.chars().any(char::is_control)
            || !matches!(suffix_of(&name).as_str(), ".mid" | ".midi") || name.starts_with('.') {
            return Err(Refused::Invalid("Supply a new MIDI filename.".into()));
        }
        crate::midi::transpose(original, edit.channel, edit.first_bar, edit.last_bar, edit.semitones)
            .map(|payload| (name, payload))
            .map_err(|why| Refused::Invalid(why.to_owned()))
    })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaveCut {
    pub path: String,
    pub start_seconds: Option<f64>,
    pub end_seconds: Option<f64>,
    pub start_frame: Option<u64>,
    pub frames: Option<u64>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WavePreview {
    pub path: String,
    pub channel: Option<u8>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaveScore {
    pub path: String,
    pub content: String,
}

/// A typed audio operation. Ordinary write_file still rejects text labelled as WAV.
/// A replay uses the same source digest, channel/range and target name.
#[derive(serde::Serialize)]
pub enum Wave {
    Cut { start: u64, frames: u64 },
    Preview { channel: Option<u8> },
    Score,
}

pub fn write_wave(
    ledger: &Ledger,
    files: &dyn Files,
    scope: (&str, &str),
    name: &str,
    source: &[u8],
    op: Wave,
) -> Written {
    let identity = serde_json::to_vec(&("wave", name, sha(source), &op)).expect("simple audio operation");
    save(ledger, files, scope, sha(&identity), || {
        if output_name(name) != name
            || name.chars().count() > 180
            || name.chars().any(char::is_control)
            || name.starts_with('.')
            || suffix_of(name) != ".wav"
            || name.contains('\\')
        {
            return Err(Refused::Invalid("Use only the requested WAV filename, without any directory or URL. Keep the same filename when removing a path.".into()));
        }
        let audio = match op {
            Wave::Cut { start, frames } => crate::wav::cut(source, start, frames),
            Wave::Preview { channel } => crate::midi::render_wav(source, channel),
            Wave::Score => std::str::from_utf8(source)
                .map_err(|_| "Expected a JSON score.")
                .and_then(crate::midi::render)
                .and_then(|smf| crate::midi::render_wav(&smf, None)),
        }
        .map_err(|why| Refused::Invalid(why.to_owned()))?;
        Ok((name.to_owned(), audio))
    })
}

fn save(
    ledger: &Ledger, files: &dyn Files, scope: (&str, &str), identity: Vec<u8>,
    make: impl FnOnce() -> Result<(String, Vec<u8>), Refused>,
) -> Written {
    let plain = |text: &str| Written { output: text.to_string(), card: None, refused_format: false, ok: false };
    let key: Key = (scope.0.to_string(), scope.1.to_string(), identity.clone());
    if let Some(saved) = ledger.reserve(&key) {
        return match saved {
            None => plain(tr(NOT_SAVED)),
            Some((confirmed, result)) if confirmed == identity => {
                let card = serde_json::from_str::<Value>(&result).ok().and_then(|v| card_of(&v["file"]));
                Written { output: result, card, refused_format: false, ok: true }
            }
            Some((_, result)) => {
                let receipt: Value = serde_json::from_str(&result).unwrap_or(Value::Null);
                let name = receipt["file"]["name"].as_str().unwrap_or("");
                let out = json!({"ok": false, "operation": "write_file", "refused": "file_conflict",
                                 "message": render(tr(FILE_CONFLICT), &[&name]),
                                 "confirmed": {"file": receipt["file"], "sha256": receipt["sha256"]}});
                plain(&out.to_string())
            }
        };
    }
    let (name, payload) = match make() {
        Ok(made) => made,
        Err(Refused::Format(message)) => {
            ledger.fail(&key);
            let out = json!({"ok": false, "operation": "write_file", "refused": "format", "message": message});
            return Written { output: out.to_string(), card: None, refused_format: true, ok: false };
        }
        Err(Refused::Invalid(message)) => {
            ledger.fail(&key);
            return plain(&message);
        }
    };
    // The same name written again in this chat replaces the file the tool made before (live
    // 2026-11-30: «make the total bold» gave a second invoice.pdf beside the first).
    let kind = content_type(&name);
    let earlier = files.earlier(&name);
    let stored = match &earlier {
        Some(id) => files.replace(id, &name, &payload, kind).map(|_| id.clone()),
        None => files.store(&name, &payload, kind),
    };
    let id = match stored {
        Ok(id) => id,
        Err(_) => {
            ledger.fail(&key);
            return plain(tr(NOT_SAVED));
        }
    };
    let card = Card { id: id.clone(), name: name.clone(), size: payload.len(), content_type: kind.to_string() };
    let link = files.link(&id);
    let note = match earlier {
        Some(_) => render(tr(REPLACED_NOTE), &[&name, &name, &name, &link]),
        None => render(tr(CREATED_NOTE), &[&name, &name, &link]),
    };
    let mut result = json!({"ok": true, "operation": "write_file",
                            "file": {"type": "file", "id": id, "name": name, "size": payload.len(), "content_type": kind},
                            "sha256": hex(&sha(&payload)), "link": link, "note": note});
    if earlier.is_some() {
        result["replaced"] = json!(true);
    }
    let output = result.to_string();
    ledger.finish(&key, (identity, output.clone()));
    Written { output, card: Some(card), refused_format: false, ok: true }
}

fn card_of(v: &Value) -> Option<Card> {
    Some(Card {
        id: v["id"].as_str()?.to_string(),
        name: v["name"].as_str()?.to_string(),
        size: v["size"].as_u64()? as usize,
        content_type: v["content_type"].as_str()?.to_string(),
    })
}
