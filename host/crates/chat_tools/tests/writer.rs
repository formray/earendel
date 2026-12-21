//! Port of tests/test_file_formats.py (FormatTests, EpubTests, DocumentModelTests,
//! RuleIsNotAPageTests, XlsxTests, DocxTests, ResultTests, FormatRefusalTests, ReplaceTests) and the
//! receipt case of tests/test_file_actions.py: the file tool renders the real format from the
//! content the model writes. The files are read back with independent readers (zip, calamine,
//! regular expressions over the XML), never with the writer's own code.
//!
//! Not ported here (the writers they test are not in Rust yet): RichPdfTests and
//! PdfOutlineAndTableTests (fpdf2's layout), every pptx case (python-pptx), test_document_layout.py.

use earendel_chat_tools::markdown::{column_aligns, md_blocks, md_document, md_runs, plain, Align, Block, Doc, Run};
use earendel_chat_tools::write::{self, prepare, write_file, Files, Ledger, Refused};
use earendel_chat_tools::{pdf, xlsx};
use pycompat::re::{Re, S};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Read;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/writer").join(name)).unwrap()
}

fn italian<T>(f: impl FnOnce() -> T) -> T {
    earendel_i18n::in_language(false, f)
}

fn made(name: &str, content: &str) -> Vec<u8> {
    prepare(name, content, None).unwrap().1
}

fn refused(name: &str, content: &str) -> String {
    match prepare(name, content, None) {
        Err(e) => e.message().to_string(),
        Ok(_) => panic!("{name} was made"),
    }
}

/// The text shown on each page, read from the PDF's own content streams.
fn pdf_text(payload: &[u8]) -> Vec<String> {
    let latin = |b: &[u8]| b.iter().map(|&c| windows_1252(c)).collect::<String>();
    let raw = latin(payload);
    let mut pages = Vec::new();
    for stream in Re::compile(r"stream\n(.*?)\nendstream", S).finditer(&raw) {
        let shown: Vec<String> = Re::compile(r"\(((?:\\.|[^\\)])*)\)\s*Tj", 0)
            .finditer(stream.group(1).unwrap())
            .iter()
            .map(|m| Re::compile(r"\\(.)", 0).sub(r"\1", m.group(1).unwrap(), 0))
            .collect();
        pages.push(shown.join(" "));
    }
    pages
}

fn windows_1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ',
        '\u{9d}', 'ž', 'Ÿ',
    ];
    if (0x80..0xA0).contains(&b) {
        HIGH[(b - 0x80) as usize]
    } else {
        b as char
    }
}

fn parts(payload: &[u8]) -> BTreeMap<String, String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(payload.to_vec())).unwrap();
    let mut out = BTreeMap::new();
    for i in 0..archive.len() {
        let mut f = archive.by_index(i).unwrap();
        let mut s = String::new();
        f.read_to_string(&mut s).unwrap();
        out.insert(f.name().to_string(), s);
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&")
}

/// The paragraphs of a Word document, each as its runs' text.
fn paragraphs(document: &str) -> Vec<String> {
    Re::compile(r"<w:p[ >].*?</w:p>", 0)
        .finditer(document)
        .iter()
        .map(|p| Re::compile(r"<w:t[^>]*>([^<]*)</w:t>", 0).finditer(p.as_str()).iter().map(|t| unescape(t.group(1).unwrap())).collect())
        .collect()
}

#[test]
fn pdf_pages_carry_the_markdown_text_without_its_marks() {
    let payload = made("Earendel-presentazione.pdf", &fixture("deck.md"));
    let pages = pdf_text(&payload);
    assert_eq!(pages.len(), 2, "a [pagebreak] line starts a new page");
    let text = pages.join(" ");
    for words in ["Earendel", "La stella più lontana.", "Progetti veri — scrive", "0 € «gratis», “sempre”", "Gemma 4 26B"] {
        assert!(text.contains(words), "{words}: {text}");
    }
    assert!(!text.contains("**") && !text.contains("## ") && !text.contains("|---"));
    assert!(payload.windows(14).any(|w| w == b"Helvetica-Bold"), "headings are set in bold");
}

