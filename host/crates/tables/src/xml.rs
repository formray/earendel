//! An XML export read as tables (docs/design/big-tables.md): the outermost repeated element that
//! carries fields is a record, its attributes and the text of its descendants are columns («cliente/nome»),
//! and an element repeated inside a record (an invoice's lines) is a table of its own whose
//! `_record` column is the number of the record it belongs to. Two streaming passes: one counts the
//! element paths, one writes a CSV per table; the file is never held in memory.

use crate::{fail, names, Failure, Source};
use quick_xml::events::Event;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The column that joins a nested table to its record.
pub const RECORD_KEY: &str = "_record";
const MAX_NESTED: usize = 5;
/// Limits for a hostile file (security review 2026-11-03): nesting, distinct element paths, the
/// text kept for one value; columns and cells use the workbook limits.
const MAX_DEPTH: usize = 64;
const MAX_PATHS: usize = 20_000;
const MAX_VALUE_CHARS: usize = 65_536;
/// An element or attribute name, and all distinct paths together (their bytes).
const MAX_NAME_BYTES: usize = 1024;
const MAX_PATH_BYTES: usize = 4 << 20;
/// Distinct attribute names over the whole file.
const MAX_ATTRIBUTES: usize = 100_000;

fn too_large(what: &str) -> Failure {
    fail("too_large", format!("The XML file has {what}: not read as a table."))
}

#[derive(Default)]
struct Shape {
    count: u64,
    has_children: bool,
    has_attributes: bool,
    has_text: bool,
}

fn reader(path: &Path) -> Result<quick_xml::Reader<std::io::BufReader<std::fs::File>>, Failure> {
    let file = std::fs::File::open(path).map_err(|e| fail("unreadable", e.to_string()))?;
    let reader = quick_xml::Reader::from_reader(std::io::BufReader::with_capacity(1 << 20, file));
    // No trim_text: it also drops the spaces next to an entity («Bottega &amp; Figli» read as
    // «Bottega&Figli»); a value is trimmed whole when its element ends.
    Ok(reader)
}

fn local(name: &[u8]) -> Result<String, Failure> {
    if name.len() > MAX_NAME_BYTES {
        return Err(too_large("a name longer than 1 KB"));
    }
    Ok(String::from_utf8_lossy(name).to_string())
}

fn unreadable(e: impl std::fmt::Display) -> Failure {
    fail("unreadable", format!("Not a readable XML file: {e}"))
}

