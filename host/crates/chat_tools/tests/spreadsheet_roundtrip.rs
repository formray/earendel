//! Exercise the file tool, then reopen its outputs independently of its serializers.
use calamine::{Data, Reader, Xlsx};
use earendel_chat_tools::{tabular, write::prepare};
use std::io::Cursor;

fn book(input: &str) -> Xlsx<Cursor<Vec<u8>>> {
    let payload =
        earendel_i18n::in_language(false, || prepare("Conti.xlsx", input, None).unwrap().1);
    calamine::open_workbook_from_rs(Cursor::new(payload)).unwrap()
}

#[test]
fn italian_text_and_multisheet_markdown_keep_amounts_codes_and_formula_results() {
    let mut wb = book(
        "# Bilancio\n\n| ID | Importo | Sconto | Netto | Data |\n|---|---|---|---|---|\n\
        | 00024 | € −1.234,50 | 12,5% | =B2*(1-C2) | 29/02/2024 |\n\
        | 00025 | -20,50 € | −0,5% | =B3*(1-C3) | 29/02/2023 |\n\
        | Totale | =SOMMA(B2:B3) | | =SOMMA(D2;D3) | |\n\n\
        # bilancio\n\n| Nota | Valore |\n|---|---|\n| articolo | 001 |",
    );
    assert_eq!(wb.sheet_names(), ["Bilancio", "bilancio (2)"]);
    let rows = wb.worksheet_range("Bilancio").unwrap();
    assert_eq!(rows[(1, 0)], Data::String("00024".into()));
    assert_eq!(rows[(1, 1)], Data::Float(-1234.5));
    assert_eq!(rows[(1, 2)], Data::Float(0.125));
    assert_eq!(rows[(1, 3)], Data::Float(-1080.1875));
    assert!(matches!(rows[(1,4)], Data::DateTime(d) if d.as_f64() == 45351.0));
    assert_eq!(rows[(2, 4)], Data::String("29/02/2023".into()));
    assert_eq!(rows[(2, 2)], Data::Float(-0.005));
    assert_eq!(rows[(3, 1)], Data::Float(-1255.0));
    assert_eq!(rows[(3, 3)], Data::Float(-1100.79));
    assert_eq!(
        wb.worksheet_formula("Bilancio")
            .unwrap()
            .get_value((3, 3))
            .unwrap(),
        "SUM(D2,D3)"
    );
    assert_eq!(
        wb.worksheet_range("bilancio (2)").unwrap()[(1, 1)],
        Data::String("001".into())
    );
}

#[test]
fn semicolon_and_tab_tables_preserve_decimal_commas_quotes_and_bom() {
    for sep in [';', '\t'] {
        let input = format!("\u{feff}Codice{sep}Nota{sep}Valore{sep}Quota\r\n0012{sep}\"caffè{sep} \"\"blu\"\"\"{sep}−1.234,56{sep}2,5%\r\n");
        let mut wb = book(&input);
        let rows = wb.worksheet_range_at(0).unwrap().unwrap();
        assert_eq!(rows.get_size(), (2, 4));
        assert_eq!(rows[(0, 0)], Data::String("Codice".into()));
        assert_eq!(rows[(1, 0)], Data::String("0012".into()));
        assert_eq!(rows[(1, 1)], Data::String(format!("caffè{sep} \"blu\"")));
        assert_eq!(rows[(1, 2)], Data::Float(-1234.56));
        assert_eq!(rows[(1, 3)], Data::Float(0.025));
    }
}

#[test]
fn unambiguous_fractional_groups_and_malformed_signs_are_not_rescaled() {
    let mut wb = book(
        "| Quantità | Costo | Aliquota | Rif | Altro |\n|---|---|---|---|---|\n\
        | 0,025 | 1.234,567 | −0,125% | --7 | 12) |\n\
        | 1,500 | 1,234.5678 | (5,5%) | (99 | 1234567890123456 |",
    );
    let rows = wb.worksheet_range_at(0).unwrap().unwrap();
    for (r, values) in [
        (1, [0.025, 1234.567, -0.00125]),
        (2, [1500.0, 1234.5678, -0.055]),
    ] {
        for (c, value) in values.into_iter().enumerate() {
            assert_eq!(rows[(r, c)], Data::Float(value));
        }
    }
    for (r, c, text) in [
        (1, 3, "--7"),
        (1, 4, "12)"),
        (2, 3, "(99"),
        (2, 4, "1234567890123456"),
    ] {
        assert_eq!(rows[(r, c)], Data::String(text.into()));
    }
}

#[test]
fn formula_literals_survive_translation_and_uncomputed_dependencies_are_not_zeroes() {
    let mut wb = book(
        "| A | B | C | D |\n|---|---|---|---|\n\
        | 5 | =SE(A2>0;\"SOMMA(x); ok\";\"\") | =B2+1 | =SUM(A2:A2) |",
    );
    let formulas = wb.worksheet_formula(&wb.sheet_names()[0]).unwrap();
    assert_eq!(
        formulas.get_value((1, 1)).unwrap(),
        "IF(A2>0,\"SOMMA(x); ok\",\"\")"
    );
    let rows = wb.worksheet_range_at(0).unwrap().unwrap();
    assert_eq!(rows[(1, 2)], Data::Empty);
    assert_eq!(rows[(1, 3)], Data::Float(5.0));
}

