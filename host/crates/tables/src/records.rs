//! JSON, JSON Lines, SQLite and Parquet files as tables (docs/design/file-readers.md §6): each is
//! written as a CSV in the work folder, then imported and typed like any CSV (`import`), so the card
//! and the queries are the same as for a spreadsheet.

use crate::{fail, names, sheet_table, Failure, Source};
use serde_json::{Map, Value};
use std::io::BufRead;
use std::path::{Path, PathBuf};

/// A JSON document read whole (a JSON Lines file is streamed): its parsed tree takes several times
/// the file (security review 2026-11-03).
const MAX_JSON_BYTES: u64 = 64 * 1024 * 1024;
/// The CSVs one file may write, and how long reading an SQLite database may take.
const MAX_WRITTEN: u64 = 2 << 30;
const SQLITE_SECONDS: u64 = 300;
/// Cells written at most, as for workbooks.
const MAX_CELLS: u64 = 200_000_000;
const MAX_COLUMNS: usize = 2_000;

fn source(table: String, file: PathBuf, header: &[String]) -> Source {
    Source { table, sheet: None, outline: None, element: None, path: file, delim: ',', encoding: "utf-8", skip: 1, names: names(header, header.len()), title_lines: 0 }
}

/// A record's fields, nested objects flattened as `a.b`; arrays and other values kept as JSON text.
fn flatten(prefix: &str, value: &Value, out: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten(&key, v, out);
            }
        }
        Value::Null => out.push((prefix.to_string(), String::new())),
        Value::String(s) => out.push((prefix.to_string(), s.clone())),
        Value::Bool(b) => out.push((prefix.to_string(), b.to_string())),
        Value::Number(n) => out.push((prefix.to_string(), n.to_string())),
        Value::Array(_) => out.push((prefix.to_string(), value.to_string())),
    }
}

fn record(value: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    match value {
        Value::Object(_) => flatten("", value, &mut out),
        other => flatten("value", other, &mut out),
    }
    out
}

/// The rows of a JSON document: a top-level array, else the longest array of objects inside the
/// top object (`{"fatture": [...]}`), else the object itself as one row.
fn json_rows(value: Value) -> Vec<Value> {
    match value {
        Value::Array(items) => items,
        Value::Object(map) => {
            let longest = map.iter().filter_map(|(k, v)| v.as_array().filter(|a| a.iter().any(Value::is_object)).map(|a| (k.clone(), a.len()))).max_by_key(|(_, n)| *n);
            match longest {
                Some((key, _)) => match map.into_iter().find(|(k, _)| *k == key) {
                    Some((_, Value::Array(items))) => items,
                    _ => Vec::new(),
                },
                None => vec![Value::Object(map)],
            }
        }
        other => vec![other],
    }
}

/// Rows written to a CSV with the union of their fields, in the order first seen.
fn write_rows(rows: &mut dyn Iterator<Item = Result<Value, Failure>>, file: &Path, again: &mut dyn FnMut() -> Result<Box<dyn Iterator<Item = Result<Value, Failure>>>, Failure>) -> Result<Vec<String>, Failure> {
    let mut header: Vec<String> = Vec::new();
    let mut count = 0u64;
    for row in rows {
        for (k, _) in record(&row?) {
            if !header.contains(&k) {
                if header.len() >= MAX_COLUMNS {
                    return Err(fail("too_large", "More than 2,000 fields."));
                }
                header.push(k);
            }
        }
        count += 1;
    }
    if count == 0 || header.is_empty() {
        return Err(fail("not_a_table", "No records in this JSON."));
    }
    if count.saturating_mul(header.len() as u64) > MAX_CELLS {
        return Err(fail("too_large", "More than 200 million cells."));
    }
    let mut writer = csv::WriterBuilder::new().from_path(file).map_err(|e| fail("cache_unavailable", e.to_string()))?;
    writer.write_record(&header).map_err(|e| fail("cache_unavailable", e.to_string()))?;
    for row in again()? {
        let fields: Map<String, Value> = record(&row?).into_iter().map(|(k, v)| (k, Value::String(v))).collect();
        writer.write_record(header.iter().map(|h| fields.get(h).and_then(Value::as_str).unwrap_or(""))).map_err(|e| fail("cache_unavailable", e.to_string()))?;
    }
    writer.flush().map_err(|e| fail("cache_unavailable", e.to_string()))?;
    if std::fs::metadata(file).map_or(0, |m| m.len()) > MAX_WRITTEN {
        return Err(fail("too_large", "More than 2 GB of rows."));
    }
    Ok(header)
}

