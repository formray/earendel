//! CSV and spreadsheet files of any size, answered by queries (docs/design/big-tables.md).
//!
//! A table is prepared once into a DuckDB file in the cache (typed columns: exact `DECIMAL`
//! numbers, `DATE`s), described by a card (columns, types, empty cells, ranges, a few rows, how the
//! file was read), and asked with one read-only SQL statement whose result is capped. The model
//! never reads the rows themselves: live final28f, a 174 KB CSV sent whole or embedded row by row
//! left the chat without an answer for more than ten minutes.
//!
//! Italian files are the norm: ";" between fields, decimal commas with thousands dots, dd/mm/yyyy
//! dates, a BOM, Windows-1252 text, a title line above the header, an unnamed column; in a
//! workbook several sheets and a header under merged cells.

use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

mod outline;
mod records;
mod xml;

/// Part of every cache key: a change in how files are prepared prepares them again.
const VERSION: &str = "earendel-tables-5";
/// Rows a query shows unless asked for more, and the most it ever shows.
pub const SHOWN_ROWS: usize = 50;
pub const MAX_ROWS: usize = 200;
const CELL_CHARS: usize = 200;
const ERROR_CHARS: usize = 600;
/// Lines read to find the separator, records read to find the header.
const SAMPLE_LINES: usize = 50;
const HEADER_SCAN: usize = 30;
const HEAD_BYTES: usize = 1 << 20;
/// A text column lists its values when it has at most this many.
const MAX_VALUES: usize = 12;
const MAX_SCALE: i64 = 12;
/// A workbook larger than this, unpacking to more than MAX_UNPACKED bytes or holding more than
/// MAX_CELLS cells is refused (a zip bomb, a sheet that would not fit in memory).
const MAX_BOOK_BYTES: u64 = 512 << 20;
const MAX_UNPACKED: u64 = 2 << 30;
const MAX_CELLS: u64 = 200_000_000;
/// Excel's own limit (XFD).
const MAX_COLUMNS: usize = 16_384;
const TEXT_SUFFIXES: [&str; 3] = [".csv", ".tsv", ".txt"];
const XML_SUFFIX: &str = ".xml";
const BOOK_SUFFIXES: [&str; 5] = [".xlsx", ".xlsm", ".xlsb", ".xls", ".ods"];
/// JSON, JSON Lines, SQLite and Parquet (records.rs).
const RECORD_SUFFIXES: [&str; 7] = [".json", ".jsonl", ".ndjson", ".parquet", ".sqlite", ".sqlite3", ".db"];

/// Whether `name` is a file this crate reads (by its suffix).
pub fn is_table(name: &str) -> bool {
    let lower = name.to_lowercase();
    TEXT_SUFFIXES.iter().chain(BOOK_SUFFIXES.iter()).chain(RECORD_SUFFIXES.iter()).any(|s| lower.ends_with(s)) || lower.ends_with(XML_SUFFIX)
}

pub struct Tables {
    cache: PathBuf,
    /// A query stops after this long.
    pub timeout: Duration,
    /// DuckDB's memory limit; past it, work spills to the cache's tmp folder.
    pub memory_limit: String,
    pub threads: i64,
    /// The prepared copies are pruned, oldest first, above this many bytes.
    pub cache_bytes: u64,
}

struct Failure {
    reason: &'static str,
    detail: String,
}

fn fail(reason: &'static str, detail: impl Into<String>) -> Failure {
    Failure { reason, detail: detail.into() }
}

impl Failure {
    fn value(&self) -> Value {
        json!({"ok": false, "reason": self.reason, "detail": self.detail})
    }
}

impl Tables {
    pub fn new(cache: PathBuf) -> Tables {
        Tables { cache, timeout: Duration::from_secs(30), memory_limit: "4GB".into(), threads: 4, cache_bytes: 20 << 30 }
    }

    /// Where the prepared copies live (callers may keep inputs there too, under `inputs/`).
    pub fn cache_dir(&self) -> &Path {
        &self.cache
    }

