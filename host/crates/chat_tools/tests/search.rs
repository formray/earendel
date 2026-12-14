//! Port of tests/test_document_search.py (SearchTextTests, TruncatedResultTests): counting in an
//! attached document is done on its text, not by the model's eye.

use earendel_chat_tools::search::{search_text, SEARCH_LINES};
use serde_json::{json, Value};

fn fixture(name: &str) -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/documents");
    std::fs::read_to_string(root.join(name)).unwrap()
}

fn find(content: &str, text: &str, also: Option<&str>) -> serde_json::Map<String, Value> {
    search_text(content, text, also, true, SEARCH_LINES, &Value::Null, &Value::Null, false, None)
}

fn italian<T>(f: impl FnOnce() -> T) -> T {
    earendel_i18n::in_language(false, f)
}

#[test]
fn interventions_of_one_firm_in_one_year() {
    let found = find(&fixture("registro-condominio.txt"), "Fabbro Colombo", Some("2016"));
    assert_eq!(found["lines_found"], 13);
    assert_eq!(found["occurrences"], 13);
    for l in found["lines"].as_array().unwrap() {
        let t = l["text"].as_str().unwrap();
        assert!(t.contains("2016") && t.contains("Fabbro Colombo"));
    }
    assert_eq!(found["lines"][0]["line"], 6, "line numbers as in the file (Voce 2, 12/01/2016)");
}

#[test]
fn every_occurrence_of_a_name() {
    let assemblee = fixture("registro-assemblee.txt");
    assert_eq!(find(&assemblee, "Falegnameria Brenna & Figli", None)["occurrences"], 37);
    assert_eq!(find(&assemblee, "falegnameria brenna & figli", None)["occurrences"], 37, "case is ignored by default");
    let exact = search_text(&assemblee, "falegnameria brenna & figli", None, false, SEARCH_LINES, &Value::Null, &Value::Null, false, None);
    assert_eq!(exact["occurrences"], 0);
    assert_eq!(find(&fixture("registro-condominio.txt"), "Falegnameria Brenna & Figli", None)["occurrences"], 0);
}

#[test]
fn two_on_one_line_count_twice_and_long_results_are_cut_but_counted() {
    let text = vec!["Rossi e Rossi"; 100].join("\n");
    let found = search_text(&text, "rossi", None, true, 10, &Value::Null, &Value::Null, false, None);
    assert_eq!((found["occurrences"].clone(), found["lines_found"].clone(), found["lines"].as_array().unwrap().len()), (json!(200), json!(100), 10));
    assert_eq!(found["truncated"], true);
}

#[test]
fn the_live_shape_shows_the_last_occurrence_and_says_what_is_missing() {
    italian(|| {
        let found = find(&fixture("registro-sezioni.txt"), "Sezione", None);
        assert_eq!((found["occurrences"].clone(), found["lines_found"].clone(), found["lines"].as_array().unwrap().len()), (json!(61), json!(61), 60));
        assert_eq!(found["truncated"], true);
        assert!(found["lines"][59]["text"].as_str().unwrap().contains("Sezione 59 "), "the first 60 lines, as in the live run");
        assert!(found["last"]["text"].as_str().unwrap().contains("Sezione 60 "));
        assert_eq!(found["first"]["line"], 1);
        assert_eq!(found["shown"], json!({"from": 1, "to": 60, "of": 61}));
        let note = found["note"].as_str().unwrap();
        for words in ["60", "61", "offset=60", "last="] {
            assert!(note.contains(words), "{words} in {note}");
        }
        let all = found["all_lines"].as_array().unwrap();
        assert_eq!(all.len(), 61, "a compact list of every line found, when it fits");
        assert!(all[60].as_str().unwrap().starts_with(&format!("{}: Sezione 60 ", found["last"]["line"])));
    });
}

#[test]
fn the_rest_is_reachable_with_offset_or_last() {
    italian(|| {
        let registro = fixture("registro-sezioni.txt");
        let starts = |f: &serde_json::Map<String, Value>| -> Vec<String> {
            f["lines"].as_array().unwrap().iter().map(|l| l["text"].as_str().unwrap().chars().take(11).collect()).collect()
        };
        let rest = search_text(&registro, "Sezione", None, true, SEARCH_LINES, &json!(60), &Value::Null, false, None);
        assert_eq!(starts(&rest), vec!["Sezione 60 "]);
        assert_eq!(rest["shown"], json!({"from": 61, "to": 61, "of": 61}));
        assert!(rest["note"].as_str().unwrap().contains("offset=0"), "the earlier lines, never an offset past the end");
        let tail = search_text(&registro, "Sezione", None, true, SEARCH_LINES, &Value::Null, &json!(3), false, None);
        assert_eq!(starts(&tail), vec!["Sezione 58 ", "Sezione 59 ", "Sezione 60 "]);
        assert_eq!(tail["shown"], json!({"from": 59, "to": 61, "of": 61}));
    });
}

#[test]
fn a_complete_result_has_no_note_and_odd_paging_values_are_bounded() {
    let registro = fixture("registro-sezioni.txt");
    let whole = find(&registro, "Sezione 1 ", None);
    assert_eq!(whole["truncated"], false);
    assert!(!whole.contains_key("note") && !whole.contains_key("all_lines"));
    assert_eq!(whole["first"], whole["last"]);
    for (offset, last) in [(json!(-5), Value::Null), (json!(10_000), Value::Null), (json!("7"), Value::Null), (json!(0), json!(-2)), (json!(0), json!("x")), (json!(0), json!(10_000))] {
        let found = search_text(&registro, "Sezione", None, true, SEARCH_LINES, &offset, &last, false, None);
        assert!(found["lines"].as_array().unwrap().len() <= SEARCH_LINES, "{offset} {last}");
        assert!(found["last"]["text"].as_str().unwrap().contains("Sezione 60 "), "{offset} {last}");
    }
    let nothing = find(&registro, "Sezione 61", None);
    assert_eq!((nothing["occurrences"].clone(), nothing["lines"].clone(), nothing["first"].clone(), nothing["last"].clone()), (json!(0), json!([]), Value::Null, Value::Null));
}

#[test]
fn a_huge_result_stays_small_and_keeps_both_ends() {
    let text: String = (1..=200_000).map(|n| format!("riga {n} con Rossi")).collect::<Vec<_>>().join("\n");
    let found = find(&text, "rossi", None);
    assert!(!found.contains_key("all_lines"), "too many to list");
    assert_eq!((found["first"]["line"].clone(), found["last"]["line"].clone()), (json!(1), json!(200_000)));
    assert!(Value::Object(found).to_string().len() < 40_000);
}
