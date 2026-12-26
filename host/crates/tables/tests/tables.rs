//! Big tables read by queries (docs/design/big-tables.md). Every fixture is generated here with
//! invented names; no real file is read.

use earendel_tables::{date_to_days, days_to_date, local_today, Tables};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let path = std::env::temp_dir().join(format!("earendel-tables-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(path.join("cache")).unwrap();
    Dir(path)
}

/// A small deterministic generator (xorshift64*).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// 123456 cents as "1.234,56" (Italian), or "1234.56" (engine output).
fn italian(cents: i64) -> String {
    let (sign, abs) = if cents < 0 { ("-", -cents) } else { ("", cents) };
    let units = (abs / 100).to_string();
    let mut grouped = String::new();
    for (i, c) in units.chars().enumerate() {
        if i > 0 && (units.len() - i) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(c);
    }
    format!("{sign}{grouped},{:02}", abs % 100)
}

fn plain(cents: i64) -> String {
    let (sign, abs) = if cents < 0 { ("-", -cents) } else { ("", cents) };
    format!("{sign}{}.{:02}", abs / 100, abs % 100)
}

fn dmy(days: i64) -> String {
    let (y, m, d) = days_to_date(days);
    format!("{d:02}/{m:02}/{y:04}")
}

const CLIENTS: [&str; 12] = [
    "Alfa Ricambi Srl", "Bottega Verdi", "Ceramiche Luna", "Delta Impianti", "Edilnova Spa", "Fornaci Riunite",
    "Gamma Trasporti", "Idraulica Neri", "Lattoneria Sole", "Meccanica Orsa", "Nautica Brezza", "Officine Pino",
];
const AGENTS: [&str; 4] = ["Agente Uno", "Agente Due", "Agente Tre", "Agente Quattro"];

struct Ledger {
    text: Vec<u8>,
    residuo_by_agent: BTreeMap<String, i64>,
    totale_by_client: BTreeMap<String, i64>,
    overdue_90: i64,
    rows: usize,
}

/// An invoice ledger shaped like the live file of final28f: BOM, ";", 18 quoted columns with
/// Italian headers, one empty header, decimal commas with thousands dots, dd/mm/yyyy dates.
fn ledger(rows: usize, seed: u64) -> Ledger {
    let mut text = Vec::new();
    let mut l = ledger_into(rows, seed, &mut text);
    l.text = text;
    l
}

/// The same ledger written as it is generated (two million rows never sit in memory).
fn ledger_into(rows: usize, seed: u64, out: &mut dyn Write) -> Ledger {
    let today = date_to_days(local_today());
    let mut rng = Rng(seed);
    let header = [
        "Numero", "Data documento", "Cliente", "Partita IVA", "Città", "Agente", "Categoria", "Imponibile", "IVA",
        "Totale", "Data scadenza", "Pagato", "Residuo", "Stato", "", "Note", "Codice", "Metodo",
    ];
    out.write_all(b"\xef\xbb\xbf").unwrap();
    let quote = |v: &str| format!("\"{}\"", v.replace('"', "\"\""));
    out.write_all(header.iter().map(|h| quote(h)).collect::<Vec<_>>().join(";").as_bytes()).unwrap();
    out.write_all(b"\r\n").unwrap();
    let (mut by_agent, mut by_client, mut overdue) = (BTreeMap::new(), BTreeMap::new(), 0i64);
    for n in 0..rows {
        let client = CLIENTS[rng.below(CLIENTS.len() as u64) as usize];
        let agent = AGENTS[rng.below(AGENTS.len() as u64) as usize];
        let imponibile = 1_000 + rng.below(900_000) as i64;
        let iva = imponibile * 22 / 100;
        let totale = imponibile + iva;
        let issued = today - 400 + rng.below(390) as i64;
        let due = issued + 30 * (1 + rng.below(3) as i64);
        let pagato = if rng.below(3) == 0 { totale } else if rng.below(2) == 0 { totale / 2 } else { 0 };
        let residuo = totale - pagato;
        *by_agent.entry(agent.to_string()).or_insert(0) += residuo;
        *by_client.entry(client.to_string()).or_insert(0) += totale;
        if residuo > 0 && due < today - 90 {
            overdue += residuo;
        }
        let stato = if residuo == 0 { "Pagata" } else if due < today { "Scaduta" } else { "Aperta" };
        let note = if n % 7 == 0 { "consegna; parziale \"urgente\"" } else { "" };
        let fields = [
            format!("FT-{:05}", n + 1), dmy(issued), client.to_string(), format!("0{:010}", 1_234_567 + n),
            "Forlì".to_string(), agent.to_string(), ["Servizi", "Materiali", "Noleggi"][n % 3].to_string(),
            italian(imponibile), italian(iva), italian(totale), dmy(due), italian(pagato), italian(residuo),
            stato.to_string(), String::new(), note.to_string(), format!("{:05}", n % 300), "Bonifico".to_string(),
        ];
        out.write_all(fields.iter().map(|f| quote(f)).collect::<Vec<_>>().join(";").as_bytes()).unwrap();
        out.write_all(b"\r\n").unwrap();
    }
    Ledger { text: Vec::new(), residuo_by_agent: by_agent, totale_by_client: by_client, overdue_90: overdue, rows }
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::File::create(path).unwrap().write_all(bytes).unwrap();
}

fn column<'a>(card: &'a Value, table: usize, name: &str) -> &'a Value {
    card["tables"][table]["columns"].as_array().unwrap().iter().find(|c| c["name"] == name).unwrap_or_else(|| panic!("no column {name} in {card}"))
}