#[test]
fn pdf_lines_stay_inside_the_page() {
    let heading = "# UN TITOLO MOLTO LUNGO IN MAIUSCOLO CHE POTREBBE USCIRE DAL BORDO DESTRO DELLA PAGINA";
    let payload = String::from_utf8_lossy(&made("a.pdf", heading)).to_string();
    let lines: Vec<String> = Re::compile(r"BT /F2 22 Tf 50 \d+ Td \(([^)]*)\) Tj ET", 0).finditer(&payload).iter().map(|m| m.group(1).unwrap().to_string()).collect();
    assert!(lines.len() >= 3, "{lines:?}");
    assert!(lines.iter().all(|l| l.len() <= 34), "{lines:?}");
    let text = pdf_text(&made("a.pdf", "Richiesta → consegna, *Esempio illustrativo*.")).join(" ");
    assert!(text.contains("Richiesta -> consegna, Esempio illustrativo."), "{text}");
}

#[test]
fn pdf_is_checked_before_it_is_announced() {
    let deck = fixture("deck.md");
    assert!(pdf::readable(&made("a.pdf", &deck), &deck));
    assert!(!pdf::readable(b"%PDF-1.4\n%%EOF\n", &deck));
    // An independent reader opens it with its text.
    let text = earendel_documents::extract_in_thread(earendel_documents::Kind::of("a.pdf").unwrap(), &made("a.pdf", &deck), &earendel_documents::LIMITS);
    let text = format!("{text:?}");
    assert!(text.contains("Progetti veri"), "{text}");
}

#[test]
fn docx_has_bold_headings_and_the_text() {
    let document = parts(&made("earendel.docx", &fixture("deck.md")))["word/document.xml"].clone();
    let paras = paragraphs(&document);
    assert!(paras.iter().any(|p| p.contains("Progetti veri — scrive")), "{paras:?}");
    assert!(document.contains("<w:b/>"));
    assert!(!document.contains("**") && !document.contains("## "));
}

#[test]
fn a_markdown_table_becomes_rows_in_xlsx_and_csv() {
    let xml = parts(&made("modelli.xlsx", &fixture("deck.md")))["xl/worksheets/sheet1.xml"].clone();
    assert!(xml.contains(">Livello<") && xml.contains(">Gemma 4 26B<") && !xml.contains("---"));
    let data = made("modelli.csv", &fixture("deck.md"));
    assert_eq!(String::from_utf8(data).unwrap(), "Livello,Modello\nLight,Qwen3.5 4B\nMedium,Gemma 4 26B\n");
    assert_eq!(made("a.csv", "a,b\n1,2\n"), b"a,b\n1,2\n", "a CSV written as CSV stays as written");
}

#[test]
fn markdown_and_text_are_written_as_given() {
    let deck = fixture("deck.md");
    assert_eq!(made("deck.md", &deck), deck.as_bytes());
    assert_eq!(made("deck.txt", &deck), deck.as_bytes());
}

#[test]
fn pptx_is_refused_plainly_while_its_writer_is_not_here() {
    italian(|| {
        let said = refused("earendel.pptx", &fixture("deck.md"));
        assert!(said.contains("PDF") && said.contains("Word"), "{said}");
    });
}

#[test]
fn formats_that_cannot_be_made_are_refused_plainly_not_written_as_text() {
    italian(|| {
        for name in ["a.doc", "a.xls", "a.ppt", "a.key", "a.pages", "a.odt"] {
            assert!(refused(name, "x").contains("PDF"), "{name}");
        }
    });
}

#[test]
fn binary_formats_without_a_writer_are_never_text_under_their_name() {
    italian(|| {
        for name in ["a.mp3", "a.mp4", "a.gif", "a.png", "a.jpg", "a.sqlite", "a.db", "a.zip", "a.tar", "a.wav", "a.webp", "a.mobi", "a.bin"] {
            let said = refused(name, "x");
            assert!(said.contains("PDF") && said.contains("EPUB") && said.contains("programma"), "{name}: {said}");
        }
    });
    for name in [
        "a.tex", "a.sql", "a.yaml", "a.xml", "a.ini", "a.toml", "a.sh", "a.html", "a.css", "a.js", "a.json", "a.svg", "a.srt", "a.vtt", "a.ics", "a.vcf", "a.bib", "a.rs",
        "a.go", "a.Makefile", "Dockerfile", "a.py", "a.ts", "a.c", "a.h", "a.cpp", "a.java", "a.rb", "a.php", "a.swift", "a.kt", "a.log", ".env", "app.env", "a.dot",
        "a.gpx", "a.geojson", "a.ipynb", "a.md", "a.txt", "a.tsv", "a.yml", "a.cfg",
    ] {
        assert_eq!(made(name, "x = 1\n"), b"x = 1\n", "{name}");
    }
}

