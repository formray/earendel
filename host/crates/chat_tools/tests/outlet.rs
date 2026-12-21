//! The answer's last step (`outlet`): the cases of tests/test_big_tables_chat.py (FigureGuard,
//! OutletKeepsTheAnswer, RowGuard, TableTurnIsNotACalculation, MeansFromVerifiedFigures),
//! tests/test_english_sources.py (weekday_note in both languages) and tests/test_plugin_language.py
//! (the guard's lines in English). What Python kept per chat in memory comes here from the
//! conversation's `query_table` calls ([`Chat::of`]); the turn's wiring (the tool calls kept when the
//! text is replaced) is the host's.

use earendel_chat_tools::context::{Chosen, Shown};
use earendel_chat_tools::outlet::*;
use serde_json::{json, Value};

fn italian<T>(f: impl FnOnce() -> T) -> T {
    earendel_i18n::in_language(false, f)
}

fn num(text: &str) -> Num {
    Num::parse(text).unwrap()
}

fn rows(v: Value) -> Vec<Vec<Value>> {
    v.as_array().unwrap().iter().map(|r| r.as_array().unwrap().clone()).collect()
}

const DAY: (i32, u32, u32) = (2026, 11, 3);

fn outlet_of(answer: &str, table: &TableTurn, queries: &[Query]) -> String {
    outlet(&Outlet { answer, question: "per agente?", table, queries, today: DAY, connectors: &Value::Null, calculated: None })
}

// FigureGuard

#[test]
fn figures_are_read_either_way_and_years_dates_and_counts_are_not_figures() {
    let found = figures_in("Totale 1.234.567,89 € (73538.96), 1,234.50 e 1.234; il 15/03/2026, nel 2026, il 35%, 5 clienti, 874 fatture, alle 10:30");
    let of = |token: &str| found.iter().find(|(t, _)| t == token).map(|(_, v)| v.clone());
    assert_eq!(of("1.234.567,89"), Some(vec![num("1234567.89")]));
    assert_eq!(of("1,234.50"), Some(vec![num("1234.50")]));
    let mut both = of("1.234").unwrap();
    both.sort();
    let mut expected = vec![num("1.234"), num("1234")];
    expected.sort();
    assert_eq!(both, expected);
    assert!(of("874").is_some());
    for not_figure in ["2026", "15/03/2026", "35", "5", "10:30"] {
        assert!(of(not_figure).is_none(), "{not_figure}");
    }
    assert_eq!(num("1234.50"), num("1234.5"), "numbers compare by value");
}

