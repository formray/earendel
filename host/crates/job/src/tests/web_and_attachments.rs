/// One local HTTP server answering every request with `body` as HTML (a search page or a page).
fn html_server(body: &'static str) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            // Read the whole request (head, then Content-Length bytes) before answering.
            let mut seen = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let Ok(n) = stream.read(&mut buf) else { break };
                if n == 0 {
                    break;
                }
                seen.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&seen).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text[..end]
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                        .unwrap_or(0);
                    if seen.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body.as_bytes());
        }
    });
    base
}

fn tool_names_offered(tools: &Value) -> Vec<String> {
    py::list(tools).iter().map(|t| t["function"]["name"].as_str().unwrap_or("").to_string()).collect()
}

/// The app's jobs can search the web and read pages; what they read is named in the summary.
#[test]
fn a_job_with_the_web_searches_reads_and_names_its_sources() {
    let search = html_server(r#"<div class="result"><a class="result__a" href="https://docs.example.org/serde">Serde docs</a><a class="result__snippet">Serialization.</a></div>"#);
    let page = html_server("<html><head><title>Serde</title></head><body><main><p>Use serde_json 1.0.</p></main></body></html>");
    let mut cfg = earendel_web::Config::new(vec![earendel_web::providers::Provider::new(earendel_web::providers::Kind::DuckDuckGo).at(&search)]);
    cfg.allow_private = true;
    let web: &'static earendel_web::Web = Box::leak(Box::new(earendel_web::Web::new(cfg)));
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let page_url = format!("{page}/serde");
    let chat = Script::new(vec![
        turn(vec![call("web_search", json!({"query": "serde json crate"}))]),
        turn(vec![call("read_web_page", json!({"url": page_url}))]),
        turn(vec![call("write_file", json!({"path": "main.rs", "content": "fn main() {}\n"}))]),
        turn(vec![call("finish", json!({"summary": "Uses serde_json."}))]),
    ]);
    let reviewer = Script::new(vec![verdict(true, "Checked.")]);
    let mut h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    h.web = Some(web);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(5);
    let _ = block(job.run_tool_loop(&h));
    let offered = tool_names_offered(&chat.tools.lock().unwrap()[0]);
    assert!(offered.contains(&"web_search".to_string()) && offered.contains(&"read_web_page".to_string()), "{offered:?}");
    let seen = chat.seen.lock().unwrap();
    let found = tool_results(&seen[1]).last().unwrap().clone();
    assert_eq!(found["ok"], json!(true), "{found}");
    assert_eq!(found["provider"], json!("duckduckgo"));
    assert_eq!(found["results"], json!("Serde docs\nhttps://docs.example.org/serde\nSerialization."));
    let read = tool_results(&seen[2]).last().unwrap().clone();
    assert_eq!(read["source"], json!(page_url), "{read}");
    assert!(read["text"].as_str().unwrap().contains("Use serde_json 1.0."));
    job.with_state(|st| assert_eq!(st.tl.finish_summary, json!(format!("Uses serde_json.\n\nFonti web: {page_url}"))));
}

/// Without the host's Web (bench, bridge) the tools are not offered and a call is refused.
#[test]
fn a_job_without_the_web_is_not_offered_it() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let chat = Script::new(vec![turn(vec![call("web_search", json!({"query": "anything"}))])]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    let _ = block(job.run_tool_loop(&h));
    let offered = tool_names_offered(&chat.tools.lock().unwrap()[0]);
    assert!(!offered.iter().any(|n| n == "web_search" || n == "read_web_page"), "{offered:?}");
    let seen = chat.seen.lock().unwrap();
    let refused = tool_results(&seen[1]).last().unwrap().clone();
    let expected = format!(r#"{{"ok":false,"reason":"unknown_tool","tools":{}}}"#, json!(offered));
    assert_eq!(refused.to_string(), expected);
}

/// Revisione 2026-11-29: every job read "Run the program ... and the page in check_web", though
#[test]
fn a_new_report_can_be_opened_with_a_query_before_the_next_job() {
    let ws = MemWs::with(&[]);
    *ws.web.lock().unwrap() = Some(json!({"ok": true}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    let path = s("report.html?sort=alpha#results");
    assert_eq!(block(job.check_web(&h, &json!([]), &path)).unwrap()["reason"], "not_a_web_page");
    ws.files.lock().unwrap().insert("report.html".into(), "<main>report</main>".into());
    let page = block(job.check_web(&h, &json!([]), &path)).unwrap();
    assert_eq!(page["ok"], true, "{page}");
    assert_eq!(page["path"], path);
}

/// check_web is offered only where there is a page; and a refusal listed the tools of the whole
/// table (check_web, the web tools) instead of the ones this job is offered.
#[test]
fn check_web_is_named_and_listed_only_where_it_is_offered() {
    assert!(!crate::developer_tools::TOOL_INSTRUCTION.contains("check_web"), "the shared instruction names a tool most jobs lack");
    let ws = MemWs::with(&[]);
    *ws.web.lock().unwrap() = Some(json!({"ok": true}));
    let cancel = Flag::default();
    let chat = Script::new(vec![turn(vec![call("web_search", json!({"query": "anything"}))])]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    let _ = block(job.run_tool_loop(&h));
    let offered = tool_names_offered(&chat.tools.lock().unwrap()[0]);
    assert!(!offered.contains(&"check_web".to_string()), "{offered:?}");
    let seen = chat.seen.lock().unwrap().clone();
    let refused = tool_results(&seen[1]).last().unwrap().clone();
    assert_eq!(refused["reason"], json!("unknown_tool"), "{refused}");
    let listed: Vec<String> = py::list(&refused["tools"]).iter().map(py::str_of).collect();
    assert_eq!(listed, offered, "the refusal lists exactly what is offered");

    // A project with a page of its own: check_web is offered, whatever the request was routed as.
    let ws = MemWs::with(&[("report.html", "<!DOCTYPE html><html><body>Totals</body></html>"), ("report.py", "print('ok')\n")]);
    *ws.web.lock().unwrap() = Some(json!({"ok": true}));
    let chat = Script::new(vec![turn(vec![])]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(1);
    let _ = block(job.run_tool_loop(&h));
    let offered = tool_names_offered(&chat.tools.lock().unwrap()[0]);
    assert!(offered.contains(&"check_web".to_string()), "{offered:?}");
}

/// Review of 5b919a98: the table sits at the head of the prompt, so a tool that joins it partway
/// through a job drops the engine's prompt cache and the whole conversation is read again (100K
/// tokens are about 5 minutes on Heavy). Whether check_web is offered is decided once, at the start:
/// a page written during the job leaves the table as it was, and check_web says what happened.
#[test]
fn a_page_written_during_the_job_leaves_the_tool_table_as_it_was() {
    let ws = MemWs::with(&[("report.py", "print('ok')\n")]);
    *ws.web.lock().unwrap() = Some(json!({"ok": true}));
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "report.html", "content": "<!DOCTYPE html><html><body>Totals</body></html>"}))]),
        turn(vec![call("check_web", json!({}))]),
        turn(vec![]),
    ]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    let _ = block(job.run_tool_loop(&h));
    let tables = chat.tools.lock().unwrap().clone();
    assert!(tables.len() >= 3, "{}", tables.len());
    assert_eq!(tables[1], tables[0], "the table changed after a page was written");
    assert_eq!(tables[2], tables[0]);
    assert!(!tool_names_offered(&tables[0]).contains(&"check_web".to_string()));
    let seen = chat.seen.lock().unwrap().clone();
    let refused = tool_results(&seen[2]).last().unwrap().clone();
    assert_eq!(refused["reason"], json!("not_a_web_page"), "{refused}");
    let detail = refused["detail"].as_str().unwrap();
    assert!(detail.contains("when the job started") && detail.contains("next request"), "{detail}");
}

