fn prose(text: &str) -> Value {
    json!({"content": text, "tool_calls": [], "done_reason": "stop"})
}

/// Audit 2026-11-29: three replies without a tool call ended the job as `no_tool_calls`, failed, with
/// no checks and no delivery, although the program was written («Done, the program is complete» in
/// prose instead of a finish call). The files now go out with the facts, as at the turn limit, with the
/// model's last words as the summary; with no source the job still stops as before.
#[test]
fn replies_without_tool_calls_deliver_the_files_with_the_facts() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let checks = Fixed { value: json!([{"profile": "python_check", "path": "main.py"}]) };
    let passing = Fixed { value: json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}) };
    let chat = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "main.py", "content": "print(2)\n"}))]),
        prose("Done: main.py prints 2."),
        prose("The program is complete."),
        prose("The program is complete and prints 2."),
    ]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &passing);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "delivered, not failed: {} {:?}", result["reason"], result["history"]);
    assert_eq!(result["finish_summary"], json!("The program is complete and prints 2."), "{result}");
    let first = crate::developer_checker::headline("", &Value::Null, &result["acceptance"]).unwrap();
    assert!(!first.contains("limite dei turni"), "not a turn-limit sentence: {first}");
    let seen = chat.seen.lock().unwrap();
    assert!(seen[2].to_string().contains("call finish with"), "the nudge says how to deliver: {}", seen[2]);

    // Nothing written: the job still stops as before.
    let ws = MemWs::with(&[]);
    let chat = Script::new(vec![prose("I will write it."), prose("Writing it now."), prose("Here it is.")]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!((result["ok"].clone(), result["reason"].clone()), (json!(false), json!("no_tool_calls")));
}

/// Audit 2026-11-29 (the parts left by 0a620ed7): a run-only job still stopped `no_tool_calls`, the same
/// engine error three times in a row and an error that ended the turns still ended the job failed with
/// the files in the folder, and a job with nothing written lost the model's words. Each now delivers
/// what exists with the facts (a run-only job: its report with the model's words), and a stop with
/// nothing to deliver carries the model's last words.
#[test]
fn every_stop_with_a_project_delivers_it_with_the_facts() {
    let cancel = Flag::default();
    let checks = Fixed { value: json!([{"profile": "python_check", "path": "main.py"}]) };
    let passing = Fixed { value: json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}) };
    // Run-only: the streak delivers the report with the model's words.
    let ws = MemWs::with(&[("main.py", "print(2)\n")]);
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "2\n", "stderr": ""}));
    let chat = Script::new(vec![
        turn(vec![call("run_command", json!({"command": "python3 main.py"}))]),
        prose("It prints 2."),
        prose("It prints 2, as asked."),
        prose("The program prints 2."),
    ]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let mut c = contract("python");
    c["request"] = json!("Run main.py and tell me what it prints");
    c["run_only"] = json!(true);
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!((result["ok"].clone(), result["acceptance"]["state"].clone()), (json!(true), json!("run_only")), "{} {:?}", result["reason"], result["history"]);
    assert_eq!(result["finish_summary"], json!("The program prints 2."));

    // The same engine error three times in a row, with a file written: delivered with the facts.
    let ws = MemWs::with(&[]);
    let chat = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "main.py", "content": "print(2)\n"}))]),
        // Each failed turn is tried again once (GENERATION_RETRIES): six failures, three turns.
        json!({"raise": "local_model_failed"}),
        json!({"raise": "local_model_failed"}),
        json!({"raise": "local_model_failed"}),
        json!({"raise": "local_model_failed"}),
        json!({"raise": "local_model_failed"}),
        json!({"raise": "local_model_failed"}),
    ]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &passing);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "{} {:?}", result["reason"], result["history"]);
    let first = earendel_i18n::in_english(|| crate::developer_checker::headline("", &Value::Null, &result["acceptance"]).unwrap());
    assert!(first.contains("failed the same way three times"), "{first}");

    // An error that ends the turns (here the project grew past the context), with a file written.
    let ws = MemWs::with(&[]);
    let chat = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "main.py", "content": "print(2)\n"}))]),
        json!({"raise": "project_context_too_large"}),
    ]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &passing);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "{} {:?}", result["reason"], result["history"]);
    assert!(result["history"].as_array().unwrap().iter().any(|r| r["phase"] == "stopped_on_error" && r["reason"] == "project_context_too_large"));
    let first = earendel_i18n::in_english(|| crate::developer_checker::headline("", &Value::Null, &result["acceptance"]).unwrap());
    assert!(first.contains("stopped on an error"), "{first}");

    // A project from before the job that the job never changed (the engine never answered): no
    // delivery of the unchanged files, the stop keeps its cause and its next step.
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let failing = json!({"raise": "local_model_failed"});
    let chat = Script::new(vec![failing; 8]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &passing);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!((result["ok"].clone(), result["reason"].clone()), (json!(false), json!("local_model_failed")), "{:?}", result["history"]);

    // Nothing written: the stop carries the model's last words.
    let ws = MemWs::with(&[]);
    let chat = Script::new(vec![prose("2 + 3 is 5."), prose("The answer is 5."), prose("It is 5.")]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!((result["ok"].clone(), result["reason"].clone(), result["last_words"].clone()), (json!(false), json!("no_tool_calls"), json!("It is 5.")));
}

