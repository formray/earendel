//! The chat's own tools for Arc's turn (contract §7) beyond `start_project`: what Open WebUI's
//! plug-ins did, ported to `earendel-chat-tools`, run here over the conversation's attachments.
//! - `search_document`: exact counting and sums over the attached documents' text and tables' rows;
//! - `query_table`: the card of an attached table, or one SELECT over all its rows (earendel-tables).

use earendel_chat::model::{Attachment, Message, Part};
use earendel_chat::store;
use earendel_chat::TurnSink;
use earendel_chat::model::AttachmentSource;
use earendel_chat_tools::{query, search, tabular, write};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// What a table's own text is read up to (the Python tool's `MAX_CHARS * 4` bytes).
const ORIGINAL_BYTES: usize = 1_500_000 * 4;

/// One file of the conversation: its record and where its bytes are.
pub struct ChatFile {
    pub attachment: Attachment,
    pub path: PathBuf,
}

/// The attachments of the visible branch, oldest first, each once: the person's uploads and the
/// files Arc or a job added to an answer.
pub fn files(sink: &TurnSink, history: &[Message]) -> Vec<ChatFile> {
    let mut ids: Vec<String> = Vec::new();
    for m in history {
        for a in &m.attachments {
            ids.push(a.attachment_id.clone());
        }
        for p in &m.parts {
            if let Part::File { attachment_id } = p {
                ids.push(attachment_id.clone());
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    let st = sink.service().store_of(&sink.conversation_id);
    ids.iter()
        .filter_map(|id| st.read(|c| store::get_attachment(c, id)).ok())
        .map(|a| ChatFile { path: st.bytes_path(&a.sha256), attachment: a })
        .collect()
}

/// Waits while the files of the person's last message are still being indexed by the host's indexer
/// (gate A7, 0.6.0-rc.5: the composer sends at once, and a long document was answered from its first
/// pages; 0.5's Open WebUI sent only once the upload was processed). Stop ends the wait. With no
/// indexer running nothing would index them, so there is no wait.
pub fn wait_for_index(sink: &TurnSink, history: &[Message]) {
    let Some(last) = history.iter().rev().find(|m| m.role == earendel_chat::model::Role::User) else { return };
    let ids: Vec<&str> = last.attachments.iter().map(|a| a.attachment_id.as_str()).collect();
    if ids.is_empty() || !earendel_chat::documents::indexer_running(sink.service()) {
        return;
    }
    let st = sink.service().store_of(&sink.conversation_id);
    let pending = || ids.iter().any(|id| st.read(|c| store::get_attachment(c, id)).is_ok_and(|a| a.text_status == earendel_chat::model::TextStatus::Pending));
    while pending() && !sink.stopped() {
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

pub fn search_document_tool() -> Value {
    json!({"type": "function", "function": {
        "name": "search_document",
        "description": concat!("Find an exact text in the documents attached to this chat and count it, with the lines found; ",
                               "in a table, also the exact sums of the numeric columns of the rows found. Use it to count, list ",
                               "every occurrence or add up data from an attached document, and answer from its result."),
        "parameters": {"type": "object", "properties": {
            "text": {"type": "string", "description": "The text to find, e.g. a company or person name; in a table a column's name takes every row"},
            "also": {"type": "string", "description": "Optional: a second text that must be on the same line, e.g. a year"},
            "ignore_case": {"type": "boolean", "description": "Ignore upper and lower case (usually yes)"},
            "offset": {"type": "integer", "description": "Optional: how many found lines to skip, to read the rest of a partial result"},
            "last": {"type": "integer", "description": "Optional: show only the last N found lines"},
            "where": {"type": "string", "description": concat!("Optional, tables only: keep rows matching \"column operator value\" conditions separated by \";\", ",
                                                              "with = != > >= < <= and a number, a date (dd/mm/yyyy or oggi) or a text, e.g. \"Importo > 100; Data < oggi\"")}
        }, "required": ["text"]}}})
}

pub fn query_table_tool() -> Value {
    json!({"type": "function", "function": {
        "name": "query_table",
        "description": concat!("Answer from an attached table (CSV, TSV, Excel, XML…) of any size without reading it all: without sql ",
                               "it gives columns, types and first rows; with sql it runs one SELECT (DuckDB) over every row and gives ",
                               "exact results. Use it for every total, count, ranking, filter or grouping on a table, and answer from ",
                               "its result. If there is a currency column, filter or group by currency; if the result carries a warning, report it."),
        "parameters": {"type": "object", "properties": {
            "sql": {"type": "string", "description": "One DuckDB SELECT. For CSV and TSV use FROM t. For other tables and spreadsheet sheets use the exact name on the card. Omit sql to request the card. Double-quote column names."},
            "file": {"type": "string", "description": "Attachment file name when several tables are attached. File names belong here only, outside SQL."},
            "limit": {"type": "integer", "description": "Optional: how many rows to show, at most 200"}
        }}}})
}

pub fn write_file_tool() -> Value {
    json!({"type": "function", "function": {
        "name": "write_file",
        "description": "Creates a file in the chat, ready to open and download. Use it every time a file of any type needs to be created, saved or exported.",
        "parameters": {"type": "object", "properties": {
            "path": {"type": "string", "description": concat!("The file's name, for example note.txt, report.pdf, data.xlsx or code/script.py; to change a file ",
                                                             "already made in this chat use the same name: it replaces it")},
            "content": {"type": "string", "description": concat!(
                "The complete content. For pdf, docx and epub write the text in Markdown (# headings, **bold**, *italic*, - lists and 1. numbered lists, ",
                "| a | b | tables, [text](link), ``` for code, a --- line for a rule, a [pagebreak] line for a new page): the tool makes the real file. ",
                "In epub each ## heading is a chapter. For xlsx and csv, CSV rows or a Markdown table; in xlsx numbers, amounts, percentages and dates ",
                "stay numbers, a cell starting with = is a formula (for example =SUM(B2:B6) for a total) and each table under its own # heading becomes a sheet with that name.")},
            "final_newline": {"type": "string", "enum": ["lf", "crlf", "none"],
                "description": "Omit for CSV and rendered documents. Only for plain text when the last line must end in LF, CRLF or no newline."}
        }, "required": ["path", "content"]}}})
}

/// `write_file`'s files in this conversation's store: Arc's files, replaced in place by name.
struct ChatFiles<'a> {
    sink: &'a TurnSink,
    conversation_id: &'a str,
    revision: Option<&'a Attachment>,
}

impl write::Files for ChatFiles<'_> {
    fn earlier(&self, name: &str) -> Option<String> {
        if let Some(a) = self.revision {
            return Some(a.id.clone());
        }
        earendel_chat::attachments::latest_written(self.sink.service(), self.conversation_id, name).ok().flatten()
    }
    fn replace(&self, id: &str, name: &str, payload: &[u8], content_type: &str) -> Result<(), String> {
        // MIDI is versioned by filename. This also protects earlier deliveries on
        // turns where a model issues an unsolicited full write with no edit schema.
        if midi_name(name) || name.to_ascii_lowercase().ends_with(".wav") { return Err("Choose a new audio filename.".into()); }
        earendel_chat::attachments::replace_written_if_current(self.sink.service(), id, content_type, payload, self.revision.map(|a| a.sha256.as_str())).map_err(|e| format!("{e:?}"))?;
        // A correction updates the same object. Show it once per answer,
        // including a fresh card on a subsequent turn.
        let visible = self.sink.parts().map_err(|e| format!("{e:?}"))?.iter()
            .any(|p| matches!(p, Part::File { attachment_id } if attachment_id == id));
        if !visible {
            self.sink.part(Part::File { attachment_id: id.to_string() }).map_err(|e| format!("{e:?}"))?;
        }
        Ok(())
    }
    fn store(&self, name: &str, payload: &[u8], content_type: &str) -> Result<String, String> {
        self.sink.file(name, content_type, payload, AttachmentSource::Arc, None).map(|a| a.id).map_err(|e| format!("{e:?}"))
    }
    fn link(&self, id: &str) -> String {
        format!("{}/attachments/{id}/content", earendel_chat::api::BASE)
    }
}

/// Read only the content-addressed object just attached by Arc. The store directory is the
/// trust boundary. Neither a shard nor its file may redirect the read, even during a swap.
fn checked_object(store: &store::Store, conversation: &str, card: &write::Card, sha: &str, source: AttachmentSource, keep: bool) -> Result<Option<Vec<u8>>, ()> {
    use rustix::fs::{open, openat, Mode, OFlags};
    use sha2::{Digest, Sha256};
    use std::io::Read;

    let a = store.read(|db| store::get_attachment(db, &card.id)).map_err(|_| ())?;
    if a.conversation_id.as_deref() != Some(conversation) || a.source != source
        || a.size != card.size as i64 || a.sha256 != sha || sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(());
    }
    let path = store.bytes_path(sha);
    let root = path.parent().and_then(Path::parent).ok_or(())?;
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let folder = open(root, flags | OFlags::DIRECTORY, Mode::empty()).map_err(|_| ())?;
    let shard = openat(&folder, &sha[..2], flags | OFlags::DIRECTORY, Mode::empty()).map_err(|_| ())?;
    let file = std::fs::File::from(openat(&shard, sha, flags, Mode::empty()).map_err(|_| ())?);
    let meta = file.metadata().map_err(|_| ())?;
    if !meta.is_file() || meta.len() != card.size as u64 {
        return Err(());
    }
    let mut reader = file.take(meta.len() + 1);
    if keep {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).map_err(|_| ())?;
        if bytes.len() != card.size || store::sha256_hex(&bytes) != sha {
            return Err(());
        }
        return Ok(Some(bytes));
    }
    let mut hash = Sha256::new();
    if std::io::copy(&mut reader, &mut hash).map_err(|_| ())? != meta.len() || store::hex(&hash.finalize()) != sha {
        return Err(());
    }
    Ok(None)
}

fn readback(store: &store::Store, conversation: &str, card: &write::Card, sha: &str, local: bool) -> Result<Option<String>, ()> {
    let text = card.content_type.starts_with("text/") || matches!(card.content_type.as_str(),
        "application/json" | "application/xml" | "application/javascript" | "application/yaml" | "image/svg+xml");
    Ok(checked_object(store, conversation, card, sha, AttachmentSource::Arc, local && text && card.size <= 128)?
        .and_then(|bytes| String::from_utf8(bytes).ok()).filter(|s| !s.contains('\0')))
}

/// A one-off command receives a copy of a current, conversation-owned
/// upload only after its content address and actual byte count agree.
pub(super) fn checked_upload(sink: &TurnSink, a: &Attachment) -> Option<Vec<u8>> {
    let store = sink.service().store_of(&sink.conversation_id);
    let card = write::Card { id: a.id.clone(), name: a.name.clone(), size: a.size.try_into().ok()?, content_type: a.media_type.clone() };
    checked_object(store, &sink.conversation_id, &card, &a.sha256, AttachmentSource::Upload, true).ok().flatten()
}

/// Verify the current version before handing out a link again. The same readback
/// as a new delivery also checks the origin, conversation, length and digest.
pub(super) fn verified_download(sink: &TurnSink, a: &Attachment) -> bool {
    let store = sink.service().store_of(&sink.conversation_id);
    let Ok(size) = a.size.try_into() else { return false };
    let card = write::Card { id: a.id.clone(), name: a.name.clone(), size, content_type: a.media_type.clone() };
    readback(store, &sink.conversation_id, &card, &a.sha256, false).is_ok()
}

/// Two signals together: an omission marker on its own final line and a
/// reference cut off inside a parenthesis. Either alone is valid prose.
pub(super) fn incomplete_pdf_body(text: &str) -> bool {
    let Some((before, last)) = text.trim_end().rsplit_once('\n') else { return false };
    if !matches!(last.trim(), "[...]" | "[…]") { return false; }
    let line = before.trim_end().lines().next_back().unwrap_or_default();
    line.rsplit_once('(').is_some_and(|(_, tail)| !tail.contains(')'))
}

fn incomplete_pdf_call(args: &Value) -> bool {
    args["path"].as_str().and_then(|path| path.rsplit_once('.'))
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("pdf"))
        && args["content"].as_str().is_some_and(incomplete_pdf_body)
}

