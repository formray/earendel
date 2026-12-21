//! Excel (.xlsx) from the model's Markdown or CSV. Port of `xlsx_number`, `xlsx_formula`,
//! `xlsx_evaluate`, `xlsx_cells`, `sheet_name`, `xlsx_sheets` and `xlsx_bytes` in
//! `scripts/write_file_tool.py`: cells typed (numbers, percentages, amounts and dates as numbers
//! with a format), a cell starting with = a formula with its computed value, a typed total row or
//! column that is exactly the sum of the cells before it as =SUM(...); header row bold and frozen,
//! columns as wide as their content; each Markdown table under its own heading is a sheet.

use crate::docx::{xml_escape, zip_bytes};
use crate::markdown::{md_document, md_runs, plain, Doc};
use pycompat::pyre;
use pycompat::re::I;
use std::collections::{BTreeMap, HashMap, HashSet};

fn currency(key: &str) -> Option<&'static str> {
    match key.to_lowercase().as_str() {
        "€" | "eur" => Some("€"),
        "$" | "usd" => Some("$"),
        "£" | "gbp" => Some("£"),
        "chf" => Some("CHF"),
        _ => None,
    }
}

fn builtin(shape: &str) -> Option<u32> {
    match shape {
        "int" => Some(0),
        "thousands" => Some(3),
        "decimal2" => Some(4),
        "percent" => Some(9),
        "percent2" => Some(10),
        _ => None,
    }
}

/// Days from 0000-03-01 style civil date to the Unix epoch (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn valid_date(y: i64, m: i64, d: i64) -> bool {
    if !(1..=9999).contains(&y) || !(1..=12).contains(&m) || d < 1 {
        return false;
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][(m - 1) as usize];
    d <= days
}

/// (value, format) when `text` is a number, an amount, a percentage or a date. A digit string with
/// leading zeros (a code, a postcode) stays text.
pub fn xlsx_number(text: &str) -> Option<(f64, String)> {
    let text = text.trim();
    if let Some(date) = pyre!(r"(\d{4})-(\d{1,2})-(\d{1,2})|(\d{1,2})[/.](\d{1,2})[/.](\d{4})").fullmatch(text) {
        let n = |i: usize| date.group(i).and_then(|g| g.parse::<i64>().ok());
        let (year, month, day, shape) = if let Some(year) = n(1) {
            (year, n(2)?, n(3)?, "yyyy-mm-dd")
        } else {
            let (first, second, year) = (n(4)?, n(5)?, n(6)?);
            let month_first = second > 12 || (first <= 12 && earendel_i18n::english() && text.contains('/'));
            let (day, month) = if month_first { (second, first) } else { (first, second) };
            (year, month, day, if month_first { "mm/dd/yyyy" } else { "dd/mm/yyyy" })
        };
        if year < 1900 || !valid_date(year, month, day) {
            return None;
        }
        // In the 1900 workbook system day 60 is the fictitious February 29.
        let epoch_day = if year == 1900 && month < 3 { 31 } else { 30 };
        return Some(((days_from_civil(year, month, day) - days_from_civil(1899, 12, epoch_day)) as f64, shape.into()));
    }
    let amount = pyre!(
        r"(?P<neg>[-−]|\()?\s*(?P<pre>€|\$|£|EUR|USD|GBP|CHF)?\s*(?P<sign>[-−+])?\s*(?P<num>\d[\d.,'   ]*)\s*(?P<post>%|€|\$|£|EUR|USD|GBP|CHF)?\s*(?P<close>\))?",
        I
    )
    .fullmatch(text)?;
    let pre = amount.name("pre");
    let post = amount.name("post");
    if (pre.is_some() && post.is_some())
        || ((amount.name("neg") == Some("(")) != amount.name("close").is_some())
        || (amount.name("neg").is_some() && amount.name("sign").is_some()) {
        return None;
    }
    let digits = amount.name("num").unwrap_or("").trim();
    if pyre!(r"0\d+").is_fullmatch(digits) || digits.chars().filter(|c| c.is_ascii_digit()).count() > 15 {
        return None;
    }
    // A single separator and three digits keep the historical thousands interpretation
    // (1,500). A leading zero or a distinct grouping character disambiguates a fraction.
    let grouped = |s: &str| pyre!(r"[1-9]\d{0,2}([.,'   ])\d{3}(?:\1\d{3})*").is_fullmatch(s);
    let decimal = if grouped(digits) || digits.bytes().all(|b| b.is_ascii_digit()) {
        None
    } else {
        let i = digits.rfind(['.', ','])?;
        let sep = digits.as_bytes()[i] as char;
        let (whole, fraction) = (&digits[..i], &digits[i + 1..]);
        if fraction.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit())
            || whole.contains(sep) || !(whole.bytes().all(|b| b.is_ascii_digit()) || grouped(whole)) {
            return None;
        }
        Some(sep)
    };
    let (whole, fraction) = match decimal {
        Some(d) => {
            let i = digits.rfind(d).unwrap_or(digits.len());
            (&digits[..i], &digits[i + d.len_utf8()..])
        }
        None => (digits, ""),
    };
    let whole: String = whole.chars().filter(|c| c.is_ascii_digit()).collect();
    let mut value: f64 = if decimal.is_some() { format!("{whole}.{fraction}").parse().ok()? } else { whole.parse::<i64>().ok()? as f64 };
    if amount.name("neg").is_some() || matches!(amount.name("sign"), Some("-" | "−")) {
        value = -value;
    }
    let places = fraction.chars().count();
    if post == Some("%") {
        let shape = match places {
            0 => "percent".into(),
            1 | 2 => "percent2".into(),
            _ => format!("0.{}%", "0".repeat(places)),
        };
        return Some((value / 100.0, shape));
    }
    if let Some(sign) = currency(pre.or(post).unwrap_or("")) {
        let amount = format!("#,##0.{}", "0".repeat(places.max(2)));
        return Some((value, if pre.is_some() { format!("\"{sign}\" {amount}") } else { format!("{amount} \"{sign}\"") }));
    }
    if places == 2 {
        return Some((value, "decimal2".into()));
    }
    if decimal.is_none() && digits.len() != whole.len() {
        return Some((value, "thousands".into()));
    }
    Some((value, "int".into()))
}