/// Founder decision 2026-11-29 (audit: the recovery from a runaway or stuck turn was dead code behind a
/// clock of hours): a turn the stream stops for repeating itself, or for the engine's silence, ends only
/// that turn. The model is told what happened and the job goes on, also after three in a row (a
/// generic engine error three times in a row would end the turns).
#[test]
fn a_repeating_or_silent_turn_is_stopped_and_the_job_goes_on() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let checks = Fixed { value: json!([{"profile": "python_check", "path": "main.py"}]) };
    let passing = Fixed { value: json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}) };
    let chat = Script::new(vec![
        json!({"raise": "model_repeating"}),
        json!({"raise": "model_repeating"}),
        json!({"raise": "engine_silent"}),
        json!({"raise": "model_repeating"}),
        turn(vec![call("write_file", json!({"path": "main.py", "content": "print(2)\n"}))]),
        turn(vec![call("finish", json!({"summary": "main.py prints 2."}))]),
    ]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &passing);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "{} {:?}", result["reason"], result["history"]);
    let stopped: Vec<Value> = job.history().into_iter().filter(|r| r["phase"] == "turn" && r["ok"] == json!(false)).map(|r| r["reason"].clone()).collect();
    assert_eq!(stopped, vec![json!("model_repeating"), json!("model_repeating"), json!("engine_silent"), json!("model_repeating")]);
    let seen = chat.seen.lock().unwrap();
    assert!(seen[1].to_string().contains("repeated the same lines over and over"), "{}", seen[1]);
    assert!(seen[3].to_string().contains("sent nothing at all for 10 minutes"), "{}", seen[3]);
}

/// Review of 575cedd6: with no clock on a turn, every TimeoutError from a turn was read as the job's
/// deadline. A turn's own timeout (a socket timing out: local_model_timeout) while the job still has
/// time is a turn lost, not the end of the job: the model is told and the job goes on.
#[test]
fn a_turns_own_timeout_is_not_the_jobs_deadline() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let checks = Fixed { value: json!([{"profile": "python_check", "path": "main.py"}]) };
    let passing = Fixed { value: json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}) };
    let chat = Script::new(vec![
        json!({"raise_timeout": "local_model_timeout"}),
        turn(vec![call("write_file", json!({"path": "main.py", "content": "print(2)\n"}))]),
        turn(vec![call("finish", json!({"summary": "main.py prints 2."}))]),
    ]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &passing);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "{} {:?}", result["reason"], result["history"]);
    job.with_state(|st| assert!(st.tl.limit_reached.is_none(), "not a time-limit delivery"));
    assert!(job.history().iter().any(|r| r["reason"] == "turn_timeout"));
}