    /// The app's tables: `EARENDEL_TABLES_CACHE`, else ~/Library/Application Support/Earendel/tables.
    pub fn shared() -> &'static Tables {
        static SHARED: OnceLock<Tables> = OnceLock::new();
        SHARED.get_or_init(|| {
            let cache = std::env::var_os("EARENDEL_TABLES_CACHE").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support/Earendel/tables")
            });
            Tables::new(cache)
        })
    }

    /// The card of the table(s) in `path`, preparing the file the first time.
    pub fn card(&self, path: &Path) -> Value {
        match self.prepare(path) {
            Ok((_, mut card, cached)) => {
                card["cached"] = json!(cached);
                card
            }
            Err(failure) => failure.value(),
        }
    }

    /// A binary workbook opened through read_file needs the actual data when
    /// small. Never describe a sample, a cut-off cell or a subset as complete.
    /// Use the same typed sheets and limits as query_table, without including
    /// any workbook data in a system prompt or an automatic upload.
    pub fn small_workbook_rows(&self, path: &Path) -> Option<Value> {
        const MAX_BYTES: usize = 6_000;
        const MAX_SHEETS: usize = 8;
        let (db, card, _) = self.prepare(path).ok()?;
        let tables = card["tables"].as_array()?;
        if tables.is_empty() || tables.len() > MAX_SHEETS {
            return None;
        }
        let mut remaining = MAX_ROWS;
        let mut data = Vec::new();
        for table in tables {
            let count = usize::try_from(table["rows"].as_u64()?).ok()?;
            remaining = remaining.checked_sub(count)?;
            if table["columns"].as_array()?.len() > 32 {
                return None;
            }
            let name = table["name"].as_str()?;
            let sql = format!("SELECT * FROM \"{}\"", name.replace('"', "\"\""));
            let result = self.run(&db, &sql, count.max(1)).ok()?;
            let rows = result["rows"].as_array()?;
            if result["truncated"] != false || rows.len() != count || rows.iter()
                .flat_map(|row| row.as_array().into_iter().flatten())
                .any(|cell| cell.as_str().is_some_and(|s| s.chars().count() >= CELL_CHARS))
            {
                return None;
            }
            data.push(json!({"sheet": table["sheet"].as_str()?, "name": name, "columns": result["columns"], "rows": rows}));
            if serde_json::to_vec(&data).ok()?.len() > MAX_BYTES {
                return None;
            }
        }
        Some(Value::Array(data))
    }

    /// One SQL statement over the table(s) in `path`: `{ok, sql, columns, rows, row_count,
    /// truncated, ms}`, values as text (exact decimals, ISO dates), at most `limit` rows.
    pub fn query(&self, path: &Path, sql: &str, limit: Option<usize>) -> Value {
        let (db, card, _) = match self.prepare(path) {
            Ok(found) => found,
            Err(failure) => return failure.value(),
        };
        let limit = limit.unwrap_or(SHOWN_ROWS).clamp(1, MAX_ROWS);
        let start = Instant::now();
        match self.run(&db, sql, limit) {
            Ok(mut result) => {
                result["ms"] = json!(start.elapsed().as_millis() as u64);
                if let Some(warning) = currency_warning(&card, sql) {
                    result["warning"] = json!(warning);
                }
                if let Some(warning) = outline::warning(&card, sql) {
                    result["outline_warning"] = json!(warning);
                }
                result
            }
            Err(mut detail) => {
                let lower = detail.to_lowercase();
                if lower.contains("date") && (lower.contains("conversion") || lower.contains("cannot compare") || lower.contains("could not convert")) {
                    // Live final28i: «errore di formato data», then a retry.
                    detail.push_str(" — Dates are DATE values: compare with DATE 'yyyy-mm-dd' (e.g. DATE '2026-11-03') or oggi(), never with text like '03/11/2026'.");
                }
                let tables: Vec<Value> = card["tables"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|t| json!({"name": t["name"], "columns": t["columns"].as_array().into_iter().flatten().map(|c| c["name"].clone()).collect::<Vec<_>>()}))
                    .collect();
                json!({"ok": false, "reason": "query_failed", "detail": head(&detail, ERROR_CHARS), "sql": sql, "tables": tables})
            }
        }
    }

    fn prepare(&self, path: &Path) -> Result<(PathBuf, Value, bool), Failure> {
        let meta = std::fs::metadata(path).map_err(|_| fail("file_missing", "No such file."))?;
        if !meta.is_file() {
            return Err(fail("not_a_file", "Not a regular file."));
        }
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if !is_table(&name) {
            return Err(fail("not_a_table", "Give a .csv, .tsv, .txt, .xlsx, .xlsm, .xls, .ods, .xml, .json, .jsonl, .parquet or SQLite (.sqlite, .db) file."));
        }
        let real = std::fs::canonicalize(path).map_err(|_| fail("file_missing", "No such file."))?;
        let modified = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
        let key = hex(&Sha256::digest(format!("{VERSION}\n{}\n{}\n{modified}", real.display(), meta.len()).as_bytes()));
        let lock = key_lock(&key);
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        std::fs::create_dir_all(self.cache.join("tmp")).map_err(|e| fail("cache_unavailable", e.to_string()))?;
        let db = self.cache.join(format!("{key}.duckdb"));
        let card_path = self.cache.join(format!("{key}.json"));
        if db.is_file() {
            if let Some(card) = std::fs::read(&card_path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
                if let Ok(file) = std::fs::File::options().append(true).open(&card_path) {
                    let _ = file.set_modified(std::time::SystemTime::now());
                }
                return Ok((db, card, false).cached());
            }
        }
        let start = Instant::now();
        let work = self.cache.join(format!("{key}.work"));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).map_err(|e| fail("cache_unavailable", e.to_string()))?;
        let built = self.build(&real, &name, &work, &db);
        let _ = std::fs::remove_dir_all(&work);
        let mut card = built?;
        card["file"] = json!(name);
        card["prepare_ms"] = json!(start.elapsed().as_millis() as u64);
        std::fs::write(&card_path, serde_json::to_vec(&card).unwrap_or_default()).map_err(|e| fail("cache_unavailable", e.to_string()))?;
        self.prune(&key);
        Ok((db, card, false))
    }

    fn build(&self, real: &Path, name: &str, work: &Path, db: &Path) -> Result<Value, Failure> {
        let lower = name.to_lowercase();
        let book = BOOK_SUFFIXES.iter().any(|s| lower.ends_with(s));
        let record = |format: &str| json!({"ok": true, "format": format});
        let (mut card, sources) = if lower.ends_with(".json") {
            (record("json"), records::json_sources(real, work, false)?)
        } else if lower.ends_with(".jsonl") || lower.ends_with(".ndjson") {
            (record("jsonl"), records::json_sources(real, work, true)?)
        } else if lower.ends_with(".sqlite") || lower.ends_with(".sqlite3") || lower.ends_with(".db") {
            (record("sqlite"), records::sqlite_sources(real, work)?)
        } else if lower.ends_with(".parquet") {
            let reader = self.connect(&work.join("parquet.duckdb"), false).map_err(|e| fail("engine_failed", e))?;
            let sources = records::parquet_sources(&reader, real, work)?;
            drop(reader);
            (record("parquet"), sources)
        } else if lower.ends_with(XML_SUFFIX) {
            (json!({"ok": true, "format": "xml"}), xml::sources(real, work)?)
        } else if book {
            let sources = workbook(real, work)?;
            (json!({"ok": true, "format": lower.rsplit('.').next().unwrap_or("xlsx")}), sources)
        } else {
            let source = text_source(real, work, lower.ends_with(".txt"))?;
            let card = json!({"ok": true, "format": if lower.ends_with(".tsv") { "tsv" } else { "csv" },
                "encoding": source.encoding, "separator": source.delim.to_string(), "title_lines": source.title_lines});
            (card, vec![source])
        };
        let part = db.with_extension("duckdb.part");
        let _ = std::fs::remove_file(&part);
        let conn = self.connect(&part, false).map_err(|e| fail("engine_failed", e))?;
        let mut tables = Vec::new();
        for source in &sources {
            tables.push(import(&conn, source, work).map_err(|e| fail("unreadable", e))?);
        }
        conn.execute_batch("CHECKPOINT").map_err(|e| fail("engine_failed", e.to_string()))?;
        drop(conn);
        std::fs::rename(&part, db).map_err(|e| fail("cache_unavailable", e.to_string()))?;
        card["tables"] = Value::Array(tables);
        card["how"] = json!(HOW);
        Ok(card)
    }

    fn connect(&self, db: &Path, read_only: bool) -> Result<duckdb::Connection, String> {
        let tmp = self.cache.join("tmp");
        let mut config = duckdb::Config::default()
            .enable_autoload_extension(false)
            .and_then(|c| c.threads(self.threads))
            .and_then(|c| c.max_memory(&self.memory_limit))
            .and_then(|c| c.with("temp_directory", tmp.to_string_lossy()))
            .and_then(|c| c.with("autoinstall_known_extensions", "false"))
            .map_err(|e| e.to_string())?;
        if read_only {
            config = config
                .access_mode(duckdb::AccessMode::ReadOnly)
                .and_then(|c| c.enable_external_access(false))
                .and_then(|c| c.with("lock_configuration", "true"))
                .map_err(|e| e.to_string())?;
        }
        duckdb::Connection::open_with_flags(db, config).map_err(|e| e.to_string())
    }

    fn run(&self, db: &Path, sql: &str, limit: usize) -> Result<Value, String> {
        let query = sql.trim().trim_end_matches(';').trim();
        if query.is_empty() {
            return Err("Write one SQL SELECT statement.".into());
        }
        let query = with_today(query, local_today());
        let conn = self.connect(db, true)?;
        let guard = Watchdog::start(&conn, self.timeout);
        let wrapped = format!("SELECT COLUMNS(*)::VARCHAR FROM ({query}\n) LIMIT {}", limit + 1);
        let mut stmt = conn.prepare(&wrapped).map_err(|e| e.to_string())?;
        let mut rows = stmt.query([]).map_err(|e| guard.explain(e))?;
        let columns = rows.as_ref().map(|s| s.column_names()).unwrap_or_default();
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(|e| guard.explain(e))? {
            let cells: Vec<Value> = (0..columns.len())
                .map(|i| row.get::<usize, Option<String>>(i).ok().flatten().map_or(Value::Null, |v| json!(head(&v, CELL_CHARS))))
                .collect();
            out.push(Value::Array(cells));
        }
        drop(rows);
        drop(stmt);
        let truncated = out.len() > limit;
        out.truncate(limit);
        let count = if truncated {
            conn.query_row(&format!("SELECT count(*) FROM ({query}\n)"), [], |r| r.get::<usize, i64>(0)).map_err(|e| guard.explain(e))? as usize
        } else {
            out.len()
        };
        Ok(json!({"ok": true, "sql": sql, "columns": columns, "rows": out, "row_count": count, "truncated": truncated}))
    }

    /// Keep the cache under `cache_bytes`, removing the least recently used copies (never `keep`).
    fn prune(&self, keep: &str) {
        let Ok(entries) = std::fs::read_dir(&self.cache) else { return };
        let mut copies: Vec<(std::time::SystemTime, u64, String)> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                let key = name.strip_suffix(".duckdb")?.to_string();
                let size = e.metadata().ok()?.len();
                let used = std::fs::metadata(self.cache.join(format!("{key}.json"))).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                Some((used, size, key))
            })
            .collect();
        let mut total: u64 = copies.iter().map(|c| c.1).sum();
        copies.sort();
        for (_, size, key) in copies {
            if total <= self.cache_bytes {
                break;
            }
            if key == keep {
                continue;
            }
            let _ = std::fs::remove_file(self.cache.join(format!("{key}.duckdb")));
            let _ = std::fs::remove_file(self.cache.join(format!("{key}.json")));
            total = total.saturating_sub(size);
        }
    }
}