// Today's date (live 2026-10-30: the chat said the current year was 2024, and an acceptance
// example fixed the output of a program that counts days to a date). The app's jobs are told the
// local date and time; the bench, the bridge and these defaults are not, so their texts stay as before.

#[test]
fn the_app_s_job_is_told_today_s_date_in_its_first_message() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let mut h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    let plain = job.opening(&h).unwrap();
    assert!(!plain[1]["content"].as_str().unwrap().contains("<today>"));
    h.today = Some(crate::developer_tools::today_text(2026, 10, 30, 5, 10, 17, "Europe/Rome"));
    let told = job.opening(&h).unwrap();
    let text = told[1]["content"].as_str().unwrap();
    assert!(text.contains("<today>Now on the person's Mac: Friday 2026-10-30 10:17, time zone Europe/Rome.</today>"), "{text}");
    assert_eq!(told[0], plain[0], "the system message is unchanged");
}

#[test]
fn today_text_names_the_weekday_from_sunday_zero() {
    use crate::developer_tools::today_text;
    assert!(today_text(2026, 11, 1, 0, 9, 5, "Europe/Rome").contains("Sunday 2026-11-01 09:05"));
    assert!(crate::developer_tools::today_line().starts_with("<today>Now on the person's Mac: "));
}

// Attached documents (2026-10-29): read_file returns the text of a PDF, Office file or notebook
// the person attached, page by page; a reference document is not the program's input.