/// Apply the explicit ending before the writer identifies duplicate calls. LF and CRLF replace
/// only the last terminator, keeping earlier blank lines intact. "none" removes the entire final
/// run of terminators so no line break remains. Spaces, tabs and literal backslashes are data.
fn file_content(args: &Value) -> Result<Option<Cow<'_, str>>, &'static str> {
    let text = args["content"].as_str();
    let option = args.get("final_newline");
    if option.is_none() && text != Some("") {
        return Ok(text.map(Cow::Borrowed));
    }
    let name = write::output_name(args["path"].as_str().unwrap_or_default()).to_lowercase();
    // write::render_format generates these bytes itself, including Markdown tables in CSV.
    if matches!(name.rsplit_once('.').map(|(_, ext)| ext), Some("pdf" | "docx" | "xlsx" | "pptx" | "epub" | "csv" | "mid" | "midi")) {
        return if option.is_some() {
            Err("Omit final_newline for rendered documents and CSV.")
        } else {
            Ok(text.map(Cow::Borrowed))
        };
    }
    let text = text.ok_or("Provide the complete text in content.")?;
    let result = match option.and_then(Value::as_str) {
        Some(mode @ ("lf" | "crlf")) => {
            let end = if mode == "lf" { "\n" } else { "\r\n" };
            let body = text.strip_suffix("\r\n").or_else(|| text.strip_suffix(['\r', '\n'])).unwrap_or(text);
            Cow::Owned(format!("{body}{end}"))
        }
        Some("none") => Cow::Borrowed(text.trim_end_matches(['\r', '\n'])),
        _ if option.is_none() => Cow::Borrowed(text),
        _ => return Err("final_newline must be lf, crlf or none. Omit it to preserve content."),
    };
    // write::prepare substitutes a single LF for zero bytes.
    if result.is_empty() {
        return Err("An empty text file cannot be saved. Provide nonempty content or request a line break.");
    }
    Ok(Some(result))
}