fn rows(result: &Value) -> Vec<Vec<String>> {
    assert_eq!(result["ok"], true, "{result}");
    result["rows"].as_array().unwrap().iter().map(|r| r.as_array().unwrap().iter().map(|v| v.as_str().unwrap_or("NULL").to_string()).collect()).collect()
}

#[test]
fn an_italian_ledger_gets_a_card_with_its_types() {
    let d = dir("card");
    let file = d.0.join("fatture.csv");
    let l = ledger(900, 7);
    write(&file, &l.text);
    let tables = Tables::new(d.0.join("cache"));
    let card = tables.card(&file);
    assert_eq!(card["ok"], true, "{card}");
    assert_eq!(card["separator"], ";");
    assert_eq!(card["encoding"], "utf-8 (BOM)");
    assert_eq!(card["tables"][0]["name"], "t");
    assert_eq!(card["tables"][0]["rows"], l.rows);
    assert_eq!(card["tables"][0]["columns"].as_array().unwrap().len(), 18);
    let totale = column(&card, 0, "Totale");
    assert_eq!(totale["type"], "number");
    assert_eq!(totale["decimal_comma"], true);
    assert_eq!(column(&card, 0, "Data scadenza")["type"], "date");
    assert_eq!(column(&card, 0, "Data scadenza")["format"], "dd/mm/yyyy");
    // Codes with leading zeros stay text: a VAT number is not an amount.
    assert_eq!(column(&card, 0, "Partita IVA")["type"], "text");
    assert_eq!(column(&card, 0, "Codice")["type"], "text");
    assert_eq!(column(&card, 0, "Città")["values"][0], "Forlì");
    // Exact counts (live final28h: the card said ~372 clients where there were 306).
    assert_eq!(column(&card, 0, "Numero")["distinct"], l.rows);
    assert_eq!(column(&card, 0, "Cliente")["distinct"], l.totale_by_client.len());
    // The unnamed column gets a name and is reported empty.
    assert_eq!(column(&card, 0, "colonna_15")["empty"], l.rows);
    assert_eq!(card["tables"][0]["sample"].as_array().unwrap().len(), 5);
    let text = earendel_tables::card_text(&card);
    assert!(text.contains("\"Data scadenza\" date (dd/mm/yyyy in the file)"), "{text}");
    assert!(text.len() < 4000, "the card is {} characters:\n{text}", text.len());
    // Prepared once: the second card comes from the cache.
    assert_eq!(tables.card(&file)["cached"], true);
}

#[test]
fn a_group_by_a_top_n_and_an_overdue_bucket_are_exact() {
    let d = dir("queries");
    let file = d.0.join("fatture.csv");
    let l = ledger(900, 11);
    write(&file, &l.text);
    let tables = Tables::new(d.0.join("cache"));
    let by_agent = rows(&tables.query(&file, "SELECT Agente, sum(Residuo) AS residuo FROM t GROUP BY Agente ORDER BY Agente", None));
    let expected: Vec<Vec<String>> = l.residuo_by_agent.iter().map(|(a, c)| vec![a.clone(), plain(*c)]).collect();
    assert_eq!(by_agent, expected);

    let top = rows(&tables.query(&file, "SELECT Cliente, sum(Totale) AS totale FROM t GROUP BY ALL ORDER BY totale DESC LIMIT 3", None));
    let mut ranked: Vec<(&String, &i64)> = l.totale_by_client.iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(a.1));
    let expected: Vec<Vec<String>> = ranked.iter().take(3).map(|(c, v)| vec![c.to_string(), plain(**v)]).collect();
    assert_eq!(top, expected);

    let overdue = rows(&tables.query(&file, "SELECT sum(Residuo) FROM t WHERE Residuo > 0 AND \"Data scadenza\" < oggi() - INTERVAL 90 DAY;", None));
    assert_eq!(overdue, vec![vec![plain(l.overdue_90)]]);
}

#[test]
fn a_long_result_is_capped_and_says_how_many_rows_there_are() {
    let d = dir("cap");
    let file = d.0.join("fatture.csv");
    write(&file, &ledger(120, 3).text);
    let tables = Tables::new(d.0.join("cache"));
    let result = tables.query(&file, "SELECT Numero, Totale FROM t", None);
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["rows"].as_array().unwrap().len(), 50);
    assert_eq!(result["row_count"], 120);
    assert_eq!(result["truncated"], true);
    assert_eq!(result["sql"], "SELECT Numero, Totale FROM t");
    assert_eq!(tables.query(&file, "SELECT Numero FROM t", Some(500))["rows"].as_array().unwrap().len(), 120);
}