fn document(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../documents/tests/fixtures").join(name)).expect("fixture")
}

fn attach(job: &Job, h: &Host<'_>, files: Vec<(&str, Vec<u8>)>) {
    let files: Vec<Value> = files.into_iter().map(|(name, data)| py::tuple(vec![s(name), py::bytes_value(&data)])).collect();
    job.add_inputs(h, &Value::Array(files)).unwrap();
}

fn read(job: &Job, h: &Host<'_>, arguments: Value) -> Value {
    block(job.call_tool(h, "read_file", &arguments, 1)).unwrap().0.unwrap()
}

#[test]
fn read_file_returns_an_attached_document_page_by_page() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    attach(&job, &h, vec![("datasheet.pdf", document("datasheet.pdf")), ("misure.xlsx", document("misure.xlsx")), ("dati.csv", b"a;b\n1;2\n".to_vec())]);

    let all = read(&job, &h, json!({"path": "build/in/datasheet.pdf"}));
    assert_eq!((all["ok"].clone(), all["document"].clone(), all["pages"].clone(), all["first_page"].clone(), all["last_page"].clone()), (json!(true), json!("PDF"), json!(3), json!(1), json!(3)), "{all}");
    let content = all["content"].as_str().unwrap();
    assert!(content.starts_with("--- page 1 of 3 ---\n") && content.contains("Supply voltage 2.7 3.3 5.5 V"), "{content}");
    assert!(all.get("next_page").is_none() && all.get("truncated").is_none());

    let second = read(&job, &h, json!({"path": "build/in/datasheet.pdf", "page": "3"}));
    assert_eq!((second["first_page"].clone(), second["last_page"].clone()), (json!(3), json!(3)));
    assert!(second["content"].as_str().unwrap().contains("SOT-23"));

    let sheet = read(&job, &h, json!({"path": "build/in/misure.xlsx"}));
    assert!(sheet["content"].as_str().unwrap().contains("--- page 2 of 2: sheet Taratura ---\nGuadagno\t1.0125"), "{sheet}");

    let csv = read(&job, &h, json!({"path": "build/in/dati.csv"}));
    assert_eq!((csv["ok"].clone(), csv["content"].clone()), (json!(true), json!("a;b\n1;2\n")));
    assert!(csv.get("document").is_none());

    let past = read(&job, &h, json!({"path": "build/in/datasheet.pdf", "page": "9"}));
    assert_eq!((past["ok"].clone(), past["reason"].clone(), past["pages"].clone()), (json!(false), json!("page_out_of_range"), json!(3)));
    let bad = read(&job, &h, json!({"path": "build/in/datasheet.pdf", "page": "two"}));
    assert_eq!(bad["reason"], json!("invalid_page"));
    let missing = read(&job, &h, json!({"path": "build/in/other.pdf"}));
    assert_eq!(missing["reason"], json!("file_missing"));
    // Sources read as before.
    assert_eq!(read(&job, &h, json!({"path": "main.py"}))["content"], json!("print('ok')\n"));
}

#[test]
fn attached_document_errors_and_legacy_csv_are_readable() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    attach(&job, &h, vec![("damaged.pdf", b"%PDF-incomplete".to_vec()),
        ("cities.csv", b"City;Fee\nForl\xec;12.75\n".to_vec()), ("raw.widget", vec![0, 1, 2, 3]), ("broken.heic", vec![0, 1, 2, 3])]);
    let damaged = read(&job, &h, json!({"path": "build/in/damaged.pdf"}));
    assert!(damaged["detail"].as_str().unwrap().contains("damaged"), "{damaged}");
    let csv = read(&job, &h, json!({"path": "build/in/cities.csv"}));
    assert_eq!(csv["content"], "City;Fee\nForlì;12.75\n");
    assert_eq!(read(&job, &h, json!({"path": "build/in/raw.widget"}))["reason"], "binary_file");
    assert_eq!(read(&job, &h, json!({"path": "build/in/broken.heic"}))["reason"], "image_unreadable");
}