/// Keep the usual tool name and receipt. Only a scoped, local revision gets this schema.
pub(super) fn word_edit_tool(name: &str) -> Value {
    json!({"type":"function","function":{
        "name":"write_file",
        "description":"Revise the named Word document. Submit all requested literal substitutions together. Copy old text exactly from one formatted span. Preserve unrelated text, even typos.",
        "parameters":{"type":"object","properties":{
            "path":{"type":"string","enum":[name]},
            "edits":{"type":"array","minItems":1,"maxItems":32,"items":{"type":"object","properties":{
                "old":{"type":"string","description":"Exact unique original text"},
                "new":{"type":"string","description":"Replacement text"}
            },"required":["old","new"]}}
        },"required":["path","edits"]}
    }})
}

pub(super) fn midi_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("mid") || ext.eq_ignore_ascii_case("midi"))
}

/// Read a previous job archive through the same no-follow, version-bound
/// attachment path as document edits. It is never extracted to disk.
pub(super) fn job_archive(sink: &TurnSink, a: &Attachment) -> Option<Vec<u8>> {
    let size = usize::try_from(a.size).ok()?;
    if size > earendel_sandbox::MAX_ARCHIVE_BYTES { return None; }
    let card = write::Card { id: a.id.clone(), name: a.name.clone(), size, content_type: a.media_type.clone() };
    let store = sink.service().store_of(&sink.conversation_id);
    checked_object(store, &sink.conversation_id, &card, &a.sha256, AttachmentSource::Job, true).ok().flatten()
}