/// A formula as Excel stores it: no «=», English function names and «,» between arguments.
pub fn xlsx_formula(text: &str) -> String {
    let body = text.trim().strip_prefix('=').unwrap_or(text).trim();
    // Translate syntax only. A quoted label or sheet name may contain a function
    // name, a semicolon, or doubled quotes. An explicit argument separator is
    // evidence for decimal commas; SUM(1,2) alone keeps its two arguments.
    let tokens = pyre!(r#"\{[^{}]*\}|"(?:""|[^"])*"|'(?:''|[^'])*'|\b(?:SOMMA|MEDIA|ARROTONDA|SE)\s*\(|;|−|\b[0-9]+,[0-9]+\b"#, I).finditer(body);
    let local = tokens.iter().any(|m| m.as_str() == ";");
    let mut result = String::new();
    let mut at = 0;
    for token in tokens {
        result.push_str(&body[at..token.start()]);
        let part = token.as_str();
        if part == ";" {
            result.push(',');
        } else if part == "−" {
            result.push('-');
        } else if part.ends_with('(') {
            result.push_str(match part.trim_end_matches('(').trim().to_ascii_uppercase().as_str() {
                "SOMMA" => "SUM(",
                "MEDIA" => "AVERAGE(",
                "ARROTONDA" => "ROUND(",
                "SE" => "IF(",
                _ => part,
            });
        } else if local && part.as_bytes()[0].is_ascii_digit() {
            result.push_str(&part.replace(',', "."));
        } else {
            result.push_str(part);
        }
        at = token.end();
    }
    result.push_str(&body[at..]);
    result
}

pub fn xlsx_reference(name: &str) -> Option<(usize, usize)> {
    let m = pyre!(r"\$?([A-Z]{1,3})\$?(\d+)").fullmatch(name)?;
    let column = m.group(1)?.bytes().fold(0usize, |c, b| c * 26 + (b - b'A' + 1) as usize);
    let row: usize = m.group(2)?.parse().ok()?;
    (row >= 1 && column >= 1).then(|| (row - 1, column - 1))
}

pub fn column_name(index: usize) -> String {
    let mut name = Vec::new();
    let mut index = index + 1;
    while index > 0 {
        let r = (index - 1) % 26;
        index = (index - 1) / 26;
        name.push(b'A' + r as u8);
    }
    name.reverse();
    String::from_utf8(name).unwrap_or_default()
}

/// A cell's value as a formula reads it.
#[derive(Clone, Debug, PartialEq)]
pub enum V {
    Num(f64),
    Text(String),
    Empty,
}

struct Eval<'a> {
    tokens: Vec<String>,
    at: usize,
    value_of: &'a mut dyn FnMut(usize, usize) -> Result<V, ()>,
}