trait Cached {
    fn cached(self) -> Self;
}
impl Cached for (PathBuf, Value, bool) {
    fn cached(self) -> Self {
        (self.0, self.1, true)
    }
}

/// What the model is told about asking (also in the card's text).
const HOW: &str = "Ask with query_table: one SQL SELECT (DuckDB dialect) over the table names above. Quote column names in \
double quotes. Numbers and dates are typed already: sum(\"Importo\"); dates are DATE values, compared with DATE \
'2026-11-03' or oggi() (\"Scadenza\" < oggi() - INTERVAL 90 DAY), never with text like '03/11/2026'; \
date_trunc('month', \"Data\"), year(\"Data\"), GROUP BY ALL, ORDER BY … DESC LIMIT 10. With a currency column, filter or \
group by it. Results are exact; at most 50 rows are shown.";

fn key_lock(key: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut map = LOCKS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    map.entry(key.to_string()).or_default().clone()
}

/// Interrupts a query that runs past its time.
struct Watchdog {
    stop: Option<mpsc::Sender<()>>,
    fired: Arc<std::sync::atomic::AtomicBool>,
    seconds: u64,
}

impl Watchdog {
    fn start(conn: &duckdb::Connection, timeout: Duration) -> Watchdog {
        let (stop, wait) = mpsc::channel::<()>();
        let handle = conn.interrupt_handle();
        let fired = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = fired.clone();
        std::thread::spawn(move || {
            if let Err(mpsc::RecvTimeoutError::Timeout) = wait.recv_timeout(timeout) {
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
                handle.interrupt();
            }
        });
        Watchdog { stop: Some(stop), fired, seconds: timeout.as_secs() }
    }

    fn explain(&self, error: duckdb::Error) -> String {
        if self.fired.load(std::sync::atomic::Ordering::SeqCst) {
            format!("The query ran longer than {} seconds and was stopped: aggregate or filter more.", self.seconds)
        } else {
            error.to_string()
        }
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

/// `oggi()`, `today()` and `current_date` as the Mac's local date (DuckDB without ICU reads UTC).
fn with_today(query: &str, (y, m, d): (i32, u32, u32)) -> String {
    let literal = format!("DATE '{y:04}-{m:02}-{d:02}'");
    let mut out = String::with_capacity(query.len());
    let lower = query.to_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < query.len() {
        let c = bytes[i];
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
        } else if c == b'\'' || c == b'"' {
            quote = Some(c);
        } else if i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_') {
            let mut matched = None;
            for word in ["oggi", "today", "current_date"] {
                if lower[i..].starts_with(word) {
                    let rest = &lower[i + word.len()..];
                    let after = rest.trim_start();
                    let call = after.strip_prefix('(').map(|a| a.trim_start()).filter(|a| a.starts_with(')'));
                    if word == "current_date" && !rest.starts_with(|ch: char| ch.is_ascii_alphanumeric() || ch == '_') {
                        matched = Some(word.len() + call.map_or(0, |a| rest.len() - a.len() + 1));
                    } else if let Some(a) = call {
                        matched = Some(word.len() + rest.len() - a.len() + 1);
                    }
                }
            }
            if let Some(len) = matched {
                out.push_str(&literal);
                i += len;
                continue;
            }
        }
        let ch = query[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

// Reading the file -------------------------------------------------------------------------------

struct Source {
    table: String,
    sheet: Option<String>,
    outline: Option<Value>,
    /// The XML element whose occurrences are the rows.
    element: Option<String>,
    path: PathBuf,
    delim: char,
    encoding: &'static str,
    /// Lines before the first data row (title lines, blank lines and the header).
    skip: usize,
    names: Vec<String>,
    title_lines: usize,
}

fn text_source(path: &Path, work: &Path, need_delim: bool) -> Result<Source, Failure> {
    let mut file = std::fs::File::open(path).map_err(|e| fail("file_missing", e.to_string()))?;
    let mut head = vec![0u8; HEAD_BYTES];
    let mut read = 0;
    while read < head.len() {
        match file.read(&mut head[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(e) => return Err(fail("unreadable", e.to_string())),
        }
    }
    head.truncate(read);
    let (encoding, source, text) = if head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]) {
        let le = head.starts_with(&[0xFF, 0xFE]);
        let copy = transcode(path, work, if le { encoding_rs::UTF_16LE } else { encoding_rs::UTF_16BE })?;
        let text = std::fs::read(&copy).map(|b| String::from_utf8_lossy(&b[..b.len().min(HEAD_BYTES)]).to_string()).unwrap_or_default();
        ("utf-16", copy, text)
    } else if head.starts_with(b"\xef\xbb\xbf") {
        ("utf-8 (BOM)", path.to_path_buf(), String::from_utf8_lossy(&head[3..]).to_string())
    } else if utf8_prefix(&head) {
        ("utf-8", path.to_path_buf(), String::from_utf8_lossy(&head).to_string())
    } else {
        let copy = transcode(path, work, encoding_rs::WINDOWS_1252)?;
        ("windows-1252", copy, encoding_rs::WINDOWS_1252.decode(&head).0.to_string())
    };
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).take(SAMPLE_LINES).collect();
    if lines.len() < 2 {
        return Err(fail("not_a_table", "The file has fewer than two lines: not a table."));
    }
    let delim = match delimiter(&lines) {
        Some(d) => d,
        None if !need_delim => ',',
        None => return Err(fail("not_a_table", "No separator between fields was found: not a table.")),
    };
    let mut reader = csv::ReaderBuilder::new().delimiter(delim as u8).has_headers(false).flexible(true).from_reader(text.as_bytes());
    let mut records: Vec<(usize, Vec<String>)> = Vec::new();
    for record in reader.records().take(HEADER_SCAN) {
        let Ok(record) = record else { break };
        // DuckDB's `skip` counts every line, blank ones too: the lines before this record, plus one.
        // The csv reader puts a record after blank lines at the first of them.
        let mut byte = record.position().map_or(0, |p| p.byte() as usize).min(text.len());
        while let Some(rest) = text[byte..].strip_prefix("\r\n").or_else(|| text[byte..].strip_prefix('\n')) {
            byte = text.len() - rest.len();
        }
        let line = text.as_bytes()[..byte].iter().filter(|b| **b == b'\n').count() + 1;
        records.push((line, record.iter().map(|c| c.to_string()).collect()));
    }
    let rows: Vec<Vec<String>> = records.iter().map(|r| r.1.clone()).collect();
    let at = header_row(&rows);
    let width = rows[at..].iter().map(Vec::len).max().unwrap_or(0);
    let header_line = records.get(at).map_or(1, |r| r.0);
    Ok(Source {
        table: "t".into(),
        sheet: None,
        outline: None,
        element: None,
        path: source,
        delim,
        encoding,
        skip: header_line,
        names: names(&rows[at], width),
        title_lines: at,
    })
}

/// Whether `head` is UTF-8, allowing a character cut at its end.
fn utf8_prefix(head: &[u8]) -> bool {
    match std::str::from_utf8(head) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none() && head.len() == HEAD_BYTES,
    }
}