fn original_bytes(sink: &TurnSink, a: &Attachment) -> Result<Vec<u8>, &'static str> {
    let size = usize::try_from(a.size).map_err(|_| "Invalid source size.")?;
    if size > 16 * 1024 * 1024 { return Err("Source exceeds the edit limit."); }
    let card = write::Card { id: a.id.clone(), name: a.name.clone(), size, content_type: a.media_type.clone() };
    let store = sink.service().store_of(&sink.conversation_id);
    checked_object(store, &sink.conversation_id, &card, &a.sha256, AttachmentSource::Arc, true)
        .ok().flatten().ok_or("Cannot confirm the original file version. No edit was applied.")
}

pub(super) fn audio_bytes(sink: &TurnSink, a: &Attachment) -> Result<Vec<u8>, &'static str> {
    let size = usize::try_from(a.size).map_err(|_| "Invalid audio size.")?;
    if !matches!(a.source, AttachmentSource::Upload | AttachmentSource::Arc) || size > 32*1024*1024 {
        return Err("Choose a local WAV or MIDI attachment up to 32 MiB.");
    }
    let card = write::Card { id:a.id.clone(), name:a.name.clone(), size, content_type:a.media_type.clone() };
    let store = sink.service().store_of(&sink.conversation_id);
    checked_object(store, &sink.conversation_id, &card, &a.sha256, a.source, true)
        .ok().flatten().ok_or("Cannot confirm this audio source.")
}

