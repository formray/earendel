//! `search_document`'s counting (scripts/write_file_tool.py `search_text`, `_matches`): exact
//! occurrences of a text in a document, line by line, so the model answers from a count and not by
//! eye (2026-10-30: Heavy answered 14 where the file has 13).

use earendel_i18n::{tr, trf};
use serde_json::{json, Map, Value};

/// Lines one result shows unless paged.
pub const SEARCH_LINES: usize = 60;
/// Lines shown when a column is totalled over conditions: the totals are the answer.
pub const WHERE_LINES: usize = 5;
/// A cut result also lists every line found (number and start) while the list stays this short.
pub const ALL_LINES_CHARS: usize = 6000;
/// The most characters of one line a result shows.
const LINE_CHARS: usize = 400;

pub const MORE_NEXT: &str = "offset={} (le successive) oppure last={} (le ultime)";
pub const MORE_FIRST: &str = "offset=0 (dalla prima)";
pub const PARTIAL_NOTE: &str = "Risultato parziale: mostrate le righe trovate da {} a {} su {}. La prima e l'ultima riga trovata sono in \"first\" e \"last\". Per le altre richiama search_document con {}.";

/// Which rows a table search keeps (`where`): the line's number (1 is the header) and its text.
pub type Keep<'a> = &'a dyn Fn(usize, &str) -> bool;

/// A paging value as the model sends it (a number, a numeric string, anything else): `default`
/// when it is not a whole number, else bounded to 0..=`highest` (`_count`).
pub fn count(value: &Value, default: usize, highest: usize) -> usize {
    let n = match value {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.trunc() as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        Value::Bool(b) => Some(*b as i64),
        _ => None,
    };
    match n {
        Some(n) => (n.max(0) as usize).min(highest),
        None => default,
    }
}

/// Case folding as Python's `str.casefold` for what documents hold (lower case; ß is ss).
pub fn fold(text: &str) -> String {
    text.to_lowercase().replace('ß', "ss")
}

