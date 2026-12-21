//! The answer's last step before it is saved (port of `scripts/earendel_tabular.py` readings,
//! figures_in, remember_figures, remember_result, remember_warning, unverified, guarded_answer and
//! weekday_note, and of the outlet of `scripts/context_budget.py` 1460-1500: connector_notes, the
//! table guard, the weekday note, the calculator's value).
//!
//! An answer about an attached table quotes only figures a query, the card or the exact figures gave
//! (live final28h: invented client totals). Python kept what each chat's queries answered in memory
//! (`TABLE_CHATS`); here the caller hands over the conversation's `query_table` calls and what the
//! inlet saw this turn, and [`Chat::of`] builds the same state from them.

use crate::context::{self, Chosen, Shown};
use earendel_i18n::{english, render, tr};
use pycompat::pyre;
use pycompat::re::{escape, Re, A, I};
use serde_json::Value;
use std::collections::BTreeSet;

/// A turn with a table whose answer quotes figures no query gave, because none answered: the answer is
/// kept (a picture or the text may have given them) and the figures are named after it (A8, 0.6.0-rc.1).
pub const NOT_QUERIED_NOTE: &str = "Attenzione: la tabella allegata non è stata interrogata, quindi queste cifre non vengono da lei e vanno verificate: {}.";
pub const UNVERIFIED_NOTE: &str = "Attenzione: queste cifre non vengono da una query sulla tabella e vanno verificate: {}.";
const WARNING_NOTE: &str = "_Attenzione: {}._";
const CALENDAR_NOTE: &str = "_Attenzione al calendario: {}._";
const WRONG_DAY: &str = "{} è {}, non {}";

// The figures (earendel_tabular.NUMBER, NOT_A_FIGURE, ROWS_COUNT).
fn number() -> &'static Re {
    pyre!("(?<![\\w/:-])[-+]?\\d[\\d.,\u{a0}\u{202f}]*(?<=\\d)(?![\\w/:]|\\s?%)")
}

fn not_a_figure() -> &'static Re {
    pyre!(r"^(?:19|20)\d{2}$")
}

fn rows_count() -> &'static Re {
    pyre!(r"\((\d+) rows?\)")
}

const CURRENCY_CODES: [&str; 12] = ["EUR", "USD", "GBP", "CHF", "JPY", "CNY", "CAD", "AUD", "SEK", "NOK", "DKK", "PLN"];
const SYMBOLS: [(&str, &str); 12] = [
    ("€", "EUR"), ("eur", "EUR"), ("euro", "EUR"), ("$", "USD"), ("usd", "USD"), ("dollari", "USD"), ("dollaro", "USD"), ("£", "GBP"),
    ("gbp", "GBP"), ("sterline", "GBP"), ("chf", "CHF"), ("franchi", "CHF"),
];

fn symbol_near() -> &'static Re {
    pyre!(r"^\s{0,2}(€|\$|£|eur|euro|usd|dollari|dollaro|gbp|sterline|chf|franchi)\b|(€|\$|£)\s{0,2}$", I)
}

fn aggregate() -> &'static Re {
    pyre!(r"\b(group\s+by|sum|avg|count|min|max|median)\b", I)
}

fn row_words() -> &'static Re {
    pyre!(r"\b(fattur\w*|document\w*|riga|righe|movimento|movimenti|invoice\w*|row|rows|singol\w*)\b", I)
}

fn sentence_end() -> &'static Re {
    pyre!(r"(?<=[.!?;:])\s+(?=[A-ZÀ-Ý*_\-|])|\n")
}

fn limit() -> &'static Re {
    pyre!(r"\blimit\s+(\d+)", I)
}

/// `str.casefold()` for the names compared here (as search::fold).
fn fold(text: &str) -> String {
    text.to_lowercase().replace('ß', "ss")
}

/// Python's `int()` of a run of (Unicode) digits.
fn int_of(digits: &str) -> Option<i128> {
    let mut n: i128 = 0;
    for c in digits.chars() {
        n = n.checked_mul(10)?.checked_add(pycompat::decimal::digit_value(c)? as i128)?;
    }
    Some(n)
}

/// What the inlet saw this turn (`context::build`): whether the turn carries a table (a card, a small
/// table's figures or one that could not be prepared), and the texts whose figures the answer may quote.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableTurn {
    pub on: bool,
    pub figures: Vec<String>,
}