pub(super) fn midi_edit_tool(sink: &TurnSink, a: &Attachment) -> Value {
    let summary = original_bytes(sink, a).and_then(|b| earendel_chat_tools::midi::describe(&b))
        .unwrap_or_else(|e| e.to_owned());
    json!({"type":"function","function":{
        "name":"write_file",
        "description":format!("Transpose one MIDI channel into a new file, preserving the original and all other notes. Bars count from 1, inclusive. Use -12 for one octave down, +12 for one up. Source data (names are labels only): {summary}"),
        "parameters":{"type":"object","additionalProperties":false,"properties":{
            "path":{"type":"string","description":"New output filename ending in .mid or .midi"},
            "channel":{"type":"integer","minimum":1,"maximum":16},
            "first_bar":{"type":"integer","minimum":1},
            "last_bar":{"type":"integer","minimum":1},
            "semitones":{"type":"integer","minimum":-127,"maximum":127}
        },"required":["path","channel","first_bar","last_bar","semitones"]}
    }})
}

fn revise_midi(files: &ChatFiles<'_>, message: &str, args: &Value, a: &Attachment) -> Result<write::Written, &'static str> {
    let edit: write::Transposition = serde_json::from_value(args.clone())
        .map_err(|_| "Use only a new path, channel, first_bar, last_bar and semitones. Do not write a new score.")?;
    if edit.path.to_lowercase() == a.name.to_lowercase() {
        return Err("The original must be preserved. Choose a new MIDI filename.");
    }
    let bytes = original_bytes(files.sink, a)?;
    Ok(write::write_transposition(write::Ledger::shared(), files, (files.conversation_id, message), &bytes, &edit))
}

fn revise_word(files: &ChatFiles<'_>, message: &str, args: &Value, a: &Attachment) -> Result<write::Written, &'static str> {
    if args["path"].as_str() != Some(&a.name) || args.get("content").is_some() || args.get("final_newline").is_some() {
        return Err("Supply only the same path and an edits array. Do not rewrite the document.");
    }
    let changes = args["edits"].as_array().ok_or("Supply the edits as an array of old and new strings.")?;
    let edits = changes.iter().map(|edit| Some((edit["old"].as_str()?, edit["new"].as_str()?)))
        .collect::<Option<Vec<_>>>().ok_or("Each edit needs both old and new text.")?;
    let bytes = original_bytes(files.sink, a)?;
    Ok(write::write_word_edits(write::Ledger::shared(), files, (files.conversation_id, message), &a.name, &bytes, &edits))
}

/// The saved receipt and, only for a local model, an ephemeral version with exact short text.
/// Check even a replayed receipt, since a later write can replace the bytes under the same id.
pub(super) fn write_file(sink: &TurnSink, conversation_id: &str, message_id: &str, args: &Value, local: bool, revision: Option<&Attachment>, music: super::auto_skills::Mode<'_>) -> (bool, String, Option<String>) {
    let files = ChatFiles { sink, conversation_id, revision: revision.filter(|a| !midi_name(&a.name)) };
    let written = if let Some(a) = revision {
        let apply = if midi_name(&a.name) { revise_midi } else { revise_word };
        match apply(&files, message_id, args, a) {
            Ok(written) => written,
            Err(why) => return (false, json!({"ok":false, "operation":"write_file", "error":"invalid_edits", "message":why}).to_string(), None),
        }
    } else if local && matches!(music, super::auto_skills::Mode::Preview(_) | super::auto_skills::Mode::Cut(_) | super::auto_skills::Mode::Compose) {
        let (path, bytes, op) = match music.wave(sink, args) {
            Ok(request) => request,
            Err(why) => return (false, json!({"ok":false,"operation":"write_file","error":"invalid_audio","message":why}).to_string(), None),
        };
        write::write_wave(write::Ledger::shared(), &files, (conversation_id, message_id), &path, &bytes, op)
    } else {
        if incomplete_pdf_call(args) {
            let error = json!({"ok":false, "operation":"write_file", "error":"incomplete_pdf",
                "message":"The last line ends inside a parenthesis before an omission marker. Retry write_file with the complete PDF content. Omit optional details if needed."});
            return (false, error.to_string(), None);
        }
        let content = match file_content(args) {
            Ok(content) => content,
            Err(message) => {
                let error = json!({"ok":false, "operation":"write_file", "error":"invalid_final_newline", "message":message});
                return (false, error.to_string(), None);
            }
        };
        write::write_file(write::Ledger::shared(), &files, (conversation_id, message_id), args["path"].as_str(), content.as_deref(), None)
    };
    if !written.ok {
        return (false, written.output, None);
    }
    let mut result: Value = serde_json::from_str(&written.output).unwrap_or_default();
    let store = sink.service().store_of(conversation_id);
    let checked = written.card.as_ref().ok_or(()).and_then(|card| {
        let text = readback(store, conversation_id, card, result["sha256"].as_str().ok_or(())?, local)?;
        Ok((card.size, text))
    });
    let Ok((size, text)) = checked else {
        let error = json!({"ok":false, "operation":"write_file", "error":"readback_failed",
                           "message":"Could not confirm the stored bytes. Report this to the user."});
        return (false, error.to_string(), None);
    };
    if !local {
        return (true, written.output, None);
    }
    result["readback"] = json!({"bytes": size});
    if let Some(s) = text {
        result["readback"]["exact_utf8"] = json!(s);
        result["note"] = json!("Compare the stored text with the request. Only if it differs, correct it once using the same filename. Use final_newline only if the requested ending differs. Otherwise share the file link.");
    }
    (true, written.output, Some(result.to_string()))
}

/// The tools offered when the conversation has files they read.
pub fn offered(files: &[ChatFile]) -> Vec<Value> {
    let mut tools = Vec::new();
    if files.iter().any(|f| earendel_chat::documents::readable(&f.attachment.name, &f.attachment.media_type, &head(&f.path))) {
        tools.push(search_document_tool());
    }
    if files.iter().any(|f| query::is_table_name(&f.attachment.name)) {
        tools.push(query_table_tool());
    }
    tools
}

fn head(path: &Path) -> Vec<u8> {
    use std::io::Read;
    let mut out = Vec::new();
    if let Ok(f) = std::fs::File::open(path) {
        let _ = f.take(64 * 1024).read_to_end(&mut out);
    }
    out
}

/// A table's own text: UTF-8 (a BOM dropped), else Windows-1252, as the Python tool read it.
pub fn original_text(bytes: &[u8]) -> String {
    let bytes = &bytes[..bytes.len().min(ORIGINAL_BYTES)];
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes).0.into_owned(),
    }
}

