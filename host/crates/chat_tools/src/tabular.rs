//! Tables in attached files read as their rows (port of `scripts/earendel_tabular.py`: delimiter,
//! parse, parse_line, conditions, totals). ";" "," tab and "|" between fields, decimal commas and
//! thousands dots kept as written, sums exact (final6 retest 2026-10-30: a ";" CSV with decimal
//! commas was summed as 456,10 € instead of 458,75 €).

use crate::search::fold;
use earendel_i18n::trf;
use std::cmp::Ordering;

/// Tried in this order: a file whose rows all hold one decimal comma is still ";"-separated.
const CANDIDATES: [char; 4] = [';', '\t', '|', ','];
const SAMPLE_LINES: usize = 50;
/// Currency signs and spaces around a number.
const AROUND_NUMBERS: &[char] = &['€', '$', '£', ' ', '\u{a0}', '\u{202f}'];

pub const BAD_CONDITION: &str = "Condizione non valida: \"{}\". Scrivi colonna operatore valore (= != > >= < <=), separate da \";\". Colonne: {}.";
pub const BAD_OPERATOR: &str = "Condizione non valida: \"{}\": {} vuole un numero o una data.";

/// One row: (column, value) in the columns' order.
pub type Row = Vec<(String, String)>;

pub fn get<'r>(row: &'r Row, name: &str) -> &'r str {
    row.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str()).unwrap_or("")
}

/// Python's `str.splitlines()` for what files hold: \n, \r\n and \r end a line.
fn split_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            b'\r' => {
                out.push(&text[start..i]);
                if bytes.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

fn count_outside_quotes(line: &str, sep: char) -> usize {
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

/// The separator between fields, or None when the text is not a table: a candidate must appear in
/// the header and at least as often on four rows in five of the sample.
pub fn delimiter(text: &str) -> Option<char> {
    let lines: Vec<&str> = split_lines(text.trim_start_matches('\u{feff}')).into_iter().filter(|l| !l.trim().is_empty()).take(SAMPLE_LINES).collect();
    if lines.len() < 2 {
        return None;
    }
    for sep in CANDIDATES {
        let header = count_outside_quotes(lines[0], sep);
        if header == 0 {
            continue;
        }
        let same = lines[1..].iter().filter(|l| count_outside_quotes(l, sep) >= header).count();
        if same * 5 >= (lines.len() - 1) * 4 {
            return Some(sep);
        }
    }
    None
}

/// Python's `csv.reader` (default dialect: `"` quotes, doubled quotes, any line ending) over `text`.
fn records(text: &str, sep: char) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let (mut quoted, mut at_start, mut any) = (false, true, false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        any = true;
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if at_start => {
                quoted = true;
                at_start = false;
            }
            c if c == sep => {
                row.push(std::mem::take(&mut field));
                at_start = true;
            }
            '\n' | '\r' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                // An empty line is a record with no fields (csv gives []).
                if row.len() == 1 && row[0].is_empty() {
                    row.clear();
                }
                out.push(std::mem::take(&mut row));
                at_start = true;
                any = false;
            }
            c => {
                field.push(c);
                at_start = false;
            }
        }
    }
    if any || !field.is_empty() || !row.is_empty() {
        row.push(field);
        out.push(row);
    }
    out
}

fn columns_of(header: &[String]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (index, name) in header.iter().enumerate() {
        let mut name = name.trim_start_matches('\u{feff}').trim().to_string();
        if name.is_empty() {
            name = format!("colonna {}", index + 1);
        }
        while names.contains(&name) {
            name = format!("{name} ({})", index + 1);
        }
        names.push(name);
    }
    names
}

/// One row as (column, value); extra values get a name ("colonna 5"), never None.
pub fn cells(columns: &[String], values: &[String]) -> Row {
    let mut row: Row = Vec::new();
    for (index, value) in values.iter().enumerate() {
        let name = columns.get(index).cloned().unwrap_or_else(|| format!("colonna {}", index + 1));
        match row.iter_mut().find(|(n, _)| *n == name) {
            Some(cell) => cell.1 = value.trim().to_string(),
            None => row.push((name, value.trim().to_string())),
        }
    }
    for name in columns.iter().skip(values.len()) {
        if !row.iter().any(|(n, _)| n == name) {
            row.push((name.clone(), String::new()));
        }
    }
    row
}