fn transcode(path: &Path, work: &Path, encoding: &'static encoding_rs::Encoding) -> Result<PathBuf, Failure> {
    let copy = work.join("source-utf8.csv");
    let input = std::fs::File::open(path).map_err(|e| fail("unreadable", e.to_string()))?;
    let mut reader = std::io::BufReader::with_capacity(1 << 20, input);
    let mut out = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&copy).map_err(|e| fail("cache_unavailable", e.to_string()))?);
    let mut decoder = encoding.new_decoder_with_bom_removal();
    let mut text = String::with_capacity(4 << 20);
    loop {
        let chunk = reader.fill_buf().map_err(|e| fail("unreadable", e.to_string()))?;
        let last = chunk.is_empty();
        text.clear();
        text.reserve(decoder.max_utf8_buffer_length(chunk.len()).unwrap_or(chunk.len() * 3));
        let (_, used, _) = decoder.decode_to_string(chunk, &mut text, last);
        out.write_all(text.as_bytes()).map_err(|e| fail("cache_unavailable", e.to_string()))?;
        reader.consume(used);
        if last {
            break;
        }
    }
    out.flush().map_err(|e| fail("cache_unavailable", e.to_string()))?;
    Ok(copy)
}

fn outside_quotes(line: &str, sep: char) -> usize {
    let (mut count, mut quoted) = (0, false);
    for c in line.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if c == sep && !quoted {
            count += 1;
        }
    }
    count
}

/// The separator, by scripts/earendel_tabular.py's rule: it appears in the widest of the first
/// lines (the header, or a title above it) and at least that often on four lines in five.
fn delimiter(lines: &[&str]) -> Option<char> {
    for sep in [';', '\t', '|', ','] {
        let counts: Vec<usize> = lines.iter().map(|l| outside_quotes(l, sep)).collect();
        // The most common non-zero count is the table's width; a title line has fewer.
        let Some(width) = counts.iter().copied().filter(|c| *c > 0).max_by_key(|c| (counts.iter().filter(|x| *x == c).count(), *c)) else {
            continue;
        };
        let same = counts.iter().filter(|c| **c >= width).count();
        if same * 5 >= lines.len() * 4 {
            return Some(sep);
        }
    }
    None
}

/// The header: the first row filled at least half as wide as the table; rows above are titles.
fn header_row(rows: &[Vec<String>]) -> usize {
    let filled = |r: &Vec<String>| r.iter().filter(|c| !c.trim().is_empty()).count();
    let widest = rows.iter().map(filled).max().unwrap_or(0);
    let need = widest.div_ceil(2).max(2.min(widest));
    rows.iter().position(|r| filled(r) >= need.max(1)).unwrap_or(0)
}

/// Column names as written; an empty one becomes `colonna_N`, a repeated one gets `_N`.
fn names(header: &[String], width: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for i in 0..width.max(header.len()) {
        let raw = header.get(i).map(|h| h.trim_start_matches('\u{feff}').trim().replace(['\n', '\r'], " ")).unwrap_or_default();
        let mut name = if raw.is_empty() { format!("colonna_{}", i + 1) } else { raw };
        while out.contains(&name) {
            name = format!("{name}_{}", i + 1);
        }
        out.push(name);
    }
    out
}

fn sheet_table(sheet: &str, taken: &[String], index: usize) -> String {
    let mut name: String = sheet
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'á' => 'a',
            'è' | 'é' => 'e',
            'ì' | 'í' => 'i',
            'ò' | 'ó' => 'o',
            'ù' | 'ú' => 'u',
            c if c.is_ascii_alphanumeric() => c,
            _ => '_',
        })
        .collect();
    name = name.trim_matches('_').to_string();
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        name = format!("foglio_{}", if name.is_empty() { (index + 1).to_string() } else { name });
    }
    while taken.contains(&name) {
        name = format!("{name}_{}", index + 1);
    }
    name
}

/// A cell as the workbook shows it: numbers in full (shortest form), dates as ISO dates, a
/// formula as its last computed value.
fn cell_text(cell: &calamine::Data) -> String {
    use calamine::Data;
    match cell {
        Data::Empty | Data::Error(_) => String::new(),
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", *f as i64),
        Data::Float(f) => format!("{f}"),
        Data::Int(i) => i.to_string(),
        Data::DateTime(value) if value.is_datetime() => {
            let (y, mo, d, h, mi, s, _) = value.to_ymd_hms_milli();
            if (h, mi, s) == (0, 0, 0) {
                format!("{y:04}-{mo:02}-{d:02}")
            } else {
                format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
            }
        }
        Data::String(text) => text.trim_end().to_string(),
        other => other.to_string(),
    }
}

/// A workbook is read from a copy whose archive entries were inflated here under a real byte
/// budget and stored uncompressed: calamine inflates without a cap, and an entry's declared size
/// can lie (security review 2026-11-03).
fn stored_copy(path: &Path, work: &Path, suffix: &str, budget: u64) -> Result<PathBuf, Failure> {
    let file = std::fs::File::open(path).map_err(|e| fail("unreadable", e.to_string()))?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|_| fail("unreadable", "Not a readable workbook."))?;
    let copy = work.join(format!("book.{suffix}"));
    let out = std::fs::File::create(&copy).map_err(|e| fail("cache_unavailable", e.to_string()))?;
    let mut writer = zip::ZipWriter::new(std::io::BufWriter::new(out));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).large_file(true);
    let mut left = budget;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|_| fail("unreadable", "Not a readable workbook."))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        writer.start_file(name.as_str(), options).map_err(|e| fail("cache_unavailable", e.to_string()))?;
        let copied = std::io::copy(&mut (&mut entry).take(left + 1), &mut writer).map_err(|_| fail("unreadable", "Not a readable workbook."))?;
        if copied > left {
            return Err(fail("too_large", "The workbook unpacks to more than 2 GB."));
        }
        left -= copied;
    }
    writer.finish().map_err(|e| fail("cache_unavailable", e.to_string()))?;
    Ok(copy)
}

/// One sheet written as a CSV while its rows arrive: the first rows decide the header, the rest
/// are streamed to the file.
struct SheetWriter {
    path: PathBuf,
    merged: Vec<calamine::Dimensions>,
    head: Vec<(u32, Vec<String>)>,
    plan: Option<(usize, usize, Vec<String>, usize)>,
    writer: Option<csv::Writer<std::fs::File>>,
    rows: usize,
    cells: u64,
    outline: outline::Outline,
}

impl SheetWriter {
    fn new(path: PathBuf, merged: Vec<calamine::Dimensions>) -> SheetWriter {
        SheetWriter { path, merged, head: Vec::new(), plan: None, writer: None, rows: 0, cells: 0, outline: outline::Outline::default() }
    }

    fn push(&mut self, row: u32, cells: Vec<String>) -> Result<(), Failure> {
        self.cells += cells.len() as u64;
        if self.cells > MAX_CELLS {
            return Err(fail("too_large", "The workbook has more than 200 million cells."));
        }
        if self.plan.is_none() {
            self.head.push((row, cells));
            if self.head.len() >= HEADER_SCAN {
                self.start()?;
            }
            return Ok(());
        }
        self.write(cells)
    }