/// Element paths in order of first appearance, with what each holds.
fn shapes(path: &Path) -> Result<(Vec<String>, HashMap<String, Shape>), Failure> {
    let mut reader = reader(path)?;
    let (mut order, mut shapes, mut stack, mut buf) = (Vec::new(), HashMap::<String, Shape>::new(), Vec::<String>::new(), Vec::new());
    let mut path_bytes = 0usize;
    loop {
        let event = reader.read_event_into(&mut buf).map_err(unreadable)?;
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                if stack.len() >= MAX_DEPTH {
                    return Err(too_large("elements nested more than 64 deep"));
                }
                if let Some(parent) = stack.last() {
                    shapes.get_mut(parent).expect("seen").has_children = true;
                }
                let name = local(e.local_name().as_ref())?;
                let here = stack.last().map_or(name.clone(), |p| format!("{p}/{name}"));
                if !shapes.contains_key(&here) {
                    path_bytes += here.len();
                    if order.len() >= MAX_PATHS || path_bytes > MAX_PATH_BYTES {
                        return Err(too_large("more than 20,000 different element paths, or paths over 4 MB"));
                    }
                    order.push(here.clone());
                }
                let shape = shapes.entry(here.clone()).or_default();
                shape.count += 1;
                shape.has_attributes |= e.attributes().next().is_some();
                if matches!(event, Event::Start(_)) {
                    stack.push(here);
                }
            }
            Event::End(_) => {
                stack.pop();
            }
            Event::Text(t) if t.iter().all(u8::is_ascii_whitespace) => {}
            Event::Text(_) | Event::CData(_) | Event::GeneralRef(_) => {
                if let Some(here) = stack.last() {
                    shapes.get_mut(here).expect("seen").has_text = true;
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok((order, shapes))
}

struct Plan {
    path: String,
    table: String,
    /// Relative path (attributes as «path/@name») → column index.
    columns: Vec<(String, String)>,
}

fn columns_of(table: &str, order: &[String], shapes: &HashMap<String, Shape>, skip: &[String], attributes: &HashMap<String, Vec<String>>) -> Result<Vec<(String, String)>, Failure> {
    let mut out = Vec::new();
    let full = |out: &Vec<(String, String)>| if out.len() >= crate::MAX_COLUMNS { Err(too_large("a record with more than 16,384 fields")) } else { Ok(()) };
    for path in order.iter().filter(|p| *p == table || p.starts_with(&format!("{table}/"))) {
        if skip.iter().any(|s| path == s || path.starts_with(&format!("{s}/"))) {
            continue;
        }
        let relative = path.strip_prefix(table).unwrap_or("").trim_start_matches('/').to_string();
        for attribute in attributes.get(path).into_iter().flatten() {
            let key = if relative.is_empty() { format!("@{attribute}") } else { format!("{relative}/@{attribute}") };
            let name = if relative.is_empty() { attribute.clone() } else { format!("{relative}/{attribute}") };
            full(&out)?;
            out.push((key, name));
        }
        if !relative.is_empty() && shapes[path].has_text {
            full(&out)?;
            out.push((relative.clone(), relative));
        }
    }
    Ok(out)
}

/// Attribute names per element path, in order of first appearance (a third, cheap pass would be
/// needed otherwise: they are collected while writing is planned from the first pass's paths).
fn attribute_names(path: &Path) -> Result<HashMap<String, Vec<String>>, Failure> {
    let mut reader = reader(path)?;
    let (mut found, mut stack, mut buf) = (HashMap::<String, Vec<String>>::new(), Vec::<String>::new(), Vec::new());
    let mut total = 0usize;
    loop {
        let event = reader.read_event_into(&mut buf).map_err(unreadable)?;
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                if stack.len() >= MAX_DEPTH {
                    return Err(too_large("elements nested more than 64 deep"));
                }
                let name = local(e.local_name().as_ref())?;
                let here = stack.last().map_or(name.clone(), |p: &String| format!("{p}/{name}"));
                for attribute in e.attributes().flatten() {
                    let key = local(attribute.key.local_name().as_ref())?;
                    let list = found.entry(here.clone()).or_default();
                    if !list.contains(&key) {
                        total += 1;
                        if list.len() >= crate::MAX_COLUMNS || total > MAX_ATTRIBUTES {
                            return Err(too_large("more than 16,384 attributes on an element or 100,000 in all"));
                        }
                        list.push(key);
                    }
                }
                if matches!(event, Event::Start(_)) {
                    stack.push(here);
                }
            }
            Event::End(_) => {
                stack.pop();
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(found)
}

/// The tables of an XML file, written as CSVs in `work`.
pub fn sources(path: &Path, work: &Path) -> Result<Vec<Source>, Failure> {
    let (order, shapes) = shapes(path)?;
    let carries = |p: &String| shapes[p].has_children || shapes[p].has_attributes;
    let Some(record) = order
        .iter()
        .filter(|p| carries(p) && shapes[*p].count >= 2)
        // The outermost repeated element (an invoice, not its lines); among equals the most frequent.
        .min_by(|a, b| a.matches('/').count().cmp(&b.matches('/').count()).then(shapes[*b].count.cmp(&shapes[*a].count)))
        .cloned()
    else {
        return Err(fail("not_a_table", "No repeated element with fields: not a table."));
    };
    let records = shapes[&record].count;
    // Lists inside a record: an element with fields found more often than records, the outermost.
    let mut nested: Vec<String> = Vec::new();
    for p in order.iter().filter(|p| p.starts_with(&format!("{record}/")) && carries(p) && shapes[*p].count > records) {
        if nested.len() < MAX_NESTED && !nested.iter().any(|n| p.starts_with(&format!("{n}/"))) {
            nested.push(p.clone());
        }
    }
    let attributes = attribute_names(path)?;
    let mut plans = vec![Plan { path: record.clone(), table: "t".into(), columns: columns_of(&record, &order, &shapes, &nested, &attributes)? }];
    let mut taken = vec!["t".to_string()];
    for (i, n) in nested.iter().enumerate() {
        let table = crate::sheet_table(n.rsplit('/').next().unwrap_or("righe"), &taken, i + 1);
        taken.push(table.clone());
        let deeper: Vec<String> = Vec::new();
        plans.push(Plan { path: n.clone(), table, columns: columns_of(n, &order, &shapes, &deeper, &attributes)? });
    }
    write(path, work, &plans)
}

struct Open {
    plan: usize,
    depth: usize,
    values: Vec<Vec<String>>,
}

fn write(path: &Path, work: &Path, plans: &[Plan]) -> Result<Vec<Source>, Failure> {
    let mut writers = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    let mut counts = vec![0usize; plans.len()];
    for (i, plan) in plans.iter().enumerate() {
        let file = work.join(format!("xml-{i}.csv"));
        let mut writer = csv::WriterBuilder::new().from_path(&file).map_err(|e| fail("cache_unavailable", e.to_string()))?;
        let mut header: Vec<String> = plan.columns.iter().map(|c| c.1.clone()).collect();
        header.insert(0, RECORD_KEY.to_string());
        writer.write_record(&header).map_err(|e| fail("cache_unavailable", e.to_string()))?;
        writers.push(writer);
        files.push(file);
    }
    let by_path: HashMap<&str, usize> = plans.iter().enumerate().map(|(i, p)| (p.path.as_str(), i)).collect();
    let mut reader = reader(path)?;
    let (mut stack, mut buf, mut open, mut texts) = (Vec::<String>::new(), Vec::new(), Vec::<Open>::new(), Vec::<String>::new());
    let mut record = 0usize;
    let mut cells = 0u64;
    let put = |open: &mut Vec<Open>, plans: &[Plan], here: &str, key_suffix: Option<&str>, value: &str| {
        let Some(top) = open.last_mut() else { return };
        let plan = &plans[top.plan];
        let relative = here.strip_prefix(&plan.path).unwrap_or("").trim_start_matches('/');
        let key = match key_suffix {
            Some(attribute) if relative.is_empty() => format!("@{attribute}"),
            Some(attribute) => format!("{relative}/@{attribute}"),
            None => relative.to_string(),
        };
        if let Some(index) = plan.columns.iter().position(|c| c.0 == key) {
            let cell = &mut top.values[index];
            let kept: usize = cell.iter().map(String::len).sum();
            if !value.is_empty() && kept < MAX_VALUE_CHARS {
                cell.push(crate::head(value, MAX_VALUE_CHARS - kept));
            }
        }
    };
    loop {
        let event = reader.read_event_into(&mut buf).map_err(unreadable)?;
        let empty = matches!(event, Event::Empty(_));
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                if stack.len() >= MAX_DEPTH {
                    return Err(too_large("elements nested more than 64 deep"));
                }
                let name = local(e.local_name().as_ref())?;
                let here = stack.last().map_or(name.clone(), |p: &String| format!("{p}/{name}"));
                if let Some(&plan) = by_path.get(here.as_str()) {
                    if plan == 0 {
                        record += 1;
                    }
                    open.push(Open { plan, depth: stack.len(), values: vec![Vec::new(); plans[plan].columns.len()] });
                }
                for attribute in e.attributes().flatten() {
                    let key = local(attribute.key.local_name().as_ref())?;
                    let value = attribute.decoded_and_normalized_value(quick_xml::XmlVersion::Implicit1_0, reader.decoder()).map(|v| v.trim().to_string()).unwrap_or_default();
                    put(&mut open, plans, &here, Some(&key), &value);
                }
                stack.push(here);
                texts.push(String::new());
            }
            Event::Text(t) => {
                if let Some(text) = texts.last_mut().filter(|t| t.len() < MAX_VALUE_CHARS) {
                    text.push_str(&t.decode().map_err(unreadable)?);
                }
            }
            Event::CData(t) => {
                if let Some(text) = texts.last_mut().filter(|t| t.len() < MAX_VALUE_CHARS) {
                    text.push_str(&String::from_utf8_lossy(t));
                }
            }
            Event::GeneralRef(r) => {
                if let Some(text) = texts.last_mut() {
                    if let Ok(Some(c)) = r.resolve_char_ref() {
                        text.push(c);
                    } else {
                        text.push_str(match r.decode().map_err(unreadable)?.as_ref() {
                            "amp" => "&",
                            "lt" => "<",
                            "gt" => ">",
                            "quot" => "\"",
                            "apos" => "'",
                            _ => "",
                        });
                    }
                }
            }
            Event::End(_) => {}
            Event::Eof => break,
            _ => {}
        }
        if matches!(event, Event::End(_)) || empty {
            let here = stack.pop().unwrap_or_default();
            let text = texts.pop().unwrap_or_default();
            put(&mut open, plans, &here, None, text.trim());
            if open.last().is_some_and(|o| o.depth == stack.len() && plans[o.plan].path == here) {
                let done = open.pop().expect("open");
                let mut row: Vec<String> = done.values.into_iter().map(|v| v.join("; ")).collect();
                row.insert(0, record.to_string());
                counts[done.plan] += 1;
                cells += row.len() as u64;
                if cells > crate::MAX_CELLS {
                    return Err(too_large("more than 200 million cells"));
                }
                writers[done.plan].write_record(&row).map_err(|e| fail("cache_unavailable", e.to_string()))?;
            }
        }
        buf.clear();
    }
    let mut out = Vec::new();
    for (i, mut writer) in writers.into_iter().enumerate() {
        writer.flush().map_err(|e| fail("cache_unavailable", e.to_string()))?;
        if counts[i] == 0 {
            continue;
        }
        let mut header: Vec<String> = plans[i].columns.iter().map(|c| c.1.clone()).collect();
        header.insert(0, RECORD_KEY.to_string());
        let width = header.len();
        out.push(Source {
            table: plans[i].table.clone(),
            sheet: None, outline: None,
            element: Some(plans[i].path.rsplit('/').next().unwrap_or("").to_string()),
            path: files[i].clone(),
            delim: ',',
            encoding: "utf-8",
            skip: 1,
            names: names(&header, width),
            title_lines: 0,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hostile_xml_is_refused_before_it_costs_memory() {
        let dir = std::env::temp_dir().join(format!("earendel-xml-limits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let deep = dir.join("deep.xml");
        std::fs::write(&deep, format!("{}{}", "<a>".repeat(10_000), "</a>".repeat(10_000))).unwrap();
        assert_eq!(sources(&deep, &dir).err().expect("refused").reason, "too_large");
        let wide = dir.join("wide.xml");
        let fields: String = (0..30_000).map(|i| format!("<f{i}>1</f{i}>")).collect();
        std::fs::write(&wide, format!("<r><x>{fields}</x><x>{fields}</x></r>")).unwrap();
        assert_eq!(sources(&wide, &dir).err().expect("refused").reason, "too_large");
        let long = dir.join("long.xml");
        let value = "v".repeat(200_000);
        std::fs::write(&long, format!("<r><x><a>{value}</a></x><x><a>b</a></x></r>")).unwrap();
        let tables = sources(&long, &dir).ok().expect("read");
        let text = std::fs::read_to_string(&tables[0].path).unwrap();
        assert!(text.len() < MAX_VALUE_CHARS + 1000, "a value is cut at 64 KB: {}", text.len());
        let name = dir.join("name.xml");
        let tag = "n".repeat(2000);
        std::fs::write(&name, format!("<r><{tag}>1</{tag}><{tag}>2</{tag}></r>")).unwrap();
        assert_eq!(sources(&name, &dir).err().expect("refused").reason, "too_large");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