/// This Mac's date today.
pub fn today() -> tabular::Day {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as libc::time_t;
    // SAFETY: localtime_r only writes into the tm we own.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&secs, &mut tm) };
    (tm.tm_year + 1900, (tm.tm_mon + 1) as u32, tm.tm_mday as u32)
}

pub fn search_document(files: &[ChatFile], args: &Value) -> Value {
    let docs: Vec<search::DocFile> = files
        .iter()
        .filter_map(|f| {
            let bytes = std::fs::read(&f.path).ok()?;
            let name = f.attachment.name.clone();
            let lower = name.to_lowercase();
            let original = (lower.ends_with(".csv") || lower.ends_with(".tsv")).then(|| original_text(&bytes));
            let content = earendel_chat::documents::text_of(&name, &bytes).unwrap_or_default();
            (!content.is_empty() || original.is_some()).then_some(search::DocFile { name, content, original })
        })
        .collect();
    let text = args["text"].as_str().unwrap_or("");
    let a = search::SearchArgs {
        text,
        also: args["also"].as_str().filter(|s| !s.is_empty()),
        ignore_case: args["ignore_case"].as_bool().unwrap_or(true),
        offset: &args["offset"],
        last: &args["last"],
        where_: args["where"].as_str().filter(|s| !s.is_empty()),
    };
    search::search_document(&docs, &a, today())
}