#[test]
fn a_query_cannot_read_write_or_reach_beyond_the_table() {
    let d = dir("safety");
    let file = d.0.join("fatture.csv");
    write(&file, &ledger(20, 5).text);
    let outside = d.0.join("secret.csv");
    write(&outside, b"a;b\n1;2\n");
    let tables = Tables::new(d.0.join("cache"));
    for sql in [
        format!("SELECT * FROM read_csv('{}')", outside.display()),
        format!("SELECT * FROM '{}'", outside.display()),
        format!("COPY t TO '{}/out.csv'", d.0.display()),
        "DROP TABLE t".to_string(),
        "SELECT 1; DROP TABLE t".to_string(),
        "INSTALL httpfs".to_string(),
        format!("ATTACH '{}/other.duckdb'", d.0.display()),
        "SET enable_external_access = true".to_string(),
    ] {
        let result = tables.query(&file, &sql, None);
        assert_eq!(result["ok"], false, "{sql} → {result}");
        assert_eq!(result["reason"], "query_failed", "{sql} → {result}");
    }
    assert!(!d.0.join("out.csv").exists());
    assert_eq!(rows(&tables.query(&file, "SELECT count(*) FROM t", None)), vec![vec!["20".to_string()]]);
}

#[test]
fn a_windows_text_with_a_title_line_is_read_from_its_header() {
    let d = dir("cp1252");
    let file = d.0.join("vendite.csv");
    // "Città" and "Forlì" in Windows-1252, a title line and a blank line above the header.
    let mut bytes = b"Estratto vendite al 31/10/2026;;\r\n\r\nCitt\xe0;Importo;Quando\r\n".to_vec();
    bytes.extend(b"Forl\xec;1.200,50;01/02/2026\r\nRavenna;79,50;15/03/2026\r\nForl\xec;0,05;31/12/2025\r\n");
    write(&file, &bytes);
    let tables = Tables::new(d.0.join("cache"));
    let card = tables.card(&file);
    assert_eq!(card["ok"], true, "{card}");
    assert_eq!(card["encoding"], "windows-1252");
    assert_eq!(card["title_lines"], 1);
    assert_eq!(card["tables"][0]["rows"], 3);
    assert_eq!(column(&card, 0, "Quando")["type"], "date");
    let result = rows(&tables.query(&file, "SELECT \"Città\", sum(Importo) FROM t GROUP BY 1 ORDER BY 1", None));
    assert_eq!(result, vec![vec!["Forlì".to_string(), "1200.55".to_string()], vec!["Ravenna".to_string(), "79.50".to_string()]]);
    let year = rows(&tables.query(&file, "SELECT year(Quando) AS anno, count(*) FROM t GROUP BY 1 ORDER BY 1", None));
    assert_eq!(year, vec![vec!["2025".to_string(), "1".to_string()], vec!["2026".to_string(), "2".to_string()]]);
}