impl Eval<'_> {
    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.at).map(String::as_str)
    }
    fn take(&mut self) -> Result<String, ()> {
        let t = self.tokens.get(self.at).cloned().ok_or(())?;
        self.at += 1;
        Ok(t)
    }
    fn cells(&mut self, token: &str) -> Result<Vec<V>, ()> {
        if let Some((a, b)) = token.split_once(':') {
            let ((r1, c1), (r2, c2)) = (xlsx_reference(a).ok_or(())?, xlsx_reference(b).ok_or(())?);
            // The cache is optional. Do not materialize an entire Excel sheet
            // for a short reference; leave the formula to fullCalcOnLoad.
            let cells = (r1.abs_diff(r2) + 1).checked_mul(c1.abs_diff(c2) + 1).ok_or(())?;
            if cells > 100_000 {
                return Err(());
            }
            let mut out = Vec::new();
            for r in r1.min(r2)..=r1.max(r2) {
                for c in c1.min(c2)..=c1.max(c2) {
                    out.push((self.value_of)(r, c)?);
                }
            }
            return Ok(out);
        }
        let (r, c) = xlsx_reference(token).ok_or(())?;
        Ok(vec![(self.value_of)(r, c)?])
    }
    fn atom(&mut self) -> Result<f64, ()> {
        let token = self.take()?;
        match token.as_str() {
            "(" => {
                let v = self.expr()?;
                if self.take()? != ")" {
                    return Err(());
                }
                Ok(v)
            }
            "-" => Ok(-self.atom()?),
            "+" => self.atom(),
            "SUM" => {
                if self.take()? != "(" {
                    return Err(());
                }
                let mut total = 0.0;
                loop {
                    let part = self.peek().map(str::to_string);
                    if let Some(part) = part.filter(|p| pyre!(r"\$?[A-Z]{1,3}\$?\d+(:\$?[A-Z]{1,3}\$?\d+)?").is_fullmatch(p)) {
                        self.take()?;
                        total += self.cells(&part)?.iter().filter_map(|v| if let V::Num(n) = v { Some(*n) } else { None }).sum::<f64>();
                    } else {
                        total += self.expr()?;
                    }
                    match self.take()?.as_str() {
                        ")" => return Ok(total),
                        "," => {}
                        _ => return Err(()),
                    }
                }
            }
            t if pyre!(r"\d+(?:\.\d+)?").is_fullmatch(t) => t.parse().map_err(|_| ()),
            t if xlsx_reference(t).is_some() => match self.cells(t)?.remove(0) {
                V::Empty => Ok(0.0),
                V::Num(n) => Ok(n),
                V::Text(_) => Err(()),
            },
            _ => Err(()),
        }
    }
    fn term(&mut self) -> Result<f64, ()> {
        let mut v = self.atom()?;
        while matches!(self.peek(), Some("*" | "/")) {
            if self.take()? == "*" {
                v *= self.atom()?;
            } else {
                let d = self.atom()?;
                if d == 0.0 {
                    return Err(());
                }
                v /= d;
            }
        }
        Ok(v)
    }
    fn expr(&mut self) -> Result<f64, ()> {
        let mut v = self.term()?;
        while matches!(self.peek(), Some("+" | "-")) {
            if self.take()? == "+" {
                v += self.term()?;
            } else {
                v -= self.term()?;
            }
        }
        Ok(v)
    }
}

/// The value of a formula made of numbers, cell references, + - * / ( ) and SUM(...); `None` for
/// anything else (Excel computes it on opening: fullCalcOnLoad). `Err` when a reference is circular.
pub fn xlsx_evaluate(formula: &str, value_of: &mut dyn FnMut(usize, usize) -> Result<V, ()>) -> Option<f64> {
    let upper = formula.to_uppercase();
    let tokens: Vec<String> = pyre!(r"\$?[A-Z]{1,3}\$?\d+:\$?[A-Z]{1,3}\$?\d+|\$?[A-Z]{1,3}\$?\d+|SUM|\d+(?:\.\d+)?|[-+*/(),]|\S")
        .finditer(&upper)
        .iter()
        .map(|m| m.as_str().to_string())
        .collect();
    if tokens.len() > 256 {
        return None;
    }
    let mut e = Eval { tokens, at: 0, value_of };
    let v = e.expr().ok()?;
    // g15 rounds at serialization; fixed decimal rounding here lost small values.
    (e.at == e.tokens.len() && v.is_finite()).then_some(v)
}

