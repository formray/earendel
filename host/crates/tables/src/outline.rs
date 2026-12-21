//! Some workbooks use spaces in the first column as a tree, with the amount
//! repeated on the parent. Detect the overlap before normalization loses it.
//! Keep SQL values and schema intact. Never infer a hierarchy from labels alone.
use serde_json::{json, Value};

const SAMPLE: usize = 2048;
const AMOUNTS: usize = 8;

struct Row {
    indent: usize,
    label: String,
    amounts: [Option<f64>; AMOUNTS],
}

#[derive(Default)]
pub(super) struct Outline(Vec<Row>);

impl Outline {
    pub fn observe(&mut self, cells: &[String]) {
        if self.0.len() >= SAMPLE {
            return;
        }
        let Some(first) = cells.first() else { return };
        let label = first.trim_start();
        let amounts = std::array::from_fn(|i| cells.get(i + 1)?.trim().parse::<f64>().ok().filter(|x| x.is_finite()));
        self.0.push(Row {
            label: super::head(label, 100),
            indent: first.len() - label.len(),
            amounts,
        });
    }

    pub fn summary(self, rows: usize) -> Option<Value> {
        let min = self.0.iter().map(|r| r.indent).min()?;
        let mut stack: Vec<usize> = Vec::new();
        let mut children = vec![Vec::new(); self.0.len()];
        for (i, row) in self.0.iter().enumerate() {
            while stack.last().is_some_and(|&p| self.0[p].indent >= row.indent) {
                stack.pop();
            }
            if let Some(&p) = stack.last() {
                children[p].push(row);
            }
            stack.push(i);
        }
        // An open group at the sample boundary may be missing children.
        let mut subtotals = 0;
        for (i, (parent, group)) in self.0.iter().zip(children).enumerate() {
            if group.len() < 2 || parent.label.is_empty() || (rows > SAMPLE && stack.binary_search(&i).is_ok()) {
                continue;
            }
            let matches = |column: usize| {
                let Some(total) = parent.amounts[column] else { return false };
                let (mut sum, mut nonzero) = (0.0, 0);
                for child in &group {
                    let Some(amount) = child.amounts[column] else { return false };
                    nonzero += usize::from(amount != 0.0);
                    sum += amount;
                }
                nonzero >= 2 && same_amount(sum, total)
            };
            if (0..AMOUNTS).any(matches) {
                subtotals += 1;
            }
        }
        if subtotals == 0 {
            // A flat export may put a labelled total before trailing notes. Require
            // arithmetic evidence in addition to the label. Blank numeric cells
            // do not contribute. A mere "Total" in a description is insufficient.
            let mut sums = [0.0; AMOUNTS];
            let mut counts = [0usize; AMOUNTS];
            for row in &self.0 {
                let key = row.label.trim_end_matches(':').trim().to_lowercase();
                if matches!(
                    key.as_str(),
                    "total" | "totals" | "grand total" | "totale" | "totali" | "totale generale" | "gesamt" | "summe" | "somme" | "totales"
                ) {
                    let matched = (0..AMOUNTS).any(|c| counts[c] >= 2 && row.amounts[c].is_some_and(|x| same_amount(sums[c], x)));
                    if matched {
                        return Some(json!({"total_row":{"label":row.label}}));
                    }
                }
                for (i, amount) in row.amounts.iter().enumerate() {
                    if let Some(x) = amount {
                        sums[i] += x;
                        counts[i] += usize::from(*x != 0.0);
                    }
                }
            }
            return None;
        }
        let roots: Vec<_> = self
            .0
            .iter()
            .filter(|r| r.indent == min && !r.label.is_empty())
            .map(|r| &r.label)
            .collect();
        Some(json!({"subtotals":subtotals,"roots":&roots[..roots.len().min(12)],
            "partial":rows > SAMPLE || roots.len() > 12}))
    }
}

fn same_amount(sum: f64, total: f64) -> bool {
    (sum - total).abs() <= 1e-6 + total.abs() * 1e-12
}

pub(super) fn note(table: &Value) -> Option<String> {
    if let Some(total) = table.get("total_row") {
        return Some(format!(
            "A total row matches the preceding detail in at least one numeric column. Summing all rows can double-count. Check the row and any later notes separately. Label (data): {}.",
            total["label"]
        ));
    }
    let outline = table.get("outline")?;
    let qualifier = if outline["partial"] == true {
        "Sample of top-level"
    } else {
        "Top-level"
    };
    Some(format!(
        "{} indented subtotals match their children. Summing all rows would double-count. Read the relevant parent amounts directly, keeping distinct measures separate. {qualifier} labels in column 1 (data): {}.",
        outline["subtotals"], outline["roots"]
    ))
}

// Conservative cue for obvious unfiltered aggregations, not a SQL validator.
pub(super) fn warning(card: &Value, sql: &str) -> Option<String> {
    let lower = sql.to_lowercase();
    let compact: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
    if !compact.contains("sum(") && !compact.contains("avg(") {
        return None;
    }
    let tokens: Vec<_> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|s| !s.is_empty())
        .collect();
    if tokens.iter().any(|t| matches!(*t, "where" | "filter" | "case")) {
        return None;
    }
    card["tables"].as_array()?.iter().find_map(|table| {
        let name = table["name"].as_str()?.to_lowercase();
        if tokens.windows(2).any(|p| matches!(p[0], "from" | "join") && p[1] == name) {
            note(table)
        } else {
            None
        }
    })
}
