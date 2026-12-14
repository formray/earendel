//! Port of tests/test_big_tables_chat.py QueryTool: query_table asks the engine for the card of
//! the first table, or one query over the table named, and shows the person the query.

use earendel_chat_tools::query::{query_table, TableFile};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

type Call = (PathBuf, String, Option<String>, Option<usize>);

fn files(names: &[&str]) -> Vec<TableFile> {
    names.iter().map(|n| TableFile { name: n.to_string(), path: PathBuf::from(format!("/data/uploads/{n}")) }).collect()
}

fn italian<T>(f: impl FnOnce() -> T) -> T {
    earendel_i18n::in_language(false, f)
}

fn host(calls: &RefCell<Vec<Call>>) -> impl Fn(&Path, &str, Option<&str>, Option<usize>) -> Option<Value> + '_ {
    move |path, name, sql, limit| {
        calls.borrow_mut().push((path.to_path_buf(), name.to_string(), sql.map(str::to_string), limit));
        Some(match sql {
            Some(sql) => json!({"ok": true, "sql": sql, "columns": ["sum"], "rows": [["1200.55"]], "row_count": 1, "truncated": false}),
            None => json!({"ok": true, "card_text": "Table t: 3 rows", "tables": []}),
        })
    }
}

#[test]
fn without_sql_the_card_of_the_first_table() {
    let calls = RefCell::new(vec![]);
    let engine = host(&calls);
    let answer = query_table(&files(&["note.txt", "fatture.csv", "registro.xlsx"]), None, None, &Value::Null, &engine);
    assert_eq!(answer.json, json!({"ok": true, "card": "Table t: 3 rows", "file": "fatture.csv", "other_tables": ["registro.xlsx"]}));
    assert_eq!(calls.borrow().clone(), vec![(PathBuf::from("/data/uploads/fatture.csv"), "fatture.csv".to_string(), None, None)]);
    assert!(answer.shown.is_none());
}

#[test]
fn a_query_is_exact_and_shown_to_the_person() {
    let calls = RefCell::new(vec![]);
    let engine = host(&calls);
    let sql = "SELECT sum(\"Importo\") FROM fatture";
    let answer = italian(|| query_table(&files(&["note.txt", "fatture.csv", "registro.xlsx"]), Some(&format!("  {sql} ")), Some("registro"), &json!(10), &engine));
    assert_eq!(answer.json["rows"], json!([["1200.55"]]));
    assert_eq!(answer.json["file"], "registro.xlsx");
    assert_eq!(calls.borrow().clone(), vec![(PathBuf::from("/data/uploads/registro.xlsx"), "registro.xlsx".to_string(), Some(sql.to_string()), Some(10))]);
    assert_eq!(answer.shown.unwrap(), format!("Query su registro.xlsx: {sql}"));
}

#[test]
fn only_the_requested_table_is_queried() {
    let calls = RefCell::new(vec![]);
    let engine = host(&calls);
    let names = ["archive-orders.csv", "orders.csv", "sales.xlsx"];
    for missing in [None, Some(""), Some("unknown.csv"), Some("ive-orders.csv"), Some("s")] {
        let answer = query_table(&files(&names), Some("SELECT 1"), missing, &Value::Null, &engine);
        assert!(answer.json.get("error").is_some(), "{missing:?}");
        assert_eq!(answer.json["available_tables"], json!(names));
    }
    assert!(calls.borrow().is_empty());
    assert_eq!(query_table(&files(&names), Some("SELECT 1"), Some("ORDERS.CSV"), &Value::Null, &engine).json["file"], "orders.csv");
    assert_eq!(query_table(&files(&names), Some("SELECT 1"), Some("sale"), &Value::Null, &engine).json["file"], "sales.xlsx");
}

#[test]
fn no_table_and_no_host_say_so() {
    let calls = RefCell::new(vec![]);
    let engine = host(&calls);
    let none = italian(|| query_table(&files(&["note.txt"]), None, None, &Value::Null, &engine));
    assert!(none.json["error"].as_str().unwrap().contains("Nessuna tabella"));
    let silent = |_: &Path, _: &str, _: Option<&str>, _: Option<usize>| None;
    let down = italian(|| query_table(&files(&["fatture.csv"]), Some("SELECT 1"), Some("fatture.csv"), &Value::Null, &silent));
    assert!(down.json["error"].as_str().unwrap().contains("Non dare cifre"));
}

#[test]
fn an_unprepared_table_gives_its_reason_and_no_figures() {
    let refused = |_: &Path, _: &str, _: Option<&str>, _: Option<usize>| Some(json!({"ok": false, "reason": "too_large", "detail": "il file supera 2 GB"}));
    let answer = italian(|| query_table(&files(&["big.csv"]), None, None, &Value::Null, &refused));
    assert!(answer.json["error"].as_str().unwrap().contains("il file supera 2 GB"));
    let failed = |_: &Path, _: &str, _: Option<&str>, _: Option<usize>| Some(json!({"ok": false, "reason": "query_failed", "detail": "no column x"}));
    let answer = query_table(&files(&["big.csv"]), Some("SELECT x FROM t"), None, &Value::Null, &failed);
    assert_eq!(answer.json["detail"], "no column x", "a failed query goes back to the model to correct");
}