#[derive(Clone, Debug, Default)]
pub struct Cell {
    pub text: String,
    pub value: Option<f64>,
    pub format: Option<String>,
    pub formula: Option<String>,
    pub bold: bool,
}

fn total_words(text: &str) -> bool {
    pyre!(r"\b(tot|total[ei]?|totals|subtotal|sum|somma|gesamt)\b", I).is_search(text)
}

fn same(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() <= 1e-9 * 1f64.max(a.abs()).max(b.abs()),
        _ => false,
    }
}

/// Each cell typed; typed totals become sums.
pub fn xlsx_cells(rows: &[Vec<String>]) -> Vec<Vec<Cell>> {
    typed_cells(rows, true)
}

fn typed_cells(rows: &[Vec<String>], markdown: bool) -> Vec<Vec<Cell>> {
    let mut grid: Vec<Vec<Cell>> = rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|raw| {
                    // Markdown emphasis may wrap a formula in a table. In CSV the marks
                    // are data and must never turn a literal into an executable cell.
                    let (text, bold) = if markdown && !raw.starts_with('=') {
                        let runs = md_runs(raw);
                        let bold = !runs.is_empty() && runs.iter().filter(|r| !r.text.trim().is_empty()).all(|r| r.bold);
                        (plain(&runs).trim().to_string(), bold)
                    } else {
                        (raw.clone(), false)
                    };
                    let mut cell = Cell { text: text.clone(), bold, ..Cell::default() };
                    if text.chars().count() > 1 && text.starts_with('=') {
                        cell.formula = Some(xlsx_formula(&text));
                    } else if let Some((v, f)) = (!text.is_empty()).then(|| xlsx_number(&text)).flatten() {
                        cell.value = Some(v);
                        cell.format = Some(f);
                    }
                    cell
                })
                .collect()
        })
        .collect();
    let width = grid.iter().map(Vec::len).max().unwrap_or(0);
    for row in &mut grid {
        row.resize_with(width, Cell::default);
    }
    let number = |g: &Vec<Vec<Cell>>, r: usize, c: usize| if g[r][c].formula.is_none() { g[r][c].value } else { None };
    // A total column: on every data row, the sum of the numbers from the row's first number up to it.
    for c in 0..width {
        let mut spans: Option<Vec<(usize, usize)>> = Some(Vec::new());
        for r in 1..grid.len() {
            let Some(here) = number(&grid, r, c) else { continue };
            let first = (0..c).find(|&k| number(&grid, r, k).is_some());
            let ok = first.is_some_and(|f| c - f >= 2 && (f..c).all(|k| number(&grid, r, k).is_some()) && same(Some((f..c).map(|k| number(&grid, r, k).unwrap_or(0.0)).sum()), Some(here)));
            if !ok {
                spans = None;
                break;
            }
            if let (Some(s), Some(f)) = (spans.as_mut(), first) {
                s.push((r, f));
            }
        }
        if let Some(spans) = spans.filter(|s| s.len() >= 2) {
            for (r, first) in spans {
                grid[r][c].formula = Some(format!("SUM({}{}:{}{})", column_name(first), r + 1, column_name(c - 1), r + 1));
            }
        }
    }
    // A total row: the last row, named a total (or all bold), each of its numbers the sum above it.
    if grid.len() >= 4 {
        let last = grid.len() - 1;
        let columns: Vec<usize> = (0..width).filter(|&c| grid[last][c].value.is_some()).collect();
        let sums: HashMap<usize, Option<f64>> = columns
            .iter()
            .map(|&c| {
                let above: Vec<f64> = (1..last).filter_map(|r| grid[r][c].value).collect();
                (c, (above.len() >= 2).then(|| above.iter().sum()))
            })
            .collect();
        let label: Vec<&str> = grid[last].iter().filter(|cell| cell.value.is_none()).map(|cell| cell.text.as_str()).collect();
        let named = grid[last].iter().filter(|cell| !cell.text.is_empty()).all(|cell| cell.bold) || total_words(&label.join(" "));
        if !columns.is_empty() && named && columns.iter().all(|&c| same(sums[&c], grid[last][c].value)) {
            for &c in &columns {
                grid[last][c].formula = Some(format!("SUM({0}2:{0}{1})", column_name(c), last));
                if grid[last][c].format.is_none() {
                    grid[last][c].format = (1..last).find_map(|r| grid[r][c].format.clone());
                }
            }
        }
    }
    // Computed values of the formulas, a formula's own references first.
    let mut done: HashMap<(usize, usize), Option<f64>> = HashMap::new();
    for r in 0..grid.len() {
        for c in 0..width {
            if grid[r][c].formula.is_none() {
                continue;
            }
            let mut busy = HashSet::new();
            let value = value_of(&grid, &mut done, &mut busy, r, c).ok().and_then(|v| if let V::Num(n) = v { Some(n) } else { None });
            grid[r][c].value = value;
            if grid[r][c].format.is_none() {
                let formula = grid[r][c].formula.clone().unwrap_or_default();
                let formats: HashSet<String> = pyre!(r"\$?[A-Z]{1,3}\$?\d+")
                    .finditer(&formula)
                    .iter()
                    .filter_map(|m| xlsx_reference(m.as_str()))
                    .filter(|&(k, j)| k < grid.len() && j < width)
                    .filter_map(|(k, j)| grid[k][j].format.clone())
                    .filter(|f| f != "int")
                    .collect();
                if formats.len() == 1 {
                    grid[r][c].format = formats.into_iter().next();
                }
            }
        }
    }
    grid
}