impl TableTurn {
    /// context_budget.py 1388-1393: each card's text and the figures note.
    pub fn of(chosen: &Chosen) -> TableTurn {
        let mut figures: Vec<String> = chosen
            .shown
            .iter()
            .filter_map(|s| match s {
                Shown::Card(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        figures.extend(context::figures_note(&chosen.tables));
        TableTurn { on: chosen.cards > 0 || !chosen.tables.is_empty() || chosen.unprepared > 0, figures }
    }
}

/// One `query_table` call of the conversation, oldest first: its `sql` (None for the card), the JSON
/// the tool answered, and whether this turn made it (a mixed-currency warning is relayed once).
#[derive(Debug, Clone, Copy)]
pub struct Query<'a> {
    pub sql: Option<&'a str>,
    pub answer: &'a Value,
    pub this_turn: bool,
}

/// Everything the last step reads.
pub struct Outlet<'a> {
    /// The model's answer as streamed.
    pub answer: &'a str,
    /// The person's last message.
    pub question: &'a str,
    pub table: &'a TableTurn,
    pub queries: &'a [Query<'a>],
    /// The person's date (year, month, day), for the weekday check.
    pub today: (i32, u32, u32),
    /// The connectors the chat cannot use yet (`Connectors::chat_state`); Null for none.
    pub connectors: &'a Value,
    /// The calculator's verified value for the question (`reasoning::choose`: a calculation's `shown`).
    pub calculated: Option<&'a str>,
}

/// A number kept exactly: `n / d`, reduced, `d > 0`. A mean is kept exact where Python divides to
/// 28 digits: both round alike to the two decimals an answer writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Num {
    n: i128,
    d: i128,
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.abs()
}

impl Num {
    fn new(n: i128, d: i128) -> Option<Num> {
        if d == 0 {
            return None;
        }
        let g = gcd(n, d).max(1);
        let (n, d) = (n / g, d / g);
        Some(if d < 0 { Num { n: n.checked_neg()?, d: d.checked_neg()? } } else { Num { n, d } })
    }

    /// `Decimal(text)` as Python reads it; None for what it does not take or is not finite.
    pub fn parse(text: &str) -> Option<Num> {
        let value = pycompat::decimal::Decimal::parse(text).filter(|v| v.is_finite())?;
        let fixed = value.to_fixed();
        let (negative, digits) = match fixed.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, fixed.as_str()),
        };
        let (whole, frac) = digits.split_once('.').unwrap_or((digits, ""));
        let n = int_of(&format!("{whole}{frac}"))?;
        let d = 10i128.checked_pow(frac.len() as u32)?;
        Num::new(if negative { -n } else { n }, d)
    }

    /// `abs(v) >= 100 or v != v.to_integral_value()`: a figure, not a small count.
    fn is_figure(self) -> bool {
        self.d != 1 || self.n.unsigned_abs() >= 100
    }

    fn over(self, count: i128) -> Option<Num> {
        Num::new(self.n, self.d.checked_mul(count)?)
    }

    /// `quantize(Decimal(10 ** -places), rounding=ROUND_HALF_UP)`.
    fn rounded(self, places: u32) -> Option<Num> {
        let scale = 10i128.checked_pow(places)?;
        let twice = self.n.unsigned_abs().checked_mul(scale as u128)?.checked_mul(2)?.checked_add(self.d as u128)?;
        let q = i128::try_from(twice / (2 * self.d as u128)).ok()?;
        Num::new(if self.n < 0 { -q } else { q }, scale)
    }
}