pub fn parse_line(line: &str, sep: char, columns: &[String]) -> Row {
    let values = records(line, sep).into_iter().next().unwrap_or_default();
    cells(columns, &values)
}

pub struct Table {
    pub delimiter: char,
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
}

/// The table's columns and rows; rows that are all empty are skipped.
pub fn parse(text: &str, sep: Option<char>) -> Table {
    let sep = sep.or_else(|| delimiter(text)).unwrap_or(',');
    let mut all = records(text.trim_start_matches('\u{feff}'), sep).into_iter();
    let header = all.next().unwrap_or_default();
    let columns = columns_of(&header);
    let rows = all.filter(|v| v.iter().any(|x| !x.trim().is_empty())).map(|v| cells(&columns, &v)).collect();
    Table { delimiter: sep, columns, rows }
}

/// A decimal number kept exactly: `mantissa / 10^scale`.
#[derive(Debug, Clone, Copy)]
pub struct Decimal {
    pub mantissa: i128,
    pub scale: u32,
}

impl Decimal {
    fn parse_plain(text: &str) -> Option<Decimal> {
        let (negative, digits) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text.strip_prefix('+').unwrap_or(text)),
        };
        let (whole, frac) = digits.split_once('.').unwrap_or((digits, ""));
        let mut m: i128 = 0;
        for c in whole.chars().chain(frac.chars()) {
            m = m.checked_mul(10)?.checked_add(c.to_digit(10)? as i128)?;
        }
        Some(Decimal { mantissa: if negative { -m } else { m }, scale: frac.len() as u32 })
    }

    fn rescale(self, scale: u32) -> i128 {
        self.mantissa * 10i128.pow(scale - self.scale)
    }

    pub fn add(self, other: Decimal) -> Decimal {
        let scale = self.scale.max(other.scale);
        Decimal { mantissa: self.rescale(scale) + other.rescale(scale), scale }
    }

    /// Python's `format(Decimal, 'f')`: the digits with this many decimals.
    pub fn text(self) -> String {
        let negative = self.mantissa < 0;
        let digits = self.mantissa.unsigned_abs().to_string();
        let s = self.scale as usize;
        let body = if s == 0 {
            digits
        } else if digits.len() > s {
            format!("{}.{}", &digits[..digits.len() - s], &digits[digits.len() - s..])
        } else {
            format!("0.{}{}", "0".repeat(s - digits.len()), digits)
        };
        if negative {
            format!("-{body}")
        } else {
            body
        }
    }
}