fn value_of(grid: &[Vec<Cell>], done: &mut HashMap<(usize, usize), Option<f64>>, busy: &mut HashSet<(usize, usize)>, r: usize, c: usize) -> Result<V, ()> {
    let Some(cell) = grid.get(r).and_then(|row| row.get(c)) else { return Ok(V::Empty) };
    let Some(formula) = &cell.formula else {
        return Ok(match (cell.value, cell.text.is_empty()) {
            (Some(v), _) => V::Num(v),
            (None, false) => V::Text(cell.text.clone()),
            (None, true) => V::Empty,
        });
    };
    if busy.len() >= 64 || busy.contains(&(r, c)) {
        return Err(());
    }
    if !done.contains_key(&(r, c)) {
        busy.insert((r, c));
        let v = {
            let mut inner = |rr: usize, cc: usize| value_of(grid, done, busy, rr, cc);
            xlsx_evaluate(formula, &mut inner)
        };
        busy.remove(&(r, c));
        done.insert((r, c), v);
    }
    // A formula Excel must calculate is not a blank input to another formula.
    done[&(r, c)].map(V::Num).ok_or(())
}

/// A valid, unique Excel sheet name (31 characters, no []:*?/\) cut at a word.
pub fn sheet_name(text: &str, taken: &mut HashSet<String>) -> String {
    let cleaned = pyre!(r"[\[\]:*?/\\]").sub(" ", text, 0);
    let first = cleaned.split(" (").next().unwrap_or("").to_string();
    let mut name = pyre!(r"\s+").sub(" ", &first, 0).trim_matches(|c| c == ' ' || c == '\'').to_string();
    if name.chars().count() > 31 {
        let head: String = name.chars().take(32).collect();
        let cut = head.rsplit_once(' ').map_or(head.as_str(), |(a, _)| a).trim_end_matches(|c| " —–-,;".contains(c)).to_string();
        let cut = if cut.is_empty() { name.clone() } else { cut };
        name = cut.chars().take(31).collect();
    }
    let base = if name.is_empty() { "Sheet".to_string() } else { name.clone() };
    if name.is_empty() {
        name = base.clone();
    }
    let mut number = 2;
    while taken.contains(&name.to_lowercase()) {
        let suffix = format!(" ({number})");
        name = format!("{}{suffix}", base.chars().take(31 - suffix.chars().count()).collect::<String>());
        number += 1;
    }
    taken.insert(name.to_lowercase());
    name
}