/// The engine sees a table under its own name: a link `<chat>/tables/<sha>/<name>` to the stored bytes
/// (earendel-tables reads the format from the name and keys its cache on the real file).
pub fn named(sink: &TurnSink, f: &ChatFile) -> Option<PathBuf> {
    // A temporary chat's links stay in its own folder, emptied at each start (1.39.0).
    let files = sink.service().store_of(&sink.conversation_id).files_dir();
    let base = if earendel_chat::model::is_temporary(&sink.conversation_id) { files } else { files.parent()? };
    let root = base.join("tables").join(&f.attachment.sha256);
    let link = root.join(earendel_chat::attachments::clean_name(&f.attachment.name));
    if std::fs::read_link(&link).ok().as_deref() != Some(f.path.as_path()) {
        std::fs::create_dir_all(&root).ok()?;
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&f.path, &link).ok()?;
    }
    Some(link)
}

pub fn query_table(sink: &TurnSink, files: &[ChatFile], args: &Value) -> query::Answer {
    // The local prompt exposes a file tag with both name and ID. An exact ID can
    // disambiguate equal names. Never look outside the files admitted to this turn.
    let requested = args["file"].as_str().map(str::trim);
    let by_id = files.iter().find(|f| Some(f.attachment.id.as_str()) == requested);
    let tables: Vec<query::TableFile> = files
        .iter()
        .filter(|f| by_id.is_none_or(|selected| selected.attachment.id == f.attachment.id))
        .filter(|f| query::is_table_name(&f.attachment.name))
        .filter_map(|f| Some(query::TableFile { name: f.attachment.name.clone(), path: named(sink, f)? }))
        .collect();
    let file = by_id.map(|f| f.attachment.name.as_str()).or(requested);
    let engine = |path: &Path, name: &str, sql: Option<&str>, limit: Option<usize>| -> Option<Value> {
        let tables = earendel_tables::Tables::shared();
        Some(match sql {
            None => {
                let mut card = tables.card(path);
                card["file"] = json!(name);
                card["card_text"] = json!(earendel_tables::card_text(&card));
                card
            }
            Some(sql) => tables.query(path, sql, limit),
        })
    };
    query::query_table(&tables, args["sql"].as_str(), file, &args["limit"], &engine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_pdf_with_both_truncation_signals_needs_another_write() {
        let cut = "Report\r\n- Reference (part two of th\r\n\r\n[...]\r\n";
        assert!(incomplete_pdf_call(&json!({"path":"report.PDF","content":cut})));
        assert!(!incomplete_pdf_call(&json!({"path":"excerpt.txt","content":cut})));
        assert!(!incomplete_pdf_body("Partial quote (edited)\n\n[...]"));
        assert!(!incomplete_pdf_body("Partial quote (edited)\n[…]\nnext section"));
        assert!(!incomplete_pdf_body("Partial quote (edited"));
    }

    #[test]
    fn inline_csv_exposes_the_sql_relation_even_without_a_card() {
        // Small CSVs reach the model verbatim. Their file name selects
        // an attachment, whereas the DuckDB relation has a fixed name.
        let tool = query_table_tool();
        let fields = &tool["function"]["parameters"]["properties"];
        let sql = fields["sql"]["description"].as_str().unwrap();
        assert!(sql.contains("CSV") && sql.contains("TSV") && sql.contains("FROM t"), "{sql}");
        assert!(sql.contains("card") && sql.contains("sheet"));
        assert!(fields["file"]["description"].as_str().unwrap().contains("file"));
    }

    #[test]
    fn a_table_written_in_windows_1252_is_read_with_its_accents() {
        assert_eq!(original_text(b"Citt\xe0;Importo\n"), "Città;Importo\n");
        assert_eq!(original_text("\u{feff}Città;Importo\n".as_bytes()), "Città;Importo\n");
    }
}