    /// The header (with «group / column» under merged cells), the first column used, the width.
    fn start(&mut self) -> Result<(), Failure> {
        let rows: Vec<Vec<String>> = self.head.iter().map(|r| r.1.clone()).collect();
        let at = header_row(&rows);
        let left = rows[at..].iter().filter_map(|r| r.iter().position(|c| !c.is_empty())).min().unwrap_or(0);
        let end = rows[at..].iter().map(|r| r.iter().rposition(|c| !c.is_empty()).map_or(0, |p| p + 1)).max().unwrap_or(0);
        let width = end.saturating_sub(left);
        let cut = |r: &Vec<String>| -> Vec<String> { (left..end).map(|i| r.get(i).cloned().unwrap_or_default()).collect() };
        let mut header = cut(&rows.get(at).cloned().unwrap_or_default());
        let mut titles = at;
        if at > 0 {
            let above = self.head[at - 1].0;
            let mut used = false;
            for region in &self.merged {
                if region.start.0 != above || region.end.1 <= region.start.1 {
                    continue;
                }
                let group = rows[at - 1].get(region.start.1 as usize).cloned().unwrap_or_default();
                if group.is_empty() {
                    continue;
                }
                for col in region.start.1 as usize..=region.end.1 as usize {
                    if col >= left && col < end {
                        let below = &header[col - left];
                        header[col - left] = if below.is_empty() { group.clone() } else { format!("{group} / {below}") };
                    }
                }
                used = true;
            }
            if used {
                titles -= 1;
            }
        }
        let names = names(&header, width);
        let mut writer = csv::WriterBuilder::new().from_path(&self.path).map_err(|e| fail("cache_unavailable", e.to_string()))?;
        writer.write_record(&names).map_err(|e| fail("cache_unavailable", e.to_string()))?;
        self.writer = Some(writer);
        self.plan = Some((left, end, names, titles));
        let rest: Vec<Vec<String>> = self.head.drain(..).skip(at + 1).map(|r| r.1).collect();
        for row in rest {
            self.write(row)?;
        }
        Ok(())
    }

    fn write(&mut self, cells: Vec<String>) -> Result<(), Failure> {
        let (left, end) = self.plan.as_ref().map_or((0, 0), |p| (p.0, p.1));
        if cells.iter().all(|c| c.is_empty()) || end == 0 {
            return Ok(());
        }
        self.outline.observe(&cells[left.min(cells.len())..end.min(cells.len())]);
        let row: Vec<_> = (left..end).map(|i| cells.get(i).map_or("", |v| v.trim_start())).collect();
        self.rows += 1;
        self.writer.as_mut().expect("started").write_record(&row).map_err(|e| fail("cache_unavailable", e.to_string()))
    }

    /// (names, title lines, detected subtotals) of a sheet that holds a table, None for an empty one.
    fn finish(mut self) -> Result<Option<(Vec<String>, usize, Option<Value>)>, Failure> {
        if self.plan.is_none() {
            if self.head.len() < 2 {
                return Ok(None);
            }
            self.start()?;
        }
        if let Some(writer) = self.writer.as_mut() {
            writer.flush().map_err(|e| fail("cache_unavailable", e.to_string()))?;
        }
        let (_, end, names, titles) = self.plan.take().expect("started");
        Ok((self.rows > 0 && end > 0).then_some((names, titles, self.outline.summary(self.rows))))
    }
}

fn workbook(path: &Path, work: &Path) -> Result<Vec<Source>, Failure> {
    use calamine::Reader;
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size > MAX_BOOK_BYTES {
        return Err(fail("too_large", "Workbooks over 512 MB are not read: save the sheet as CSV and attach that."));
    }
    let suffix = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let readable = if suffix == "xls" { path.to_path_buf() } else { stored_copy(path, work, &suffix, MAX_UNPACKED)? };
    let mut book = calamine::open_workbook_auto(&readable).map_err(|e| fail("unreadable", format!("Not a readable workbook: {e}")))?;
    let mut sources = Vec::new();
    let mut taken = Vec::new();
    for (index, sheet) in book.sheet_names().into_iter().enumerate() {
        let csv_path = work.join(format!("sheet-{index}.csv"));
        let found = match &mut book {
            calamine::Sheets::Xlsx(x) => {
                // Cell by cell: a dense range of a large sheet would sit in memory.
                let merged = x.merge_cells_by_sheet_name(&sheet).unwrap_or_default();
                let mut out = SheetWriter::new(csv_path.clone(), merged);
                let Ok(mut cells) = x.worksheet_cells_reader(&sheet) else { continue };
                let (mut current, mut row): (Option<u32>, Vec<String>) = (None, Vec::new());
                while let Some(cell) = cells.next_cell().map_err(|e| fail("unreadable", e.to_string()))? {
                    let (r, c) = cell.get_position();
                    if current != Some(r) {
                        if let Some(done) = current {
                            out.push(done, std::mem::take(&mut row))?;
                        }
                        current = Some(r);
                    }
                    let c = c as usize;
                    if c >= MAX_COLUMNS {
                        continue;
                    }
                    if row.len() <= c {
                        row.resize(c + 1, String::new());
                    }
                    row[c] = cell_text(&calamine::Data::from(cell.get_value().clone()));
                }
                if let Some(done) = current {
                    out.push(done, row)?;
                }
                out.finish()?
            }
            other => {
                let merged = match other {
                    calamine::Sheets::Xls(x) => x.merge_cells_by_sheet_name(&sheet).unwrap_or_default(),
                    _ => Vec::new(),
                };
                let Ok(range) = other.worksheet_range(&sheet) else { continue };
                let (top, left) = range.start().unwrap_or((0, 0));
                let mut out = SheetWriter::new(csv_path.clone(), merged);
                for (i, r) in range.rows().enumerate() {
                    let mut cells = vec![String::new(); left as usize];
                    cells.extend(r.iter().map(cell_text));
                    out.push(top + i as u32, cells)?;
                }
                out.finish()?
            }
        };
        let Some((names, titles, outline)) = found else { continue };
        let table = sheet_table(&sheet, &taken, index);
        taken.push(table.clone());
        sources.push(Source { table, sheet: Some(sheet), outline, element: None, path: csv_path, delim: ',', encoding: "utf-8", skip: 1, names, title_lines: titles });
    }
    if sources.is_empty() {
        return Err(fail("not_a_table", "No sheet holds a table."));
    }
    Ok(sources)
}

// Typing and the card ----------------------------------------------------------------------------

fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

const COMMA: &str = r"[+-]?(\d{1,3}(\.\d{3})+|\d+)(,\d+)?";
const POINT: &str = r"[+-]?(\d{1,3}(,\d{3})+|\d+)(\.\d+)?";
const INTEGER: &str = r"[+-]?\d+";
const DOT_THOUSANDS: &str = r"[+-]?\d{1,3}(\.\d{3})+";
const DMY: &str = r"\d{1,2}[/.-]\d{1,2}[/.-]\d{4}( \d{1,2}:\d{2}(:\d{2})?)?";
const ISO: &str = r"\d{4}-\d{2}-\d{2}([ T]\d{2}:\d{2}(:\d{2}(\.\d+)?)?)?";
/// Counts per column, in this order, from one scan of the raw text.
const MEASURES: usize = 14;