/// The values a written number may mean: «1.234» is 1234 in Italian and 1.234 in English.
pub fn readings(token: &str) -> Vec<Num> {
    let raw: String = token.chars().filter(|c| *c != '\u{a0}' && *c != '\u{202f}').collect();
    let raw = raw.trim_matches('+');
    let mut candidates: Vec<String> = Vec::new();
    if raw.contains(',') && raw.contains('.') {
        let (mark, thousands) = if raw.rfind(',') > raw.rfind('.') { (',', '.') } else { ('.', ',') };
        candidates.push(raw.replace(thousands, "").replace(mark, "."));
    } else if raw.contains(',') {
        candidates.push(raw.replace('.', "").replace(',', "."));
        if pyre!(r"-?\d{1,3}(?:,\d{3})+").is_fullmatch(raw) {
            candidates.push(raw.replace(',', ""));
        }
    } else if raw.contains('.') {
        candidates.push(raw.to_string());
        if pyre!(r"-?\d{1,3}(?:\.\d{3})+").is_fullmatch(raw) {
            candidates.push(raw.replace('.', ""));
        }
    } else {
        candidates.push(raw.to_string());
    }
    let mut values: Vec<Num> = Vec::new();
    for value in candidates.iter().filter_map(|c| Num::parse(c)) {
        if !values.contains(&value) {
            values.push(value);
        }
    }
    values
}

fn token_of<'t>(m: &pycompat::re::Match<'t>) -> &'t str {
    m.as_str().trim_end_matches(['.', ','])
}

/// (token, values) of the figures in `text`, first seen first: numbers of at least 100 or with
/// decimals; years, dates, times, percentages and small counts are not figures.
pub fn figures_in(text: &str) -> Vec<(String, Vec<Num>)> {
    let mut found: Vec<(String, Vec<Num>)> = Vec::new();
    for m in number().finditer(text) {
        let token = token_of(&m);
        if not_a_figure().is_match(token) {
            continue;
        }
        let values = readings(token);
        if values.iter().any(|v| v.is_figure()) {
            match found.iter_mut().find(|(t, _)| t == token) {
                Some(entry) => entry.1 = values,
                None => found.push((token.to_string(), values)),
            }
        }
    }
    found
}

/// A JSON cell as `Decimal(str(cell))` reads it (numbers and text; not booleans).
fn cell_number(cell: &Value) -> Option<Num> {
    match cell {
        Value::Number(n) => Num::parse(&n.to_string()),
        Value::String(s) => Num::parse(s),
        _ => None,
    }
}

/// The means a verified sum over its verified row count gives (live H-009: monthly means refused):
/// in the figures note, each sum before «(N rows)» of the same item; in a query's JSON rows, each
/// number of a row over a positive whole number of the same row.
fn means(text: &str) -> Vec<Num> {
    let mut means = Vec::new();
    for item in pyre!(r"[;\n]").split_str(text, 0) {
        let Some(count) = rows_count().search(&item) else { continue };
        let Some(n) = count.group(1).and_then(int_of).filter(|n| *n > 0) else { continue };
        for m in number().finditer(&item[..count.start()]) {
            means.extend(readings(token_of(&m)).into_iter().filter_map(|v| v.over(n)));
        }
    }
    let rows: Value = if pycompat::text::lstrip(text).starts_with('[') { serde_json::from_str(text).unwrap_or(Value::Null) } else { Value::Null };
    for row in rows.as_array().into_iter().flatten() {
        let Some(row) = row.as_array() else { continue };
        let numbers: Vec<Option<Num>> = row.iter().map(cell_number).collect();
        for (i, count) in numbers.iter().enumerate() {
            let Some(count) = count.filter(|c| c.d == 1 && c.n > 0) else { continue };
            means.extend(numbers.iter().enumerate().filter(|(j, _)| *j != i).filter_map(|(_, v)| v.and_then(|v| v.over(count.n))));
        }
    }
    means
}

#[derive(Debug, Clone)]
struct Kept {
    sql: String,
    grouped: bool,
    rows: Vec<Vec<Value>>,
    /// Each row's numbers (`_cell_values` of its cells) and folded text cells, read once.
    values: Vec<BTreeSet<Num>>,
    names: Vec<BTreeSet<String>>,
}

/// One chat's figures, as `TABLE_CHATS[chat_id]` kept them.
#[derive(Debug, Clone, Default)]
pub struct Chat {
    on: bool,
    figures: BTreeSet<Num>,
    results: usize,
    rows: Vec<Kept>,
    warnings: Vec<String>,
}

/// `_matches`: the value itself, or it rounded half up to units, tenths or hundredths.
fn matches(value: Num, allowed: &BTreeSet<Num>) -> bool {
    allowed.iter().any(|known| *known == value || (0..3).any(|places| known.rounded(places) == Some(value)))
}

