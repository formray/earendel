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
            "sql": {"type": "string", "description": concat!("A SELECT on table t (in an Excel file, on the sheet names the card gives), column names in double quotes, ",
                                                            "e.g. SELECT \"Cliente\", sum(\"Importo\") FROM t GROUP BY ALL ORDER BY 2 DESC LIMIT 10")},
            "file": {"type": "string", "description": "The file's name, for a SELECT when several tables are attached"},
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
                "stay numbers, a cell starting with = is a formula (for example =SUM(B2:B6) for a total) and each table under its own # heading becomes a sheet with that name.")}
        }, "required": ["path", "content"]}}})
}

/// `write_file`'s files in this conversation's store: Arc's files, replaced in place by name.
struct ChatFiles<'a> {
    sink: &'a TurnSink,
    conversation_id: &'a str,
}

impl write::Files for ChatFiles<'_> {
    fn earlier(&self, name: &str) -> Option<String> {
        earendel_chat::attachments::latest_written(self.sink.service(), self.conversation_id, name).ok().flatten()
    }
    fn replace(&self, id: &str, _name: &str, payload: &[u8], content_type: &str) -> Result<(), String> {
        earendel_chat::attachments::replace_written(self.sink.service(), id, content_type, payload).map_err(|e| format!("{e:?}"))?;
        // The latest answer shows the one file.
        self.sink.part(Part::File { attachment_id: id.to_string() }).map_err(|e| format!("{e:?}"))?;
        Ok(())
    }
    fn store(&self, name: &str, payload: &[u8], content_type: &str) -> Result<String, String> {
        self.sink.file(name, content_type, payload, AttachmentSource::Arc, None).map(|a| a.id).map_err(|e| format!("{e:?}"))
    }
    fn link(&self, id: &str) -> String {
        format!("{}/attachments/{id}/content", earendel_chat::api::BASE)
    }
}

/// The `write_file` tool for this turn: (ok, output for the model).
pub fn write_file(sink: &TurnSink, conversation_id: &str, message_id: &str, args: &Value) -> (bool, String) {
    let files = ChatFiles { sink, conversation_id };
    let written = write::write_file(write::Ledger::shared(), &files, (conversation_id, message_id), args["path"].as_str(), args["content"].as_str(), None);
    (written.ok, written.output)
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
    let tables: Vec<query::TableFile> = files
        .iter()
        .filter(|f| query::is_table_name(&f.attachment.name))
        .filter_map(|f| Some(query::TableFile { name: f.attachment.name.clone(), path: named(sink, f)? }))
        .collect();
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
    query::query_table(&tables, args["sql"].as_str(), args["file"].as_str(), &args["limit"], &engine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_written_in_windows_1252_is_read_with_its_accents() {
        assert_eq!(original_text(b"Citt\xe0;Importo\n"), "Città;Importo\n");
        assert_eq!(original_text("\u{feff}Città;Importo\n".as_bytes()), "Città;Importo\n");
    }
}
