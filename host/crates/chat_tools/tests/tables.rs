//! Port of tests/test_tabular_documents.py (Delimiters, Tool) and tests/test_large_table.py
//! (FilteredTotals): tabular attachments are read as their rows, summed exactly, filtered by
//! number, date or value. The receivables fixture was written by test_large_table.receivables();
//! its expected totals were computed by Python's csv and Decimal, not by this crate.

use earendel_chat_tools::search::{search_document, search_table, DocFile, SearchArgs};
use earendel_chat_tools::tabular;
use serde_json::{json, Value};

const TODAY: tabular::Day = (2026, 11, 3);

fn docs(name: &str) -> String {
    std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/documents").join(name)).unwrap()
}

fn own(name: &str) -> String {
    std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).unwrap()
}

/// A decimal text without trailing zeros, with "." as the mark.
fn norm(text: &str) -> String {
    let t = text.replace('.', "").replace(',', ".");
    let t = if text.contains(',') { t } else { text.to_string() };
    if t.contains('.') {
        t.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        t
    }
}

fn italian<T>(f: impl FnOnce() -> T) -> T {
    earendel_i18n::in_language(false, f)
}

fn run_tool(text: &str, content: &str, original: Option<&str>, also: Option<&str>) -> Value {
    let files = vec![DocFile { name: "spese-ottobre.csv".into(), content: content.into(), original: original.map(str::to_string) }];
    let args = SearchArgs { text, also, ignore_case: true, offset: &Value::Null, last: &Value::Null, where_: None };
    italian(|| search_document(&files, &args, TODAY))
}

#[test]
fn semicolon_with_decimal_commas_comma_tab_and_pipe() {
    assert_eq!(tabular::delimiter(&docs("spese-ottobre.csv")), Some(';'));
    assert_eq!(tabular::delimiter("nome,importo\nRossi,10\nBianchi,20\n"), Some(','));
    assert_eq!(tabular::delimiter("nome\timporto\nRossi\t10,5\n"), Some('\t'));
    assert_eq!(tabular::delimiter("nome|importo\nRossi|10,5\nVerdi|1.200,00\n"), Some('|'));
    assert_eq!(tabular::delimiter("a;b\nx;1,5\ny;2,5\n"), Some(';'), "the header has no decimal comma");
    assert_eq!(tabular::delimiter("Una lettera\nsenza colonne.\n"), None);
}

#[test]
fn rows_keep_decimal_commas_thousands_and_quoted_separators() {
    let table = tabular::parse(&docs("spese-ottobre.csv"), None);
    assert_eq!(table.columns, ["Data", "Descrizione", "Categoria", "Importo (€)"]);
    assert_eq!(table.rows.len(), 5);
    assert_eq!(tabular::get(&table.rows[1], "Descrizione"), "Bollette; luce e gas");
    let totals = tabular::totals(&table.columns, &table.rows);
    assert_eq!(norm(&totals.iter().find(|t| t.column == "Importo (€)").unwrap().sum), "458.75");
    let wide = tabular::parse("a;b\n1;2;3\n", None);
    assert_eq!(wide.rows[0], vec![("a".into(), "1".into()), ("b".into(), "2".into()), ("colonna 3".into(), "3".into())], "extra cells get a name");
    assert_eq!(tabular::get(&tabular::parse("nome;importo\nVerdi;1.200,00\n", None).rows[0], "importo"), "1.200,00");
}

#[test]
fn rows_come_from_the_file_not_from_the_broken_extraction() {
    let broken = "Data;Descrizione;Categoria;Importo (€): 05/10/2026;Spesa al mercato;Casa;79\nNone: 50";
    let found = run_tool("/2026", broken, Some(&docs("spese-ottobre.csv")), None);
    let rows = &found["files"][0];
    assert_eq!(rows["lines_found"], 5);
    assert_eq!(rows["columns"], json!(["Data", "Descrizione", "Categoria", "Importo (€)"]));
    assert_eq!(rows["lines"][0]["text"], "05/10/2026;Spesa al mercato;Casa;79,50");
    assert!(!found.to_string().contains("None"));
    assert_eq!(norm(rows["totals"]["Importo (€)"]["sum"].as_str().unwrap()), "458.75");
}

#[test]
fn a_column_name_takes_every_row_and_the_tool_sums_it() {
    let original = docs("utenze-2023-2025.csv");
    for (year, total) in [("2023", "2064,54"), ("2024", "1946,69"), ("2025", "2113,34")] {
        let found = &run_tool("importo", "", Some(&original), Some(year))["files"][0];
        assert_eq!(found["lines_found"], 24, "{year}");
        assert_eq!(found["totals"], json!({"importo": {"sum": total, "rows": 24}}), "{year}");
        assert!(found["note"].as_str().unwrap().contains("somme esatte"));
    }
    let everything = &run_tool("Importo", "", Some(&original), None)["files"][0];
    assert_eq!(everything["lines_found"], 72, "the header is not a row");
    assert_eq!(everything["totals"]["importo"]["sum"], "6124,57");
}