impl PartialEq for Decimal {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Decimal {}
impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Decimal {
    fn cmp(&self, other: &Self) -> Ordering {
        let scale = self.scale.max(other.scale);
        self.rescale(scale).cmp(&other.rescale(scale))
    }
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// `^[+-]?(?:\d{1,3}(?:<sep>\d{3})+|\d+)(?:<mark>\d+)?$`
fn decimal_shape(value: &str, thousands: char, mark: char) -> bool {
    let body = value.strip_prefix(['+', '-']).unwrap_or(value);
    let (whole, frac) = match body.split_once(mark) {
        Some((w, f)) => (w, Some(f)),
        None => (body, None),
    };
    if let Some(f) = frac {
        if !digits(f) {
            return false;
        }
    }
    if digits(whole) {
        return true;
    }
    let groups: Vec<&str> = whole.split(thousands).collect();
    groups.len() >= 2 && (1..=3).contains(&groups[0].len()) && digits(groups[0]) && groups[1..].iter().all(|g| g.len() == 3 && digits(g))
}

pub fn comma_decimal(value: &str) -> bool {
    decimal_shape(value, '.', ',')
}

pub fn point_decimal(value: &str) -> bool {
    decimal_shape(value, ',', '.')
}

fn around(value: &str) -> &str {
    value.trim_matches(AROUND_NUMBERS)
}

fn number(value: &str, comma: bool) -> Option<Decimal> {
    let value = around(value);
    if comma && comma_decimal(value) {
        return Decimal::parse_plain(&value.replace('.', "").replace(',', "."));
    }
    if !comma && point_decimal(value) {
        return Decimal::parse_plain(&value.replace(',', ""));
    }
    None
}

/// A calendar day as (year, month, day).
pub type Day = (i32, u32, u32);

fn valid(y: i32, m: u32, d: u32) -> Option<Day> {
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    ((1..=9999).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= days[m as usize - 1]).then_some((y, m, d))
}

/// dd/mm/yyyy (or with . or -), or yyyy-mm-dd, optionally followed by a time.
pub fn date(value: &str) -> Option<Day> {
    let v = value.trim();
    let end = v.find([' ', 'T']).unwrap_or(v.len());
    let (head, _) = v.split_at(end);
    let parts: Vec<&str> = head.split(['/', '.', '-']).collect();
    if parts.len() != 3 || !parts.iter().all(|p| digits(p)) {
        return None;
    }
    if parts[2].len() == 4 && (1..=2).contains(&parts[0].len()) && (1..=2).contains(&parts[1].len()) {
        return valid(parts[2].parse().ok()?, parts[1].parse().ok()?, parts[0].parse().ok()?);
    }
    // yyyy-mm-dd only with dashes.
    if parts[0].len() == 4 && (1..=2).contains(&parts[1].len()) && (1..=2).contains(&parts[2].len()) && head.matches('-').count() == 2 {
        return valid(parts[0].parse().ok()?, parts[1].parse().ok()?, parts[2].parse().ok()?);
    }
    None
}

fn comma_column(rows: &[Row], name: &str) -> bool {
    let filled: Vec<&str> = rows.iter().map(|r| around(get(r, name))).filter(|v| !v.is_empty()).collect();
    filled.iter().any(|v| v.contains(',')) && filled.iter().all(|v| comma_decimal(v))
}

/// "column op value": the earliest operator after the column's first character.
fn condition(part: &str) -> Option<(String, &'static str, String)> {
    let s = part.trim_start();
    let first = s.chars().next()?.len_utf8();
    for (at, _) in s.char_indices().filter(|(i, _)| *i >= first) {
        for op in [">=", "<=", "!=", "<>", "=", ">", "<"] {
            if s[at..].starts_with(op) {
                let name = s[..at].trim().to_string();
                let value = s[at + op.len()..].trim().to_string();
                return Some((name, if op == "<>" { "!=" } else { op }, value));
            }
        }
    }
    None
}

enum Want {
    Date(Day),
    Number(Decimal, bool),
    Text(String),
}

fn strip_quotes(s: &str) -> &str {
    s.trim_matches(['"', '\''])
}

/// A rule for `where` (conditions separated by ";" or new lines), or an error text naming what is
/// wrong and the columns.
pub fn conditions(where_: &str, columns: &[String], rows: &[Row], today: Day) -> Result<Box<dyn Fn(&Row) -> bool + Send + Sync>, String> {
    let mut tests: Vec<(String, &'static str, Want)> = Vec::new();
    for part in where_.split([';', '\n']).filter(|p| !p.trim().is_empty()) {
        let parsed = condition(part);
        let name = parsed.as_ref().and_then(|(n, _, _)| {
            let wanted = fold(strip_quotes(n.trim()));
            columns.iter().find(|c| fold(c) == wanted).cloned()
        });
        let (Some((_, op, raw)), Some(name)) = (parsed, name) else {
            return Err(trf!("Condizione non valida: \"{}\". Scrivi colonna operatore valore (= != > >= < <=), separate da \";\". Colonne: {}.", part.trim(), columns.join(", ")));
        };
        let raw = strip_quotes(raw.trim()).to_string();
        let when = if ["oggi", "today"].contains(&fold(&raw).as_str()) { Some(today) } else { date(&raw) };
        if let Some(day) = when {
            tests.push((name, op, Want::Date(day)));
            continue;
        }
        let comma = comma_column(rows, &name);
        if let Some(n) = if raw.is_empty() { None } else { number(&raw, raw.contains(',')) } {
            tests.push((name, op, Want::Number(n, comma)));
            continue;
        }
        if op != "=" && op != "!=" {
            return Err(trf!("Condizione non valida: \"{}\": {} vuole un numero o una data.", part.trim(), op));
        }
        tests.push((name, op, Want::Text(fold(&raw))));
    }
    fn holds<T: Ord>(op: &str, l: T, r: &T) -> bool {
        match op {
            "=" => l == *r,
            "!=" => l != *r,
            ">" => l > *r,
            ">=" => l >= *r,
            "<" => l < *r,
            _ => l <= *r,
        }
    }
    Ok(Box::new(move |row: &Row| {
        tests.iter().all(|(name, op, want)| {
            let cell = get(row, name);
            match want {
                Want::Date(d) => date(cell).is_some_and(|l| holds(op, l, d)),
                Want::Number(n, comma) => number(cell, *comma).is_some_and(|l| holds(op, l, n)),
                Want::Text(t) => holds(op, fold(cell.trim()), t),
            }
        })
    }))
}

/// A column's exact sum, written as the file writes its numbers, with the rows that held a value
/// and the empty ones.
#[derive(Debug, Clone)]
pub struct Total {
    pub column: String,
    pub sum: String,
    pub rows: usize,
    pub empty: usize,
}

/// The exact totals of each column whose every non-empty value is a number. A column with a decimal
/// comma anywhere is read the Italian way ("1.200,50"); otherwise a point is the decimal mark.
pub fn totals(columns: &[String], rows: &[Row]) -> Vec<Total> {
    let mut out = Vec::new();
    for name in columns {
        let values: Vec<&str> = rows.iter().map(|r| around(get(r, name))).collect();
        let filled: Vec<&str> = values.iter().copied().filter(|v| !v.is_empty()).collect();
        if filled.is_empty() {
            continue;
        }
        let zero = Decimal { mantissa: 0, scale: 0 };
        let sum = if filled.iter().any(|v| v.contains(',')) && filled.iter().all(|v| comma_decimal(v)) {
            let parsed: Option<Vec<Decimal>> = filled.iter().map(|v| Decimal::parse_plain(&v.replace('.', "").replace(',', "."))).collect();
            parsed.map(|p| p.into_iter().fold(zero, Decimal::add).text().replace('.', ","))
        } else if filled.iter().all(|v| point_decimal(v)) {
            let parsed: Option<Vec<Decimal>> = filled.iter().map(|v| Decimal::parse_plain(&v.replace(',', ""))).collect();
            parsed.map(|p| p.into_iter().fold(zero, Decimal::add).text())
        } else {
            None
        };
        if let Some(sum) = sum {
            out.push(Total { column: name.clone(), sum, rows: filled.len(), empty: values.len() - filled.len() });
        }
    }
    out
}

/// A table's first lines as written, up to `chars`, under one line saying how many rows there are
/// and where the rest is: the model reads the columns and a few rows, never the whole table (final28f:
/// a 174 KB table went whole as 177,615 tokens and no answer came in ten minutes).
pub fn sample(text: &str, chars: usize) -> String {
    let body = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let lines: Vec<&str> = body.split('\n').filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return String::new();
    }
    let rows = parse(text, None).rows.len();
    let mut kept = vec![lines[0]];
    let mut size = lines[0].chars().count();
    for line in &lines[1..] {
        let n = line.chars().count();
        if size + n + 1 > chars {
            break;
        }
        kept.push(line);
        size += n + 1;
    }
    let shown = kept.len() - 1;
    format!(
        "[A table of {rows} rows; below, its header and the first {shown} rows as written. For any total, \
count or row over the table use the exact figures in the system message, or call search_document \
(a column name as text takes every row; `where` keeps rows by number, date or value).]\n{}",
        kept.join("\n")
    )
}

/// A group by a column's values only when it has few: a key per row is no summary.
pub const MAX_GROUPS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// The year in a date column.
    Year,
    /// A column's own values.
    Value,
}

#[derive(Debug, Clone)]
pub struct Bucket {
    pub key: Vec<String>,
    pub rows: usize,
    pub totals: Vec<Total>,
}

#[derive(Debug, Clone)]
pub struct Group {
    pub by: Vec<(String, Key)>,
    pub values: Vec<Bucket>,
}

/// A table's exact totals (`figures`).
#[derive(Debug, Clone)]
pub struct Figures {
    pub rows: usize,
    pub columns: Vec<String>,
    pub totals: Vec<Total>,
    pub groups: Vec<Group>,
}

/// The exact totals of a table's numeric columns: over all rows, by year of a date column, by each
/// column with 2-12 distinct values, and by year and such a column (at most 24 pairs). None when the
/// text is not a table or has no numeric column.
pub fn figures(text: &str) -> Option<Figures> {
    delimiter(text)?;
    let table = parse(text, None);
    let (columns, rows) = (table.columns, table.rows);
    let sums = totals(&columns, &rows);
    if sums.is_empty() {
        return None;
    }
    let numeric: Vec<String> = sums.iter().map(|t| t.column.clone()).collect();
    let year = pycompat::pyre!(r"(?<!\d)(19\d{2}|20\d{2})(?!\d)");
    let distinct = |v: &[String]| v.iter().collect::<std::collections::HashSet<_>>().len();
    let mut keys: Vec<((String, Key), Vec<String>)> = Vec::new();
    for name in &columns {
        if numeric.contains(name) {
            continue;
        }
        let values: Vec<String> = rows.iter().map(|r| get(r, name).to_string()).collect();
        let years: Vec<Option<String>> = values.iter().map(|v| year.search(v).and_then(|m| m.group(1)).map(str::to_string)).collect();
        if years.iter().all(Option::is_some) {
            let years: Vec<String> = years.into_iter().flatten().collect();
            if distinct(&years) >= 2 {
                keys.push(((name.clone(), Key::Year), years));
            }
        }
        if (2..=MAX_GROUPS).contains(&distinct(&values)) {
            keys.push(((name.clone(), Key::Value), values));
        }
    }
    let mut sets: Vec<Vec<usize>> = (0..keys.len()).map(|k| vec![k]).collect();
    for (y, year_key) in keys.iter().enumerate().filter(|(_, k)| k.0 .1 == Key::Year) {
        for (o, other) in keys.iter().enumerate() {
            if other.0 .1 == Key::Value && other.0 .0 != year_key.0 .0 && distinct(&year_key.1) * distinct(&other.1) <= 2 * MAX_GROUPS {
                sets.push(vec![y, o]);
            }
        }
    }
    let groups = sets
        .into_iter()
        .map(|parts| {
            // One pass per group, in the order the keys first appear.
            let mut order: Vec<Vec<String>> = Vec::new();
            let mut buckets: std::collections::HashMap<Vec<String>, Vec<Row>> = std::collections::HashMap::new();
            for (index, row) in rows.iter().enumerate() {
                let key: Vec<String> = parts.iter().map(|&p| keys[p].1[index].clone()).collect();
                if !buckets.contains_key(&key) {
                    order.push(key.clone());
                }
                buckets.entry(key).or_default().push(row.clone());
            }
            let values = order
                .into_iter()
                .map(|key| {
                    let chosen = &buckets[&key];
                    Bucket { rows: chosen.len(), totals: totals(&numeric, chosen), key }
                })
                .collect();
            Group { by: parts.iter().map(|&p| keys[p].0.clone()).collect(), values }
        })
        .collect();
    Some(Figures { rows: rows.len(), columns, totals: sums, groups })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_records_follow_python() {
        assert_eq!(records("a;\"b;c\";\"d\"\"e\"\r\n1;2\n\n3", ';'), vec![vec!["a", "b;c", "d\"e"], vec!["1", "2"], vec![], vec!["3"]]);
        assert_eq!(records("x,y\n", ','), vec![vec!["x", "y"]]);
    }

    #[test]
    fn numbers_and_dates() {
        assert!(comma_decimal("1.200,50") && comma_decimal("-79,5") && !comma_decimal("1.20,5") && !comma_decimal("n.d."));
        assert!(point_decimal("1,200.50") && point_decimal("10") && !point_decimal("1,2"));
        assert_eq!(date("03/11/2026"), Some((2026, 11, 3)));
        assert_eq!(date("2026-11-03T10:00"), Some((2026, 11, 3)));
        assert_eq!(date("31/02/2026"), None);
        assert_eq!(date("2026/11/03"), None);
        let a = Decimal::parse_plain("79.50").unwrap().add(Decimal::parse_plain("1").unwrap());
        assert_eq!(a.text(), "80.50");
        assert_eq!(Decimal::parse_plain("-0.05").unwrap().text(), "-0.05");
        assert_eq!(condition("Scadenza < oggi"), Some(("Scadenza".into(), "<", "oggi".into())));
        assert_eq!(condition("Ritardo>=90"), Some(("Ritardo".into(), ">=", "90".into())));
        assert_eq!(condition("a <> b"), Some(("a".into(), "!=", "b".into())));
    }
}