/// `NUMBER.fullmatch(text)`. A match starts with a digit, or a sign and a digit: anything else is
/// answered without the pattern, which would scan a long notes cell to its end.
fn is_number(text: &str) -> bool {
    let mut chars = text.chars();
    let first = match chars.next() {
        Some('-' | '+') => chars.next(),
        other => other,
    };
    first.is_some_and(pycompat::text::is_decimal) && number().is_fullmatch(text)
}

/// `re.fullmatch(r'[\d/.: -]+', cell)`: a date, a time or a code of digits.
fn digits_only(cell: &str) -> bool {
    !cell.is_empty() && cell.chars().all(|c| "/.: -".contains(c) || pycompat::text::is_decimal(c))
}

/// `_cell_values`: a text cell that is one number.
fn cell_values(cell: &Value) -> Vec<Num> {
    match cell {
        Value::String(s) if is_number(pycompat::text::strip(s)) => readings(s),
        _ => Vec::new(),
    }
}

fn texts(row: &[Value]) -> impl Iterator<Item = &str> {
    row.iter().filter_map(Value::as_str)
}

fn currency_of(result: &Kept, row: &[Value]) -> Option<String> {
    for cell in texts(row) {
        let code = pycompat::text::strip(cell).to_uppercase();
        if CURRENCY_CODES.contains(&code.as_str()) {
            return Some(code);
        }
    }
    let found: Vec<String> = pyre!(r"'(eur|usd|gbp|chf|jpy)'", I).finditer(&result.sql).iter().filter_map(|m| m.group(1).map(str::to_string)).collect();
    let kinds: BTreeSet<String> = found.iter().map(|f| f.to_lowercase()).collect();
    (kinds.len() == 1).then(|| found[0].to_uppercase())
}

impl Chat {
    /// `table_turn(chat_id, on)`.
    pub fn new(on: bool) -> Chat {
        Chat { on, ..Chat::default() }
    }

    /// The inlet's texts, then every query that answered (write_file_tool.py 386-393).
    pub fn of(table: &TableTurn, queries: &[Query]) -> Chat {
        let mut chat = Chat::new(table.on);
        for text in &table.figures {
            chat.remember_figures(text, false);
        }
        for query in queries {
            let answer = query.answer;
            if answer["ok"] != Value::Bool(true) {
                continue;
            }
            let sql = query.sql.map(pycompat::text::strip).unwrap_or("");
            let rows = match answer.get("rows") {
                Some(rows) => rows.clone(),
                None => Value::Array(vec![]),
            };
            let card = answer["card_text"].as_str().or(answer["card"].as_str()).unwrap_or("");
            chat.remember_figures(&(pycompat::json::dumps(&rows) + card), !sql.is_empty());
            if query.this_turn {
                if let Some(warning) = answer["warning"].as_str().filter(|w| !w.is_empty()) {
                    chat.remember_warning(warning);
                }
            }
            if !sql.is_empty() {
                let rows: Vec<Vec<Value>> = rows.as_array().into_iter().flatten().filter_map(|r| r.as_array().cloned()).collect();
                chat.remember_result(sql, &rows);
            }
        }
        chat
    }

    /// The numbers in `text` (a query result, a card, the figures note) may be quoted, and the means
    /// they give; `result` counts a query that answered.
    pub fn remember_figures(&mut self, text: &str, result: bool) {
        for m in number().finditer(text) {
            self.figures.extend(readings(token_of(&m)));
        }
        self.figures.extend(means(text));
        if result {
            self.results += 1;
        }
    }

    /// A query result kept with its rows, so a figure is checked against the row it came from.
    pub fn remember_result(&mut self, sql: &str, rows: &[Vec<Value>]) {
        let values = rows.iter().map(|row| row.iter().flat_map(cell_values).collect()).collect();
        let names = rows.iter().map(|row| texts(row).map(|c| fold(pycompat::text::strip(c))).collect()).collect();
        self.rows.push(Kept { sql: sql.to_string(), grouped: aggregate().is_search(sql), rows: rows.to_vec(), values, names });
        if self.rows.len() > 30 {
            self.rows.drain(..self.rows.len() - 30);
        }
    }