/// Detect a delimited table before looking for Markdown inside quoted records.
/// Count logical records so an embedded newline does not change the dialect.
pub(crate) fn delimited_table(source: &str) -> Option<Vec<Vec<String>>> {
    let source = source.trim_start_matches('\u{feff}');
    let header = source.lines().next()?.trim();
    if header.starts_with('|') || header.starts_with("# ") {
        return None;
    }
    for sep in [';', '\t', ',', '|'] {
        if !header.contains(sep) {
            continue;
        }
        let dialect = pycompat::csv::Dialect::with_delimiter(sep);
        let Ok(rows) = pycompat::csv::read_all(source, &dialect) else { continue };
        let Some(first) = rows.first().filter(|r| r.len() > 1) else { continue };
        let sample = rows.iter().skip(1).filter(|r| !r.is_empty()).take(50);
        let count = sample.clone().count();
        if count > 0 && sample.filter(|r| r.len() == first.len()).count() * 5 >= count * 4 {
            return Some(rows);
        }
    }
    None
}

type Sheet = (Option<String>, Vec<Vec<String>>, Vec<String>);

/// One sheet per Markdown table, named by the heading above it; the section's other lines are kept
/// under the table. Content with no Markdown table is CSV rows.
pub fn xlsx_sheets(text: &str) -> Vec<Sheet> {
    sheets_from_text(text).0
}

fn sheets_from_text(text: &str) -> (Vec<Sheet>, bool) {
    if let Some(rows) = delimited_table(text) {
        return (vec![(None, rows, Vec::new())], false);
    }
    let mut sheets: Vec<Sheet> = Vec::new();
    let mut heading: Option<String> = None;
    for block in md_document(text) {
        match block {
            Doc::Heading(_, runs) => {
                let h = plain(&runs).trim().to_string();
                if !h.is_empty() {
                    heading = Some(h);
                }
            }
            Doc::Table(rows, _) => sheets.push((heading.take(), rows, Vec::new())),
            Doc::Lines(lines) => {
                if let Some(last) = sheets.last_mut() {
                    last.2.extend(lines.iter().map(|runs| plain(runs)));
                }
            }
            _ => {}
        }
    }
    if !sheets.is_empty() {
        return (sheets, true);
    }
    let source = if text.trim().is_empty() { "" } else { text };
    let mut rows = pycompat::csv::read_all(source, &pycompat::csv::Dialect::default()).unwrap_or_default();
    if rows.is_empty() {
        rows = vec![vec![String::new()]];
    }
    (vec![(None, rows, Vec::new())], false)
}