#[test]
fn sums_cover_every_row_found_and_only_numeric_columns() {
    let count = 80;
    let rows: Vec<String> = (1..=count).map(|n| format!("2026-{n:03};voce {n};1.000,{:02}", n % 100)).collect();
    let found = &run_tool("2026", "", Some(&format!("data;voce;importo\n{}\n", rows.join("\n"))), None)["files"][0];
    assert_eq!(found["truncated"], true, "more rows than one page shows");
    let cents: i64 = (1..=count).map(|n| 100_000 + n % 100).sum();
    assert_eq!(found["totals"], json!({"importo": {"sum": format!("{},{:02}", cents / 100, cents % 100), "rows": count}}));
    let dotted = &run_tool("x", "", Some("nome,prezzo\nx,10.5\nx,0.25\ny,3\n"), None)["files"][0];
    assert_eq!(dotted["totals"], json!({"prezzo": {"sum": "10.75", "rows": 2}}));
    let mixed = &run_tool("a", "", Some("k;v\na;12\na;n.d.\n"), None)["files"][0];
    assert!(mixed.get("totals").is_none(), "a column with a value that is not a number has no sum");
}

#[test]
fn nothing_found_says_that_no_total_was_computed() {
    let found = &run_tool("gas", "", Some(&docs("utenze-2023-2025.csv")), Some("2023"))["files"][0];
    assert_eq!(found["lines_found"], 0);
    assert!(found.get("totals").is_none());
    let note = found["note"].as_str().unwrap();
    assert!(note.contains("nessun totale") && note.contains("data, voce, importo"), "{note}");
}

#[test]
fn a_text_document_is_searched_as_before() {
    let files = vec![DocFile { name: "note.txt".into(), content: "Il mercato apre alle 8.\nChiude alle 13.".into(), original: None }];
    let args = SearchArgs { text: "mercato", also: None, ignore_case: true, offset: &Value::Null, last: &Value::Null, where_: None };
    let found = search_document(&files, &args, TODAY);
    assert_eq!(found["files"][0]["lines_found"], 1);
    assert!(found["files"][0].get("columns").is_none());
}

#[test]
fn without_an_attached_file_it_says_so() {
    let args = SearchArgs { text: "x", also: None, ignore_case: true, offset: &Value::Null, last: &Value::Null, where_: None };
    assert!(search_document(&[], &args, TODAY).get("error").is_some());
    let empty = SearchArgs { text: "  ", ..args };
    assert!(search_document(&[], &empty, TODAY).get("error").is_some());
}

fn filtered(where_: &str) -> (serde_json::Map<String, Value>, Option<String>) {
    let text = own("receivables.csv");
    let result = italian(|| search_table(&text, "Da incassare", None, true, &Value::Null, &Value::Null, Some(where_), TODAY)).unwrap();
    let sum = result.get("totals").map(|t| norm(t["Da incassare"]["sum"].as_str().unwrap()));
    (result, sum)
}

#[test]
fn overdue_and_over_ninety_days_are_exact() {
    let expected: Value = serde_json::from_str(&own("receivables-expected.json")).unwrap();
    let want = |k: &str| norm(expected[k].as_str().unwrap());
    assert_eq!(filtered("Ritardo > 90").1.unwrap(), want("over_90"));
    assert_eq!(filtered("Scadenza < oggi").1.unwrap(), want("overdue"));
    let (result, both) = filtered("Scadenza < 03/11/2026; Da incassare > 0");
    assert_eq!(both.unwrap(), want("both"));
    assert!(result.contains_key("where"));
    assert!(Value::Object(result).to_string().len() < 8000, "a total over conditions stays short to read");
}

#[test]
fn a_value_condition_and_a_bad_condition() {
    let expected: Value = serde_json::from_str(&own("receivables-expected.json")).unwrap();
    assert_eq!(filtered("Banca = banca alfa").1.unwrap(), norm(expected["banca_alfa"].as_str().unwrap()));
    let (result, _) = filtered("Colonna inesistente > 3");
    let error = result["error"].as_str().unwrap();
    assert!(error.contains("Colonna inesistente") && error.contains("Ritardo"), "the error lists the columns: {error}");
}

#[test]
fn the_tool_takes_where() {
    let expected: Value = serde_json::from_str(&own("receivables-expected.json")).unwrap();
    let files = vec![DocFile { name: "crediti.csv".into(), content: String::new(), original: Some(own("receivables.csv")) }];
    let args = SearchArgs { text: "Da incassare", also: None, ignore_case: true, offset: &Value::Null, last: &Value::Null, where_: Some("Ritardo > 90") };
    let answer = search_document(&files, &args, TODAY);
    assert_eq!(norm(answer["files"][0]["totals"]["Da incassare"]["sum"].as_str().unwrap()), norm(expected["over_90"].as_str().unwrap()));
}

#[test]
fn english_notes_in_the_english_app() {
    let files = vec![DocFile { name: "u.csv".into(), content: String::new(), original: Some(docs("utenze-2023-2025.csv")) }];
    let args = SearchArgs { text: "gas", also: Some("2023"), ignore_case: true, offset: &Value::Null, last: &Value::Null, where_: None };
    let found = earendel_i18n::in_language(true, || search_document(&files, &args, TODAY));
    assert!(found["note"].as_str().unwrap().contains("no total computed"), "{}", found["note"]);
}