/// Audit 2026-11-29: six attached files reached the job as four, and the other two were named
/// nowhere. Files past the count are listed as not copied, with what the person can do.
#[test]
fn files_past_the_count_are_named_as_not_copied() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let names = ["a.csv", "b.csv", "c.csv", "d.csv", "e.csv", "f.csv"];
    let mut files: Vec<Value> = names.iter().take(5).map(|n| py::tuple(vec![s(n), py::bytes_value(b"x;y\n1;2\n")])).collect();
    // The host does not fetch a file it will not copy.
    files.push(py::tuple(vec![s("f.csv"), Value::Null]));
    job.add_inputs(&h, &Value::Array(files)).unwrap();
    assert_eq!(job.copied_inputs().len(), 4);
    let block = job.person_files_block();
    for name in ["e.csv", "f.csv"] {
        assert!(block.contains(&format!("- {name}: not copied (more than 4 files in one request; ask the person to put them in one .zip archive of at most 1 MB and attach it)")), "{block}");
    }
    assert!(!block.contains("a.csv: not copied"), "{block}");
}

/// docs/design/big-tables.md: a table is answered by queries in the host, never read whole.
#[test]
fn query_table_gives_a_card_and_exact_totals_of_an_attached_table() {
    std::env::set_var("EARENDEL_TABLES_CACHE", std::env::temp_dir().join(format!("earendel-job-tables-{}", std::process::id())));
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let table = "\u{feff}Cliente;Importo;Scadenza;\nAlfa Srl;1.200,50;01/02/2026;\nBeta Snc;79,50;15/03/2026;\nAlfa Srl;0,05;31/12/2025;\n";
    attach(&job, &h, vec![("fatture.csv", table.as_bytes().to_vec())]);
    let call = |arguments: Value| block(job.call_tool(&h, "query_table", &arguments, 1)).unwrap().0.unwrap();
    let card = call(json!({"path": "build/in/fatture.csv"}));
    assert_eq!(card["ok"], json!(true), "{card}");
    let text = card["card"].as_str().unwrap();
    assert!(text.contains("Table t: 3 rows") && text.contains("\"Importo\" number") && text.contains("\"Scadenza\" date (dd/mm/yyyy in the file)"), "{text}");
    let sums = call(json!({"path": "build/in/fatture.csv", "sql": "SELECT \"Cliente\", sum(\"Importo\") FROM t GROUP BY 1 ORDER BY 1"}));
    assert_eq!(sums["rows"], json!([["Alfa Srl", "1200.55"], ["Beta Snc", "79.50"]]), "{sums}");
    let wrong = call(json!({"path": "build/in/fatture.csv", "sql": "SELECT \"Totale\" FROM t"}));
    assert_eq!((wrong["ok"].clone(), wrong["reason"].clone()), (json!(false), json!("query_failed")), "{wrong}");
    assert_eq!(
        call(json!({"path": "main.py"})).to_string(),
        r#"{"ok":false,"reason":"not_a_table","path":"main.py","detail":"Give a .csv, .tsv, .txt, .xlsx, .xlsm, .xls, .ods, .xml, .json, .jsonl, .parquet or SQLite (.sqlite, .db) file."}"#
    );
    assert_eq!(call(json!({"path": "../../etc/hosts.csv"}))["reason"], json!("file_missing"));
    assert_eq!(call(json!({"path": "build/in/altro.csv"}))["reason"], json!("file_missing"));
}

