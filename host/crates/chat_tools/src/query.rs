//! `query_table` (port of write_file_tool.py `Tools.query_table`): an attached table of any size
//! answered by one SELECT on the host's table engine (earendel-tables), never read whole by the model.

use earendel_i18n::{tr, trf};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The table formats the engine reads (earendel_tabular.TABLE_NAMES).
pub const TABLE_NAMES: [&str; 13] = [".csv", ".tsv", ".xlsx", ".xlsm", ".xls", ".ods", ".xml", ".jsonl", ".ndjson", ".parquet", ".sqlite", ".sqlite3", ".db"];

pub const NO_TABLE: &str = "Nessuna tabella allegata (CSV, TSV, Excel, XML) in questa chat. Non dare cifre: di' alla persona che la tabella non si è potuta leggere.";
pub const TABLE_NAME_REQUIRED: &str = "Il nome indicato non identifica una sola tabella allegata. Usa il nome completo tra quelli disponibili.";
pub const NO_ENGINE: &str = "Il motore delle tabelle di Earendel non risponde ora. Non dare cifre: di' alla persona che la tabella non si è potuta interrogare.";

pub fn is_table_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    TABLE_NAMES.iter().any(|s| lower.ends_with(s))
}

/// An attached file: its name as the person gave it and where its bytes are.
pub struct TableFile {
    pub name: String,
    pub path: PathBuf,
}

/// The engine: (path, name, sql, limit) → its answer (the card without sql), None when it does not
/// answer. The host passes earendel-tables; tests pass a fake.
pub type Engine<'a> = &'a dyn Fn(&Path, &str, Option<&str>, Option<usize>) -> Option<Value>;

/// What the tool gives back: the model's JSON, and the line that shows the person the query their
/// figures come from (with `sql` only).
pub struct Answer {
    pub json: Value,
    pub shown: Option<String>,
    /// The engine's own result when it answered `ok` (for the answer's figures guard).
    pub result: Option<Value>,
}

fn limit_of(limit: &Value) -> Option<usize> {
    match limit {
        Value::Number(n) => n.as_u64().map(|n| n as usize),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn error(text: String, available: Option<&[String]>) -> Answer {
    let mut json = json!({"error": text});
    if let Some(names) = available {
        json["available_tables"] = json!(names);
    }
    Answer { json, shown: None, result: None }
}

/// The tool: `sql` (one SELECT, or none for the card), `file` (which table when there are several),
/// `limit` (rows shown).
pub fn query_table(files: &[TableFile], sql: Option<&str>, file: Option<&str>, limit: &Value, engine: Engine) -> Answer {
    let found: Vec<&TableFile> = files.iter().filter(|f| is_table_name(&f.name)).collect();
    if found.is_empty() {
        return error(tr(NO_TABLE).to_string(), None);
    }
    let names: Vec<String> = found.iter().map(|f| f.name.clone()).collect();
    let wanted = crate::search::fold(file.unwrap_or("").trim());
    let sql = sql.map(str::trim).unwrap_or("");
    if wanted.is_empty() && names.len() > 1 && !sql.is_empty() {
        return error(tr(TABLE_NAME_REQUIRED).to_string(), Some(&names));
    }
    let mut index = 0;
    if !wanted.is_empty() {
        let mut matches: Vec<usize> = names.iter().enumerate().filter(|(_, n)| crate::search::fold(n) == wanted).map(|(i, _)| i).collect();
        if matches.is_empty() && !is_table_name(&wanted) {
            matches = names.iter().enumerate().filter(|(_, n)| crate::search::fold(n).contains(&wanted)).map(|(i, _)| i).collect();
        }
        if matches.len() != 1 {
            return error(tr(TABLE_NAME_REQUIRED).to_string(), Some(&names));
        }
        index = matches[0];
    }
    let (name, chosen) = (&names[index], found[index]);
    let asked = (!sql.is_empty()).then_some(sql);
    let Some(mut result) = engine(&chosen.path, name, asked, limit_of(limit)).filter(Value::is_object) else {
        return error(tr(NO_ENGINE).to_string(), None);
    };
    let ok = result["ok"] == json!(true);
    let shown = asked.map(|q| trf!("Query su {}: {}", name, q.chars().take(300).collect::<String>()));
    if !ok && !(result["reason"].is_null() || result["reason"] == json!("query_failed")) {
        // Not prepared (unreadable, too large…): the person reads why, and no figure is given.
        let why = result["detail"].as_str().filter(|d| !d.is_empty()).or_else(|| result["reason"].as_str()).unwrap_or("").to_string();
        return Answer { json: json!({"error": trf!("Non riesco a preparare la tabella: {}. Dillo alla persona con queste parole e non dare cifre.", why)}), shown, result: None };
    }
    let engine_result = ok.then(|| result.clone());
    if asked.is_none() && ok {
        result = json!({"ok": true, "card": result["card_text"].as_str().unwrap_or("")});
    }
    result["file"] = json!(name);
    if names.len() > 1 {
        result["other_tables"] = json!(names.iter().filter(|n| *n != name).collect::<Vec<_>>());
    }
    Answer { json: result, shown, result: engine_result }
}