/// Python's `format(value, ".15g")`.
pub fn g15(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let sci = format!("{v:.14e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if !(-4..15).contains(&exp) {
        let m = mantissa.trim_end_matches('0').trim_end_matches('.');
        return format!("{m}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs());
    }
    let decimals = (14 - exp).max(0) as usize;
    let fixed = format!("{v:.decimals$}");
    if fixed.contains('.') {
        fixed.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        fixed
    }
}

/// Characters of Python's `format(value, ",.2f")`.
fn shown_len(v: f64) -> usize {
    let fixed = format!("{:.2}", v.abs());
    let whole = fixed.split('.').next().unwrap_or("").len();
    fixed.len() + (whole.saturating_sub(1)) / 3 + usize::from(v < 0.0)
}

struct Styles {
    /// (bold, number format id, fill) in order of first use.
    xfs: Vec<(bool, u32, u32)>,
    custom: Vec<String>,
}

impl Styles {
    fn style(&mut self, bold: bool, shape: Option<&str>, fill: u32) -> usize {
        let number = match shape {
            None => 0,
            Some(s) => builtin(s).unwrap_or_else(|| {
                let at = self.custom.iter().position(|c| c == s).unwrap_or_else(|| {
                    self.custom.push(s.to_string());
                    self.custom.len() - 1
                });
                164 + at as u32
            }),
        };
        let key = (bold, number, fill);
        self.xfs.iter().position(|x| *x == key).unwrap_or_else(|| {
            self.xfs.push(key);
            self.xfs.len() - 1
        })
    }
}

fn attr(text: &str) -> String {
    xml_escape(text).replace('"', "&quot;")
}

pub fn xlsx_bytes(text: &str, title: &str) -> Vec<u8> {
    let mut styles = Styles { xfs: vec![(false, 0, 0)], custom: Vec::new() };
    let mut taken = HashSet::new();
    let mut sheets: Vec<(String, String)> = Vec::new();
    let default = if earendel_i18n::english() { "Sheet" } else { "Foglio" };
    let (tables, markdown) = sheets_from_text(text);
    for (index, (heading, rows, notes)) in tables.into_iter().enumerate() {
        let index = index + 1;
        let grid = typed_cells(&rows, markdown);
        // Prefer the workbook title, then a descriptive column header for anonymous workbooks.
        let header = rows.first().and_then(|r| r.first()).cloned().unwrap_or_default();
        let label = [title, header.as_str()].into_iter().find(|s| pyre!(r"[^\W\d_]{2}").is_search(s)).unwrap_or("");
        let wanted = heading.clone().filter(|h| !h.is_empty()).or_else(|| (!label.is_empty()).then(|| label.to_string())).unwrap_or_else(|| format!("{default}{index}"));
        let name = sheet_name(&wanted, &mut taken);
        let mut sheet_rows: Vec<String> = Vec::new();
        let mut widths: BTreeMap<usize, f64> = BTreeMap::new();
        let mut header_formats: HashMap<usize, String> = HashMap::new();
        for (c, cell) in grid.first().map(|r| r.as_slice()).unwrap_or(&[]).iter().enumerate() {
            let label = &cell.text;
            if let Some(unit) = pyre!(r"€|\$|£|\b(?:EUR|USD|GBP|CHF)\b", I).search(label) {
                if let Some(sign) = currency(unit.as_str()) {
                    header_formats.insert(c, format!("#,##0.00 \"{sign}\""));
                }
            } else if label.contains('%') || pyre!(r"\b(?:percent(?:age)?|percentuale)\b", I).is_search(label) {
                // Raw points (25, 1) and fractional rates (0.25, 0.01) each keep a consistent display.
                let points = grid[1..].iter().any(|row| {
                    row[c].formula.is_none() && matches!(row[c].format.as_deref(), Some("int" | "decimal2" | "thousands")) && row[c].value.is_some_and(|v| v.abs() > 1.0)
                });
                header_formats.insert(c, if points { "0.00\"%\"".into() } else { "percent2".into() });
            } else if pyre!(r"date|data", I).is_fullmatch(label.trim()) {
                header_formats.insert(c, "yyyy-mm-dd".into());
            }
        }
        for (r, row) in grid.iter().enumerate() {
            let row_label = row.first().map(|c| c.text.trim_matches(|ch| ch == ' ' || ch == ':').to_string()).unwrap_or_default();
            let total = pyre!(r"\b(tot|total[ei]?|totals|subtotal|sum|somma|gesamt)\b", I).is_fullmatch(&row_label)
                || ["grand total", "totale generale"].contains(&row_label.to_lowercase().as_str());
            let fill = if r == 0 {
                2
            } else if total {
                3
            } else {
                0
            };
            let mut cells = String::new();
            for (c, cell) in row.iter().enumerate() {
                let reference = format!("{}{}", column_name(c), r + 1);
                let bold = cell.bold || fill > 0;
                if cell.text.is_empty() {
                    if fill > 0 {
                        cells.push_str(&format!(r#"<c r="{reference}" s="{}"/>"#, styles.style(true, None, fill)));
                    }
                    continue;
                }
                let mut shape = cell.format.clone();
                if r > 0 && header_formats.contains_key(&c) && matches!(shape.as_deref(), None | Some("int" | "thousands" | "decimal2")) {
                    shape = header_formats.get(&c).cloned();
                }
                let s = styles.style(bold, if r > 0 { shape.as_deref() } else { None }, fill);
                let mut shown = cell.text.chars().count();
                if let Some(formula) = &cell.formula {
                    let value = cell.value.map(|v| format!("<v>{}</v>", g15(v))).unwrap_or_default();
                    cells.push_str(&format!(r#"<c r="{reference}" s="{s}"><f>{}</f>{value}</c>"#, xml_escape(formula)));
                    if let Some(v) = cell.value {
                        shown = shown_len(v);
                    }
                } else if let (Some(v), true) = (cell.value, r > 0) {
                    cells.push_str(&format!(r#"<c r="{reference}" s="{s}"><v>{}</v></c>"#, g15(v)));
                } else {
                    cells.push_str(&format!(r#"<c r="{reference}" s="{s}" t="inlineStr"><is><t>{}</t></is></c>"#, xml_escape(&cell.text)));
                }
                let w = shown as f64 * if bold { 1.1 } else { 1.0 };
                let entry = widths.entry(c).or_insert(0.0);
                *entry = entry.max(w);
            }
            sheet_rows.push(format!(r#"<row r="{}">{cells}</row>"#, r + 1));
        }
        for (offset, note) in notes.iter().enumerate() {
            let at = grid.len() + 2 + offset;
            sheet_rows.push(format!(r#"<row r="{at}"><c r="A{at}" t="inlineStr"><is><t>{}</t></is></c></row>"#, xml_escape(note)));
        }
        let last_row = grid.len() + if notes.is_empty() { 0 } else { notes.len() + 1 };
        let cols: String = widths.iter().map(|(c, w)| format!(r#"<col min="{0}" max="{0}" width="{1:.1}" customWidth="1"/>"#, c + 1, (w + 2.5).clamp(8.0, 60.0))).collect();
        let frozen = if grid.len() > 1 {
            r#"<sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/><selection pane="bottomLeft" activeCell="A2" sqref="A2"/></sheetView></sheetViews>"#
        } else {
            r#"<sheetViews><sheetView workbookViewId="0"/></sheetViews>"#
        };
        let first_width = grid.first().map_or(0, Vec::len).max(1);
        let cols = if cols.is_empty() { String::new() } else { format!("<cols>{cols}</cols>") };
        sheets.push((
            name,
            format!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetPr><pageSetUpPr fitToPage="1"/></sheetPr><dimension ref="A1:{}{}"/>{frozen}<sheetFormatPr defaultRowHeight="15"/>{cols}<sheetData>{}</sheetData><pageSetup fitToWidth="1" fitToHeight="0"/></worksheet>"#,
                column_name(first_width - 1),
                last_row.max(1),
                sheet_rows.concat()
            ),
        ));
    }
    let n = sheets.len();
    let overrides: String = (1..=n)
        .map(|i| format!(r#"<Override PartName="/xl/worksheets/sheet{i}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#))
        .collect();
    let content_types = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>{overrides}<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#
    );
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;
    let listed: String = sheets.iter().enumerate().map(|(i, (name, _))| format!(r#"<sheet name="{}" sheetId="{}" r:id="rId{}"/>"#, attr(name), i + 1, i + 1)).collect();
    let workbook = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>{listed}</sheets><calcPr calcId="191029" fullCalcOnLoad="1"/></workbook>"#
    );
    let links: String = (1..=n)
        .map(|i| format!(r#"<Relationship Id="rId{i}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{i}.xml"/>"#))
        .collect();
    let workbook_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{links}<Relationship Id="rId{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#,
        n + 1
    );
    let formats: String = styles.custom.iter().enumerate().map(|(i, code)| format!(r#"<numFmt numFmtId="{}" formatCode="{}"/>"#, 164 + i, attr(code))).collect();
    let xfs: String = styles
        .xfs
        .iter()
        .map(|(bold, number, fill)| {
            format!(
                r#"<xf numFmtId="{number}" fontId="{}" fillId="{fill}" applyFill="{}" borderId="0" xfId="0"{}{}/>"#,
                u8::from(*bold),
                u8::from(*fill > 0),
                if *number > 0 { r#" applyNumberFormat="1""# } else { "" },
                if *bold { r#" applyFont="1""# } else { "" }
            )
        })
        .collect();
    let numfmts = if styles.custom.is_empty() { String::new() } else { format!(r#"<numFmts count="{}">{formats}</numFmts>"#, styles.custom.len()) };
    let stylesheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">{numfmts}<fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts><fills count="4"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFCDDFE7"/></patternFill></fill><fill><patternFill patternType="solid"><fgColor rgb="FFE4ECEF"/></patternFill></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="{}">{xfs}</cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#,
        styles.xfs.len()
    );
    let mut parts: Vec<(String, String)> = vec![
        ("[Content_Types].xml".into(), content_types),
        ("_rels/.rels".into(), root_rels.to_string()),
        ("xl/workbook.xml".into(), workbook),
        ("xl/_rels/workbook.xml.rels".into(), workbook_rels),
        ("xl/styles.xml".into(), stylesheet),
    ];
    for (i, (_, xml)) in sheets.into_iter().enumerate() {
        parts.push((format!("xl/worksheets/sheet{}.xml", i + 1), xml));
    }
    let refs: Vec<(&str, String)> = parts.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    zip_bytes(&refs)
}
