//! The fixtures are small files made by tests/fixtures/make_fixtures.sh (Chrome, pandoc, and
//! an .xlsx and a notebook written by hand), read here exactly as a person attaches them.

use super::*;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).expect("fixture")
}

fn read(kind: Kind, name: &str) -> Document {
    extract(kind, &fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn kinds_come_from_the_extension() {
    assert_eq!(Kind::of("build/in/TS42 Datasheet.PDF"), Some(Kind::Pdf));
    assert_eq!(Kind::of("note.docx"), Some(Kind::Word));
    assert_eq!(Kind::of("misure.xlsx"), Some(Kind::Excel));
    assert_eq!(Kind::of("macro.xlsm"), Some(Kind::Excel));
    assert_eq!(Kind::of("deck.pptx"), Some(Kind::PowerPoint));
    assert_eq!(Kind::of("train.ipynb"), Some(Kind::Notebook));
    for plain in ["dati.csv", "README.md", "foto.png", "pdf", "dati.gz"] {
        assert_eq!(Kind::of(plain), None, "{plain}");
    }
    assert!(Kind::Pdf.is_reference() && !Kind::Excel.is_reference());
}

#[test]
fn a_pdf_reads_page_by_page_with_its_table_rows() {
    let doc = read(Kind::Pdf, "datasheet.pdf");
    assert_eq!(doc.pages.len(), 3);
    assert!(doc.pages.iter().all(|p| p.origin.is_none()));
    assert!(doc.pages[0].text.contains("TS-42 temperature sensor"));
    let electrical = &doc.pages[1].text;
    assert!(electrical.contains("Supply voltage 2.7 3.3 5.5 V"), "{electrical}");
    assert!(electrical.contains("0x4A") && electrical.contains("±0.5 °C"), "{electrical}");
    assert!(doc.pages[2].text.contains("SOT-23"));
    assert!(doc.has_text());
    assert_eq!(doc.summary(), "PDF, 3 pages");
    // No padding: lines are trimmed and blank runs collapsed.
    assert!(!electrical.lines().any(|l| l.ends_with(' ')));
    assert!(!electrical.contains("\n\n\n"));
}

#[test]
fn chat_keeps_physical_pdf_numbers_across_empty_and_split_pages() {
    let doc = Document {
        kind: Kind::Pdf,
        pages: paginate(vec![(None, "abcdef".into()), (None, String::new()), (None, "end".into())],
            &Limits { page_chars: 3, ..LIMITS }),
    };
    assert_eq!(doc.pdf_context(), "--- PDF page 1 ---\nabc\ndef\n\n--- PDF page 3 ---\nend");
    let scan = Document { kind: Kind::Pdf, pages: vec![Page { origin: None, text: "  ".into() }] };
    assert!(scan.pdf_context().is_empty(), "a page label cannot turn a scan into readable text");
}

#[test]
fn an_excerpt_names_its_pages_and_where_the_next_read_starts() {
    let doc = read(Kind::Pdf, "datasheet.pdf");
    let all = doc.excerpt(1, READ_CHARS).unwrap();
    assert_eq!((all.first, all.last, all.pages, all.cut, all.next()), (1, 3, 3, false, None));
    assert!(all.text.starts_with("--- page 1 of 3 ---\n"));
    assert!(all.text.contains("\n--- page 2 of 3 ---\n") && all.text.contains("--- page 3 of 3 ---"));
    let one = doc.excerpt(2, doc.pages[1].text.chars().count() + 5).unwrap();
    assert_eq!((one.first, one.last, one.next()), (2, 2, Some(3)));
    let short = doc.excerpt(2, 40).unwrap();
    assert!(short.cut && short.text.chars().count() <= 40 + "--- page 2 of 3 ---\n".len(), "{}", short.text);
    assert_eq!(doc.excerpt(4, READ_CHARS).unwrap_err(), "page_out_of_range");
    assert_eq!(doc.excerpt(0, READ_CHARS).unwrap_err(), "page_out_of_range");
}

#[test]
fn a_pdf_without_text_says_so() {
    let doc = read(Kind::Pdf, "scan.pdf");
    assert_eq!(doc.pages.len(), 1);
    assert!(!doc.has_text());
    let excerpt = doc.excerpt(1, READ_CHARS).unwrap();
    assert!(excerpt.text.contains("no text on this page"), "{}", excerpt.text);
}

#[test]
fn a_word_document_keeps_paragraphs_and_table_cells() {
    let doc = read(Kind::Word, "notes.docx");
    let text: String = doc.pages.iter().map(|p| p.text.as_str()).collect();
    assert!(text.contains("Wiring notes\n"), "{text}");
    assert!(text.contains("Connect SDA to pin 3 and SCL to pin 5."));
    assert!(text.contains("Signal\tPin\nSDA\t3\nSCL\t5"), "{text}");
    assert!(text.contains("Pull-up resistors: 4.7 kΩ."));
}

#[test]
fn a_workbook_reads_by_sheet_with_cached_formula_values_and_dates() {
    let doc = read(Kind::Excel, "misure.xlsx");
    assert_eq!(doc.pages.len(), 2);
    assert_eq!(doc.pages[0].origin.as_deref(), Some("sheet Misure"));
    let misure = &doc.pages[0].text;
    assert!(misure.starts_with("Data\tSensore\tTemperatura\n"), "{misure}");
    assert!(misure.contains("2026-10-29\t1\t21.5\n2026-10-30\t2\t-3.25"), "{misure}");
    assert!(misure.contains("\t\t9.125"), "{misure}");
    assert_eq!(doc.pages[1].origin.as_deref(), Some("sheet Taratura"));
    assert_eq!(doc.pages[1].text, "Guadagno\t1.0125\nOffset & deriva\t0.37");
    assert_eq!(doc.summary(), "Excel workbook, 2 sheets");
    let excerpt = doc.excerpt(1, READ_CHARS).unwrap();
    assert!(excerpt.text.contains("--- page 2 of 2: sheet Taratura ---"), "{}", excerpt.text);
}

#[test]
fn a_presentation_reads_by_slide() {
    let doc = read(Kind::PowerPoint, "slides.pptx");
    assert_eq!(doc.pages.len(), 2);
    assert_eq!(doc.pages[0].origin.as_deref(), Some("slide 1"));
    assert!(doc.pages[0].text.contains("Training plan") && doc.pages[0].text.contains("learning rate 0.003"), "{:?}", doc.pages);
    assert!(doc.pages[1].text.contains("Validation accuracy 91.4 %"));
    assert_eq!(doc.summary(), "PowerPoint presentation, 2 slides");
}

#[test]
fn a_notebook_reads_as_cells_with_their_outputs() {
    let doc = read(Kind::Notebook, "analisi.ipynb");
    assert_eq!(doc.pages.len(), 4);
    assert_eq!(doc.pages[0].origin.as_deref(), Some("cell 1, markdown"));
    assert!(doc.pages[0].text.contains("# Training run\nSmall MLP"));
    assert_eq!(doc.pages[1].origin.as_deref(), Some("cell 2, code"));
    assert_eq!(doc.pages[1].text, "epochs = 12\nprint(epochs * 2)\n[output]\n24");
    assert_eq!(doc.pages[2].text, "accuracy\n[output]\n0.914\n[image/png output]");
    assert_eq!(doc.pages[3].text, "1/0\n[output]\nZeroDivisionError: division by zero");
    assert_eq!(doc.summary(), "Jupyter notebook, 4 cells");
}

#[test]
fn a_long_unit_is_split_into_pages_at_line_breaks() {
    // 100 lines of 102 characters: 38 fit in a page of 4,000 (38 × 103 − 1 = 3,913).
    let line = "x".repeat(99);
    let long: Vec<String> = (0..100).map(|i| format!("{i:03}{line}")).collect();
    let notebook = serde_json::json!({"nbformat": 4, "cells": [{"cell_type": "markdown", "source": long.join("\n")}]});
    let limits = Limits { page_chars: 4_000, ..LIMITS };
    let doc = extract_with(Kind::Notebook, notebook.to_string().as_bytes(), &limits).unwrap();
    assert_eq!(doc.pages.len(), 3);
    assert_eq!(doc.pages[0].origin.as_deref(), Some("cell 1, markdown, part 1 of 3"));
    assert!(doc.pages.iter().all(|p| p.text.chars().count() <= 4_000));
    assert!(doc.pages[1].text.starts_with("038x"), "{}", &doc.pages[1].text[..10]);
    let joined: Vec<&str> = doc.pages.iter().flat_map(|p| p.text.lines()).collect();
    assert_eq!(joined.len(), 100);
}

#[test]
fn broken_or_oversized_documents_fail_with_a_reason() {
    assert_eq!(extract(Kind::Pdf, b"%PDF-1.4 not really").unwrap_err(), "unreadable");
    assert_eq!(extract(Kind::Word, b"PK not a zip").unwrap_err(), "unreadable");
    assert_eq!(extract(Kind::Notebook, b"{\"cells\": 3}").unwrap_err(), "unreadable");
    assert_eq!(extract(Kind::Excel, &fixture("notes.docx")).unwrap_err(), "unreadable");
    let tight = Limits { max_unpacked: 1_000, ..LIMITS };
    assert_eq!(extract_with(Kind::Word, &fixture("notes.docx"), &tight).unwrap_err(), "too_large");
    assert_eq!(extract_with(Kind::Excel, &fixture("misure.xlsx"), &tight).unwrap_err(), "too_large");
    let few = Limits { max_pages: 2, ..LIMITS };
    let doc = extract_with(Kind::Pdf, &fixture("datasheet.pdf"), &few).unwrap();
    assert_eq!(doc.pages.len(), 2, "pages past the limit are left out");
}

#[test]
fn a_pdf_whose_streams_inflate_past_the_limit_is_refused_before_parsing() {
    use std::io::Write;
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    packed.write_all(&vec![0u8; 2 * 1024 * 1024]).unwrap();
    let packed = packed.finish().unwrap();
    let mut pdf = format!("%PDF-1.4\n1 0 obj\n<< /Length {} /Filter /FlateDecode >>\nstream\n", packed.len()).into_bytes();
    pdf.extend_from_slice(&packed);
    pdf.extend_from_slice(b"\nendstream\nendobj\n%%EOF\n");
    let small = Limits { max_unpacked: 1024 * 1024, ..LIMITS };
    assert!(pdf.len() < 16 * 1024, "the bomb itself is small");
    assert_eq!(extract_with(Kind::Pdf, &pdf, &small).unwrap_err(), "too_large");
    // The real fixture inflates far less than the default budget.
    assert!(extract_with(Kind::Pdf, &fixture("datasheet.pdf"), &LIMITS).is_ok());
}

#[test]
fn word_includes_footnotes_and_keeps_only_the_current_revision() {
    let doc = read(Kind::Word, "amendment.docx");
    let text = doc.excerpt(1, READ_CHARS).unwrap().text;
    assert!(doc.pages[0].text.starts_with(WORD_REVISION_NOTICE), "{text}");
    assert!(text.contains("Current terms") && !text.contains("Old terms"), "{text}");
    assert!(text.contains("Current terms[1]") && text.contains("Footnotes\n[1] Payment due in May"), "{text}");
}

#[test]
fn a_limited_extraction_names_the_last_page_and_the_missing_remainder() {
    let limited = Limits { max_pages: 2, ..LIMITS };
    let doc = extract_with(Kind::Pdf, &fixture("datasheet.pdf"), &limited).unwrap();
    assert!(doc.excerpt(1, READ_CHARS).unwrap().text.contains("remaining pages were omitted"));
    assert!(doc.summary().contains("after page 2"));
    let pages = paginate(vec![(Some("sheet Ledger".into()), "one\ntwo\nthree".into())], &Limits { page_chars: 5, ..limited });
    assert!(pages[1].text.contains("remaining pages were omitted"));
}

#[test]
fn a_filled_pdf_form_keeps_its_field_value() {
    let doc = read(Kind::Pdf, "subscriber-form.pdf");
    assert!(doc.pages[0].text.contains("Subscriber: FORM-716"), "{:?}", doc.pages);
}

#[test]
fn document_errors_tell_the_reader_how_to_continue() {
    assert!(error_detail("encrypted").contains("unlocked"));
    assert!(error_detail("unreadable").contains("damaged"));
    assert!(error_detail("too_large").contains("smaller"));
}

#[test]
fn a_slide_table_keeps_each_value_with_its_column() {
    let doc = read(Kind::PowerPoint, "seating.pptx");
    assert_eq!(doc.pages[0].text, "Opening remarks");
    assert!(doc.pages[1].text.contains("Venue\tSeats\nStudio\t64"), "{:?}", doc.pages);
}

#[test]
fn attachment_text_recognizes_a_utf16_bom_before_checking_for_binary_data() {
    assert_eq!(attachment_text("notes.txt", b"\xff\xfeL\0i\0s\0t\0").as_deref(), Some("List"));
    assert_eq!(attachment_text("notes.txt", b"\xfe\xff\0L\0i\0s\0t").as_deref(), Some("List"));
    assert_eq!(attachment_text("unsupported.bin", b"List\0"), None);
}

#[test]
fn word_reads_referenced_margins_once_without_orphans_or_field_values() {
    use std::io::Write;
    let parts = [
        ("word/document.xml", r#"<w:document xmlns:w="urn:word" xmlns:r="urn:rels">
          <w:body><w:p><w:r><w:t>Body</w:t></w:r></w:p><w:sectPr>
            <w:headerReference r:id="h1"/><w:footerReference r:id="f"/>
            <w:headerReference r:id="h2"/><w:footerReference r:id="ext"/>
            <w:footerReference r:id="wrong"/>
            <w:footerReference w:type="first" r:id="inactive"/>
            <w:headerReference w:type="even" r:id="even"/>
            <w:sectPrChange><w:sectPr><w:headerReference r:id="stale"/></w:sectPr></w:sectPrChange>
            <w:titlePg w:val="false"/>
          </w:sectPr><w:sectPr>
            <w:headerReference w:type="first" r:id="title"/><w:headerReference r:id="h1"/><w:titlePg/>
          </w:sectPr></w:body></w:document>"#),
        ("word/_rels/document.xml.rels", r#"<Relationships>
          <Relationship Id="inactive" Type="urn:x/footer" Target="footer3.xml"/>
          <Relationship Id="even" Type="urn:x/header" Target="header4.xml"/>
          <Relationship Id="title" Type="urn:x/header" Target="header5.xml"/>
          <Relationship Id="unused" Type="urn:x/header" Target="header2.xml"/>
          <Relationship Id="h1" Target="header1.xml" Type="urn:x/header"/>
          <Relationship Id="h2" Target="header1.xml" Type="urn:x/header"/>
          <Relationship Id="f" Type="urn:x/footer" Target="/word/footer1.xml"/>
          <Relationship Id="stale" Type="urn:x/header" Target="header3.xml"/>
          <Relationship Id="ext" Type="urn:x/footer" TargetMode="External" Target="footer2.xml"/>
          <Relationship Id="wrong" Type="urn:x/footer" Target="header2.xml"/>
        </Relationships>"#),
        ("word/header1.xml", "<w:hdr><w:p><w:r><w:t>Ref. A &amp; B</w:t></w:r></w:p></w:hdr>"),
        ("word/footer1.xml", r#"<w:ftr><w:p><w:r><w:t>Due 18 May</w:t></w:r></w:p>
          <w:p><w:r><w:fldChar w:fldCharType="begin"/><w:instrText>PAGE</w:instrText></w:r>
          <w:r><w:fldChar w:fldCharType="separate"/><w:t>345</w:t><w:fldChar w:fldCharType="end"/></w:r></w:p>
          <w:p><w:fldSimple w:instr="NUMPAGES"><w:r><w:t>678</w:t></w:r></w:fldSimple></w:p>
        </w:ftr>"#),
        ("word/header2.xml", "<w:hdr><w:p><w:t>Orphan</w:t></w:p></w:hdr>"),
        ("word/header3.xml", "<w:hdr><w:p><w:t>Old section</w:t></w:p></w:hdr>"),
        ("word/header4.xml", "<w:hdr><w:p><w:t>Even text</w:t></w:p></w:hdr>"),
        ("word/header5.xml", "<w:hdr><w:p><w:t>Title text</w:t></w:p></w:hdr>"),
        ("word/footer3.xml", "<w:ftr><w:p><w:t>Inactive</w:t></w:p></w:ftr>"),
        ("word/footer2.xml", "<w:ftr><w:p><w:t>External</w:t></w:p></w:ftr>"),
    ];
    for even in [false, true] {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, data) in parts {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data.as_bytes()).unwrap();
        }
        if even {
            zip.start_file("word/settings.xml", zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(b"<w:settings><w:evenAndOddHeaders/></w:settings>").unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        let text = &word(&bytes, &LIMITS).unwrap()[0].1;
        assert!(text.starts_with("Body") && text.contains("Due 18 May"), "{text}");
        assert_eq!(text.matches("Ref. A & B").count(), 1);
        assert!(text.contains("Title text"), "{text}");
        assert_eq!(text.contains("Even text"), even, "{text}");
        for unwanted in ["Inactive", "Orphan", "Old section", "External", "345", "678"] {
            assert!(!text.contains(unwanted), "{text}");
        }
    }
}

fn revision_text(body: &str, notes: &str) -> String {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).unwrap();
    write!(zip, r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#).unwrap();
    if !notes.is_empty() {
        zip.start_file("word/footnotes.xml", zip::write::SimpleFileOptions::default()).unwrap();
        write!(zip, "<w:footnotes>{notes}</w:footnotes>").unwrap();
    }
    word(&zip.finish().unwrap().into_inner(), &LIMITS).unwrap().remove(0).1
}

#[test]
fn word_revision_keeps_only_the_live_values_and_no_editor_metadata() {
    let text = revision_text(r#"<w:p><w:r><w:t>Start </w:t></w:r>
        <w:del w:author="Sensitive"><w:r><w:delText>10:15</w:delText><w:tab/><w:t>removed</w:t></w:r></w:del>
        <w:ins w:id="7"><w:r><w:t>11:30</w:t></w:r></w:ins>
        <w:moveFrom><w:r><w:t>private</w:t></w:r></w:moveFrom>
        <w:moveTo><w:r><w:t> Gate 4</w:t></w:r></w:moveTo></w:p>"#, "");
    assert_eq!(text, format!("{WORD_REVISION_NOTICE}\nStart 11:30 Gate 4"));
}

#[test]
fn word_revision_flags_individual_edits_but_not_styles_or_settings() {
    for change in [
        "<w:del><w:r><w:delText>old</w:delText></w:r></w:del>",
        "<w:ins><w:r><w:t>new</w:t></w:r></w:ins>",
        "<w:moveFrom><w:r><w:t>old</w:t></w:r></w:moveFrom>",
        "<w:moveTo><w:r><w:t>new</w:t></w:r></w:moveTo>",
    ] {
        let text = revision_text(&format!("<w:p><w:r><w:t>Base</w:t></w:r>{change}</w:p>"), "");
        assert!(text.starts_with(WORD_REVISION_NOTICE) && !text.contains("old"), "{text}");
    }
    let text = revision_text(r#"<w:p><w:pPr><w:pPrChange><w:pPr/></w:pPrChange></w:pPr>
        <w:ins/><w:del/><w:ins></w:ins><w:trackRevisions/>
        <w:r><w:t>Literal &lt;w:del&gt; in the instructions</w:t></w:r></w:p>"#, "");
    assert_eq!(text, "Literal <w:del> in the instructions");
}

#[test]
fn word_revision_omits_deleted_rows_and_orphan_notes() {
    let text = revision_text(r#"<w:tbl><w:tr><w:trPr><w:del w:id="1"/></w:trPr>
        <w:tc><w:p><w:r><w:t>Former price</w:t><w:footnoteReference w:id="7"/></w:r></w:p></w:tc></w:tr>
        <w:tr><w:tc><w:p><w:r><w:t>Current price</w:t><w:footnoteReference w:id="8"/></w:r></w:p></w:tc>
        </w:tr></w:tbl>"#, r#"<w:footnote w:id="7"><w:p><w:r><w:t>Previous client</w:t></w:r></w:p></w:footnote>
        <w:footnote w:id="8"><w:p><w:moveFrom><w:r><w:t>private</w:t></w:r></w:moveFrom>
        <w:ins><w:r><w:t>June</w:t></w:r></w:ins></w:p></w:footnote>"#);
    assert!(text.starts_with(WORD_REVISION_NOTICE) && text.contains("Current price[8]") && text.contains("[8] June"), "{text}");
    assert!(!text.contains("Former") && !text.contains("Previous") && !text.contains("private"), "{text}");
}

#[test]
fn word_revision_ignores_empty_runs_but_checks_referenced_notes() {
    let empty = "<w:p><w:r><w:t>Room</w:t></w:r><w:ins><w:r><w:t></w:t></w:r></w:ins></w:p>";
    assert_eq!(revision_text(empty, ""), "Room");
    let text = revision_text(r#"<w:p><w:r><w:t>Open</w:t><w:footnoteReference w:id="5"></w:footnoteReference></w:r></w:p>"#,
        r#"<w:footnote w:id="5"><w:p><w:del><w:r><w:delText>past</w:delText></w:r></w:del>
           <w:ins><w:r><w:t>today</w:t></w:r></w:ins></w:p></w:footnote>"#);
    assert!(text.starts_with(WORD_REVISION_NOTICE) && text.contains("Open[5]") && text.contains("[5] today"), "{text}");
    assert!(!text.contains("past"));
}

#[test]
fn word_revision_reports_only_the_linked_header() {
    use std::io::Write;
    for linked in [false, true] {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let body = if linked { r#"<w:sectPr><w:headerReference r:id="header"/></w:sectPr>"# } else { "" };
        zip.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).unwrap();
        write!(zip, "<w:document><w:body><w:p><w:t>Main</w:t></w:p>{body}</w:body></w:document>").unwrap();
        zip.start_file("word/_rels/document.xml.rels", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(br#"<Relationships><Relationship Id="header" Type="urn:x/header" Target="header1.xml"/></Relationships>"#).unwrap();
        zip.start_file("word/header1.xml", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"<w:hdr><w:p><w:moveFrom><w:t>former</w:t></w:moveFrom><w:ins><w:t>valid</w:t></w:ins></w:p></w:hdr>").unwrap();
        let text = word(&zip.finish().unwrap().into_inner(), &LIMITS).unwrap().remove(0).1;
        assert_eq!(text.starts_with(WORD_REVISION_NOTICE), linked);
        assert_eq!(text.contains("valid"), linked);
        assert!(!text.contains("former"));
    }
}