fn measures(c: &str) -> Vec<String> {
    let t = format!("trim({c})");
    let v = stripped(c);
    let full = |what: &str, re: &str| format!("regexp_full_match({what}, '{re}')");
    vec![
        format!("count(*) FILTER (WHERE {t} <> '')"),
        format!("count(*) FILTER (WHERE {})", full(&v, COMMA)),
        format!("count(*) FILTER (WHERE strpos({v}, ',') > 0 AND {})", full(&v, COMMA)),
        format!("count(*) FILTER (WHERE {})", full(&v, POINT)),
        format!("count(*) FILTER (WHERE {})", full(&v, INTEGER)),
        format!("count(*) FILTER (WHERE {})", full(&t, r"0\d+")),
        format!("count(*) FILTER (WHERE {})", full(&t, DMY)),
        format!("count(*) FILTER (WHERE {} AND TRY_CAST(regexp_extract({t}, '^(\\d{{1,2}})', 1) AS INTEGER) > 12)", full(&t, DMY)),
        format!("count(*) FILTER (WHERE {} AND TRY_CAST(regexp_extract({t}, '^\\d{{1,2}}[/.-](\\d{{1,2}})', 1) AS INTEGER) > 12)", full(&t, DMY)),
        format!("count(*) FILTER (WHERE {} AND length({t}) > 10)", full(&t, DMY)),
        format!("count(*) FILTER (WHERE {})", full(&t, ISO)),
        format!("count(*) FILTER (WHERE {})", full(&v, DOT_THOUSANDS)),
        format!("coalesce(max(length(regexp_extract({v}, ',(\\d+)$', 1))) FILTER (WHERE {}), 0)", full(&v, COMMA)),
        format!("coalesce(max(length(regexp_extract({v}, '\\.(\\d+)$', 1))) FILTER (WHERE {}), 0)", full(&v, POINT)),
    ]
}

#[derive(Clone, PartialEq)]
enum Kind {
    Empty,
    Text,
    Integer,
    Number { comma: bool, scale: i64 },
    Date { dmy: bool, mdy: bool, time: bool },
}

fn decide(m: &[i64]) -> Kind {
    let [filled, comma, has_comma, point, integer, lead0, dmy, first12, second12, dmy_time, iso, _dotk, cscale, pscale] = m[..MEASURES] else {
        return Kind::Text;
    };
    if filled == 0 {
        return Kind::Empty;
    }
    if integer == filled {
        // A code with leading zeros (VAT number, postcode) stays text.
        return if lead0 > 0 { Kind::Text } else { Kind::Integer };
    }
    if comma == filled && has_comma > 0 {
        return Kind::Number { comma: true, scale: cscale.min(MAX_SCALE) };
    }
    if point == filled {
        return Kind::Number { comma: false, scale: pscale.min(MAX_SCALE) };
    }
    if dmy == filled {
        let mdy = second12 > 0 && first12 == 0;
        return Kind::Date { dmy: true, mdy, time: dmy_time > 0 };
    }
    if iso == filled {
        return Kind::Date { dmy: false, mdy: false, time: false };
    }
    Kind::Text
}

/// The cell without currency signs and spaces (one regex: seven nested replaces were slower,
/// 22 s instead of 17 s to prepare two million rows).
fn stripped(c: &str) -> String {
    format!("regexp_replace({c}, '[€$£ \t\u{a0}\u{202f}]', '', 'g')")
}

fn typed(c: &str, kind: &Kind) -> String {
    let v = stripped(c);
    match kind {
        Kind::Empty | Kind::Text => format!("NULLIF(trim({c}), '')"),
        Kind::Integer => format!("TRY_CAST({v} AS HUGEINT)"),
        Kind::Number { comma: true, scale } => format!("TRY_CAST(replace(replace({v}, '.', ''), ',', '.') AS DECIMAL(38, {scale}))"),
        Kind::Number { comma: false, scale } => format!("TRY_CAST(replace({v}, ',', '') AS DECIMAL(38, {scale}))"),
        Kind::Date { dmy: true, mdy, time } => {
            let day = if *mdy { "%m/%d/%Y" } else { "%d/%m/%Y" };
            let norm = format!("replace(replace(trim({c}), '.', '/'), '-', '/')");
            let formats = format!("['{day} %H:%M:%S', '{day} %H:%M', '{day}']");
            if *time {
                format!("try_strptime({norm}, {formats})")
            } else {
                format!("CAST(try_strptime({norm}, {formats}) AS DATE)")
            }
        }
        Kind::Date { .. } => format!("TRY_CAST(trim({c}) AS TIMESTAMP)::DATE"),
    }
}