/// A minimal .xlsx: inline strings and numbers, merged cells; enough for calamine.
fn xlsx(sheets: &[(&str, Vec<Vec<Cell>>, &[&str])]) -> Vec<u8> {
    use zip::write::SimpleFileOptions;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    let mut put = |name: &str, body: String| {
        zip.start_file(name, options).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    };
    let overrides: String = (1..=sheets.len())
        .map(|i| format!("<Override PartName=\"/xl/worksheets/sheet{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"))
        .collect();
    put("[Content_Types].xml", format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>{overrides}</Types>"));
    put("_rels/.rels", "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>".into());
    let list: String = sheets.iter().enumerate().map(|(i, s)| format!("<sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"/>", s.0, i + 1, i + 1)).collect();
    put("xl/workbook.xml", format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>{list}</sheets></workbook>"));
    let rels: String = (1..=sheets.len())
        .map(|i| format!("<Relationship Id=\"rId{i}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{i}.xml\"/>"))
        .collect();
    put("xl/_rels/workbook.xml.rels", format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels}</Relationships>"));
    for (i, (_, rows, merged)) in sheets.iter().enumerate() {
        let mut data = String::new();
        for (r, row) in rows.iter().enumerate() {
            data.push_str(&format!("<row r=\"{}\">", r + 1));
            for (c, cell) in row.iter().enumerate() {
                let at = format!("{}{}", (b'A' + c as u8) as char, r + 1);
                match cell {
                    Cell::Empty => {}
                    Cell::Text(t) if t.starts_with(' ') => data.push_str(&format!("<c r=\"{at}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{t}</t></is></c>")),
                    Cell::Text(t) => data.push_str(&format!("<c r=\"{at}\" t=\"inlineStr\"><is><t>{t}</t></is></c>")),
                    Cell::Number(n) => data.push_str(&format!("<c r=\"{at}\"><v>{n}</v></c>")),
                }
            }
            data.push_str("</row>");
        }
        let merges = if merged.is_empty() {
            String::new()
        } else {
            format!("<mergeCells count=\"{}\">{}</mergeCells>", merged.len(), merged.iter().map(|m| format!("<mergeCell ref=\"{m}\"/>")).collect::<String>())
        };
        put(&format!("xl/worksheets/sheet{}.xml", i + 1), format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>{data}</sheetData>{merges}</worksheet>"));
    }
    zip.finish().unwrap().into_inner()
}

enum Cell {
    Empty,
    Text(String),
    Number(String),
}

#[test]
fn a_workbook_gives_one_table_per_sheet_with_merged_headers_and_decimal_commas() {
    let d = dir("xlsx");
    let file = d.0.join("registro.xlsx");
    let t = |v: &str| Cell::Text(v.to_string());
    let n = |v: &str| Cell::Number(v.to_string());
    let mut fatture = vec![
        vec![t("Registro fatture 2026"), Cell::Empty, Cell::Empty, Cell::Empty],
        vec![Cell::Empty, Cell::Empty, t("Importi"), Cell::Empty],
        vec![t("Cliente"), t("Data"), t("Netto"), t("Lordo")],
    ];
    let mut netto = 0i64;
    for i in 0..40 {
        let cents = 1_000 + i * 37;
        netto += cents;
        fatture.push(vec![t(CLIENTS[i as usize % 3]), t(&format!("2026-0{}-1{}", 1 + i % 9, i % 10)), n(&plain(cents)), n(&plain(cents * 122 / 100))]);
    }
    let riepilogo = vec![vec![t("Voce"), t("Valore")], vec![t("Affitto"), t("1.234,50")], vec![t("Utenze"), t("98,75")]];
    write(&file, &xlsx(&[("Fatture", fatture, &["C2:D2"]), ("Riepilogo", riepilogo, &[])]));
    let tables = Tables::new(d.0.join("cache"));
    let card = tables.card(&file);
    assert_eq!(card["ok"], true, "{card}");
    assert_eq!(card["format"], "xlsx");
    assert_eq!(card["tables"][0]["name"], "fatture");
    assert_eq!(card["tables"][0]["sheet"], "Fatture");
    assert_eq!(card["tables"][0]["rows"], 40);
    assert_eq!(card["tables"][0]["title_lines"], 1);
    assert_eq!(column(&card, 0, "Importi / Netto")["type"], "number");
    assert_eq!(column(&card, 0, "Data")["type"], "date");
    assert_eq!(card["tables"][1]["name"], "riepilogo");
    assert_eq!(column(&card, 1, "Valore")["decimal_comma"], true);
    let sum = rows(&tables.query(&file, "SELECT sum(\"Importi / Netto\") FROM fatture", None));
    assert_eq!(sum, vec![vec![plain(netto)]]);
    let total = rows(&tables.query(&file, "SELECT sum(Valore) FROM riepilogo", None));
    assert_eq!(total, vec![vec!["1333.25".to_string()]]);
}

#[test]
fn a_file_that_is_not_a_table_says_so() {
    let d = dir("not");
    let file = d.0.join("note.csv");
    write(&file, b"solo una riga di testo\n");
    let card = Tables::new(d.0.join("cache")).card(&file);
    assert_eq!(card["ok"], false, "{card}");
    assert_eq!(card["reason"], "not_a_table");
    let missing = Tables::new(d.0.join("cache")).card(&d.0.join("assente.csv"));
    assert_eq!(missing["reason"], "file_missing");
}

fn peak_rss_mb() -> f64 {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
    // macOS reports bytes.
    unsafe { usage.assume_init() }.ru_maxrss as f64 / 1_048_576.0
}

/// The measurement on two million rows (release build): `cargo test -p earendel-tables --release
/// -- --ignored --nocapture two_million`.
#[test]
#[ignore]
fn two_million_rows_answer_in_seconds() {
    let d = dir("big");
    let file = d.0.join("movimenti.csv");
    let l = {
        let mut out = std::io::BufWriter::new(std::fs::File::create(&file).unwrap());
        ledger_into(2_000_000, 99, &mut out)
    };
    let size = std::fs::metadata(&file).unwrap().len();
    let tables = Tables::new(d.0.join("cache"));
    let start = Instant::now();
    let card = tables.card(&file);
    let card_s = start.elapsed().as_secs_f64();
    assert_eq!(card["ok"], true, "{card}");
    assert_eq!(card["tables"][0]["rows"], 2_000_000);
    let timed = |sql: &str| {
        let start = Instant::now();
        let r = rows(&tables.query(&file, sql, None));
        (r, start.elapsed().as_secs_f64())
    };
    let (by_agent, group_s) = timed("SELECT Agente, sum(Residuo) FROM t GROUP BY Agente ORDER BY Agente");
    let expected: Vec<Vec<String>> = l.residuo_by_agent.iter().map(|(a, c)| vec![a.clone(), plain(*c)]).collect();
    assert_eq!(by_agent, expected);
    let (_, top_s) = timed("SELECT Cliente, sum(Totale) AS totale FROM t GROUP BY ALL ORDER BY totale DESC LIMIT 5");
    let (overdue, overdue_s) = timed("SELECT sum(Residuo) FROM t WHERE Residuo > 0 AND \"Data scadenza\" < oggi() - INTERVAL 90 DAY");
    assert_eq!(overdue, vec![vec![plain(l.overdue_90)]]);
    let start = Instant::now();
    assert_eq!(tables.card(&file)["cached"], true);
    let cached_s = start.elapsed().as_secs_f64();
    println!("MEASURE steps_ms={}", card["tables"][0]["steps_ms"]);
    println!(
        "MEASURE rows=2000000 csv_mb={:.0} card_s={card_s:.2} cached_card_s={cached_s:.3} group_by_s={group_s:.3} top_n_s={top_s:.3} overdue_s={overdue_s:.3} peak_rss_mb={:.0}",
        size as f64 / 1_048_576.0,
        peak_rss_mb()
    );
}

/// An XML export of invoices: attributes, nested fields, a list of lines in each record, decimal
/// commas, an escaped «&». Generated here with invented names.
pub fn invoices_xml(records: usize, seed: u64) -> (String, i64, BTreeMap<String, i64>, usize) {
    let mut rng = Rng(seed);
    let today = date_to_days(local_today());
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<export generato=\"2026-11-03\">\n");
    let (mut total, mut by_client, mut lines) = (0i64, BTreeMap::new(), 0usize);
    for n in 0..records {
        let client = CLIENTS[rng.below(CLIENTS.len() as u64) as usize].replace("Bottega", "Bottega & Figli");
        let count = 1 + rng.below(4) as usize;
        let amounts: Vec<i64> = (0..count).map(|_| 500 + rng.below(200_000) as i64).collect();
        let sum: i64 = amounts.iter().sum();
        total += sum;
        lines += count;
        *by_client.entry(client.clone()).or_insert(0) += sum;
        out.push_str(&format!("  <fattura numero=\"FT-{:04}\" data=\"{}\">\n    <cliente><nome>{}</nome><piva>0{:010}</piva></cliente>\n    <totale>{}</totale>\n    <righe>\n",
            n + 1, dmy(today - rng.below(300) as i64), client.replace('&', "&amp;"), 7_654_321 + n, italian(sum)));
        for (i, a) in amounts.iter().enumerate() {
            out.push_str(&format!("      <riga><descrizione>Voce {}</descrizione><importo>{}</importo></riga>\n", i + 1, italian(*a)));
        }
        out.push_str("    </righe>\n  </fattura>\n");
    }
    out.push_str("</export>\n");
    (out, total, by_client, lines)
}

#[test]
fn an_xml_export_gives_its_records_and_their_nested_lines_as_tables() {
    let d = dir("xml");
    let file = d.0.join("fatture.xml");
    let (text, total, by_client, lines) = invoices_xml(300, 21);
    write(&file, text.as_bytes());
    let tables = Tables::new(d.0.join("cache"));
    let card = tables.card(&file);
    assert_eq!(card["ok"], true, "{card}");
    assert_eq!(card["format"], "xml");
    assert_eq!((card["tables"][0]["name"].clone(), card["tables"][0]["element"].clone(), card["tables"][0]["rows"].clone()), (json!("t"), json!("fattura"), json!(300)));
    assert_eq!(column(&card, 0, "numero")["type"], "text");
    assert_eq!(column(&card, 0, "data")["type"], "date");
    assert_eq!(column(&card, 0, "cliente/piva")["type"], "text");
    assert_eq!(column(&card, 0, "totale")["decimal_comma"], true);
    assert_eq!((card["tables"][1]["name"].clone(), card["tables"][1]["rows"].clone()), (json!("riga"), json!(lines)));
    assert!(earendel_tables::card_text(&card).contains("one row per <fattura>"));
    assert_eq!(rows(&tables.query(&file, "SELECT sum(totale) FROM t", None)), vec![vec![plain(total)]]);
    // The lines add up to the same total, joined to their invoice by _record.
    let joined = rows(&tables.query(&file, "SELECT t.\"cliente/nome\", sum(r.importo) FROM t JOIN riga r USING (_record) GROUP BY 1 ORDER BY 1", None));
    let expected: Vec<Vec<String>> = by_client.iter().map(|(c, v)| vec![c.clone(), plain(*v)]).collect();
    assert_eq!(joined, expected);
    assert!(joined.iter().any(|r| r[0].contains("Bottega & Figli")), "the escaped & is read");
}

use serde_json::json;

/// A file given by path (`EARENDEL_TABLES_PROBE`): its card and the time it took. Diagnosis only.
#[test]
#[ignore]
fn probe_a_file() {
    let file = PathBuf::from(std::env::var("EARENDEL_TABLES_PROBE").expect("EARENDEL_TABLES_PROBE"));
    let d = dir("probe");
    let start = Instant::now();
    let card = Tables::new(d.0.join("cache")).card(&file);
    println!("PROBE {:.2}s {}", start.elapsed().as_secs_f64(), serde_json::to_string(&card).unwrap().chars().take(3000).collect::<String>());
}

/// Live final28i: «residuo in euro» summed EUR and USD. A currency column is marked in the card, and a
/// sum that neither filters nor groups by it carries a warning; a date compared with text is explained.
#[test]
fn a_sum_over_mixed_currencies_carries_a_warning() {
    let d = dir("currency");
    let file = d.0.join("conti.csv");
    write(&file, "Cliente;Valuta;Importo;Scadenza\nAlfa;EUR;1.000,00;01/02/2026\nBeta;USD;500,00;01/03/2026\nAlfa;EUR;250,50;01/04/2026\n".as_bytes());
    let tables = Tables::new(d.0.join("cache"));
    let card = tables.card(&file);
    assert_eq!(column(&card, 0, "Valuta")["currency"], true, "{card}");
    assert!(earendel_tables::card_text(&card).contains("never add up amounts of different currencies"));
    let mixed = tables.query(&file, "SELECT sum(Importo) FROM t", None);
    assert!(mixed["warning"].as_str().unwrap_or("").starts_with("somma di valute diverse"), "{mixed}");
    for sql in ["SELECT sum(Importo) FROM t WHERE Valuta = 'EUR'", "SELECT \"Valuta\", sum(Importo) FROM t GROUP BY 1", "SELECT count(*) FROM t"] {
        assert!(tables.query(&file, sql, None).get("warning").is_none(), "{sql}");
    }
    let wrong = tables.query(&file, "SELECT count(*) FROM t WHERE Scadenza < '03/11/2026'", None);
    assert_eq!(wrong["ok"], false, "{wrong}");
    assert!(wrong["detail"].as_str().unwrap().contains("DATE 'yyyy-mm-dd'"), "{wrong}");
    let one = d.0.join("solo-euro.csv");
    write(&one, "Cliente;Valuta;Importo\nAlfa;EUR;1,00\nBeta;EUR;2,00\n".as_bytes());
    assert!(tables.query(&one, "SELECT sum(Importo) FROM t", None).get("warning").is_none(), "one currency: no warning");
}

/// docs/design/file-readers.md §6: JSON, JSON Lines, SQLite and Parquet as tables, typed and queried
/// like a CSV. Each file is written here.
#[test]
fn json_and_json_lines_are_tables_with_nested_fields_flattened() {
    let d = dir("json");
    let tables = Tables::new(d.0.join("cache"));
    let json_file = d.0.join("ordini.json");
    write(&json_file, br#"{"esportato": "2026-11-03", "ordini": [
        {"id": "007", "cliente": {"nome": "Alfa Srl", "citta": "Milano"}, "importo": 1200.50, "righe": [1, 2]},
        {"id": "008", "cliente": {"nome": "Beta Snc", "citta": "Torino"}, "importo": 79.5, "pagato": true},
        {"id": "009", "cliente": {"nome": "Alfa Srl"}, "importo": 0.05, "nota": null}]}"#);
    let card = tables.card(&json_file);
    assert_eq!((card["ok"].clone(), card["format"].clone(), card["tables"][0]["rows"].clone()), (json!(true), json!("json"), json!(3)), "{card}");
    assert_eq!(column(&card, 0, "importo")["type"], "number");
    assert_eq!(column(&card, 0, "id")["type"], "text", "codes keep their leading zeros");
    let sums = rows(&tables.query(&json_file, "SELECT \"cliente.nome\", sum(importo) FROM t GROUP BY 1 ORDER BY 1", None));
    assert_eq!(sums, vec![vec!["Alfa Srl".to_string(), "1200.55".to_string()], vec!["Beta Snc".to_string(), "79.50".to_string()]]);
    assert_eq!(rows(&tables.query(&json_file, "SELECT righe FROM t WHERE id = '007'", None)), vec![vec!["[1,2]".to_string()]]);
    let lines = d.0.join("eventi.jsonl");
    let mut text = String::new();
    for i in 0..5_000 {
        text.push_str(&format!("{{\"n\": {i}, \"tipo\": \"{}\"}}\n", if i % 4 == 0 { "errore" } else { "ok" }));
    }
    text.push('\n');
    write(&lines, text.as_bytes());
    let started = Instant::now();
    assert_eq!(rows(&tables.query(&lines, "SELECT tipo, count(*) FROM t GROUP BY 1 ORDER BY 1", None)), vec![vec!["errore".to_string(), "1250".to_string()], vec!["ok".to_string(), "3750".to_string()]]);
    eprintln!("5,000 JSON lines carded and queried in {:?}", started.elapsed());
    let broken = d.0.join("rotto.jsonl");
    write(&broken, b"{\"a\": 1}\nnot json\n");
    assert_eq!(tables.card(&broken)["reason"], "unreadable");
}

#[test]
fn an_sqlite_database_gives_each_table_read_only() {
    let d = dir("sqlite");
    let file = d.0.join("negozio.db");
    {
        let conn = rusqlite::Connection::open(&file).unwrap();
        conn.execute_batch("CREATE TABLE clienti (id INTEGER PRIMARY KEY, nome TEXT); CREATE TABLE \"vendite 2026\" (cliente INTEGER, importo REAL, foto BLOB);
            INSERT INTO clienti VALUES (1, 'Alfa Srl'), (2, 'Beta Snc');
            INSERT INTO \"vendite 2026\" VALUES (1, 10.25, x'00ff'), (1, 5.5, NULL), (2, 3.0, NULL);").unwrap();
    }
    let before = std::fs::read(&file).unwrap();
    let tables = Tables::new(d.0.join("cache"));
    let card = tables.card(&file);
    assert_eq!((card["ok"].clone(), card["format"].clone()), (json!(true), json!("sqlite")), "{card}");
    let names: Vec<&str> = card["tables"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["clienti", "vendite_2026"]);
    let joined = rows(&tables.query(&file, "SELECT c.nome, sum(v.importo) FROM vendite_2026 v JOIN clienti c ON c.id = v.cliente GROUP BY 1 ORDER BY 1", None));
    assert_eq!(joined, vec![vec!["Alfa Srl".to_string(), "15.75".to_string()], vec!["Beta Snc".to_string(), "3.00".to_string()]]);
    assert_eq!(rows(&tables.query(&file, "SELECT foto FROM vendite_2026 WHERE foto IS NOT NULL", None)), vec![vec!["<2 bytes>".to_string()]]);
    assert_eq!(std::fs::read(&file).unwrap(), before, "the database is never written");
    // A generated column computed on read and a virtual table are not run; a view's function neither.
    let hostile = d.0.join("ostile.sqlite");
    {
        let conn = rusqlite::Connection::open(&hostile).unwrap();
        conn.execute_batch("CREATE TABLE r (a INTEGER, b INTEGER GENERATED ALWAYS AS (a * 2) VIRTUAL, c INTEGER GENERATED ALWAYS AS (a + 1) STORED);
            INSERT INTO r (a) VALUES (1), (2); CREATE VIRTUAL TABLE s USING rtree(id, x0, x1);
            CREATE /* hidden */ VIRTUAL TABLE s2 USING rtree(id, x0, x1);").unwrap();
    }
    let card = tables.card(&hostile);
    assert_eq!(card["ok"], true, "{card}");
    let names: Vec<&str> = card["tables"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    // Virtual tables (however their CREATE is written) and their shadow tables are skipped: r alone, named t.
    assert_eq!(names, vec!["t"], "no virtual table: {names:?}");
    assert_eq!(card["tables"][0]["sheet"], "r", "{card}");
    assert_eq!(rows(&tables.query(&hostile, "SELECT * FROM t ORDER BY a", None)), vec![vec!["1".to_string(), "2".to_string()], vec!["2".to_string(), "3".to_string()]], "a and the stored c only");
    let fake = d.0.join("finto.db");
    write(&fake, b"not a database at all");
    assert_eq!(tables.card(&fake)["reason"], "not_a_table");
}

#[test]
fn a_parquet_file_is_a_table() {
    let d = dir("parquet");
    let file = d.0.join("misure.parquet");
    {
        let conn = duckdb::Connection::open_in_memory().unwrap();
        conn.execute_batch(&format!("COPY (SELECT i AS sensore, i * 0.5 AS valore, DATE '2026-01-01' + i::INTEGER AS giorno FROM range(1000) r(i)) TO '{}' (FORMAT parquet)", file.display())).unwrap();
    }
    let tables = Tables::new(d.0.join("cache"));
    let card = tables.card(&file);
    assert_eq!((card["ok"].clone(), card["format"].clone(), card["tables"][0]["rows"].clone()), (json!(true), json!("parquet"), json!(1000)), "{card}");
    assert_eq!(column(&card, 0, "giorno")["type"], "date");
    assert_eq!(rows(&tables.query(&file, "SELECT sum(valore), max(giorno) FROM t", None)), vec![vec!["249750.0".to_string(), "2028-09-26".to_string()]]);
    assert!(earendel_tables::is_table("x.PARQUET") && earendel_tables::is_table("x.ndjson") && earendel_tables::is_table("x.sqlite3"));
}

#[test]
fn workbook_outline_warns_before_summing_subtotals_and_details() {
    let d = dir("outline");
    let file = d.0.join("distribution.xlsx");
    let row = |label: &str, value: &str| vec![Cell::Text(label.into()), Cell::Number(value.into())];
    let header = || vec![Cell::Text("Zone".into()), Cell::Text("Units".into())];
    let grouped = vec![
        header(), row("  Coast","18"), row("     Bay","15"), row("        East","10"), row("        West","5"),
        row("     Port","3"), row("  Hills","5"), row("     Red","8"), row("     Blue","-3"),
    ];
    let flat = vec![header(),row("One","11"),row("   Two","4"),row("   Three","9"),row("Four","4")];
    write(&file,&xlsx(&[("Zones",grouped,&[]),("Plain",flat,&[])]));
    let tables = Tables::new(d.0.join("cache"));
    let card = tables.card(&file);
    assert_eq!(card["tables"][0]["outline"]["subtotals"], 3, "{card}");
    assert_eq!(card["tables"][0]["outline"]["roots"], serde_json::json!(["Coast","Hills"]));
    assert!(earendel_tables::card_text(&card).contains("double-count"));
    assert_eq!(card["tables"][0]["summary_rows"], serde_json::json!([["Coast","18"],["Hills","5"]]));
    assert!(card["tables"][1].get("outline").is_none());
    let sum = tables.query(&file,"SELECT SUM (Units) FROM \"zones\"",None);
    assert_eq!(rows(&sum)[0][0], "61");
    assert!(sum["outline_warning"].as_str().unwrap().contains("double-count"));
    let filtered = tables.query(&file,"SELECT sum(Units) FROM zones WHERE Zone IN ('Coast','Hills')",None);
    assert_eq!(rows(&filtered)[0][0],"23");
    assert!(filtered.get("outline_warning").is_none());
    for sql in ["SELECT count(*) FROM zones", "SELECT sum(Units) FROM plain", "SELECT Zone, Units FROM zones"] {
        assert!(tables.query(&file,sql,None).get("outline_warning").is_none(),"{sql}");
    }
}

#[test]
fn workbook_inline_total_with_trailing_notes_and_a_repeated_amount() {
    let d = dir("inline-total");
    let file = d.0.join("harvest.xlsx");
    let text = |s: &str| Cell::Text(s.into());
    let row = |label: &str, a: &str, b: &str| vec![text(label), Cell::Number(a.into()), Cell::Number(b.into())];
    let grouped = vec![
        vec![text("Place"), text("Kg"), text("Cases")],
        row("West", "7.1", "3"), row("East", "12.2", "6"), row("North", "-1.0", "2"),
        row("TOTALI", "18.3", "11"), vec![text("Notes")], row("Budget", "22.1", "21"),
    ];
    let flat = vec![vec![text("Item"), text("Kg"), text("Pieces")],
        row("First", "1", "2"), row("Second", "2", "3"), row("Total eclipse", "3", "5"), row("Total", "10", "9")];
    write(&file, &xlsx(&[("Stock",grouped,&[]), ("Other",flat,&[])]));
    let tables = Tables::new(d.0.join("cache"));
    let card = tables.card(&file);
    assert_eq!(card["tables"][0]["total_row"]["label"], "TOTALI");
    assert!(earendel_tables::card_text(&card).contains("TOTALI"));
    assert!(card["tables"][1].get("total_row").is_none());
    let sum = tables.query(&file,"SELECT sum(Kg) FROM stock",None);
    assert!(sum["outline_warning"].as_str().unwrap().contains("double-count"));
    assert!(tables.query(&file,"SELECT * FROM stock WHERE Place = 'TOTALI'",None).get("outline_warning").is_none());
}

#[test]
fn the_card_flags_mixed_signs_even_when_the_sample_only_shows_positive_numbers() {
    let d = dir("mixed-signs");
    let file = d.0.join("energy.xlsx");
    let t = |s: &str| Cell::Text(s.to_owned());
    let mut measurements = vec![vec![t("day"), t("flow"), t("distance")]];
    for (i, flow) in [21, 17, 15, 8, 2, -13, -9].into_iter().enumerate() {
        measurements.push(vec![t(&format!("D{i}")), Cell::Number(flow.to_string()), Cell::Number((i + 1).to_string())]);
    }
    std::fs::write(&file, xlsx(&[("Readings", measurements, &[])])).unwrap();
    let tables = Tables::new(d.0.join("cache"));
    let card = tables.card(&file);
    assert_eq!(card["ok"], true, "{card}");
    assert_eq!(rows(&tables.query(&file, "select sum(flow) from readings", None))[0][0], "41");
    let content = earendel_tables::card_text(&card);
    let line = |name: &str| content.lines().find(|line| line.starts_with(&format!("- \"{name}\" "))).unwrap();
    assert!(line("flow").contains("both signs") && line("flow").contains("SUM("), "{content}");
    assert!(!line("distance").contains("both signs"));
}

#[test]
fn workbook_read_is_all_sheets_or_no_inline_rows() {
    let d = dir("small-book");
    let file = d.0.join("supply.xlsx");
    let sheet = |n: usize| {
        let t = |s: &str| Cell::Text(s.to_owned());
        let mut rows = vec![vec![t("Item"), t("Count")]];
        rows.extend((1..=n).map(|i| vec![t("unseen"), Cell::Number(i.to_string())]));
        rows
    };
    write(&file, &xlsx(&[("Store", sheet(5), &[]), ("Returns", sheet(6), &[])]));
    let tables = Tables::new(d.0.join("cache"));
    let data = tables.small_workbook_rows(&file).expect("a short workbook fits");
    assert_eq!(data.as_array().unwrap().len(), 2);
    assert_eq!(data[0]["sheet"], "Store");
    assert_eq!(data[1]["sheet"], "Returns");
    assert_eq!(data[1]["columns"], serde_json::json!(["Item", "Count"]));
    assert_eq!(data[1]["rows"][5][1], "6");
    // No sample of the first sheet can be mistaken for the whole data set.
    let large = d.0.join("large.xlsx");
    write(&large, &xlsx(&[("Small", sheet(5), &[]), ("Large", sheet(240), &[])]));
    assert!(tables.small_workbook_rows(&large).is_none());
}