#[test]
fn epub_is_a_zip_with_the_mimetype_first_and_stored() {
    let payload = made("the-lantern.epub", &fixture("story.md"));
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(payload.clone())).unwrap();
    {
        let first = archive.by_index(0).unwrap();
        assert_eq!(first.name(), "mimetype");
        assert_eq!(first.compression(), zip::CompressionMethod::Stored);
    }
    assert_eq!(&payload[30..38], b"mimetype");
    assert_eq!(parts(&payload)["mimetype"], "application/epub+zip");
}

#[test]
fn epub_package_lists_every_chapter_in_order_and_each_is_xhtml_with_its_text() {
    let files = parts(&made("the-lantern.epub", &fixture("story.md")));
    let container = &files["META-INF/container.xml"];
    let opf_path = Re::compile(r#"full-path="([^"]+)""#, 0).search(container).unwrap().group(1).unwrap().to_string();
    let opf = &files[&opf_path];
    let base = opf_path.rsplit_once('/').map(|(b, _)| format!("{b}/")).unwrap_or_default();
    assert!(opf.contains(r#"version="3.0""#));
    assert!(opf.contains("<dc:title>The Lantern</dc:title>"));
    assert!(Re::compile(r"<dc:identifier[^>]*>urn:uuid:[0-9a-f-]{36}</dc:identifier>", 0).is_search(opf));
    assert!(Re::compile(r"<dc:language>\w+</dc:language>", 0).is_search(opf));
    let items: BTreeMap<String, String> = Re::compile(r#"<item id="([^"]+)" href="([^"]+)""#, 0)
        .finditer(opf)
        .iter()
        .map(|m| (m.group(1).unwrap().to_string(), m.group(2).unwrap().to_string()))
        .collect();
    let spine: Vec<String> = Re::compile(r#"<itemref idref="([^"]+)"/>"#, 0).finditer(opf).iter().map(|m| items[m.group(1).unwrap()].clone()).collect();
    let texts: Vec<String> = spine
        .iter()
        .map(|href| {
            let page = &files[&format!("{base}{href}")];
            let body = Re::compile(r"<body>(.*)</body>", S).search(page).unwrap().group(1).unwrap().to_string();
            unescape(&Re::compile(r"<[^>]+>", 0).sub("", &body, 0))
        })
        .collect();
    let chapters: Vec<&String> = texts.iter().filter(|t| t.contains("Chapter")).collect();
    assert_eq!(chapters.len(), 3);
    assert!(chapters[0].contains("Chapter 1: The Keeper's Hour"));
    assert!(chapters[0].contains("Elias climbed the hundred steps at dusk."));
    assert!(chapters[0].contains("cold & silent <as ever>"));
    assert!(!chapters[0].contains("**"));
    assert!(chapters[1].contains("Wind"));
    assert!(chapters[2].contains("The ship came home."));
    let nav = &files[&format!("{base}nav.xhtml")];
    let links: Vec<String> = Re::compile(r"<a [^>]*>([^<]*)</a>", 0).finditer(nav).iter().map(|m| unescape(m.group(1).unwrap())).collect();
    assert_eq!(links[links.len() - 3..], ["Chapter 1: The Keeper's Hour", "Chapter 2: The Storm", "Chapter 3: Morning"]);
}

#[test]
fn bold_italic_code_and_links_become_runs() {
    let runs = md_runs("a **Total: 5 €** and *thanks* `x=1` [terms](https://e.x/t) end");
    let r = |text: &str, bold, italic, code, link: Option<&str>| Run { text: text.into(), bold, italic, code, link: link.map(str::to_string) };
    assert!(runs.contains(&r("Total: 5 €", true, false, false, None)));
    assert!(runs.contains(&r("thanks", false, true, false, None)));
    assert!(runs.contains(&r("x=1", false, false, true, None)));
    assert!(runs.contains(&r("terms", false, false, false, Some("https://e.x/t"))));
    assert_eq!(plain(&runs), "a Total: 5 € and thanks x=1 terms end");
}

#[test]
fn blocks_keep_tables_lists_rules_code_and_page_breaks() {
    let blocks = md_document(&fixture("invoice.md"));
    let tables: Vec<&Doc> = blocks.iter().filter(|b| matches!(b, Doc::Table(..))).collect();
    assert_eq!(tables.len(), 1);
    let Doc::Table(rows, aligns) = tables[0] else { unreachable!() };
    assert_eq!(rows[0], ["Description", "Hours", "Rate (EUR/h)", "Amount (EUR)"]);
    assert_eq!(rows.len(), 3, "the separator row is not a row");
    assert_eq!(column_aligns(rows, aligns.as_deref()), [Align::L, Align::R, Align::R, Align::R]);
    let items: Vec<(usize, Option<String>)> = blocks.iter().filter_map(|b| if let Doc::Item(l, label, _) = b { Some((*l, label.clone())) } else { None }).collect();
    assert_eq!(items, [(0, Some("1.".into())), (0, Some("2.".into())), (1, None), (0, None)]);
    assert!(blocks.contains(&Doc::Rule) && blocks.contains(&Doc::Break));
    assert!(blocks.contains(&Doc::Code("let total = 524.60;".into())));
    let levels: Vec<usize> = blocks.iter().filter_map(|b| if let Doc::Heading(l, _) = b { Some(*l) } else { None }).collect();
    assert_eq!(levels, [1, 1]);
}

#[test]
fn the_model_reads_rules_not_page_breaks() {
    let separated = fixture("separated_invoice.md");
    let blocks = md_document(&separated);
    assert!(!blocks.contains(&Doc::Break));
    assert_eq!(blocks.iter().filter(|b| **b == Doc::Rule).count(), 3);
    assert!(!md_blocks(&separated).contains(&Block::Break));
    assert!(!md_blocks("a\n\n***\n\nb\n\n___\n\nc").contains(&Block::Break));
}

#[test]
fn the_plain_pdf_invoice_is_one_page_and_a_marker_still_breaks() {
    assert_eq!(pdf_text(&made("invoice.pdf", &fixture("separated_invoice.md"))).len(), 1);
    assert_eq!(pdf_text(&made("a.pdf", "# One\n\n[pagebreak]\n\n# Two\n")).len(), 2);
}

#[test]
fn the_word_invoice_has_no_page_break() {
    let document = |text: &str| parts(&made("invoice.docx", text))["word/document.xml"].clone();
    assert!(!document(&fixture("separated_invoice.md")).contains(r#"w:type="page""#));
    assert!(document("# One\n\n[pagebreak]\n\n# Two\n").contains(r#"w:type="page""#));
}

fn sheet_xml(payload: &[u8]) -> BTreeMap<String, String> {
    parts(payload)
}

fn has(xml: &str, pattern: &str) -> bool {
    Re::compile(pattern, 0).is_search(xml)
}

#[test]
fn numbers_are_numbers_and_typed_totals_become_sums() {
    let p = sheet_xml(&made("budget.xlsx", &fixture("budget.md")));
    let first = &p["xl/worksheets/sheet1.xml"];
    assert!(has(first, r#"<c r="B2"[^>]*><v>1500</v></c>"#), "a number, not a string");
    assert!(has(first, r#"<c r="B3"[^>]*><v>520.5</v></c>"#));
    assert!(has(first, r#"<c r="B4"[^>]*><f>SUM\(B2:B3\)</f><v>2020.5</v></c>"#), "the typed total row is a sum: {first}");
    assert!(has(first, r#"<c r="E2"[^>]*><f>SUM\(B2:D2\)</f><v>4550</v></c>"#), "the typed total column is a sum");
    assert!(first.contains(r#"state="frozen""#) && first.contains("<cols>"));
    assert!(p["xl/workbook.xml"].contains(r#"fullCalcOnLoad="1""#));
}

#[test]
fn headings_name_the_sheets_and_formulas_dates_percent_currency() {
    italian(|| {
        let p = sheet_xml(&made("budget.xlsx", &fixture("budget.md")));
        let names: Vec<String> = Re::compile(r#"<sheet name="([^"]+)""#, 0).finditer(&p["xl/workbook.xml"]).iter().map(|m| m.group(1).unwrap().to_string()).collect();
        assert_eq!(names, ["Monthly Budget — Illustrative", "Rates"]);
        let second = &p["xl/worksheets/sheet2.xml"];
        assert!(has(second, r#"<c r="B2"[^>]*><v>0.22</v></c>"#), "{second}");
        assert!(has(second, r#"<c r="C2"[^>]*><v>1234.5</v></c>"#));
        assert!(has(second, r#"<c r="D2"[^>]*><v>46387</v></c>"#), "a date is a date serial");
        assert!(has(second, r#"<c r="D3"[^>]*><v>46387</v></c>"#));
        assert!(has(second, r#"<c r="E2" [^>]*t="inlineStr"><is><t[^>]*>00123</t>"#), "a code keeps its zeros");
        assert!(has(second, r#"<c r="F2"[^>]*><f>C2\*B2</f><v>271.59</v></c>"#));
        assert!(has(second, r#"<c r="F3"[^>]*><f>SUM\(C2:C3\)</f><v>1314.5</v></c>"#));
    });
    assert_eq!(xlsx::xlsx_number("4111111111111111"), None, "sixteen digits stay text, not a rounded number");
    assert_eq!(xlsx::xlsx_number("123456789012345"), Some((123456789012345.0, "int".into())));
}

#[test]
fn headingless_budget_uses_the_workbook_title_across_app_languages() {
    for (english, filename, content, title) in [(false, "Monthly Budget.xlsx", "Category,Amount\nRent,800", "Monthly Budget"), (true, "Spese mensili.xlsx", "Categoria,Importo\nAffitto,800", "Spese mensili")] {
        let xml = earendel_i18n::in_language(english, || sheet_xml(&made(filename, content))["xl/workbook.xml"].clone());
        assert!(xml.contains(&format!(r#"<sheet name="{title}""#)), "{xml}");
    }
}

#[test]
fn a_sheet_without_a_heading_is_named_in_the_apps_language() {
    let english = earendel_i18n::in_language(true, || sheet_xml(&made("a.xlsx", "a,b\n1,2\n"))["xl/workbook.xml"].clone());
    let italian = earendel_i18n::in_language(false, || sheet_xml(&made("a.xlsx", "a,b\n1,2\n"))["xl/workbook.xml"].clone());
    assert!(english.contains(r#"<sheet name="Sheet1""#));
    assert!(italian.contains(r#"<sheet name="Foglio1""#));
}

#[test]
fn a_spreadsheet_reader_reads_types_formulas_and_sheets() {
    use calamine::{Data, Reader, Xlsx};
    let payload = made("budget.xlsx", &fixture("budget.md"));
    let mut book: Xlsx<_> = calamine::open_workbook_from_rs(std::io::Cursor::new(payload)).unwrap();
    assert_eq!(book.sheet_names(), ["Monthly Budget — Illustrative", "Rates"]);
    let first = book.worksheet_range("Monthly Budget — Illustrative").unwrap();
    assert_eq!(first.get_value((1, 1)), Some(&Data::Float(1500.0)));
    assert_eq!(first.get_value((3, 4)), Some(&Data::Float(6170.5)), "a cached value for viewers that do not compute");
    let formulas = book.worksheet_formula("Monthly Budget — Illustrative").unwrap();
    assert_eq!(formulas.get_value((3, 1)).map(String::as_str), Some("SUM(B2:B3)"));
    let second = book.worksheet_range("Rates").unwrap();
    assert_eq!(second.get_value((1, 4)), Some(&Data::String("00123".into())));
    let date = second.get_value((1, 3)).unwrap();
    assert!(matches!(date, Data::DateTime(d) if d.as_f64() == 46387.0), "a date: {date:?}");
    let styles = &parts(&made("budget.xlsx", &fixture("budget.md")))["xl/styles.xml"];
    assert!(styles.contains("€") && styles.contains("$"), "currency formats: {styles}");
}

#[test]
fn the_word_xml_has_heading_styles_lists_a_table_and_a_page_break() {
    let p = parts(&made("invoice.docx", &fixture("invoice.md")));
    let document = &p["word/document.xml"];
    assert!(document.contains(r#"<w:pStyle w:val="Heading1"/>"#));
    assert!(p["word/styles.xml"].contains(r#"w:styleId="Heading1""#));
    assert!(document.contains("<w:numPr>"));
    assert!(p["word/numbering.xml"].contains("<w:abstractNum "));
    assert_eq!(document.matches("<w:tbl>").count(), 1);
    assert!(document.contains(r#"<w:br w:type="page"/>"#));
    assert!(document.contains("<w:hyperlink r:id="));
    assert!(p["word/_rels/document.xml.rels"].contains("https://example.com/terms"));
}

#[test]
fn word_runs_lists_and_the_table_read_back() {
    let p = parts(&made("invoice.docx", &fixture("invoice.md")));
    let document = &p["word/document.xml"];
    let paras: Vec<&str> = Re::compile(r"<w:p[ >].*?</w:p>", 0).finditer(document).iter().map(|m| m.as_str()).collect();
    let style_of = |text: &str| {
        let p = paras.iter().find(|p| paragraphs(p).first().is_some_and(|t| t == text)).unwrap();
        Re::compile(r#"<w:pStyle w:val="([^"]+)"/>"#, 0).search(p).map(|m| m.group(1).unwrap().to_string())
    };
    assert_eq!(style_of("Invoice").as_deref(), Some("Heading1"));
    assert_eq!(style_of("Second page").as_deref(), Some("Heading1"));
    let run_with = |text: &str| Re::compile(&format!(r"<w:r>(?:(?!</w:r>).)*>{}</w:t></w:r>", pycompat::re::escape(text)), 0).search(document).unwrap().as_str().to_string();
    assert!(run_with("Total due: EUR 524.60").contains("<w:b/>"));
    assert!(!run_with("Subtotal: EUR 430.00").contains("<w:b/>"));
    let lines = paras.iter().find(|p| p.contains("Subtotal")).unwrap();
    assert_eq!(lines.matches("<w:br/>").count(), 2, "the lines the model wrote stay lines");
    assert!(run_with("Thank you").contains("<w:i/>"));
    let nested = paras.iter().find(|p| p.contains("a nested point")).unwrap();
    assert!(nested.contains(r#"<w:ilvl w:val="1"/>"#), "the nested point is one level in");
    for item in ["First step", "Second step", "a bullet"] {
        assert!(paras.iter().find(|p| p.contains(item)).unwrap().contains("<w:numPr>"), "{item}: real Word lists");
    }
    assert!(has(&p["word/numbering.xml"], r#"w:ilvl="1">\s*<w:start w:val="1"/>\s*<w:numFmt w:val="bullet"/>"#), "a bullet under a numbered step stays a bullet");
    let table = Re::compile(r"<w:tbl>.*?</w:tbl>", 0).search(document).unwrap().as_str().to_string();
    assert!(table.contains("<w:tblBorders>"));
    let rows: Vec<&str> = Re::compile(r"<w:tr>.*?</w:tr>", 0).finditer(&table).iter().map(|m| m.as_str()).collect();
    assert_eq!(rows.len(), 3);
    let header: Vec<String> = Re::compile(r"<w:tc>.*?</w:tc>", 0).finditer(rows[0]).iter().map(|c| paragraphs(c.as_str()).concat()).collect();
    assert_eq!(header, ["Description", "Hours", "Rate (EUR/h)", "Amount (EUR)"]);
    assert!(Re::compile(r"<w:r>.*?</w:r>", 0).finditer(rows[0]).iter().all(|r| r.as_str().contains("<w:b/>")));
    let amount = Re::compile(r"<w:tc>.*?</w:tc>", 0).finditer(rows[1])[3].as_str().to_string();
    assert!(amount.contains(r#"<w:jc w:val="right"/>"#), "numbers right-aligned");
    let code = paras.iter().find(|p| p.contains("let total")).unwrap();
    assert!(code.contains(r#"<w:pStyle w:val="Code"/>"#));
    // An independent reader opens the document with its text.
    let text = format!("{:?}", earendel_documents::extract_in_thread(earendel_documents::Kind::of("a.docx").unwrap(), &made("invoice.docx", &fixture("invoice.md")), &earendel_documents::LIMITS));
    assert!(text.contains("Consulting") && text.contains("Total due"), "{text}");
}

/// A chat's files in memory: what was stored and replaced.
#[derive(Default)]
struct Fake {
    stored: RefCell<Vec<(String, Vec<u8>, String)>>,
    replaced: RefCell<Vec<(String, String, Vec<u8>)>>,
    fail: bool,
}

impl Files for Fake {
    fn earlier(&self, name: &str) -> Option<String> {
        self.stored.borrow().iter().position(|(n, _, _)| n == name).map(|i| format!("id-{i}"))
    }
    fn replace(&self, id: &str, name: &str, payload: &[u8], _kind: &str) -> Result<(), String> {
        self.replaced.borrow_mut().push((id.into(), name.into(), payload.to_vec()));
        Ok(())
    }
    fn store(&self, name: &str, payload: &[u8], kind: &str) -> Result<String, String> {
        if self.fail {
            return Err("disk".into());
        }
        self.stored.borrow_mut().push((name.into(), payload.to_vec(), kind.into()));
        Ok(format!("id-{}", self.stored.borrow().len() - 1))
    }
    fn link(&self, id: &str) -> String {
        format!("/earendel/chat/v1/attachments/{id}/content")
    }
}

#[test]
fn the_result_says_the_file_exists_and_gives_its_link() {
    let (ledger, files) = (Ledger::default(), Fake::default());
    let written = italian(|| write_file(&ledger, &files, ("chat", "reply"), Some("Earendel.pdf"), Some(&fixture("deck.md")), None));
    let result: Value = serde_json::from_str(&written.output).unwrap();
    assert_eq!(result["ok"], true);
    assert_eq!(result["link"], "/earendel/chat/v1/attachments/id-0/content");
    let note = result["note"].as_str().unwrap();
    assert!(note.contains("[Earendel.pdf](/earendel/chat/v1/attachments/id-0/content)") && note.contains("write_file"), "{note}");
    assert_eq!(written.card.unwrap().id, "id-0");
    assert_eq!(files.stored.borrow()[0].2, "application/pdf");
}

#[test]
fn the_receipt_matches_what_was_stored() {
    let (ledger, files) = (Ledger::default(), Fake::default());
    let written = write_file(&ledger, &files, ("chat", "reply"), Some("nota.md"), Some("# Titolo\n\nTesto."), None);
    let receipt: Value = serde_json::from_str(&written.output).unwrap();
    use sha2_hex::hex;
    assert_eq!(receipt["sha256"], hex("# Titolo\n\nTesto.".as_bytes()));
    assert_eq!(receipt["file"]["size"], files.stored.borrow()[0].1.len());
    assert_eq!(receipt["file"]["content_type"], files.stored.borrow()[0].2);
}

mod sha2_hex {
    pub fn hex(data: &[u8]) -> String {
        use sha2::Digest;
        sha2::Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
    }
}

#[test]
fn an_exact_retry_replays_the_receipt_and_writes_nothing_more() {
    let (ledger, files) = (Ledger::default(), Fake::default());
    let first = write_file(&ledger, &files, ("chat", "reply"), Some("a.txt"), Some("one"), None);
    let again = write_file(&ledger, &files, ("chat", "reply"), Some("a.txt"), Some("one"), None);
    assert_eq!(first.output, again.output);
    assert_eq!(files.stored.borrow().len(), 1);
    // Another answer writes again (and replaces the file of the same name).
    write_file(&ledger, &files, ("chat", "next"), Some("a.txt"), Some("two"), None);
    assert_eq!(files.replaced.borrow().len(), 1);
}

#[test]
fn an_unavailable_format_answers_the_model_plainly() {
    let (ledger, files) = (Ledger::default(), Fake::default());
    let written = italian(|| write_file(&ledger, &files, ("chat", "reply"), Some("deck.pptx"), Some(&fixture("deck.md")), None));
    assert!(written.output.contains("PDF") && written.output.contains("PowerPoint"), "{}", written.output);
}

#[test]
fn a_binary_format_is_a_final_refusal_the_host_can_show() {
    let (ledger, files) = (Ledger::default(), Fake::default());
    let written = italian(|| write_file(&ledger, &files, ("chat", "reply"), Some("library.sqlite"), Some("CREATE TABLE books (id INTEGER);"), None));
    let result: Value = serde_json::from_str(&written.output).unwrap();
    assert_eq!((result["ok"].as_bool(), result["operation"].as_str(), result["refused"].as_str()), (Some(false), Some("write_file"), Some("format")));
    let message = result["message"].as_str().unwrap();
    assert!(message.contains(".sqlite") && message.contains("EPUB"));
    assert!(written.refused_format && files.stored.borrow().is_empty());
}

#[test]
fn the_same_name_in_the_same_chat_replaces_the_earlier_file() {
    let (ledger, files) = (Ledger::default(), Fake::default());
    let first: Value = serde_json::from_str(&write_file(&ledger, &files, ("chat-1", "answer-1"), Some("invoice.pdf"), Some("# Invoice\n\nTotal due: EUR 240"), None).output).unwrap();
    let second = earendel_i18n::in_language(true, || write_file(&ledger, &files, ("chat-1", "answer-2"), Some("invoice.pdf"), Some("# Invoice\n\n**Total due: EUR 292.80**"), None));
    let result: Value = serde_json::from_str(&second.output).unwrap();
    assert!(first.get("replaced").is_none());
    assert_eq!(files.stored.borrow().len(), 1, "no second file is stored");
    let replaced = files.replaced.borrow();
    assert_eq!((replaced[0].0.as_str(), replaced[0].1.as_str()), ("id-0", "invoice.pdf"));
    assert!(replaced[0].2.starts_with(b"%PDF"));
    assert_eq!(result["replaced"], true);
    assert_eq!(result["file"]["id"], "id-0");
    let note = result["note"].as_str().unwrap();
    assert!(note.contains("replaced") && note.contains("[invoice.pdf](/earendel/chat/v1/attachments/id-0/content)"), "{note}");
    assert_eq!(second.card.unwrap().id, "id-0", "the latest answer shows the one file");
}

#[test]
fn a_failed_save_says_so_and_a_retry_writes() {
    let ledger = Ledger::default();
    let broken = Fake { fail: true, ..Fake::default() };
    let written = italian(|| write_file(&ledger, &broken, ("chat", "reply"), Some("a.txt"), Some("x"), None));
    assert_eq!(written.output, write::NOT_SAVED);
    let files = Fake::default();
    assert!(write_file(&ledger, &files, ("chat", "reply"), Some("a.txt"), Some("x"), None).ok, "a failed write is not remembered");
}

#[test]
fn a_name_and_the_content_are_needed() {
    italian(|| {
        assert_eq!(prepare("", "x", None), Err(Refused::Invalid(write::NO_NAME.into())));
        assert_eq!(prepare("dir/", "x", None), Err(Refused::Invalid(write::NO_NAME.into())));
        let (ledger, files) = (Ledger::default(), Fake::default());
        assert_eq!(write_file(&ledger, &files, ("c", "m"), Some("a.txt"), None, None).output, write::NO_CONTENT);
        assert_eq!(prepare("cartella/nota.txt", "x", None).unwrap().0, "nota.txt");
    });
}

#[test]
fn the_pdf_preserves_signs_in_measurements_and_tables() {
    let file = made("meter.pdf", "# Δ °C\n\n| Period | Δ |\n| --- | --- |\n| Q2 | −12,35 |\n\n⚠️ x ≤ −2, y ≥ 5 ≠ 6");
    let text = pdf_text(&file).join(" ");
    for part in ["Delta", "-12,35", "[!]", "<= -2", ">= 5", "!= 6"] {
        assert!(text.contains(part), "{part} missing from {text}");
    }
    assert!(!text.contains('?'), "{text}");
}

#[test]
fn pdf_tables_keep_columns_and_repeat_the_header_on_new_pages() {
    let mut text = String::from("# Conto sintetico\n\n| Voce | Importo | Delta | Commento |\n|---|---|---:|---|\n");
    for i in 0..55 {
        let amount = if i % 2 == 0 { "1.234.567,89 €" } else { "7,20 €" };
        text.push_str(&format!("| Riga-{i:02} | {amount} | −12,35% | Spesa correlata ai servizi del trimestre per le sedi di Milano e Bologna. |\n"));
    }
    let file = made("budget.pdf", &text);
    let pages = pdf_text(&file);
    assert!(pages.len() >= 2);
    for page in &pages {
        assert_eq!(page.matches("Voce").count(), 1);
        assert!(page.contains("Riga-") && page.contains("-12,35%"));
    }
    let raw = String::from_utf8_lossy(&file);
    assert!(raw.contains("Td (Importo) Tj") && raw.contains("Td (Riga-00) Tj"));
    let x = |amount: &str| -> f64 {
        let prefix = raw.split(&format!(" Td ({amount}")).next().unwrap();
        prefix.split_whitespace().rev().nth(1).unwrap().parse().unwrap()
    };
    // Six extra digits and two thousands separators in Helvetica.
    assert!(((x("7,20") - x("1.234.567,89")) / (6.0 * 0.556 + 2.0 * 0.278) - 10.0).abs() < 0.1);
}

#[test]
fn pdf_wide_and_oversized_rows_keep_their_contents() {
    let mut table = String::from("| Product ");
    for i in 1..=16 { table.push_str(&format!("| Period {i} ")); }
    table.push_str(&format!("|\n{}|\n| Winter ", "|---".repeat(17)));
    for i in 1..=16 { table.push_str(&format!("| {i}.234.567,89 EUR ")); }
    table.push_str("|\n\n| Key | Detail |\n|---|---|\n| Single | ");
    table.push_str(&"segment ".repeat(1500));
    table.push_str("END |\n\nAfter");
    let file = made("wide.pdf", &table);
    let pages = pdf_text(&file);
    let shown = pages.join(" ");
    for i in 1..=16 { assert!(shown.contains(&format!(" {i}.234.567,89 EUR"))); }
    assert!(shown.matches("Winter").count() > 1, "the key follows the columns");
    assert_eq!(shown.matches("segment").count(), 1500);
    assert!(shown.ends_with("END After"));
    for page in &pages {
        assert_eq!(page.contains("segment"), page.contains("Detail"), "header and row must stay together");
    }
}

#[test]
fn pdf_cells_preserve_escaped_pipes_line_breaks_and_ragged_rows() {
    let file = made("cells.pdf", "| Label | Value |\n| --- | :---: |\n| A \\| B | first<br>second |\n| short |\n| extra | 200 | final |");
    let raw = String::from_utf8_lossy(&file);
    assert!(raw.contains("Td (A | B) Tj"));
    for cell in ["first", "second", "short", "extra", "200", "final"] {
        assert!(raw.contains(&format!("Td ({cell}) Tj")), "{cell}");
    }
}