/// Audit 2026-11-29 (caps on a job's commands): the host's own run of the program after an edit is a
/// preview bounded at 60 s, so a slow program is not run to its end after every edit; when the preview
/// stops, the model is told it was the host's preview and how to run the program fully.
#[test]
fn the_hosts_preview_after_an_edit_says_it_is_a_preview() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    *ws.shell.lock().unwrap() = Some(json!({"ok": false, "exit_code": -9, "timed_out": true, "reason": "timeout", "stdout": "Epoch 1/50\n", "stderr": ""}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    job.with_state(|st| st.tl.program_run = Some(json!({"argv": ["python3", "main.py"], "stdin": null})));
    let edited = guarded(&job, &h, "apply_edit", json!({"path": "main.py", "old": "print(1)", "new": "print(2)"}), 1);
    let preview = &edited["program_after_edit"];
    assert_eq!(preview["timed_out"], json!(true), "{edited}");
    let note = py::str_of(&preview["note"]);
    assert!(note.contains("preview") && note.contains("run_command"), "{edited}");
}

/// Audit 2026-11-29: a helper that replied with neither a tool call nor a word went on until its turns
/// ran out. After the job's streak limit it is asked for its report at once, and its report then says
/// the streak was its budget.
#[test]
fn a_helper_replying_with_nothing_is_asked_for_its_report() {
    let ws = builder_ws(&[]);
    let chat = Parts::new(vec![], vec![("Write table.py", vec![
        turn(vec![call("write_file", json!({"path": "table.py", "content": "X = 1\n"}))]),
        turn(vec![]),
        turn(vec![]),
        turn(vec![]),
        turn(vec![call("report", json!({"result": "table.py holds X."}))]),
    ])]);
    let result = build_directly(&ws, &chat, "Write table.py.", &["table.py"]);
    assert_eq!((result["ok"].clone(), result["budget_reached"].clone()), (json!(true), json!("no_tool_calls")), "{result}");
    assert_eq!(ws.files.lock().unwrap().get("table.py").map(String::as_str), Some("X = 1\n"));
}

/// rc.14 walk, 2026-12-09: «…con i suoi test» was not read as asking for tests, so the job was told
/// «do not write unit tests» and Inkling spent 19 minutes arguing the conflict without writing a file.
/// Possessives, «relativi», «and tests for it» and plurals ask for tests in both languages; «test» as
/// the thing the program is about does not.
#[test]
fn possessive_and_plural_requests_for_tests_are_read_as_asking_for_tests() {
    use crate::tool_loop::asks_for_tests;
    let asked = [
        "Scrivimi un piccolo programma Python da riga di comando che converte temperature tra Celsius e Fahrenheit, con i suoi test.",
        "Un parser di date in Python e i relativi test",
        "Script Node che somma una colonna, con test",
        "Fammi una CLI che rinomina file, con i suoi test unitari",
        "Una funzione che valida un IBAN con i relativi test",
        "Crea un convertitore di valute con dei test automatici",
        "Programma che conta le righe di un file, con i propri test",
        "Scrivi una CLI per il meteo e aggiungi anche i suoi test",
        "Un tool che deduplica un CSV, includi i test",
        "Write a small CLI that converts temperatures, with its tests.",
        "A word counter in Python and tests for it",
        "Build a URL shortener including tests",
        "A Rust tool that parses logs, with their tests",
        "Make a JSON formatter plus a few tests",
        "Write a date parser and its tests",
        "A script that renames photos, and write tests for it",
        "A small calculator CLI with some unit tests",
    ];
    for request in asked {
        assert!(asks_for_tests(request), "asks for tests: {request}");
    }
    let plain = [
        "Scrivi un testo di prova per la mia newsletter",
        "Fammi un test di velocità del Mac",
        "Un programma che testa se un sito risponde",
        "Riassumi i risultati del test di ingresso",
        "A script that reads a URL list and tests whether each is up",
        "Parse the test cases in cases.txt and print the totals",
        "Convert this file using the test data in data.csv",
        "Build a typing speed test game in the browser",
        "Make a CLI that counts words",
        "Un quiz sulle capitali europee",
    ];
    for request in plain {
        assert!(!asks_for_tests(request), "does not ask for tests: {request}");
    }
}

/// Audit 2026-11-29: every Python or Node command-line job was told «do not write unit tests» and its
/// `_test` check was dropped at finish, also when the request asked for tests. A request that asks for
/// tests keeps the test check and the «with tests» opening; a plain script keeps the measured default
/// (tests the project already had are run at finish by the existing-tests check).
#[test]
fn a_request_for_tests_keeps_the_test_check_and_drops_the_ban() {
    use crate::tool_loop::asks_for_tests;
    for asked in [
        "Write a Python CLI that converts CSV to JSON, with pytest tests",
        "A node script that sums a column, with unit tests",
        "Fammi uno script Python che conta le parole, con i test",
        "Add tests for the parser",
        "Use jest to test the module",
    ] {
        assert!(asks_for_tests(asked), "{asked}");
    }
    for plain in ["A script that reads a URL list and tests whether each is up", "Parse the test cases in cases.txt and print the totals", "A script that tests whether a URL is up", "Convert this file using the test data in data.csv", "Scrivi un testo di prova", "Make a CLI that counts words"] {
        assert!(!asks_for_tests(plain), "{plain}");
    }
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let profiles = |request: &str, start: &[&str]| {
        let mut c = contract("python");
        c["request"] = json!(request);
        let job = tool_job(c);
        block(job.init(&h, Value::Null)).unwrap();
        job.with_state(|st| st.tl.start_files = start.iter().map(|p| p.to_string()).collect());
        let checks: Vec<String> = job.mandatory_checks(&h).unwrap().iter().map(|c| py::str_of(&c["profile"])).collect();
        let opening = job.opening(&h).unwrap().to_string();
        (checks, opening)
    };
    let (checks, opening) = profiles("Write a Python CLI that converts CSV to JSON, with pytest tests", &["main.py"]);
    assert!(checks.contains(&"python_test".to_string()), "{checks:?}");
    assert!(!opening.contains("do not write unit tests") && opening.contains("with tests"), "{opening}");
    let (checks, opening) = profiles("Make a CLI that counts words", &["main.py"]);
    assert!(!checks.contains(&"python_test".to_string()), "the plain script keeps the default: {checks:?}");
    assert!(opening.contains("do not write unit tests"), "{opening}");
}

/// Audit 2026-11-29: command_status showed 1.5 KiB from each end of what was printed since the last
/// read and moved past the middle, which could then never be read; run_command cut the middle of a
/// long output without saying how to see it. command_status now pages: it shows the next part and
/// says more follows, so every byte can be read; run_command says how to read what it left out.
#[test]
fn long_output_can_be_read_in_full() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    let run = Arc::new(FakeRun::default());
    *ws.background.lock().unwrap() = Some(run.clone());
    let printed: String = (1..=600).map(|i| format!("line {i:04} of the build log\n")).collect();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    // The paging itself, at a small part size (the default is 16 KiB since the audit of 2026-11-29).
    job.with_state(|st| st.tl.cfg.output_excerpt_bytes = 3072);
    assert_eq!(guarded(&job, &h, "run_command", json!({"command": "make all", "background": "true"}), 1)["id"], json!(1));
    *run.printed.lock().unwrap() = printed.clone();
    *run.result.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "timed_out": false, "cancelled": false}));
    let mut read = String::new();
    for turn in 2..20 {
        let part = guarded(&job, &h, "command_status", json!({"id": "1"}), turn);
        assert_eq!(part["ok"], json!(true), "{part}");
        assert_eq!((part["running"].clone(), part["exit_code"].clone()), (json!(false), json!(0)), "the end is known from the first part: {part}");
        let text = py::str_of(&part["output"]);
        assert!(!text.contains("bytes omitted"), "nothing is skipped: {text}");
        read.push_str(&text);
        if part["more"] != json!(true) {
            break;
        }
        assert!(part["remaining_bytes"].as_u64().is_some_and(|n| n > 0), "{part}");
    }
    assert_eq!(read, printed, "every line was read");

    *ws.shell.lock().unwrap() = Some(json!({"ok": false, "exit_code": 1, "stdout": printed, "stderr": ""}));
    let long = guarded(&job, &h, "run_command", json!({"command": "pytest -q"}), 30);
    assert!(py::str_of(&long["stdout"]).contains("bytes omitted"), "{long}");
    let hint = py::str_of(&long["omitted"]);
    assert!(hint.contains("build/out.txt") && hint.contains("grep"), "says how to read the rest: {long}");
}