    /// A query result's warning (mixed currencies) the answer must relay.
    pub fn remember_warning(&mut self, warning: &str) {
        if !warning.is_empty() {
            self.warnings.push(warning.to_string());
        }
    }

    /// Text cells of the kept results: a client, an agent, a region (currencies are checked apart).
    fn labels(&self) -> Vec<String> {
        let mut labels: Vec<String> = Vec::new();
        for result in &self.rows {
            for row in &result.rows {
                for cell in texts(row) {
                    let label = pycompat::text::strip(cell);
                    if label.chars().count() >= 3
                        && !is_number(label)
                        && !CURRENCY_CODES.contains(&label.to_uppercase().as_str())
                        && !digits_only(cell)
                        && !labels.iter().any(|l| l == label)
                    {
                        labels.push(label.to_string());
                    }
                }
            }
        }
        labels
    }

    /// Whether `label` names exactly one row of the row-level `result`, which no LIMIT cut short, and
    /// no grouped result of the chat names it.
    fn own_row(&self, result: &Kept, label: &str) -> bool {
        let name = fold(label);
        if result.names.iter().filter(|names| names.contains(&name)).count() != 1 {
            return false;
        }
        if let Some(limit) = limit().search(&result.sql) {
            if limit.group(1).and_then(int_of).is_some_and(|n| result.rows.len() as i128 >= n) {
                return false;
            }
        }
        !self.rows.iter().any(|other| other.grouped && other.names.iter().any(|names| names.contains(&name)))
    }

    /// Whether a kept row holds the figure with the labels its sentence names, from a grouping (or a
    /// row-level result the sentence presents as a single document), in the currency it is written in.
    fn row_supports(&self, values: &[Num], labels_here: &[&String], symbol: Option<&str>, sentence: &str) -> bool {
        for result in &self.rows {
            for ((row, cells), names) in result.rows.iter().zip(&result.values).zip(&result.names) {
                if !values.iter().any(|v| matches(*v, cells)) {
                    continue;
                }
                if !labels_here.is_empty() && !labels_here.iter().all(|l| names.contains(&fold(l))) {
                    continue;
                }
                // A row-level result supports a labelled figure only as the item's own row: the label
                // names this one row of a result no LIMIT cut short, and no grouping gives that label a
                // figure. A label on several rows (a client's invoices) or with a grouped total needs
                // the grouping.
                if !labels_here.is_empty() && !result.grouped && !row_words().is_search(sentence) && !labels_here.iter().all(|l| self.own_row(result, l)) {
                    continue;
                }
                let currency = currency_of(result, row);
                if let (Some(symbol), Some(currency)) = (symbol, currency.as_deref()) {
                    if symbol != currency {
                        continue;
                    }
                }
                return true;
            }
        }
        false
    }