fn import(conn: &duckdb::Connection, source: &Source, work: &Path) -> Result<Value, String> {
    let columns: Vec<String> = source.names.iter().map(|n| format!("{}: 'VARCHAR'", literal(n))).collect();
    let read = |path: &Path| {
        format!(
            "CREATE OR REPLACE TEMP TABLE raw AS SELECT * FROM read_csv({}, delim = {}, quote = '\"', escape = '\"', header = false, skip = {}, \
             columns = {{{}}}, auto_detect = false, null_padding = true, strict_mode = false, max_line_size = 16777216)",
            literal(&path.to_string_lossy()),
            literal(&source.delim.to_string()),
            source.skip,
            columns.join(", ")
        )
    };
    let mut steps = Vec::new();
    let mut clock = Instant::now();
    let mut lap = |name: &str| {
        steps.push((name.to_string(), clock.elapsed().as_millis() as u64));
        clock = Instant::now();
    };
    let mut encoding = source.encoding;
    if let Err(error) = conn.execute_batch(&read(&source.path)) {
        // UTF-8 at the head, Windows-1252 further down: read a converted copy.
        if !error.to_string().to_lowercase().contains("unicode") || source.encoding != "utf-8" {
            return Err(error.to_string());
        }
        let copy = transcode(&source.path, work, encoding_rs::WINDOWS_1252).map_err(|f| f.detail)?;
        conn.execute_batch(&read(&copy)).map_err(|e| e.to_string())?;
        encoding = "windows-1252";
    }
    lap("read");
    let raw: Vec<String> = source.names.iter().map(|n| ident(n)).collect();
    let all: Vec<String> = raw.iter().flat_map(|c| measures(c)).map(|m| format!("CAST({m} AS BIGINT)")).collect();
    let counted: Vec<i64> = conn
        .query_row(&format!("SELECT {} FROM raw", all.join(", ")), [], |row| (0..all.len()).map(|i| row.get::<usize, Option<i64>>(i).map(|v| v.unwrap_or(0))).collect())
        .map_err(|e| e.to_string())?;
    lap("infer");
    let mut kinds: Vec<Kind> = counted.chunks(MEASURES).map(decide).collect();
    // In a file with decimal commas, a column of "1.234"-style numbers has thousands dots.
    if kinds.iter().any(|k| matches!(k, Kind::Number { comma: true, .. })) {
        for (i, kind) in kinds.iter_mut().enumerate() {
            let m = &counted[i * MEASURES..(i + 1) * MEASURES];
            if matches!(kind, Kind::Number { comma: false, .. }) && m[11] > 0 && m[11] + m[4] == m[0] {
                *kind = Kind::Number { comma: true, scale: 0 };
            }
        }
    }
    let select: Vec<String> = raw.iter().zip(&kinds).map(|(c, k)| format!("{} AS {c}", typed(c, k))).collect();
    let table = ident(&source.table);
    conn.execute_batch(&format!("CREATE TABLE {table} AS SELECT {} FROM raw; DROP TABLE raw;", select.join(", "))).map_err(|e| e.to_string())?;

    lap("type");
    let mut stats = vec!["count(*)".to_string()];
    for (c, k) in raw.iter().zip(&kinds) {
        stats.push(format!("count({c})"));
        match k {
            Kind::Text | Kind::Empty => {
                stats.push(format!("count(DISTINCT {c})::VARCHAR"));
                stats.push("NULL".into());
            }
            _ => {
                stats.push(format!("min({c})::VARCHAR"));
                stats.push(format!("max({c})::VARCHAR"));
            }
        }
    }
    let values: Vec<Value> = conn
        .query_row(&format!("SELECT {} FROM {table}", stats.join(", ")), [], |row| {
            (0..stats.len())
                .map(|i| if i == 0 || i % 3 == 1 { row.get::<usize, i64>(i).map(|v| json!(v)) } else { row.get::<usize, Option<String>>(i).map(|v| json!(v)) })
                .collect()
        })
        .map_err(|e| e.to_string())?;
    let rows = values[0].as_i64().unwrap_or(0);
    let mut cards = Vec::new();
    for (i, (name, kind)) in source.names.iter().zip(&kinds).enumerate() {
        let filled = counted[i * MEASURES];
        let present = values[1 + i * 3].as_i64().unwrap_or(0);
        let mut card = Map::new();
        card.insert("name".into(), json!(name));
        let label = match kind {
            Kind::Empty => "empty",
            Kind::Text => "text",
            Kind::Integer => "integer",
            Kind::Number { .. } => "number",
            Kind::Date { time: true, .. } => "timestamp",
            Kind::Date { .. } => "date",
        };
        card.insert("type".into(), json!(label));
        match kind {
            Kind::Number { comma, scale } => {
                card.insert("decimal_comma".into(), json!(comma));
                card.insert("scale".into(), json!(scale));
            }
            Kind::Date { dmy, mdy, .. } => {
                card.insert("format".into(), json!(if !dmy { "yyyy-mm-dd" } else if *mdy { "mm/dd/yyyy" } else { "dd/mm/yyyy" }));
            }
            _ => {}
        }
        card.insert("filled".into(), json!(filled));
        card.insert("empty".into(), json!(rows - filled));
        if filled > present && *kind != Kind::Text {
            card.insert("unparsed".into(), json!(filled - present));
        }
        match kind {
            Kind::Text => {
                let distinct = values[2 + i * 3].as_str().and_then(|d| d.parse::<i64>().ok()).unwrap_or(0);
                card.insert("distinct".into(), json!(distinct));
                if distinct as usize <= MAX_VALUES + 2 {
                    let c = ident(name);
                    let mut stmt = conn
                        .prepare(&format!("SELECT {c} FROM {table} WHERE {c} IS NOT NULL GROUP BY 1 ORDER BY count(*) DESC, 1 LIMIT {}", MAX_VALUES + 1))
                        .map_err(|e| e.to_string())?;
                    let found: Vec<String> = stmt.query_map([], |r| r.get::<usize, String>(0)).map_err(|e| e.to_string())?.flatten().map(|v| head(&v, 80)).collect();
                    if found.len() <= MAX_VALUES {
                        if !found.is_empty() && found.iter().all(|v| is_currency(v)) {
                            card.insert("currency".into(), json!(true));
                        }
                        card.insert("values".into(), json!(found));
                    }
                }
            }
            Kind::Empty => {}
            _ => {
                card.insert("min".into(), values[2 + i * 3].clone());
                card.insert("max".into(), values[3 + i * 3].clone());
            }
        }
        cards.push(Value::Object(card));
    }
    let mut stmt = conn.prepare(&format!("SELECT COLUMNS(*)::VARCHAR FROM {table} LIMIT 5")).map_err(|e| e.to_string())?;
    let width = source.names.len();
    let sample: Vec<Value> = stmt
        .query_map([], |r| Ok(Value::Array((0..width).map(|i| r.get::<usize, Option<String>>(i).ok().flatten().map_or(Value::Null, |v| json!(head(&v, 80)))).collect())))
        .map_err(|e| e.to_string())?
        .flatten()
        .collect();
    lap("describe");
    let steps: Map<String, Value> = steps.into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut out = json!({"name": source.table, "rows": rows, "columns": cards, "sample": sample, "steps_ms": steps});
    if let Some(element) = &source.element {
        out["element"] = json!(element);
    }
    if let Some(sheet) = &source.sheet {
        out["sheet"] = json!(sheet);
        if let Some(outline) = &source.outline {
            let labels: Vec<_> = if let Some(total) = outline.get("total_row") {
                out["total_row"] = total.clone();
                vec![&total["label"]]
            } else {
                out["outline"] = outline.clone();
                outline["roots"].as_array().into_iter().flatten().collect()
            };
            // Read the displayed values from the same typed columns as query_table.
            // Detection uses approximate sums; those never become reported figures.
            let keys: Vec<_> = labels.iter().filter_map(|s| s.as_str()).map(literal).collect();
            if !keys.is_empty() && width > 0 {
                let cols = source.names.iter().take(9).map(|name| format!("{}::VARCHAR", ident(name))).collect::<Vec<_>>().join(", ");
                let sql = format!("SELECT {cols} FROM {table} WHERE {}::VARCHAR IN ({}) LIMIT 12", ident(&source.names[0]), keys.join(", "));
                let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
                let summary: Vec<Value> = stmt.query_map([], |r| {
                    Ok(Value::Array((0..width.min(9)).map(|i| r.get::<usize, Option<String>>(i).ok().flatten().map_or(Value::Null, |v| json!(head(&v, 100)))).collect()))
                }).map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
                out["summary_rows"] = Value::Array(summary);
            }
        }
        out["title_lines"] = json!(source.title_lines);
    } else if encoding != source.encoding {
        out["encoding"] = json!(encoding);
    }
    Ok(out)
}

/// ISO 4217 codes and signs a currency column holds (a short list of the usual ones).
const CURRENCIES: [&str; 24] = ["EUR", "USD", "GBP", "CHF", "JPY", "CNY", "CAD", "AUD", "SEK", "NOK", "DKK", "PLN", "CZK", "HUF",
                                "RON", "BGN", "TRY", "RUB", "INR", "BRL", "MXN", "€", "$", "£"];

fn is_currency(value: &str) -> bool {
    let v = value.trim();
    CURRENCIES.iter().any(|c| v.eq_ignore_ascii_case(c)) || matches!(v.to_lowercase().as_str(), "euro" | "dollari" | "dollaro" | "sterline")
}

/// The currency columns of a card's tables that hold more than one currency: (column, values).
fn mixed_currencies(card: &Value) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    for table in card["tables"].as_array().into_iter().flatten() {
        for c in table["columns"].as_array().into_iter().flatten() {
            let values: Vec<String> = c["values"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect();
            if c["currency"] == json!(true) && values.len() > 1 {
                out.push((c["name"].as_str().unwrap_or("").to_string(), values));
            }
        }
    }
    out
}

/// A sum or an average that neither filters nor groups by a currency column holding several
/// currencies adds different currencies together (live final28i: «residuo in euro» summed EUR and
/// USD). The warning the model must relay, or None.
pub fn currency_warning(card: &Value, sql: &str) -> Option<String> {
    let lower = sql.to_lowercase();
    let squeezed: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
    if !(squeezed.contains("sum(") || squeezed.contains("avg(")) {
        return None;
    }
    let (column, values) = mixed_currencies(card).into_iter().find(|(name, _)| !lower.contains(&name.to_lowercase()))?;
    Some(earendel_i18n::trf!(
        "somma di valute diverse: la colonna \"{}\" ha {} e questa query non filtra né raggruppa per valuta. \
         Dillo alla persona e rifai la query con WHERE \"{}\" = '…' o GROUP BY \"{}\".",
        column,
        values.join(", "),
        column,
        column
    ))
}