/// Audit 2026-11-29: run_command showed 3 KiB of each stream (1.5 KiB from each end), the error of a
/// failed run sat in the cut middle, and the rest could not be read. The default is 16 KiB, a failed
/// run's excerpt is centred on the line that names the error, and the whole output of a command that
/// ran as a run to hand over is read in order with command_status.
#[test]
fn a_failed_command_shows_its_error_and_all_its_output_can_be_read() {
    assert_eq!(crate::developer_tools::ToolsConfig::default().output_excerpt_bytes, 16 * 1024);
    let mut printed: String = (1..=1500).map(|i| format!("collected item {i:05} passed\n")).collect();
    printed.push_str("E   AssertionError: total was 41, expected 42\n");
    printed.extend((1..=1500).map(|i| format!("teardown line {i:05}\n")));
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    *ws.shell.lock().unwrap() = Some(json!({"ok": false, "exit_code": 1, "stdout": printed.clone(), "stderr": ""}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(40);
    let failed = guarded(&job, &h, "run_command", json!({"command": "python3 -m pytest -q"}), 1);
    let shown = py::str_of(&failed["stdout"]);
    assert!(shown.contains("AssertionError: total was 41, expected 42"), "the line that names the error: {}", shown.len());
    assert!(shown.len() <= 16 * 1024 + 200, "{}", shown.len());
    // A failed program that is not a test run keeps every line it printed (none is a «passing test»).
    *ws.shell.lock().unwrap() = Some(json!({"ok": false, "exit_code": 1, "stdout": "connecting to the device ... ok\nError: the device did not answer\n", "stderr": ""}));
    let program = guarded(&job, &h, "run_command", json!({"command": "python3 main.py --port 3"}), 3);
    assert!(py::str_of(&program["stdout"]).contains("connecting to the device ... ok"), "{program}");

    // A run the job could hand over keeps its whole output for command_status.
    ws.handover.store(true, Ordering::SeqCst);
    *ws.level.lock().unwrap() = "protected".into();
    let run = Arc::new(FakeRun::default());
    *run.printed.lock().unwrap() = printed.clone();
    *run.result.lock().unwrap() = Some(json!({"ok": false, "exit_code": 1, "timed_out": false, "cancelled": false, "stdout": printed.clone(), "stderr": ""}));
    *ws.background.lock().unwrap() = Some(run);
    let long = guarded(&job, &h, "run_command", json!({"command": "python3 -m pytest -q tests"}), 2);
    let hint = py::str_of(&long["omitted"]);
    let id = long["output_id"].clone();
    assert!(hint.contains("command_status") && hint.contains(&format!("id=\"{}\"", id.as_u64().unwrap())), "{long}");
    let mut read = String::new();
    for turn in 3..40 {
        let part = guarded(&job, &h, "command_status", json!({"id": id.to_string()}), turn);
        read.push_str(&py::str_of(&part["output"]));
        if part["more"] != json!(true) {
            break;
        }
    }
    assert_eq!(read, printed, "every line can be read");
    // Only the last three kept outputs stay; a background command's unread end is never dropped for them.
    let server = Arc::new(FakeRun::default());
    *server.printed.lock().unwrap() = "served\n".into();
    *server.result.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "timed_out": false, "cancelled": false}));
    let server_id = job.with_state(|st| {
        st.tl.background_ids += 1;
        let id = st.tl.background_ids;
        st.tl.background.push(crate::tool_loop::BackgroundRun { id, command: "python3 serve.py".into(), handle: server.clone(), read: 0, tail_shown: false, kept: false, noted: false, moved: None });
        id
    });
    let ids: Vec<u64> = (0..4).map(|_| {
        let run = Arc::new(FakeRun::default());
        *run.printed.lock().unwrap() = printed.clone();
        *run.result.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0}));
        job.keep_output("make", run)
    }).collect();
    let kept: Vec<u64> = job.with_state(|st| st.tl.background.iter().map(|r| r.id).collect());
    assert!(kept.contains(&server_id) && !kept.contains(&ids[0]) && ids[1..].iter().all(|i| kept.contains(i)), "{kept:?}");
}