pub fn json_sources(path: &Path, work: &Path, lines: bool) -> Result<Vec<Source>, Failure> {
    let file = work.join("json.csv");
    let header = if lines {
        let open = || -> Result<Box<dyn Iterator<Item = Result<Value, Failure>>>, Failure> {
            let reader = std::io::BufReader::new(std::fs::File::open(path).map_err(|_| fail("file_missing", "No such file."))?);
            Ok(Box::new(reader.lines().filter(|l| l.as_ref().map_or(true, |l| !l.trim().is_empty())).map(|l| {
                let l = l.map_err(|_| fail("unreadable", "Not UTF-8 text."))?;
                serde_json::from_str::<Value>(l.trim_start_matches('\u{feff}')).map_err(|e| fail("unreadable", format!("A line is not JSON: {e}")))
            })))
        };
        let mut first = open()?;
        write_rows(&mut first, &file, &mut || open())?
    } else {
        if std::fs::metadata(path).map_or(0, |m| m.len()) > MAX_JSON_BYTES {
            return Err(fail("too_large", "A JSON document over 64 MB: give it as JSON Lines."));
        }
        let value: Value = {
            let bytes = std::fs::read(path).map_err(|_| fail("file_missing", "No such file."))?;
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf".as_slice()).unwrap_or(&bytes)).map_err(|e| fail("unreadable", format!("Not JSON: {e}")))?
        };
        // One row copied at a time, in both passes; the tree is never copied whole.
        let rows = std::rc::Rc::new(json_rows(value));
        let mut first = (0..rows.len()).map(|i| Ok(rows[i].clone()));
        let again = rows.clone();
        write_rows(&mut first, &file, &mut || {
            let rows = again.clone();
            Ok(Box::new((0..rows.len()).map(move |i| Ok(rows[i].clone()))))
        })?
    };
    Ok(vec![source("t".into(), file, &header)])
}