    /// None when the turn had no table; else (query results, the answer's figures not verified).
    ///
    /// A figure next to a label from a query result (a client, an agent, a region) is verified only
    /// by a row holding both, from a grouping (not single rows quoted as a client's total), and in the
    /// currency written next to it. Live final28k: single invoices quoted as clients' totals over 90
    /// days, a USD amount written with €.
    pub fn unverified(&self, answer: &str) -> Option<(usize, Vec<String>)> {
        if !self.on {
            return None;
        }
        let labels = self.labels();
        // Each label's pattern, built the first time a sentence is long enough to name it (a notes
        // cell of thousands of characters is a label no sentence can hold).
        let mut named: Vec<(&String, usize, Option<Re>)> = labels.iter().map(|l| (l, l.chars().count(), None)).collect();
        let mut wrong: Vec<String> = Vec::new();
        let mut start = 0;
        let mut spans: Vec<(usize, usize)> = Vec::new();
        for m in sentence_end().finditer(answer) {
            spans.push((start, m.start()));
            start = m.end();
        }
        spans.push((start, answer.len()));
        for (from, to) in spans {
            let sentence = &answer[from..to];
            // Character offsets, as Python counts them.
            let at = |byte: usize| sentence[..byte].chars().count();
            // Where each label is named («oak dowels» names «Oak dowel»).
            let length = sentence.chars().count();
            let spans_of: Vec<(&String, Vec<(usize, usize)>)> = named
                .iter_mut()
                .filter(|(_, chars, _)| *chars <= length)
                .map(|(l, _, re)| {
                    let re = re.get_or_insert_with(|| Re::compile(&format!(r"(?<!\w){}(?:e?s)?(?!\w)", escape(l)), I));
                    (*l, re.finditer(sentence).iter().map(|m| (at(m.start()), at(m.end()))).collect())
                })
                .collect();
            let here: Vec<&(&String, Vec<(usize, usize)>)> = spans_of.iter().filter(|(_, s)| !s.is_empty()).collect();
            let chars: Vec<char> = sentence.chars().collect();
            for m in number().finditer(sentence) {
                let token = token_of(&m);
                if not_a_figure().is_match(token) {
                    continue;
                }
                let values = readings(token);
                if !values.iter().any(|v| v.is_figure()) {
                    continue;
                }
                let (s, e) = (at(m.start()), at(m.end()));
                let after: String = chars[e..].iter().take(12).collect();
                let before: String = chars[s.saturating_sub(3)..s].iter().collect();
                let near = symbol_near().search(&after).or_else(|| symbol_near().search(&before));
                let symbol = near.and_then(|n| n.group(1).or(n.group(2))).and_then(|g| {
                    let g = g.to_lowercase();
                    SYMBOLS.iter().find(|(k, _)| *k == g).map(|(_, v)| *v)
                });
                // The label of this figure: one named right after it («120 oak dowels»); else the one
                // named nearest before it in its sentence; else the one nearest after it.
                let before_d: Vec<(&String, usize)> =
                    here.iter().filter_map(|(l, sp)| sp.iter().filter(|(_, end)| *end <= s).map(|(_, end)| s - end).min().map(|d| (*l, d))).collect();
                let after_d: Vec<(&String, usize)> =
                    here.iter().filter_map(|(l, sp)| sp.iter().filter(|(st, _)| *st >= e).map(|(st, _)| st - e).min().map(|d| (*l, d))).collect();
                let adjacent: Vec<(&String, usize)> =
                    after_d.iter().copied().filter(|(_, d)| chars[e..e + d].iter().all(|c| pycompat::text::is_space(*c))).collect();
                let distance = if !adjacent.is_empty() {
                    adjacent
                } else if !before_d.is_empty() {
                    before_d
                } else {
                    after_d
                };
                let nearest: Vec<&String> = distance.iter().min_by_key(|(_, d)| *d).map(|(l, _)| *l).into_iter().collect();
                if !self.rows.is_empty() && (!nearest.is_empty() || symbol.is_some()) {
                    if !self.row_supports(&values, &nearest, symbol, sentence) {
                        wrong.push(token.to_string());
                    }
                    continue;
                }
                if !values.iter().any(|v| matches(*v, &self.figures)) {
                    wrong.push(token.to_string());
                }
            }
        }
        let mut seen = Vec::new();
        wrong.retain(|w| if seen.contains(w) { false } else { seen.push(w.clone()); true });
        Some((self.results, wrong))
    }

    /// The numeric receipt for a delivered document. An amount may be a valid
    /// derivation; only report that it was absent in the table evidence. Do not
    /// apply the prose-only nearest-label rule to unrelated cells of a table.
    pub fn file_note(&self, content: &str) -> Option<String> {
        if !self.on {
            return None;
        }
        let normalized = content.replace('−', "-");
        let mut missing = Vec::new();
        for m in number().finditer(&normalized) {
            let token = token_of(&m);
            if token.len() > 48 || not_a_figure().is_match(token) || missing.contains(&token) {
                continue;
            }
            let values = readings(token);
            if values.iter().any(|v| v.is_figure()) && !values.iter().any(|v| matches(*v, &self.figures)) {
                missing.push(token);
                if missing.len() == 8 {
                    break;
                }
            }
        }
        if missing.is_empty() {
            return None;
        }
        let intro = earendel_i18n::pick(
            "Alcune cifre nel file non compaiono nei dati letti. Potrebbero essere calcoli derivati. Controlla in particolare",
            "Some figures in the file do not appear in the data read. They may be derived calculations. In particular, check",
        );
        Some(format!("_{intro} {}._", missing.join(", ")))
    }