/// docs/design/file-readers.md: an attached recording is read as its transcript with times, made
/// once by earendel-media (the real Swift helper) and the engine's whisper (a fake engine here).
#[test]
fn read_file_gives_an_attached_recording_as_its_transcript_with_times() {
    use std::io::{BufRead, BufReader, Read as _, Write as _};
    let dir = std::env::temp_dir().join(format!("earendel-job-media-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let helper = dir.join("earendel-media");
    let built = std::process::Command::new("swiftc")
        .args(["-O", "-parse-as-library", "-target", "arm64-apple-macosx13.0", "-o"])
        .arg(&helper)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../media/swift/earendel-media.swift"))
        .status()
        .unwrap();
    assert!(built.success());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut r = BufReader::new(stream.try_clone().unwrap());
            let (mut line, mut length, mut first) = (String::new(), 0usize, String::new());
            while r.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
                if first.is_empty() {
                    first = line.trim().to_string();
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                line.clear();
            }
            let mut body = vec![0; length];
            r.read_exact(&mut body).unwrap();
            seen.lock().unwrap().push(first);
            let reply = json!({"text": "Buongiorno a tutti.", "language": "italian", "segments": [{"start": 1.2, "end": 2.6, "text": "Buongiorno a tutti."}]}).to_string();
            let mut stream = stream;
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{reply}", reply.len());
        }
    });
    std::env::set_var("EARENDEL_MEDIA_BIN", &helper);
    std::env::set_var("EARENDEL_MEDIA_CACHE", dir.join("cache"));
    std::env::set_var("EARENDEL_ENGINE_PORT", port.to_string());
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    // Three seconds of a quiet tone, larger than build/in/'s 1 MiB limit once padded with silence.
    let mut samples = Vec::new();
    for i in 0..16_000 * 40 {
        let v = if i < 48_000 { ((i as f64 * 0.17).sin() * 3000.0) as i16 } else { 0 };
        samples.extend_from_slice(&v.to_le_bytes());
    }
    attach(&job, &h, vec![("riunione.wav", earendel_media::wav(&samples))]);
    let files = job.person_files_block();
    assert!(files.contains("build/in/riunione.wav") && files.contains("an audio file; read_file returns its transcript with times"), "{files}");
    let first = read(&job, &h, json!({"path": "build/in/riunione.wav"}));
    assert_eq!(first["ok"], json!(true), "{first}");
    assert_eq!(first["document"], json!("audio or video transcript"));
    let content = first["content"].as_str().unwrap();
    assert!(content.starts_with("--- page 1 of 1 ---\nriunione.wav: "), "{content}");
    assert!(content.contains("00:40") && content.ends_with("[00:01] Buongiorno a tutti."), "{content}");
    // Read again: from the job's memory, then from the media cache; whisper was asked once.
    assert_eq!(read(&job, &h, json!({"path": "build/in/riunione.wav"}))["content"], first["content"]);
    assert_eq!(*asked.lock().unwrap(), vec!["POST /v1/audio/transcriptions HTTP/1.1".to_string()]);
    let missing = read(&job, &h, json!({"path": "build/in/altro.mp3"}));
    assert_eq!(
        missing.to_string(),
        r#"{"ok":false,"reason":"file_missing","path":"build/in/altro.mp3","detail":"No such file among the project's files or the person's files in build/in/."}"#
    );
    std::env::remove_var("EARENDEL_ENGINE_PORT");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Audit 2026-11-29: the job refused every new file once the project held 128 text files or 1 MiB
/// (then 1024 files or 8 MiB), and every edit of a file above 128 KiB, even in the protected
/// terminal, where a project holds as many sources as it needs. Strict keeps its limits, and the
/// refusal says why.
#[test]
fn the_protected_terminal_takes_new_files_past_128_and_strict_says_why_not() {
    let call_on = |level: &str| {
        let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
        for i in 0..2000 {
            ws.files.lock().unwrap().insert(format!("data/f{i}.txt"), format!("row {i}\n"));
        }
        *ws.level.lock().unwrap() = level.to_string();
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(contract("python"));
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(80);
        let arguments = job.tool_arguments("write_file", &json!({"path": "new.py", "content": "x = 1\n"})).unwrap();
        let answer = block(job.call_tool(&h, "write_file", &arguments, 1)).unwrap().0.unwrap();
        let written = ws.files.lock().unwrap().contains_key("new.py");
        (answer, written)
    };
    let (answer, written) = call_on("protected");
    assert!(written && answer["ok"] != json!(false), "{answer}");
    // A 300 KB source is edited in place there; at the strict level it is past one file's size.
    let edit_on = |level: &str| {
        let lock = format!("{{\"v\": 3, \"pad\": \"{}\"}}\n", "x".repeat(300 * 1024));
        let ws = MemWs::with(&[("package-lock.json", lock.as_str())]);
        *ws.level.lock().unwrap() = level.to_string();
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(contract("python"));
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(80);
        let arguments = job.tool_arguments("apply_edit", &json!({"path": "package-lock.json", "old": "\"v\": 3", "new": "\"v\": 4"})).unwrap();
        let answer = block(job.call_tool(&h, "apply_edit", &arguments, 1)).unwrap().0.unwrap();
        let edited = ws.files.lock().unwrap()["package-lock.json"].starts_with("{\"v\": 4");
        (answer, edited)
    };
    let (answer, edited) = edit_on("protected");
    assert!(edited && answer["ok"] != json!(false), "{answer}");
    let (answer, edited) = edit_on("strict");
    assert!(!edited && answer["reason"] == json!("file_too_large"), "{answer}");
    assert!(answer["detail"].as_str().is_some_and(|d| d.contains("128 KiB")), "{answer}");
    let (answer, written) = call_on("strict");
    assert!(!written, "{answer}");
    assert_eq!(answer["reason"], json!("source_limit"), "{answer}");
    assert!(answer["detail"].as_str().is_some_and(|d| d.contains("128 files")), "{answer}");
}