/// Every table of an SQLite database, opened read-only (the file is never changed).
pub fn sqlite_sources(path: &Path, work: &Path) -> Result<Vec<Source>, Failure> {
    use rusqlite::{types::ValueRef, OpenFlags};
    let mut magic = [0u8; 16];
    let read = std::fs::File::open(path).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic));
    if read.is_err() || &magic != b"SQLite format 3\0" {
        return Err(fail("not_a_table", "Not an SQLite database."));
    }
    let conn = rusqlite::Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| fail("unreadable", e.to_string()))?;
    // A database is someone else's file: its schema runs no function and no virtual-table module
    // (security review 2026-11-03), and only stored columns are read.
    use rusqlite::config::DbConfig;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true).map_err(|e| fail("unreadable", e.to_string()))?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false).map_err(|e| fail("unreadable", e.to_string()))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(SQLITE_SECONDS);
    let mut list = conn
        // SQLite's parsed schema decides, never the CREATE text (a comment or a space would get past
        // a text match): pragma_table_list says `virtual`, and a virtual table has no root page.
        .prepare("SELECT m.name FROM sqlite_master m JOIN pragma_table_list l ON l.name = m.name AND l.schema = 'main' \
                  WHERE m.type = 'table' AND l.type = 'table' AND m.rootpage > 0 AND m.name NOT LIKE 'sqlite_%' ORDER BY m.rowid")
        .map_err(|e| fail("unreadable", e.to_string()))?;
    let tables: Vec<String> = list.query_map([], |r| r.get::<_, String>(0)).map_err(|e| fail("unreadable", e.to_string()))?.filter_map(Result::ok).collect();
    if tables.is_empty() {
        return Err(fail("not_a_table", "The database has no tables."));
    }
    let (mut out, mut taken, mut cells, mut written) = (Vec::new(), Vec::<String>::new(), 0u64, 0u64);
    let quote = |name: &str| format!("\"{}\"", name.replace('"', "\"\""));
    for (i, table) in tables.iter().enumerate() {
        // table_xinfo's `hidden`: 0 a plain column, 3 a stored generated one; 2 (computed on read) is left out.
        let mut info = conn.prepare(&format!("SELECT name FROM pragma_table_xinfo({}) WHERE hidden IN (0, 3) ORDER BY cid", literal(table))).map_err(|e| fail("unreadable", e.to_string()))?;
        let header: Vec<String> = info.query_map([], |r| r.get::<_, String>(0)).map_err(|e| fail("unreadable", e.to_string()))?.filter_map(Result::ok).collect();
        if header.is_empty() {
            continue;
        }
        let select = header.iter().map(|c| quote(c)).collect::<Vec<_>>().join(", ");
        let mut stmt = conn.prepare(&format!("SELECT {select} FROM {}", quote(table))).map_err(|e| fail("unreadable", e.to_string()))?;
        let file = work.join(format!("sqlite-{i}.csv"));
        let mut writer = csv::WriterBuilder::new().from_path(&file).map_err(|e| fail("cache_unavailable", e.to_string()))?;
        writer.write_record(&header).map_err(|e| fail("cache_unavailable", e.to_string()))?;
        let mut rows = stmt.query([]).map_err(|e| fail("unreadable", e.to_string()))?;
        while let Some(row) = rows.next().map_err(|e| fail("unreadable", e.to_string()))? {
            cells += header.len() as u64;
            if cells > MAX_CELLS || written > MAX_WRITTEN {
                return Err(fail("too_large", "More than 200 million cells or 2 GB of rows."));
            }
            if cells % 4096 < header.len() as u64 && std::time::Instant::now() > deadline {
                return Err(fail("timed_out", "Reading the database took too long."));
            }
            let values: Vec<String> = (0..header.len())
                .map(|c| match row.get_ref(c) {
                    Ok(ValueRef::Integer(n)) => n.to_string(),
                    Ok(ValueRef::Real(x)) => x.to_string(),
                    Ok(ValueRef::Text(t)) => String::from_utf8_lossy(t).into_owned(),
                    Ok(ValueRef::Blob(b)) => format!("<{} bytes>", b.len()),
                    _ => String::new(),
                })
                .collect();
            written += values.iter().map(|v| v.len() as u64 + 1).sum::<u64>();
            writer.write_record(&values).map_err(|e| fail("cache_unavailable", e.to_string()))?;
        }
        writer.flush().map_err(|e| fail("cache_unavailable", e.to_string()))?;
        let name = if tables.len() == 1 { "t".to_string() } else { sheet_table(table, &taken, i) };
        taken.push(name.clone());
        let mut s = source(name, file, &header);
        s.sheet = Some(table.clone());
        out.push(s);
    }
    Ok(out)
}

/// A Parquet file through DuckDB's own reader (compiled in, no extension loaded at run time).
fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

pub fn parquet_sources(conn: &duckdb::Connection, path: &Path, work: &Path) -> Result<Vec<Source>, Failure> {
    let mut magic = [0u8; 4];
    let read = std::fs::File::open(path).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic));
    if read.is_err() || &magic != b"PAR1" {
        return Err(fail("not_a_table", "Not a Parquet file."));
    }
    let file = work.join("parquet.csv");
    let literal = |p: &Path| format!("'{}'", p.to_string_lossy().replace('\'', "''"));
    conn.execute_batch(&format!("COPY (SELECT * FROM read_parquet({})) TO {} (HEADER, DELIMITER ',')", literal(path), literal(&file)))
        .map_err(|e| fail("unreadable", e.to_string()))?;
    let first = std::io::BufReader::new(std::fs::File::open(&file).map_err(|e| fail("cache_unavailable", e.to_string()))?);
    let mut reader = csv::ReaderBuilder::new().has_headers(true).from_reader(first);
    let header: Vec<String> = reader.headers().map_err(|e| fail("unreadable", e.to_string()))?.iter().map(str::to_string).collect();
    Ok(vec![source("t".into(), file, &header)])
}