#[test]
fn stop_keeps_the_observed_failure_of_an_explicit_background_command() {
    let ws = MemWs::with(&[("main.py", "print(42)\n")]);
    let run = Arc::new(FakeRun::default());
    *ws.background.lock().unwrap() = Some(run.clone());
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let command = "python3 main.py";
    let launched = guarded(&job, &h, "run_command", json!({"command":command,"background":"true"}), 1);
    assert_eq!(launched["running"], true);
    let poll = || guarded(&job, &h, "command_status", json!({"id":"1"}), 2);
    assert_eq!(poll()["running"], true);
    assert!(job.facts().iter().all(|f| f["what"] != command));
    *run.printed.lock().unwrap() = "invalid input at row 7\n".to_string();
    *run.result.lock().unwrap() = Some(json!({"ok":false,"exit_code":2}));
    assert_eq!(poll()["exit_code"], 2);
    let stopped = block(job.facts_at_stop(&h)).unwrap();
    let facts = stopped["facts"].as_array().unwrap();
    let fact = facts.iter().find(|f| f["what"] == command).expect("observed command retained at Stop");
    assert_eq!(fact["ok"], false);
    assert_eq!(fact["exit_code"], 2);
    assert_eq!(fact["excerpt"], "invalid input at row 7");
}

/// Review 2026-11-29 (6e8d8242): with paging, the end of a failed build's log (where its error is)
/// needed up to about 21 calls, one slow model turn each. Once the command has ended, the first part
/// comes with the last lines as `tail`, once, and the read still goes on from the part shown.
#[test]
fn an_ended_command_shows_its_last_lines_with_the_first_part() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    let run = Arc::new(FakeRun::default());
    *ws.background.lock().unwrap() = Some(run.clone());
    let mut printed: String = (1..=600).map(|i| format!("line {i:04} of the build log\n")).collect();
    printed.push_str("error[E0425]: cannot find value `x` in this scope\nerror: could not compile `app`\n");
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    // The paging itself, at a small part size (the default is 16 KiB since the audit of 2026-11-29).
    job.with_state(|st| st.tl.cfg.output_excerpt_bytes = 3072);
    assert_eq!(guarded(&job, &h, "run_command", json!({"command": "make all", "background": "true"}), 1)["id"], json!(1));
    *run.printed.lock().unwrap() = printed.clone();
    *run.result.lock().unwrap() = Some(json!({"ok": false, "exit_code": 101, "timed_out": false, "cancelled": false}));
    let first = guarded(&job, &h, "command_status", json!({"id": "1"}), 2);
    let tail = py::str_of(&first["tail"]);
    assert!(tail.contains("error[E0425]") && tail.ends_with("could not compile `app`\n"), "{first}");
    assert!(tail.starts_with("line ") && tail.len() < 3000, "starts at a line: {tail}");
    assert!(!py::str_of(&first["output"]).contains("error[E0425]"), "{first}");
    assert!(py::str_of(&first["detail"]).contains("tail"), "{first}");
    let second = guarded(&job, &h, "command_status", json!({"id": "1"}), 3);
    assert!(second["tail"].is_null(), "the tail is shown once: {second}");
    let read = format!("{}{}", py::str_of(&first["output"]), py::str_of(&second["output"]));
    assert!(printed.starts_with(&read), "the tail does not move the read");
}