#[test]
fn capability_lookup_finds_real_tools_and_obeys_terminal_and_host_policy() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let lookup = |q| {
        let (result, _) = block(job.call_tool(&h, "find_tools", &json!({"query":q}), 1)).unwrap();
        result.unwrap()
    };
    let found = |r: &Value, name| {
        r["matches"].as_array().is_some_and(|tools| tools.iter().any(|t| t["name"] == name))
    };
    assert!(found(&lookup("audio"), "read_file"));
    assert!(found(&lookup("query_table"), "query_table"));
    assert!(!found(&lookup("install_package"), "install_package"));
    assert!(!found(&lookup("web_search"), "web_search"));
    assert!(!found(&lookup("check_web"), "check_web"));
    *ws.level.lock().unwrap() = "ask".into();
    assert!(found(&lookup("install_package"), "install_package"));
}

#[test]
fn capability_lookup_sends_a_generated_page_to_the_browser_with_a_stable_tool_table() {
    let ws = MemWs::with(&[("report.py", "print('ok')\n")]);
    *ws.web.lock().unwrap() = Some(json!({"ok":true, "text":"Quarterly totals"}));
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("find_tools", json!({"query":"browser"}))]),
        turn(vec![call("write_file", json!({"path":"report.html","content":"<html>Quarterly totals</html>"}))]),
        turn(vec![call("use_tool", json!({"name":"check_web","arguments": {"path":"report.html"}}))]),
        turn(vec![]),
    ]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let _ = block(job.run_tool_loop(&h));
    let seen = chat.seen.lock().unwrap();
    let discovery = tool_results(&seen[1]).last().unwrap().clone();
    assert!(discovery["matches"].as_array().is_some_and(|m| m.iter().any(|t| t["name"] == "check_web" && t["via"] == "use_tool")), "{discovery}");
    let opened = tool_results(&seen[3]).last().unwrap().clone();
    assert_eq!(opened["text"], "Quarterly totals", "{opened}");
    let tables = chat.tools.lock().unwrap();
    assert!(tables.iter().all(|t| t == &tables[0]));
    assert!(!tool_names_offered(&tables[0]).contains(&"check_web".to_string()));
}

#[test]
fn capability_lookup_preserves_native_guards_and_never_admits_an_arbitrary_call() {
    std::env::set_var("EARENDEL_TABLES_CACHE", std::env::temp_dir().join(format!("earendel-job-tables-{}", std::process::id())));
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);

    let use_tool = |name, args| guarded(&job, &h, "use_tool", json!({"name":name, "arguments":args}), 1);
    for name in ["run_command", "write_file", "connector_write", "delegate", "check_media", "use_tool", "check_web"] {
        assert_eq!(use_tool(name, json!({}))["reason"], "unknown_tool", "{name}");
    }
    assert!(ws.opened.lock().unwrap().is_empty());
    assert!(ws.files.lock().unwrap().is_empty());
    *ws.web.lock().unwrap() = Some(json!({"ok":true}));
    assert_eq!(use_tool("check_web", json!({"unknown":1}))["reason"], "arguments_mismatch");
    assert_eq!(use_tool("check_web", json!({"path":"../outside.html"}))["reason"], "not_a_web_page");
    *ws.web.lock().unwrap() = None;
    assert_eq!(use_tool("check_web", json!({"path":"report.html"}))["reason"], "unknown_tool");
    let refused = guarded(&job, &h, "query_table", json!({"path":"../outside.csv"}), 1);
    assert_eq!(refused["reason"], "file_missing", "{refused}");

    let initial = crate::tool_loop::offered_tools(&job, &h);
    assert!(tool_names_offered(&initial).contains(&"query_table".to_string()));
    attach(&job, &h, vec![("receipts.csv", b"receipt,amount\nA,7\nB,11\n".to_vec())]);
    assert_eq!(crate::tool_loop::offered_tools(&job, &h), initial);
    let found = guarded(&job, &h, "find_tools", json!({"query":"query_table"}), 2);
    assert_eq!(found["matches"][0]["name"], "query_table");
    assert!(found["matches"][0]["via"].is_null(), "a supplied table keeps its existing native tool");
    let total = guarded(&job, &h, "query_table", json!({"path":"build/in/receipts.csv","sql":"SELECT SUM(amount) FROM t"}), 3);
    assert_eq!(total["rows"], json!([["18"]]), "{total}");
}