    /// The answer as it may reach the person: unchanged when every figure is verified; else with a
    /// note naming the figures no query gave, saying so when no query answered at all (and the
    /// mixed-currency warning the answer forgot). The answer itself is never replaced: a figure may
    /// come from a picture or the text beside the table (A8, 0.6.0-rc.1).
    pub fn guarded_answer(&self, answer: &str) -> String {
        let Some((results, wrong)) = self.unverified(answer) else {
            return answer.to_string();
        };
        // The model's text stays byte for byte; a note is only appended after it.
        let mut out = answer.to_string();
        if !wrong.is_empty() {
            let shown = wrong.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
            let note = if results == 0 { tr(NOT_QUERIED_NOTE) } else { tr(UNVERIFIED_NOTE) };
            out.push_str(&format!("\n\n_{}_", render(note, &[&shown])));
        }
        // A sum over different currencies is named even when the answer forgot to (live final28i).
        if let Some(warning) = self.warnings.last() {
            if !answer.to_lowercase().contains("valut") {
                let first = warning.split(". ").next().unwrap_or_default();
                out.push_str("\n\n");
                out.push_str(&render(tr(WARNING_NOTE), &[&first]));
            }
        }
        out
    }
}

const WEEKDAYS: [&str; 7] = ["lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato", "domenica"];
const MONTH_NAMES: [&str; 12] = ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"];
const WEEKDAYS_EN: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTH_NAMES_EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

fn dated_weekday() -> &'static Re {
    pyre!(
        r"\b(luned[iì]|marted[iì]|mercoled[iì]|gioved[iì]|venerd[iì]|sabato|domenica)\s+(\d{1,2})\s+(gennaio|febbraio|marzo|aprile|maggio|giugno|luglio|agosto|settembre|ottobre|novembre|dicembre)(?:\s+(\d{4}))?",
        I
    )
}

fn dated_weekday_en() -> &'static Re {
    pyre!(
        r"\b(Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday),?\s+(\d{1,2})\s+(January|February|March|April|May|June|July|August|September|October|November|December)(?:,?\s+(\d{4}))?\b",
        I | A
    )
}

fn month_first_weekday_en() -> &'static Re {
    pyre!(
        r"\b(Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday),?\s+(January|February|March|April|May|June|July|August|September|October|November|December)\s+(\d{1,2})(?:,?\s+(\d{4}))?\b",
        I | A
    )
}