#[test]
fn csv_preserves_raw_input_and_markdown_cell_boundaries_and_symbols() {
    let raw = "Codice;Valore\r\n0002;−0,25\r\n";
    assert_eq!(prepare("Lista.csv", raw, None).unwrap().1, raw.as_bytes());
    let md =
        "| Codice | Stato | Valore |\n|---|---|---|\n| **0002** | ✓ A \\| B, \"blu\" | −0,25 |";
    let csv = String::from_utf8(prepare("Lista.csv", md, None).unwrap().1).unwrap();
    // Attachment reader uses its own record parser, not pycompat's CSV writer.
    let parsed = tabular::parse(&csv, Some(','));
    assert_eq!(parsed.columns, ["Codice", "Stato", "Valore"]);
    assert_eq!(tabular::get(&parsed.rows[0], "Codice"), "0002");
    assert_eq!(tabular::get(&parsed.rows[0], "Stato"), "✓ A | B, \"blu\"");
    assert_eq!(tabular::get(&parsed.rows[0], "Valore"), "−0,25");
}

#[test]
fn raw_tables_are_not_reinterpreted_as_markdown_or_formula_markup() {
    let source = "Codice,Nota,Origine\n0002,\"prima\n|testo|testo|\ndopo\",**=1+2**\n";
    assert_eq!(
        prepare("Lista.csv", source, None).unwrap().1,
        source.as_bytes()
    );
    let mut wb = book(source);
    let rows = wb.worksheet_range_at(0).unwrap().unwrap();
    assert_eq!(
        rows[(1, 1)],
        Data::String("prima\n|testo|testo|\ndopo".into())
    );
    assert_eq!(rows[(1, 2)], Data::String("**=1+2**".into()));
}

#[test]
fn missing_formula_values_do_not_create_false_totals() {
    let mut wb = book("A,B,C,D\n=1/0,=A2+3,=SUM(A2:B2),=2*4\n");
    let rows = wb.worksheet_range_at(0).unwrap().unwrap();
    assert_eq!(rows[(1, 1)], Data::Empty);
    assert_eq!(rows[(1, 2)], Data::Empty);
    assert_eq!(rows[(1, 3)], Data::Float(8.0));
}

#[test]
fn local_formula_translation_distinguishes_decimal_commas_arguments_and_quoted_sheets() {
    let mut wb = book("# Base\n\n| Importo | Formula |\n|---|---|\n| 10 | =SOMMA(1,5;2,25) |\n\
        | 12 | =SUM(1,2) |\n| 13 | ='Totali; 2026'!A2 |\n\n# Totali; 2026\n\n| Valore |\n|---|\n| 13 |");
    let formulas = wb.worksheet_formula("Base").unwrap();
    assert_eq!(formulas.get_value((1, 1)).unwrap(), "SUM(1.5,2.25)");
    assert_eq!(formulas.get_value((2, 1)).unwrap(), "SUM(1,2)");
    assert_eq!(formulas.get_value((3, 1)).unwrap(), "'Totali; 2026'!A2");
    let rows = wb.worksheet_range("Base").unwrap();
    assert_eq!(rows[(1, 1)], Data::Float(3.75));
    assert_eq!(rows[(2, 1)], Data::Float(3.0));
}

#[test]
fn old_dates_do_not_gain_the_fictitious_excel_leap_day() {
    let mut wb =
        book("Data,Valore\n1900-01-01,1\n1900-02-28,2\n1900-02-29,3\n1900-03-01,4\n1899-12-01,5");
    let rows = wb.worksheet_range_at(0).unwrap().unwrap();
    for (r, expected) in [(1, 1.0), (2, 59.0), (4, 61.0)] {
        assert!(
            matches!(rows[(r,0)], Data::DateTime(d) if d.as_f64() == expected),
            "{:?}",
            rows[(r, 0)]
        );
    }
    assert_eq!(rows[(3, 0)], Data::String("1900-02-29".into()));
    assert_eq!(rows[(5, 0)], Data::String("1899-12-01".into()));
}

#[test]
fn local_array_constants_and_small_nonzero_results_are_preserved() {
    let mut wb =
        book("| Valore | Formula |\n|---|---|\n| 1 | =SUM({1,2;3,4}) |\n| 2 | =1/100000000000 |");
    let formulas = wb.worksheet_formula(&wb.sheet_names()[0]).unwrap();
    assert_eq!(formulas.get_value((1, 1)).unwrap(), "SUM({1,2;3,4})");
    let rows = wb.worksheet_range_at(0).unwrap().unwrap();
    assert_eq!(rows[(2, 1)], Data::Float(1e-11));
}

#[test]
fn a_large_range_stays_a_formula_without_materializing_every_cell_in_memory() {
    use earendel_chat_tools::xlsx::xlsx_evaluate;
    let mut requests = 0;
    let cached = xlsx_evaluate("SUM(A1:XFD1048576)", &mut |_, _| {
        requests += 1;
        Err(())
    });
    assert_eq!(cached, None);
    assert_eq!(requests, 0);
}

#[test]
fn explicit_precision_is_visible_and_a_formula_minus_is_an_operator() {
    use std::io::Read;
    let input = "| Costo | Aliquota | Formula |\n|---|---|---|\n| 1,2345 € | −0,125% | =−A2 |";
    let payload = prepare("Precisione.xlsx", input, None).unwrap().1;
    let mut archive = zip::ZipArchive::new(Cursor::new(&payload)).unwrap();
    let mut styles = String::new();
    archive
        .by_name("xl/styles.xml")
        .unwrap()
        .read_to_string(&mut styles)
        .unwrap();
    assert!(
        styles.contains("#,##0.0000 ") && styles.contains("0.000%"),
        "{styles}"
    );
    let mut wb = book(input);
    let formulas = wb.worksheet_formula(&wb.sheet_names()[0]).unwrap();
    assert_eq!(formulas.get_value((1, 2)).unwrap(), "-A2");
    let rows = wb.worksheet_range_at(0).unwrap().unwrap();
    assert_eq!(rows[(1, 2)], Data::Float(-1.2345));
}