#[test]
fn capability_lookup_preserves_the_full_native_window_schema_for_gui_jobs() {
    let source: Value = serde_json::from_str(include_str!("../jobs_texts/tools_tools.json")).unwrap();
    let original = source.as_array().unwrap().iter().find(|t| t["function"]["name"] == "observe_app").unwrap();
    let ws = MemWs::with(&[]);
    *ws.observed.lock().unwrap() = Some(json!({"ok":true}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut request = contract("rust");
    request["needs_launch"] = json!(true);
    let job = tool_job(request);
    block(job.init(&h, Value::Null)).unwrap();
    job.prepare_support(&h, false).unwrap();
    job.init_tool_loop(4);
    for level in ["strict", "open"] {
        *ws.level.lock().unwrap() = level.into();
        let tools = crate::tool_loop::offered_tools(&job, &h);
        let gui = tools.as_array().unwrap().iter().find(|t| t["function"]["name"] == "observe_app").unwrap();
        let mut expected = original.clone();
        if level == "open" {
            let text = original["function"]["description"].as_str().unwrap();
            expected["function"]["description"] = json!(crate::developer_tools::OPEN_TOOL_WORDS.iter()
                .fold(text.to_string(), |s, (from, to)| s.replace(from, to)));
        }
        assert_eq!(gui, &expected, "{level}");
    }
}

#[test]
fn add_inputs_preserves_tagged_pairs_and_rejects_malformed_entries_in_order() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    let pair = py::tuple(vec![s("a.txt"), py::bytes_value(b"abc")]);
    let valid = py::tuple(vec![pair.clone(), json!(["a.txt", null])]);
    job.add_inputs(&h, &valid).unwrap();
    let inputs = job.with_state(|st| st.tl.inputs.clone());
    assert_eq!(inputs[0]["data"], py::bytes_value(b"abc"));
    assert_eq!(inputs[0]["text"], "abc");
    assert_eq!(inputs[1]["name"], "a-2.txt");
    assert_eq!(inputs[1]["skipped"], "unreadable");

    let history = job.history();
    let tag = earendel_core::developer_context::pyobj::PY;
    for invalid in [Value::Null, json!([]), json!(["one"]), py::tuple(vec![json!(1), json!(2), json!(3)]),
        json!({(tag): "tuple", "items":"ab"}), json!({(tag):"dict","items":[1,2]})] {
        let error = job.add_inputs(&h, &json!([pair, invalid])).unwrap_err();
        assert!(error.is("ValueError"));
        assert_eq!(error.message(), "not enough values to unpack (expected 2)");
        assert_eq!(job.history(), history);
        assert_eq!(job.with_state(|st| st.tl.inputs.clone()), inputs);
    }
    for empty in [Value::Null, json!("xy"), json!([]), py::tuple(vec![]), json!({(tag):"tuple","items":"ab"})] {
        job.add_inputs(&h, &empty).unwrap();
        assert!(job.with_state(|st| st.tl.inputs.is_empty()));
        assert_eq!(job.history().last().unwrap()["files"], json!([]));
    }
}

#[test]
#[ignore = "manual paired latency measurement for add_inputs"]
fn measure_add_inputs_with_four_128_kib_files() {
    let payload = py::bytes_value(&vec![b'A'; 128 * 1024]);
    let files = py::tuple((0..6).map(|i| {
        let data = if i < 4 { payload.clone() } else { Value::Null };
        py::tuple(vec![s(&format!("f{i}.txt")), data])
    }).collect());
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    for pass in 0..4 {
        let job = tool_job(contract("python"));
        let start = std::time::Instant::now();
        job.add_inputs(&h, std::hint::black_box(&files)).unwrap();
        let elapsed_us = start.elapsed().as_micros();
        assert_eq!(job.with_state(|st| st.tl.inputs.len()), 6);
        if pass > 0 {
            println!("add_inputs_us {elapsed_us}");
        }
    }
}

#[test]
fn an_external_window_uses_only_its_jobs_process_or_own_render() {
    for runtime in ["python", "rust"] {
        let ws = MemWs::with(&[("README.md", "An existing framework project")]);
        *ws.observed.lock().unwrap() = Some(json!({"ok":true,"frames":["wrong binary"]}));
        let background = Arc::new(FakeRun::default());
        *ws.background.lock().unwrap() = Some(background.clone());
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let mut request = contract(runtime);
        request["cargo_run"] = json!(runtime == "rust");
        // A graphical route alone cannot turn an imported framework into the host SDK.
        request["needs_launch"] = json!(runtime == "rust");
        let job = tool_job(request);
        block(job.init(&h, Value::Null)).unwrap();
        job.prepare_support(&h, false).unwrap();
        job.init_tool_loop(12);
        let tools = tool_names_offered(&crate::tool_loop::offered_tools(&job, &h));
        assert!(!tools.contains(&"observe_app".into()), "{runtime}: SDK-only probe was offered");
        assert!(tools.contains(&"command_status".into()));
        let catalog = guarded(&job, &h, "find_tools", json!({"query":"observe_app"}), 1);
        assert!(catalog["matches"].as_array().unwrap().iter().all(|tool| tool["name"] != "observe_app"));
        let start = guarded(&job, &h, "run_command", json!({"command":"printf ready","background":"true"}), 2);
        let stale = guarded(&job, &h, "observe_app", json!({"seconds":"5"}), 3);
        assert_eq!(stale["reason"], "observation_unavailable", "{runtime}: {stale}");
        assert_eq!(stale["id"], start["id"]);
        assert!(stale["detail"].as_str().unwrap().contains("command_status"));
        assert!(!background.stopped.load(Ordering::SeqCst));
        *background.printed.lock().unwrap() = "project ready".into();
        let status = guarded(&job, &h, "command_status", json!({"id":"1"}), 4);
        assert_eq!(status["output"], "project ready");
        *background.result.lock().unwrap() = Some(json!({"ok":true,"exit_code":0}));
        guarded(&job, &h, "command_status", json!({"id":"1"}), 5);
        let ended = guarded(&job, &h, "observe_app", json!({"seconds":"2"}), 6);
        assert_eq!(ended["reason"], "observation_unavailable", "{ended}");
        assert!(ended["id"].is_null());
    }
}

#[test]
fn an_external_window_fallback_reads_only_the_command_started_by_this_job() {
    let dir = std::env::temp_dir().join(format!("earendel-window-status-{}", earendel_sandbox::exec::uuid4_hex()));
    let ws = crate::job_runner::RustWs::open_at(&dir,
        &earendel_sandbox::HostConfig { python: "/usr/bin/python3".into(), support_dir: None },
        None, earendel_sandbox::exec::Event::default(), "open").unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    let start = guarded(&job, &h, "run_command", json!({
        "command": "echo job-ready; for i in $(seq 1 200); do [ -f release ] && break; sleep 0.1; done; test -f release && echo job-ended",
        "background": "true"
    }), 1);
    assert_eq!(start["running"], true, "{start}");
    let other = tool_job(contract("rust"));
    block(other.init(&h, Value::Null)).unwrap();
    other.init_tool_loop(4);
    let unseen = guarded(&other, &h, "observe_app", json!({}), 2);
    assert!(unseen["id"].is_null());
    assert_eq!(other.command_status(&h, "1", false)["reason"], "unknown_command_id");
    let refused = guarded(&job, &h, "observe_app", json!({"seconds":"5"}), 2);
    assert_eq!(refused["id"], start["id"]);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let status = job.command_status(&h, "1", false);
        assert_eq!(status["running"], true, "{status}");
        if status["output"].as_str().unwrap_or("").contains("job-ready") { break; }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    std::fs::write(dir.join("release"), b"").unwrap();
    loop {
        let status = job.command_status(&h, "1", false);
        if status["running"] == false {
            assert_eq!(status["exit_code"], 0, "{status}");
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    std::fs::remove_dir_all(dir).unwrap();
}