/// (occurrences, [(line number, line)]) of `text`; with `every_row`, every non-empty line after the
/// first (a table's rows, asked by column name), each counted once.
pub fn matches<'c>(content: &'c str, text: &str, also: Option<&str>, ignore_case: bool, every_row: bool, keep: Option<Keep>) -> (usize, Vec<(usize, &'c str)>) {
    let f = |v: &str| if ignore_case { fold(v) } else { v.to_string() };
    let needle = f(text);
    let extra = also.filter(|a| !a.is_empty()).map(f);
    let mut occurrences: i64 = 0;
    let mut found = Vec::new();
    for (i, line) in content.split('\n').enumerate() {
        let number = i + 1;
        let folded = f(line);
        let here: i64;
        if every_row {
            if number == 1 || line.trim().is_empty() || extra.as_ref().is_some_and(|x| !folded.contains(x.as_str())) {
                continue;
            }
            here = 1;
        } else if needle.is_empty() || !folded.contains(&needle) || extra.as_ref().is_some_and(|x| !folded.contains(x.as_str())) {
            // Python: "" is in every string, and "".count("") is len+1; the tool refuses an empty
            // text before it gets here.
            continue;
        } else {
            here = folded.matches(needle.as_str()).count() as i64;
        }
        occurrences += here;
        if let Some(keep) = keep {
            if !keep(number, line) {
                occurrences -= here;
                continue;
            }
        }
        found.push((number, line));
    }
    (occurrences.max(0) as usize, found)
}

fn head(text: &str, chars: usize) -> &str {
    match text.char_indices().nth(chars) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

fn entry(m: &(usize, &str)) -> Value {
    json!({"line": m.0, "text": head(m.1, LINE_CHARS)})
}

/// Exact occurrences of `text` in `content`, line by line; with `also`, only lines containing it too.
///
/// At most `limit` lines are shown, from `offset` on (or the `last` ones). The first and the last line
/// found are always given, and a cut result says how to get the rest.
#[allow(clippy::too_many_arguments)]
pub fn search_text(content: &str, text: &str, also: Option<&str>, ignore_case: bool, limit: usize, offset: &Value, last: &Value, every_row: bool, keep: Option<Keep>) -> Map<String, Value> {
    let (occurrences, found) = matches(content, text, also, ignore_case, every_row, keep);
    let n = found.len();
    let last = count(last, 0, limit);
    let start = if last > 0 { n.saturating_sub(last) } else { count(offset, 0, n) };
    let take = if last > 0 { last } else { limit };
    let window = &found[start..(start + take).min(n)];
    let mut result = Map::new();
    result.insert("text".into(), json!(text));
    result.insert("also".into(), also.map(Value::from).unwrap_or(Value::Null));
    result.insert("occurrences".into(), json!(occurrences));
    result.insert("lines_found".into(), json!(n));
    result.insert("lines".into(), Value::Array(window.iter().map(entry).collect()));
    let truncated = window.len() < n;
    result.insert("truncated".into(), json!(truncated));
    result.insert("first".into(), found.first().map(entry).unwrap_or(Value::Null));
    result.insert("last".into(), found.last().map(entry).unwrap_or(Value::Null));
    let from = if window.is_empty() { 0 } else { start + 1 };
    result.insert("shown".into(), json!({"from": from, "to": start + window.len(), "of": n}));
    if truncated {
        let after = start + window.len();
        let more = if after < n { trf!("offset={} (le successive) oppure last={} (le ultime)", after, limit.min(n)) } else { tr(MORE_FIRST).to_string() };
        let note = trf!(
            "Risultato parziale: mostrate le righe trovate da {} a {} su {}. La prima e l'ultima riga trovata sono in \"first\" e \"last\". Per le altre richiama search_document con {}.",
            from,
            start + window.len(),
            n,
            more
        );
        result.insert("note".into(), json!(note));
        let compact: Vec<String> = found.iter().map(|(number, line)| format!("{number}: {}", head(line, 60))).collect();
        if compact.iter().map(|c| c.chars().count()).sum::<usize>() <= ALL_LINES_CHARS {
            result.insert("all_lines".into(), json!(compact));
        }
    }
    result
}

use crate::tabular;

/// A file the chat can search: its name, the text extracted from it, and (for a table) its own
/// text as written, so rows are never read through a broken extraction.
pub struct DocFile {
    pub name: String,
    pub content: String,
    pub original: Option<String>,
}

const TABLE_SUFFIXES: [&str; 2] = [".csv", ".tsv"];

fn cells_value(row: &tabular::Row) -> Value {
    Value::Object(row.iter().map(|(k, v)| (k.clone(), json!(v))).collect())
}

/// A table searched on its own rows (`search_table`): each line found keeps its text and gets its
/// cells; a column's name takes every row (filtered by `also` and `where`), and the numeric columns
/// of all the rows found, not only those shown, are summed exactly in "totals". None when the text
/// is not a table.
#[allow(clippy::too_many_arguments)]
pub fn search_table(original: &str, text: &str, also: Option<&str>, ignore_case: bool, offset: &Value, last: &Value, where_: Option<&str>, today: tabular::Day) -> Option<Map<String, Value>> {
    let sep = tabular::delimiter(original)?;
    let body = original.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let header = body.split('\n').next().unwrap_or("");
    let columns = tabular::parse(header, Some(sep)).columns;
    let f = |v: &str| if ignore_case { fold(v) } else { v.to_string() };
    let every_row = columns.iter().any(|c| f(c) == f(text.trim()));
    let mut rule = None;
    if let Some(w) = where_.filter(|w| !w.trim().is_empty()) {
        let rows = tabular::parse(original, Some(sep)).rows;
        match tabular::conditions(w, &columns, &rows, today) {
            Ok(r) => rule = Some(r),
            Err(error) => {
                let mut out = Map::new();
                out.insert("columns".into(), json!(columns));
                for (k, v) in [("text", json!(text)), ("where", json!(w)), ("occurrences", json!(0)), ("lines_found", json!(0)), ("lines", json!([])), ("truncated", json!(false)), ("first", Value::Null), ("last", Value::Null), ("error", json!(error)), ("note", json!(error))] {
                    out.insert(k.into(), v);
                }
                return Some(out);
            }
        }
    }
    let cols = &columns;
    let keep_fn = rule.as_ref().map(|r| move |number: usize, line: &str| number > 1 && r(&tabular::parse_line(line, sep, cols)));
    let keep: Option<Keep> = keep_fn.as_ref().map(|k| k as Keep);
    let limit = if keep.is_some() && every_row { WHERE_LINES } else { SEARCH_LINES };
    let mut found = search_text(&body, text, also, ignore_case, limit, offset, last, every_row, keep);
    if keep.is_some() {
        found.insert("where".into(), json!(where_.unwrap_or("")));
        found.remove("all_lines");
    }
    let add_cells = |line: &mut Value| {
        if line.is_object() && line["line"].as_u64().unwrap_or(0) > 1 && line.get("cells").is_none() {
            let row = tabular::parse_line(line["text"].as_str().unwrap_or(""), sep, &columns);
            line["cells"] = cells_value(&row);
        }
    };
    if let Some(Value::Array(lines)) = found.get_mut("lines") {
        lines.iter_mut().for_each(add_cells);
    }
    for key in ["first", "last"] {
        if let Some(line) = found.get_mut(key) {
            add_cells(line);
        }
    }
    let (_, rows_found) = matches(&body, text, also, ignore_case, every_row, keep);
    let rows: Vec<tabular::Row> = rows_found.iter().filter(|(n, _)| *n > 1).map(|(_, l)| tabular::parse_line(l, sep, &columns)).collect();
    let sums = tabular::totals(&columns, &rows);
    let mut notes: Vec<String> = found.get("note").and_then(Value::as_str).map(|n| vec![n.to_string()]).unwrap_or_default();
    if !sums.is_empty() {
        let mut totals = Map::new();
        for t in &sums {
            let mut entry = Map::new();
            entry.insert("sum".into(), json!(t.sum));
            entry.insert("rows".into(), json!(t.rows));
            if t.empty > 0 {
                entry.insert("empty".into(), json!(t.empty));
            }
            totals.insert(t.column.clone(), Value::Object(entry));
        }
        found.insert("totals".into(), Value::Object(totals));
        notes.push(if rows.len() == 1 {
            earendel_i18n::tr("Le somme in \"totals\" sono esatte e calcolate su una sola riga trovata: usale così come sono.").to_string()
        } else {
            trf!("Le somme in \"totals\" sono somme esatte calcolate su tutte le {} righe trovate, anche quelle non mostrate: usale così come sono.", rows.len())
        });
    } else if rows_found.is_empty() {
        notes.push(trf!("Nessuna riga trovata: nessun totale calcolato, non dare numeri come calcolati dal file. Colonne: {}; per sommare una colonna cerca il suo nome, con also per filtrare (per esempio un anno).", columns.join(", ")));
    }
    if !notes.is_empty() {
        found.insert("note".into(), json!(notes.join(" ")));
    }
    let mut out = Map::new();
    out.insert("columns".into(), json!(columns));
    out.extend(found);
    Some(out)
}

/// The arguments of `search_document` as the model sends them.
pub struct SearchArgs<'a> {
    pub text: &'a str,
    pub also: Option<&'a str>,
    pub ignore_case: bool,
    pub offset: &'a Value,
    pub last: &'a Value,
    pub where_: Option<&'a str>,
}

/// The `search_document` tool over the chat's files: its JSON answer to the model.
pub fn search_document(files: &[DocFile], args: &SearchArgs, today: tabular::Day) -> Value {
    if args.text.trim().is_empty() {
        return json!({"error": tr("Serve il testo da cercare.")});
    }
    let mut results: Vec<Map<String, Value>> = Vec::new();
    for file in files {
        let lower = file.name.to_lowercase();
        if TABLE_SUFFIXES.iter().any(|s| lower.ends_with(s)) {
            if let Some(original) = file.original.as_deref().filter(|o| !o.is_empty()) {
                if let Some(table) = search_table(original, args.text, args.also, args.ignore_case, args.offset, args.last, args.where_, today) {
                    let mut entry = Map::new();
                    entry.insert("name".into(), json!(file.name));
                    entry.extend(table);
                    results.push(entry);
                    continue;
                }
            }
        }
        if !file.content.is_empty() {
            let found = search_text(&file.content, args.text, args.also, args.ignore_case, SEARCH_LINES, args.offset, args.last, false, None);
            let mut entry = Map::new();
            entry.insert("name".into(), json!(file.name));
            entry.extend(found);
            results.push(entry);
        }
    }
    if results.is_empty() {
        return json!({"error": tr("Nessun documento allegato da leggere in questa chat.")});
    }
    let sum = |k: &str| results.iter().map(|r| r[k].as_u64().unwrap_or(0)).sum::<u64>();
    let mut summary = Map::new();
    let (occurrences, lines_found) = (sum("occurrences"), sum("lines_found"));
    let truncated = results.iter().any(|r| r["truncated"] == true);
    let notes: Vec<String> = results.iter().filter_map(|r| r.get("note").and_then(Value::as_str).map(|n| format!("{}: {n}", r["name"].as_str().unwrap_or("")))).collect();
    summary.insert("files".into(), Value::Array(results.into_iter().map(Value::Object).collect()));
    summary.insert("occurrences".into(), json!(occurrences));
    summary.insert("lines_found".into(), json!(lines_found));
    summary.insert("truncated".into(), json!(truncated));
    if !notes.is_empty() {
        summary.insert("note".into(), json!(notes.join(" ")));
    }
    Value::Object(summary)
}