/// Review 2026-11-29 (6e8d8242): command_status moved its read by the length of the decoded text,
/// while the offsets count raw bytes; each invalid byte decodes to 3 bytes of text, so output that is
/// not UTF-8 (binary, Latin-1) sent the read backwards and the same part came back on every call.
#[test]
fn output_that_is_not_utf8_is_read_to_its_end() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    let run = Arc::new(FakeRun::default());
    *ws.background.lock().unwrap() = Some(run.clone());
    let mut raw: Vec<u8> = Vec::new();
    for i in 0..200 {
        raw.extend_from_slice(format!("row {i:03} caf").as_bytes());
        raw.extend_from_slice(&[0xE9, 0xFF, 0xFE, 0xFF, 0xFE, 0xFF, 0xFE, 0xFF, 0xFE, 0xFF, 0xFE, 0xFF, 0xFE, b'\n']);
    }
    raw.extend_from_slice(b"DONE marker\n");
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    assert_eq!(guarded(&job, &h, "run_command", json!({"command": "make all", "background": "true"}), 1)["id"], json!(1));
    *run.raw.lock().unwrap() = raw.clone();
    *run.result.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "timed_out": false, "cancelled": false}));
    let mut read = String::new();
    let mut left = u64::MAX;
    let mut ended = false;
    for turn in 2..30 {
        let part = guarded(&job, &h, "command_status", json!({"id": "1"}), turn);
        read.push_str(&py::str_of(&part["output"]));
        if part["more"] != json!(true) {
            ended = true;
            break;
        }
        let now = part["remaining_bytes"].as_u64().unwrap();
        assert!(now < left, "the read moves forward: {now} after {left}");
        left = now;
    }
    assert!(ended && read.ends_with("DONE marker\n"), "the end is reached: {}", &read[read.len().saturating_sub(200)..]);
    assert_eq!(read, String::from_utf8_lossy(&raw), "every byte was read once");
}

// -- The open terminal is the Mac's own (founder decision 2026-11-30) ---------------------------