#[test]
fn a_verified_answer_passes_an_invented_figure_is_named_and_no_query_means_no_figure() {
    italian(|| {
        let mut g1 = Chat::new(true);
        g1.remember_figures(r#"[["Alfa", "73538.96"], ["Beta", "1234567.89"]]"#, true);
        let ok = "Alfa ha 73.538,96 € e Beta circa 1.234.568 €.";
        assert_eq!(g1.guarded_answer(ok), ok);
        assert!(g1.guarded_answer("Gamma ha 99.999,00 €.").lines().last().unwrap().contains("99.999,00"));
        let mut g2 = Chat::new(true);
        g2.remember_figures("Table t: 874 rows", false);
        assert_eq!(g2.guarded_answer("In totale 5.000,00 €."), not_queried("In totale 5.000,00 €.", "5.000,00"));
        assert_eq!(g2.guarded_answer("Ci sono 874 righe."), "Ci sono 874 righe.", "a figure of the card");
        let g3 = Chat::new(false);
        assert_eq!(g3.guarded_answer("Costa 5.000 €."), "Costa 5.000 €.", "no table this turn: untouched");
        assert_eq!(g3.unverified("Costa 5.000 €."), None);
    });
}

// OutletKeepsTheAnswer: through the outlet, from the conversation's query_table calls.

const TABLE: &str = "Scaduto per agente:\n\n| Agente | Residuo |\n|---|---|\n| Rossi | 347.562.911,93 EUR |\n\
| Galli | 332.809.644,87 EUR |\n\n- prima riga\n- seconda riga\n";

#[test]
fn a_table_answer_passes_byte_for_byte() {
    italian(|| {
        let answer = json!({"ok": true, "columns": ["Agente", "Residuo"], "rows": [["Rossi", "347562911.93"], ["Galli", "332809644.87"]], "file": "s.csv"});
        let queries = [Query { sql: Some("SELECT \"Agente\", \"Residuo\" FROM t"), answer: &answer, this_turn: true }];
        let on = TableTurn { on: true, figures: vec![] };
        assert_eq!(outlet_of(TABLE, &on, &queries), TABLE);
        assert_eq!(outlet_of(TABLE, &TableTurn::default(), &[]), TABLE, "no table in this chat");
    });
}

#[test]
fn a_note_is_only_appended() {
    italian(|| {
        let answer = json!({"ok": true, "columns": ["Agente", "Residuo"], "rows": [["Rossi", "347562911.93"]]});
        let queries = [Query { sql: Some("SELECT \"Agente\", \"Residuo\" FROM t"), answer: &answer, this_turn: true }];
        let out = outlet_of(TABLE, &TableTurn { on: true, figures: vec![] }, &queries);
        assert!(out.starts_with(TABLE), "{out:?}");
        let note = &out[TABLE.len()..];
        assert!(note.contains("332.809.644,87"), "{note:?}");
        assert_eq!(note, "\n\n_Attenzione: queste cifre non vengono da una query sulla tabella e vanno verificate: 332.809.644,87._");
    });
}

// RowGuard

fn row_chat() -> Chat {
    let mut chat = Chat::new(true);
    chat.remember_figures("x", true);
    chat.remember_result(
        r#"SELECT "Cliente", "Residuo" FROM t WHERE "Ritardo" > 90 ORDER BY 2 DESC LIMIT 5"#,
        &rows(json!([["Tecno Srl", "73538.96"], ["Ritmo Srl", "55693.26"], ["Tecno Srl", "4090.00"]])),
    );
    chat.remember_result(r#"SELECT "Cliente", sum("Residuo") FROM t WHERE "Ritardo" > 90 GROUP BY 1"#, &rows(json!([["Tecno Srl", "77628.96"], ["Ritmo Srl", "63074.26"]])));
    chat.remember_result(r#"SELECT sum("Residuo") FROM t WHERE "Valuta" = 'USD'"#, &rows(json!([["1650000.00"]])));
    chat
}

fn wrong(chat: &Chat, answer: &str) -> Vec<String> {
    chat.unverified(answer).unwrap().1
}

#[test]
fn a_client_total_needs_a_grouped_row_with_that_client() {
    let chat = row_chat();
    assert_eq!(wrong(&chat, "Tecno Srl deve 73.538,96 € oltre 90 giorni."), ["73.538,96"]);
    assert_eq!(wrong(&chat, "Tecno Srl deve 77.628,96 € oltre 90 giorni."), Vec::<String>::new());
    assert_eq!(wrong(&chat, "Ritmo Srl deve 77.628,96 €."), ["77.628,96"], "another client's figure");
    assert_eq!(wrong(&chat, "Ritmo Srl deve 55.693,26 € oltre 90 giorni."), ["55.693,26"], "one invoice quoted as a total while a grouping gives the client's total");
    assert_eq!(wrong(&chat, "La fattura più grande è di Tecno Srl, 73.538,96 €."), Vec::<String>::new(), "a single invoice said as such");
}

#[test]
fn an_items_own_row_supports_its_figure() {
    let mut chat = Chat::new(true);
    chat.remember_figures("x", true);
    chat.remember_result(
        r#"SELECT "Item", "Shelf", "Quantity" FROM t"#,
        &rows(json!([["Brass hinge", "A3", "48"], ["Oak dowel", "B1", "120"], ["Linseed oil", "C2", "9"], ["Cabinet key", "A1", "15"]])),
    );
    assert_eq!(wrong(&chat, "There are 120 oak dowels in stock, and the linseed oil is on shelf C2."), Vec::<String>::new());
    assert_eq!(wrong(&chat, "The linseed oil is on shelf C2, and there are 120 oak dowels."), Vec::<String>::new());
    assert_eq!(wrong(&chat, "Oak dowel: 120 in stock."), Vec::<String>::new());
    assert_eq!(wrong(&chat, "There are 120 brass hinges in stock."), ["120"], "another item's figure");
    let answer = "There are 120 oak dowels in stock, and the linseed oil is on shelf C2.";
    assert_eq!(chat.guarded_answer(answer), answer);
    // A result a LIMIT cut short may hide the item's other rows: no proof there.
    let mut cut = Chat::new(true);
    cut.remember_figures("x", true);
    cut.remember_result(r#"SELECT "Item", "Quantity" FROM t LIMIT 2"#, &rows(json!([["Oak dowel", "120"], ["Brass hinge", "48"]])));
    assert_eq!(wrong(&cut, "There are 120 oak dowels in stock."), ["120"]);
}

#[test]
fn the_currency_written_must_be_the_rows() {
    let chat = row_chat();
    assert_eq!(wrong(&chat, "Il residuo in dollari è di 1.650.000,00 €."), ["1.650.000,00"]);
    assert_eq!(wrong(&chat, "Il residuo in dollari è di 1.650.000,00 USD."), Vec::<String>::new());
    // The figure itself known, the symbol decides (verdicts of today's earendel_tabular). A «€»
    // followed by a full stop is not read as a symbol today («€\b»), so that figure passes as a figure.
    let mut known = row_chat();
    known.remember_figures("1650000.00", false);
    assert_eq!(wrong(&known, "Il residuo è di € 1.650.000,00."), ["1.650.000,00"]);
    assert_eq!(wrong(&known, "Il residuo è di $ 1.650.000,00."), Vec::<String>::new());
    assert_eq!(wrong(&known, "Il residuo in dollari è di 1.650.000,00 €."), Vec::<String>::new());
}

#[test]
fn a_wrong_weekday_is_named() {
    italian(|| {
        let note = weekday_note("GGD Edizioni scade lunedì 3 novembre.", DAY).unwrap();
        assert!(note.contains("3 novembre 2026 è martedì, non lunedì"), "{note}");
        assert_eq!(note, "_Attenzione al calendario: 3 novembre 2026 è martedì, non lunedì._");
        assert_eq!(weekday_note("Scade martedì 3 novembre.", DAY), None);
    });
}

// test_english_sources: dates written in either language, the note in the app's language.

#[test]
fn a_weekday_is_checked_in_either_language_and_named_in_the_apps() {
    for english in [false, true] {
        earendel_i18n::in_language(english, || {
            let warning = weekday_note("Scade lunedì 3 novembre 2026", DAY);
            assert_eq!(warning, weekday_note("Due Monday, November 3, 2026", DAY));
            assert_eq!(warning, weekday_note("Due Monday 3 November 2026", DAY));
            assert_eq!(weekday_note("Due Monday, November 2026", DAY), None);
            assert_eq!(weekday_note("Due FRİDAY 3 November 2026", DAY), None);
            let warning = warning.unwrap();
            if english {
                assert_eq!(warning, "_Check the calendar: November 3, 2026 is a Tuesday, not Monday._");
            } else {
                assert!(warning.contains("3 novembre 2026 è martedì, non lunedì"), "{warning}");
            }
        });
    }
    italian(|| {
        assert_eq!(weekday_note("Scade lunedi 3 novembre 2026", DAY), weekday_note("Scade lunedì 3 novembre 2026", DAY), "written without the accent");
        assert_eq!(weekday_note("Scade lunedì 31 novembre", DAY), None, "no such date");
        assert_eq!(weekday_note("Pagata martedì 3 novembre 2025", DAY).unwrap(), "_Attenzione al calendario: 3 novembre 2025 è lunedì, non martedì._");
    });
}

// test_plugin_language: the guard's lines in English, Italian as written.

#[test]
fn the_guards_lines_are_english_in_english() {
    earendel_i18n::in_language(true, || {
        let mut none = Chat::new(true);
        none.remember_figures("Table t: 874 rows", false);
        assert_eq!(
            none.guarded_answer("In total 5,000.00 €."),
            "In total 5,000.00 €.\n\n_Careful: the attached table was not queried, so these figures do not come from it and need checking: 5,000.00._"
        );
        let mut one = Chat::new(true);
        one.remember_figures("[]", true);
        assert_eq!(one.guarded_answer("It is 12.5 units."), "It is 12.5 units.\n\n_Careful: these figures do not come from a query on the table and need checking: 12.5._");
    });
}

// TableTurnIsNotACalculation: the calculator's value replaces only an answer off a table turn.

#[test]
fn a_table_turn_keeps_its_answer_and_only_a_verified_value_replaces_one() {
    italian(|| {
        let answer = "Non riesco a preparare la tabella: il file non si apre come foglio di calcolo.";
        let on = TableTurn { on: true, figures: vec![] };
        let at = |answer: &str, table: &TableTurn, calculated: Option<&str>| {
            outlet(&Outlet { answer, question: "Quanto fa 6 × 7?", table, queries: &[], today: DAY, connectors: &Value::Null, calculated })
        };
        assert_eq!(at(answer, &on, Some("42")), answer);
        assert_eq!(at("Fa 41.", &TableTurn::default(), Some("42")), "42");
        assert_eq!(at("Sono 40.", &TableTurn::default(), None), "Sono 40.", "with no verified value the model's answer stands");
    });
}

/// rc.20 gate: the engine's line in front of the answer (here its window back to 256K, live on 73c86a980) was lost
/// when the calculator's value replaced the answer. The engine's lines stay; only the model's prose is replaced.
#[test]
fn a_verified_value_replaces_the_models_prose_and_keeps_the_engines_lines() {
    italian(|| {
        let at = |answer: &str| outlet(&Outlet { answer, question: "Quanto fa 31 × 29?", table: &TableTurn::default(), queries: &[], today: DAY, connectors: &Value::Null, calculated: Some("899") });
        let line = "_Arc Heavy lavora di nuovo con Qwen4 35B-A3B alla finestra di 256K: lo swap si è fermato._\n\n";
        assert_eq!(at(&format!("{line}Fa 898.")), format!("{line}899"));
        let two = "_Arc Heavy: scarico Qwen4 35B-A3B (40 %): rispondo con Arc Light per ora._\n\n_Arc Light lavora con Gemma 4 E4B alla finestra di 32K._\n\n";
        assert_eq!(at(&format!("{two}Fa 898.")), format!("{two}899"));
        assert_eq!(at("_Fa_ 898."), "899", "an answer that only starts in italics is the model's");
    });
}

// MeansFromVerifiedFigures

#[test]
fn a_mean_from_a_listed_sum_and_its_rows_passes() {
    italian(|| {
        let mut chat = Chat::new(true);
        chat.remember_figures("- by year of Data: 2025: Importo 1234.50 (10 rows); 2026: Importo 300 (4 rows)", false);
        assert_eq!(chat.guarded_answer("Nel 2025 la media è 123,45 € per riga."), "Nel 2025 la media è 123,45 € per riga.");
        assert_eq!(chat.guarded_answer("Nel 2026 la media è 75 €."), "Nel 2026 la media è 75 €.");
        assert_eq!(chat.guarded_answer("La media è 999,99 €."), not_queried("La media è 999,99 €.", "999,99"), "an invented mean is still named");
    });
}

#[test]
fn a_mean_from_a_query_rows_sum_and_count_passes() {
    let mut chat = Chat::new(true);
    chat.remember_figures(&pycompat::json::dumps(&json!([["2026-01", "1500.00", 12], ["2026-02", "900", 9]])), true);
    let answer = "A gennaio la media è 125,00 €, a febbraio 100,00 €.";
    assert_eq!(chat.guarded_answer(answer), answer);
}

// What Python kept per chat, built from the conversation's calls.

#[test]
fn the_inlet_gives_the_cards_and_the_figures_note() {
    let chosen = Chosen { shown: vec![Shown::Card("Table t: 874 rows".into())], cards: 1, ..Chosen::default() };
    assert_eq!(TableTurn::of(&chosen), TableTurn { on: true, figures: vec!["Table t: 874 rows".into()] });
    let unprepared = Chosen { unprepared: 1, ..Chosen::default() };
    assert_eq!(TableTurn::of(&unprepared), TableTurn { on: true, figures: vec![] });
    assert_eq!(TableTurn::of(&Chosen::default()), TableTurn::default());
    let small = earendel_chat_tools::tabular::figures("Data;Importo\n2025-01-02;10,5\n2025-03-04;4\n").unwrap();
    let with_figures = Chosen { tables: vec![small.clone()], ..Chosen::default() };
    let turn = TableTurn::of(&with_figures);
    assert!(turn.on);
    assert_eq!(turn.figures, vec![earendel_chat_tools::context::figures_note(&[small]).unwrap()]);
}

#[test]
fn a_card_is_a_figure_but_not_a_query_and_an_earlier_turns_query_counts() {
    italian(|| {
        let card = json!({"ok": true, "card": "Table t: 874 rows", "file": "t.csv"});
        let on = TableTurn { on: true, figures: vec![] };
        let only_card = [Query { sql: None, answer: &card, this_turn: true }];
        assert_eq!(outlet_of("Ci sono 874 righe.", &on, &only_card), "Ci sono 874 righe.");
        assert_eq!(outlet_of("In totale 5.000,00 €.", &on, &only_card), not_queried("In totale 5.000,00 €.", "5.000,00"));
        let failed = json!({"ok": false, "reason": "query_failed", "detail": "no such column"});
        let earlier = json!({"ok": true, "columns": ["sum"], "rows": [["5000.00"]]});
        let queries = [Query { sql: Some("SELECT sum(\"Importo\") FROM t"), answer: &earlier, this_turn: false }, Query { sql: Some("SELECT x"), answer: &failed, this_turn: true }];
        assert_eq!(outlet_of("In totale 5.000,00 €.", &on, &queries), "In totale 5.000,00 €.", "the total an earlier turn's query gave");
        assert_eq!(Chat::of(&on, &queries[1..]).unverified("In totale 5.000,00 €.").unwrap().0, 0, "a failed query is no result");
    });
}

#[test]
fn bare_numbers_of_a_row_stay_apart() {
    // json.dumps writes «[1500, 300]»: compact JSON «[1500,300]» would read as one number, 1500,3.
    let answer = json!({"ok": true, "columns": ["a", "b"], "rows": [[1500, 300]]});
    let chat = Chat::of(&TableTurn { on: true, figures: vec![] }, &[Query { sql: Some("SELECT a, b FROM t"), answer: &answer, this_turn: true }]);
    assert_eq!(wrong(&chat, "Sono 300 in tutto."), Vec::<String>::new());
}

#[test]
fn a_mixed_currency_warning_is_relayed_once_by_the_turn_that_queried() {
    italian(|| {
        let mixed = json!({"ok": true, "columns": ["sum"], "rows": [["1200.00"]], "warning": "La somma unisce EUR e USD. Separa per valuta."});
        let on = TableTurn { on: true, figures: vec![] };
        let now = [Query { sql: Some("SELECT sum(\"Importo\") FROM t"), answer: &mixed, this_turn: true }];
        assert_eq!(outlet_of("Il totale è 1.200,00.", &on, &now), "Il totale è 1.200,00.\n\n_Attenzione: La somma unisce EUR e USD._");
        assert_eq!(outlet_of("Il totale è 1.200,00 in due valute.", &on, &now), "Il totale è 1.200,00 in due valute.", "the answer named it");
        let before = [Query { this_turn: false, ..now[0] }];
        assert_eq!(outlet_of("Il totale è 1.200,00.", &on, &before), "Il totale è 1.200,00.", "an earlier turn relayed it");
    });
}

// The outlet's other notes (context_budget.py 1460-1500).

#[test]
fn a_connector_the_question_names_gets_its_sentence_once() {
    italian(|| {
        let state = json!({"connectors": [{"id": "github", "words": ["github", "repository"], "how": "GitHub ha un connettore in Earendel, ora spento.", "how_en": "GitHub has a connector in Earendel, now off."}]});
        let at = |answer: &str, question: &str| {
            outlet(&Outlet { answer, question, table: &TableTurn::default(), queries: &[], today: DAY, connectors: &state, calculated: None })
        };
        assert_eq!(at("Non lo so.  ", "Cosa c'è nel mio repository GitHub?"), "Non lo so.\n\n_GitHub ha un connettore in Earendel, ora spento._");
        assert_eq!(at("", "github?"), "_GitHub ha un connettore in Earendel, ora spento._");
        assert_eq!(at("GitHub ha un connettore in Earendel, ora spento.", "github?"), "GitHub ha un connettore in Earendel, ora spento.", "already said");
        assert_eq!(at("Ciao.", "Che tempo fa?"), "Ciao.");
        assert_eq!(earendel_i18n::in_language(true, || connector_notes("my GitHub repos", &state)), ["GitHub has a connector in Earendel, now off."]);
    });
}

#[test]
fn every_answer_gets_the_weekday_note_after_the_guard() {
    italian(|| {
        let at = |answer: &str| outlet_of(answer, &TableTurn::default(), &[]);
        assert_eq!(at("Scade lunedì 3 novembre."), "Scade lunedì 3 novembre.\n\n_Attenzione al calendario: 3 novembre 2026 è martedì, non lunedì._");
        let noted = at("Scade lunedì 3 novembre.");
        assert_eq!(at(&noted), noted, "not twice");
    });
}

/// A label is any text cell of a result: every character a cell can hold is named literally (the
/// pattern is built from the cell), and a wide result with long notes cells is read.
#[test]
fn any_cell_is_a_label_and_wide_results_are_read() {
    let odd: Vec<String> = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~"
        .chars()
        .map(|c| format!("Cliente {c}{c} x"))
        .chain(["Tab\there".to_string(), "Negozio 🛒 centro".to_string(), "(?P<x>".to_string(), "a\\Qb\\E".to_string()])
        .collect();
    let mut chat = Chat::new(true);
    chat.remember_figures("x", true);
    let grouped: Vec<Vec<Value>> = odd.iter().enumerate().map(|(i, l)| vec![json!(l), json!(format!("{}.50", 1000 + i))]).collect();
    chat.remember_result("SELECT \"Cliente\", sum(\"Importo\") FROM t GROUP BY 1", &grouped);
    let right: Vec<String> = odd.iter().enumerate().map(|(i, l)| format!("{l}: {}.50 €", 1000 + i)).collect();
    assert_eq!(wrong(&chat, &right.join("\n")), Vec::<String>::new());
    let swapped: Vec<String> = odd.iter().enumerate().map(|(i, l)| format!("{l}: {}.50 €", 1001 + i)).collect();
    assert_eq!(wrong(&chat, &swapped.join("\n")).len(), odd.len(), "each label checked against its own row");
    let notes = "parola ".repeat(1000);
    let wide: Vec<Vec<Value>> = (0..200).map(|i| vec![json!(format!("Cliente {i}")), json!(notes.clone()), json!(format!("{}.25", 2000 + i))]).collect();
    chat.remember_result("SELECT \"Cliente\", \"Note\", \"Importo\" FROM t", &wide);
    let answer = (0..40).map(|i| format!("Cliente {i} ha {}.25 €.", 2000 + i)).collect::<Vec<_>>().join(" ");
    assert_eq!(wrong(&chat, &answer), Vec::<String>::new());
}

/// A call with no output, or one that does not parse, comes as Null: a query that did not answer.
#[test]
fn a_call_without_an_answer_is_a_query_that_did_not_answer() {
    italian(|| {
        let on = TableTurn { on: true, figures: vec![] };
        let null = Value::Null;
        let text = json!("not json");
        let queries = [Query { sql: Some("SELECT sum(x) FROM t"), answer: &null, this_turn: true }, Query { sql: None, answer: &text, this_turn: true }];
        assert_eq!(outlet_of("In totale 5.000,00 €.", &on, &queries), not_queried("In totale 5.000,00 €.", "5.000,00"));
        assert_eq!(outlet_of("Nessuna cifra.", &on, &queries), "Nessuna cifra.");
    });
}

/// The answer with the note a turn gets when its table was not queried: the text kept, the figures named.
fn not_queried(answer: &str, figures: &str) -> String {
    format!("{answer}\n\n_Attenzione: la tabella allegata non è stata interrogata, quindi queste cifre non vengono da lei e vanno verificate: {figures}._")
}

// A8 (6c, 0.6.0-rc.1): a picture and a table in one message; the model read the picture and did not
// query the table. The guard swapped the whole answer for a refusal, so the order number read from
// the picture was lost too. The answer stays; the figures no query gave are named after it.
#[test]
fn an_answer_whose_table_was_not_queried_is_kept_with_its_figures_named() {
    earendel_i18n::in_language(true, || {
        let mut chat = Chat::new(true);
        chat.remember_figures("Table sales: 12 rows", false);
        let answer = "The receipt is order 48213, paid on 3 March. The sales file has 12 rows.";
        let out = chat.guarded_answer(answer);
        assert!(out.starts_with(answer), "the model's text is kept byte for byte: {out}");
        assert_eq!(out, format!("{answer}\n\n_Careful: the attached table was not queried, so these figures do not come from it and need checking: 48213._"));
    });
}

#[test]
fn an_unfiltered_sum_of_nested_rows_is_flagged_even_for_a_file_only_reply() {
    italian(|| {
        let result = json!({"ok":true,"columns":["amount"],"rows":[["200"]],"outline_warning":"May double-count."});
        let on = TableTurn {on:true,figures:vec![]};
        let now = Query {sql: Some("SELECT sum(amount) FROM zones"),answer:&result,this_turn:true};
        assert_eq!(outlet_of("", &on, &[now,now]).matches("subtotali").count(), 1);
        assert_eq!(outlet_of("Ricevuto.", &on, &[Query {this_turn:false,..now}]), "Ricevuto.");
    });
}