/// The card as the model reads it: a few lines per table, about 1–3 KB.
pub fn card_text(card: &Value) -> String {
    if card["ok"] != true {
        return format!("The table could not be read: {}", card["detail"].as_str().unwrap_or("unknown reason"));
    }
    let mut out = String::new();
    let file = card["file"].as_str().unwrap_or("table");
    let format = card["format"].as_str().unwrap_or("").to_uppercase();
    out.push_str(&format!("File {file} ({format}"));
    if let Some(sep) = card["separator"].as_str() {
        out.push_str(&format!(", separator {}", if sep == "\t" { "tab".to_string() } else { format!("\"{sep}\"") }));
    }
    if let Some(enc) = card["encoding"].as_str() {
        out.push_str(&format!(", {enc}"));
    }
    match card["title_lines"].as_u64() {
        Some(n) if n > 0 => out.push_str(&format!(", {n} title line(s) above the header skipped")),
        _ => {}
    }
    out.push_str(").\n");
    for table in card["tables"].as_array().into_iter().flatten() {
        let name = table["name"].as_str().unwrap_or("t");
        let sheet = table["sheet"].as_str().map(|s| format!(" (sheet \"{s}\")"))
            .or_else(|| table["element"].as_str().map(|e| format!(" (one row per <{e}>; {} joins a nested table to its record)", xml::RECORD_KEY)))
            .unwrap_or_default();
        out.push_str(&format!("Table {name}{sheet}: {} rows. Columns:\n", table["rows"]));
        if let Some(note) = outline::note(table) {
            out.push_str(&format!("{note}\n"));
        }
        for c in table["columns"].as_array().into_iter().flatten() {
            let mut line = format!("- {} {}", ident(c["name"].as_str().unwrap_or("")), c["type"].as_str().unwrap_or("text"));
            if let Some(f) = c["format"].as_str() {
                line.push_str(&format!(" ({f} in the file)"));
            }
            if c["decimal_comma"] == true {
                line.push_str(" (decimal comma in the file)");
            }
            if let (Some(min), Some(max)) = (c["min"].as_str(), c["max"].as_str()) {
                line.push_str(&format!(", {min} .. {max}"));
                // The first rows can all have one sign. Describe the full column
                // without adding records to the sample or changing any query.
                if matches!(c["type"].as_str(), Some("integer" | "number"))
                    && min.parse::<f64>().is_ok_and(|n| n < 0.0)
                    && max.parse::<f64>().is_ok_and(|n| n > 0.0)
                {
                    let col = ident(c["name"].as_str().unwrap_or(""));
                    line.push_str(&format!(", both signs already stored. For a net total use SUM({col}) directly. Do not subtract negative values again."));
                }
            }
            if let Some(values) = c["values"].as_array() {
                let shown: Vec<&str> = values.iter().filter_map(|v| v.as_str()).map(|v| head_str(v, 30)).collect();
                line.push_str(&format!(", {} distinct, values: {}", shown.len(), shown.join(" | ")));
            } else if let Some(d) = c["distinct"].as_i64() {
                line.push_str(&format!(", {d} distinct"));
            }
            match c["empty"].as_i64() {
                Some(e) if e > 0 && c["type"] != "empty" => line.push_str(&format!(", {e} empty")),
                _ => {}
            }
            if c["currency"] == json!(true) {
                line.push_str(" — a currency: never add up amounts of different currencies; filter or group by this column");
            }
            if let Some(u) = c["unparsed"].as_i64() {
                line.push_str(&format!(", {u} unreadable cells left empty"));
            }
            out.push_str(&line);
            out.push('\n');
        }
        let names: Vec<&str> = table["columns"].as_array().into_iter().flatten().filter_map(|c| c["name"].as_str()).collect();
        if let Some(summary) = table.get("summary_rows") {
            out.push_str(&format!("Summary rows from {name} (data, first {} columns in order): {summary}\n", names.len().min(9)));
        }
        out.push_str(&format!("First rows: {}\n", names.join(" | ")));
        for row in table["sample"].as_array().into_iter().flatten().take(3) {
            let cells: Vec<String> = row.as_array().into_iter().flatten().map(|v| head_str(v.as_str().unwrap_or(""), 24).to_string()).collect();
            out.push_str(&format!("  {}\n", cells.join(" | ")));
        }
    }
    out.push_str(HOW);
    out
}

// Small helpers ----------------------------------------------------------------------------------

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn head(text: &str, chars: usize) -> String {
    head_str(text, chars).to_string()
}

fn head_str(text: &str, chars: usize) -> &str {
    match text.char_indices().nth(chars) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

/// The Mac's local date (year, month, day).
pub fn local_today() -> (i32, u32, u32) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        return days_to_date(now as i64 / 86_400);
    }
    (tm.tm_year + 1900, tm.tm_mon as u32 + 1, tm.tm_mday as u32)
}

/// Days since 1970-01-01 of a civil date (H. Hinnant's algorithm).
pub fn date_to_days((y, m, d): (i32, u32, u32)) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a day count since 1970-01-01.
pub fn days_to_date(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((yoe + era * 400 + i64::from(m <= 2)) as i32, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn today_replaces_the_date_words_outside_strings() {
        let q = with_today("SELECT * FROM t WHERE d < oggi() - INTERVAL 90 DAY AND x = 'oggi()' AND e < current_date AND f < today( )", (2026, 11, 3));
        assert_eq!(q, "SELECT * FROM t WHERE d < DATE '2026-11-03' - INTERVAL 90 DAY AND x = 'oggi()' AND e < DATE '2026-11-03' AND f < DATE '2026-11-03'");
        assert_eq!(with_today("SELECT oggi_col, current_date_x FROM t", (2026, 1, 1)), "SELECT oggi_col, current_date_x FROM t");
    }

    #[test]
    fn days_and_dates_round_trip() {
        for days in [-1, 0, 59, 365, 20_000, 20_760] {
            assert_eq!(date_to_days(days_to_date(days)), days);
        }
        assert_eq!(days_to_date(0), (1970, 1, 1));
        assert_eq!(date_to_days((2026, 11, 3)), 20_760);
    }

    #[test]
    fn a_workbook_that_inflates_past_its_budget_is_refused_while_copying() {
        let dir = std::env::temp_dir().join(format!("earendel-tables-bomb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let book = dir.join("bomb.xlsx");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&book).unwrap());
        zip.start_file("xl/sharedStrings.xml", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(&vec![b'a'; 8 << 20]).unwrap();
        zip.finish().unwrap();
        assert!(std::fs::metadata(&book).unwrap().len() < 200_000, "a small file that inflates to 8 MB");
        let refused = stored_copy(&book, &dir, "xlsx", 1 << 20).err().expect("refused");
        assert_eq!(refused.reason, "too_large");
        assert!(stored_copy(&book, &dir, "xlsx", 16 << 20).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_separator_and_the_header_are_found_under_a_title() {
        let lines = ["Estratto al 31/10;;", "A;B;C", "1;2,5;x", "2;3,5;y"];
        assert_eq!(delimiter(&lines), Some(';'));
        let rows: Vec<Vec<String>> = lines.iter().map(|l| l.split(';').map(String::from).collect()).collect();
        assert_eq!(header_row(&rows), 1);
        assert_eq!(names(&["".into(), "A".into(), "A".into()], 4), vec!["colonna_1", "A", "A_3", "colonna_4"]);
    }
}