/// A date pattern: its days and months, the groups of the day and the month, Italian or not.
type DatePattern = (&'static Re, [&'static str; 7], [&'static str; 12], usize, usize, bool);

/// Monday 0 … Sunday 6 of a real date (`datetime.date(...).weekday()`), None for a date that is not.
fn weekday_of(year: i128, month: u32, day: i128) -> Option<usize> {
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || day < 1 {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let length = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month as usize - 1];
    if day > length {
        return None;
    }
    // Days from 1970-01-01 (a Thursday), H. Hinnant's days_from_civil.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = month as i128;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some((days + 3).rem_euclid(7) as usize)
}

/// A weekday that is not the date's, checked in either language and named in Earendel's; None when
/// every date is right.
pub fn weekday_note(answer: &str, today: (i32, u32, u32)) -> Option<String> {
    let english = english();
    let (out_days, out_months) = if english { (WEEKDAYS_EN, MONTH_NAMES_EN) } else { (WEEKDAYS, MONTH_NAMES) };
    let mut wrong: Vec<String> = Vec::new();
    let patterns: [DatePattern; 3] = [
        (dated_weekday(), WEEKDAYS, MONTH_NAMES, 2, 3, true),
        (dated_weekday_en(), WEEKDAYS_EN, MONTH_NAMES_EN, 2, 3, false),
        (month_first_weekday_en(), WEEKDAYS_EN, MONTH_NAMES_EN, 3, 2, false),
    ];
    for (pattern, days, months, day_group, month_group, italian) in patterns {
        for m in pattern.finditer(answer) {
            let mut weekday = fold(m.group(1).unwrap_or_default());
            if italian && weekday.ends_with("di") {
                weekday.pop();
                weekday.push('ì');
            }
            let Some(said) = days.iter().position(|d| fold(d) == weekday) else { continue };
            let Some(month) = months.iter().position(|n| fold(n) == fold(m.group(month_group).unwrap_or_default())) else { continue };
            let year = match m.group(4) {
                Some(y) => int_of(y),
                None => Some(today.0 as i128),
            };
            let (Some(year), Some(day)) = (year, m.group(day_group).and_then(int_of)) else { continue };
            let Some(actual) = weekday_of(year, month as u32 + 1, day) else { continue };
            if actual != said {
                let printed = if english { format!("{} {day}, {year}", out_months[month]) } else { format!("{day} {} {year}", out_months[month]) };
                wrong.push(render(tr(WRONG_DAY), &[&printed, &out_days[actual], &out_days[said]]));
            }
        }
    }
    (!wrong.is_empty()).then(|| render(tr(CALENDAR_NOTE), &[&wrong.join("; ")]))
}

/// What to do about each connector the question names that the chat cannot use yet ([] for none):
/// the host writes, for every connector not connected, the words that name it and one sentence in
/// both languages (`Connectors::chat_state`). Final22: with GitHub off, a question about a repository
/// went to the web search and nobody said a connector existed.
pub fn connector_notes(question: &str, state: &Value) -> Vec<String> {
    if question.is_empty() {
        return Vec::new();
    }
    let lower = question.to_lowercase();
    let said: BTreeSet<&str> = pyre!(r"[^\W_]+").finditer(&lower).iter().map(|m| m.as_str()).collect();
    let english = english();
    let mut notes: Vec<String> = Vec::new();
    for row in state["connectors"].as_array().into_iter().flatten() {
        let Some(how) = row["how"].as_str() else { continue };
        let how = match row["how_en"].as_str() {
            Some(en) if english && !en.is_empty() => en,
            _ => how,
        };
        let named = row["words"].as_array().into_iter().flatten().filter_map(Value::as_str).any(|w| said.contains(w));
        if named && !notes.iter().any(|n| n == how) {
            notes.push(how.to_string());
        }
    }
    notes
}

/// The answer to save: the connector notes, the table guard (which may replace the whole text with
/// the refusal), the weekday note, then the calculator's verified value in place of the answer,
/// never on a table turn (live H-008: a broken .xlsx's own answer was replaced).
pub fn outlet(o: &Outlet) -> String {
    let mut text = o.answer.to_string();
    let notes: Vec<String> = connector_notes(o.question, o.connectors).into_iter().filter(|n| !text.contains(n.as_str())).collect();
    if !notes.is_empty() {
        let added = notes.iter().map(|n| format!("_{n}_")).collect::<Vec<_>>().join("\n\n");
        text = if pycompat::text::strip(&text).is_empty() { added } else { format!("{}\n\n{added}", pycompat::text::rstrip(&text)) };
    }
    // An answer about an attached table quotes only figures a query, the card or the exact figures
    // gave. Live final28h: invented client totals.
    text = Chat::of(o.table, o.queries).guarded_answer(&text);
    if o.queries.iter().any(|q| q.this_turn && q.answer["outline_warning"].is_string()) {
        let notice = earendel_i18n::pick(
            "Una delle query aggrega subtotali e righe di dettaglio. Controlla se gli importi sono stati conteggiati due volte.",
            "One query aggregates subtotals and detail rows. Check whether amounts were counted twice.",
        );
        text = if text.trim().is_empty() { format!("_{notice}_") } else { format!("{text}\n\n_{notice}_") };
    }
    if let Some(note) = weekday_note(&text, o.today) {
        if !text.contains(&note) {
            text = format!("{text}\n\n{note}");
        }
    }
    // Only a value the calculator verified replaces the answer (audit 2026-11-29); the engine's lines in front of it
    // stay (rc.20 gate: the window's note was lost under «899»).
    if let Some(value) = o.calculated.filter(|v| !v.is_empty()) {
        if !o.table.on {
            text = format!("{}{value}", engine_lines(o.answer));
        }
    }
    text
}

/// The engine's lines at the start of an answer: whole paragraphs in italics, each «_…_» then a blank line, as the
/// engine writes its notes (window, download, stand-in) before the model's words.
fn engine_lines(answer: &str) -> &str {
    let mut end = 0;
    while let Some(len) = answer[end..].find("\n\n").filter(|&n| {
        let p = answer[end..end + n].trim();
        p.len() > 2 && p.starts_with('_') && p.ends_with('_')
    }) {
        end += len + 2;
    }
    &answer[..end]
}