#[test]
fn reading_an_older_background_failure_after_a_retry_keeps_the_latest_exit() {
    let ws = MemWs::with(&[("main.py", "print(42)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let command = "python3 main.py";
    let args = json!({"command":command,"background":"true"});
    let first = Arc::new(FakeRun::default());
    *ws.background.lock().unwrap() = Some(first.clone());
    let old = guarded(&job, &h, "run_command", args.clone(), 1);
    *first.result.lock().unwrap() = Some(json!({"ok":false,"exit_code":1}));
    let second = Arc::new(FakeRun::default());
    *ws.background.lock().unwrap() = Some(second.clone());
    let new = guarded(&job, &h, "run_command", args, 2);
    *second.result.lock().unwrap() = Some(json!({"ok":true,"exit_code":0}));
    let poll = |id: &Value| guarded(&job, &h, "command_status", json!({"id":id.to_string(),"stop":"true"}), 3);
    assert_eq!(poll(&new["id"])["exit_code"], 0);
    assert_eq!(poll(&old["id"])["exit_code"], 1);
    job.stop_background(&h);
    let facts = job.facts();
    let exits: Vec<_> = facts.iter().filter(|f| f["what"] == command).map(|f| &f["exit_code"]).collect();
    assert_eq!(exits, [&json!(0)]);
    assert!(!first.stopped.load(Ordering::SeqCst) && !second.stopped.load(Ordering::SeqCst));
}

#[test]
fn cloud_project_provider_refusal_is_terminal_on_the_first_attempt() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let failure = json!({"raise":"local_model_failed","metrics":{"upstream_status":409,"upstream_error":"Cloud usage limit reached."}});
    let chat = Script::new(vec![failure; 8]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = Job::new(Kind { tool_loop:true, review_v2:false }, ClassAttrs::default(), cfg(), contract("python"), s("cloud/chatgpt/gpt-test"), Value::Null);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(chat.seen.lock().unwrap().len(), 1);
    assert_eq!(result["reason"], "cloud_project_failed");
    assert_eq!(result["history"].as_array().unwrap().last().unwrap()["metrics"]["upstream_error"], "Cloud usage limit reached.");
}

#[test]
fn pipeline_exit_zero_does_not_confirm_the_upstream_check() {
    let ws = MemWs::with(&[]);
    *ws.shell.lock().unwrap() = Some(json!({"ok":true,"exit_code":0,"stdout":"last lines\n","stderr":""}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("node"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    let run = |cmd| block(job.run_command_with(&h, cmd, 1, &Value::Null, false, false)).unwrap();
    for cmd in ["npm test 2>&1 | tail -30", "cargo test|tee build/log", "pytest | grep result | sort"] {
        let reply = run(cmd);
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(reply["exit_code"], 0);
        assert_eq!(reply["stdout"], "last lines\n");
        assert!(reply["pipeline_note"].as_str().is_some_and(|s| s.contains("exit") && s.contains("directly")), "{cmd}: {reply}");
    }
    for cmd in ["echo 'a|b'", "echo \"a|b\"", "echo a\\|b", "false || true", "echo x # a | b",
        "echo x >| build/out", "cat <<EOF\na | b\nEOF", "set -o pipefail && npm test | tail"] {
        let reply = run(cmd);
        assert_eq!(reply["ok"], true, "{cmd}: {reply}");
        assert!(reply.get("pipeline_note").is_none(), "{cmd}: {reply}");
    }
    *ws.shell.lock().unwrap() = Some(json!({"ok":false,"exit_code":2}));
    let failed = run("false | grep missing");
    assert_eq!(failed["exit_code"], 2);
    assert!(failed.get("pipeline_note").is_none());
}

#[test]
fn pipeline_note_reaches_the_completed_background_command() {
    let ws = MemWs::with(&[]);
    let run = Arc::new(FakeRun::default());
    *ws.background.lock().unwrap() = Some(run.clone());
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    let launched = guarded(&job, &h, "run_command", json!({"command":"pytest | tail","background":"true"}), 1);
    assert_eq!(launched["running"], true);
    let poll = || guarded(&job, &h, "command_status", json!({"id":"1"}), 2);
    assert!(poll().get("pipeline_note").is_none());
    *run.result.lock().unwrap() = Some(json!({"ok":true,"exit_code":0}));
    let done = poll();
    assert_eq!(done["exit_code"], 0);
    assert!(done["pipeline_note"].is_string(), "{done}");
}
