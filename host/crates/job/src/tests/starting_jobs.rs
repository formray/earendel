#[test]
fn model_reads_the_exact_file_bytes_and_reuses_the_same_message() {
    let source = "α = \"c:\\d\"\t# città\r\n\\n\r\n";
    let root = std::env::temp_dir().join(format!("earendel-raw-text-{}", crate::journal::new_job_id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("sample.txt"), source).unwrap();
    let config = earendel_sandbox::HostConfig { python: "python3".into(), support_dir: None };
    let ws = crate::job_runner::RustWs::open(&root, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("read_file", json!({"path": "sample.txt"}))]),
        turn(vec![call("search_files", json!({"pattern": "città"}))]),
        turn(vec![call("run_command", json!({"command": "cat sample.txt; cat sample.txt >&2"}))]),
        turn(vec![]),
    ]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(6);
    let _ = block(job.run_tool_loop(&h));
    let seen = chat.seen.lock().unwrap();
    let messages = seen[1].as_array().unwrap();
    let index = messages.iter().position(|m| m["tool_name"] == "read_file").unwrap();
    let message = messages[index]["content"].as_str().unwrap();
    assert!(message.as_bytes().windows(source.len()).any(|window| window == source.as_bytes()), "{message:?}");
    assert_eq!(message_result(message)["content"].as_str().unwrap().as_bytes(), source.as_bytes());
    assert_eq!(seen[2].as_array().unwrap()[..=index], messages[..=index]);
    let found = last_result(&seen[2]);
    assert_eq!(found["matches"], json!(format!("sample.txt:1: {}", source.lines().next().unwrap())));
    let command = last_result(&seen[3]);
    assert_eq!(command["exit_code"], json!(0));
    assert_eq!(command["stdout"].as_str().unwrap().as_bytes(), source.as_bytes());
    assert_eq!(command["stderr"].as_str().unwrap().as_bytes(), source.as_bytes());
    std::fs::remove_dir_all(root).unwrap();
}

/// A new standalone page or single source file needs no brief; existing work and inputs do. No acceptance contract is
/// asked any more (founder decision 2026-11-25).
#[test]
fn a_new_explicit_single_file_starts_without_a_brief_or_a_contract() {
    for (request, files, needs_brief) in [
        ("Create a small Rust CLI to sort records, with integration tests.", vec![], false),
        ("Build a small Python CLI to summarize TSV records, with tests.", vec![], false),
        ("Create a simple Python CLI for the attached sample.", vec![], true),
        ("Make a JSON file named shifts.json containing the three shifts.", vec![], false),
        ("Crea un file Markdown chiamato turni.md con i tre turni.", vec![], false),
        ("Crea un piccolo programma Python da riga di comando per filtrare file CSV, con test.", vec![], false),
        ("Build a small Python CLI to summarize TSV records.", vec![("leggi_dati.py", "# existing user file")], true),
        ("Make a simple Python command-line tool that lists labels, with tests.", vec![], false),
        ("Write a single Python file to rename the photos by date.", vec![], false),
        ("Scrivimi un piccolo strumento da riga di comando per ordinare record, con test.", vec![], false),
        ("Build a service that a small CLI can use.", vec![], true),
        ("Create a small Rust CLI to sort records.", vec![("main.rs", "// existing")], true),
        ("Scrivi un unico script Bash che organizzi le foto per data.", vec![], false),
        ("Write a tool that reads a single Python file and reports errors.", vec![], true),
        ("Build a single file manager to browse the archive.", vec![], true),
        ("Create one script per input directory.", vec![], true),
        ("Write a single Python file to adapt this project.", vec![("app.py", "# existing")], true),
        ("Make me a small game I can download as a single file called flight.html and play offline.", vec![], false),
        ("Create a single self-contained HTML page for a chess clock.", vec![], false),
        ("Crea una singola pagina HTML con un calendario.", vec![], false),
        ("Update a single HTML page for a chess clock.", vec![("clock.html", "<html></html>")], true),
        ("Build a Python program that reads a single HTML page as input.", vec![], true),
    ] {
        let ws = MemWs::with(&files);
        let cancel = Flag::default();
        let briefer = Script::new(vec![json!({"raise":"brief_failed"})]);
        let actor = Script::new(vec![turn(vec![call("list_files", json!({}))])]);
        let mut h = host(&ws, &cancel, Some(&actor), None, None);
        h.briefer = Some(&briefer);
        let progress = Replaced { value: Value::Null, seen: Mutex::default() };
        h.progress_observer = Some(&progress);
        let mut c = contract(if request.contains("Python") { "python" } else { "javascript" });
        c["static_format"] = json!(crate::static_delivery::format(request));
        c["request"] = json!(request);
        let attrs = ClassAttrs { brief_first: true, ..ClassAttrs::default() };
        let job = Job::new(Kind { tool_loop: true, review_v2: false }, attrs, cfg(), c, s("fixture-model"), Value::Null);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(1);
        if request.contains("attached sample") {
            attach(&job, &h, vec![("sample.tsv", b"label\nred".to_vec())]);
        }
        let _result = block(job.run_tool_loop(&h)).unwrap();
        assert_eq!(!briefer.seen.lock().unwrap().is_empty(), needs_brief, "{request}");
        assert!(!job.history().iter().any(|row| matches!(row["phase"].as_str(), Some("acceptance_spec" | "checker" | "contract"))),
            "unexpected contract or checker phase: {request}");
        assert!(actor.seen.lock().unwrap()[0].to_string().contains(request), "actor lost the request: {request}");
        if let Some((name, original)) = files.first() {
            assert_eq!(ws.files.lock().unwrap().get(*name).map(String::as_str), Some(*original), "{request}");
        }
        let snapshots = progress.seen.lock().unwrap();
        assert_eq!(snapshots.iter().any(|args| args[0]["phase"] == "brief"), needs_brief, "{request}");
        assert!(snapshots.iter().any(|args| args[0]["phase"] == "first_action" && args[0]["round"] == 1), "{request}");
    }
}

#[test]
fn an_actor_with_a_brief_starts_work_without_repeating_the_plan() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    job.with_state(|st| st.tl.brief = three_part_brief());
    let opening = job.opening(&h).unwrap();
    assert!(opening[1]["content"].as_str().unwrap().contains("<brief"));
    let system = opening[0]["content"].as_str().unwrap();
    assert!(!system.contains("Plan first: call update_plan"));
    assert!(system.contains("update_plan"));
}

#[test]
fn the_brief_checker_reports_its_own_phase_before_the_actor_starts() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let actor = Script::new(vec![turn(vec![call("list_files", json!({}))])]);
    let plan = Script::new(vec![
        json!({"content": three_part_brief().to_string()}),
        json!({"content": "{\"contradictions\":[]}"}),
    ]);
    let progress = Replaced { value: Value::Null, seen: Mutex::default() };
    let mut h = host(&ws, &cancel, Some(&actor), None, None);
    h.chat_turn_module = Some(&plan);
    h.progress_observer = Some(&progress);
    let attrs = ClassAttrs { brief_first: true, delegate: false, ..ClassAttrs::default() };
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, attrs, cfg(), contract("python"), s("fixture-model"), Value::Null);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(1);
    block(job.run_tool_loop(&h)).unwrap();
    let snapshots = progress.seen.lock().unwrap();
    let phase_at = |name: &str| snapshots.iter().position(|args| args[0]["phase"] == name).expect(name);
    assert!(phase_at("brief") < phase_at("checking_brief"));
    assert!(phase_at("checking_brief") < phase_at("first_action"));
}

/// RC7 b15 Registro on the 64 GB M2 (2026-12-03): Inkling 2 Mini at «none» deliberated the brief for
/// 31 minutes without reaching its JSON answer. Replayed on the same engine, the b13 brief text answered
/// after 4,848 tokens and the b15 text was still reasoning at 12,768; with a 4,096-token reasoning
/// allowance the b15 text answered after 5,484. The brief and its check carry that allowance.
#[test]
fn the_brief_and_its_check_bound_the_reasoning_before_their_answer() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let actor = Script::new(vec![turn(vec![call("list_files", json!({}))])]);
    let plan = Script::new(vec![
        json!({"content": three_part_brief().to_string()}),
        json!({"content": "{\"contradictions\":[]}"}),
    ]);
    let mut h = host(&ws, &cancel, Some(&actor), None, None);
    h.chat_turn_module = Some(&plan);
    let attrs = ClassAttrs { brief_first: true, delegate: false, ..ClassAttrs::default() };
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, attrs, cfg(), contract("python"), s("fixture-model"), Value::Null);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(1);
    block(job.run_tool_loop(&h)).unwrap();
    let options = plan.options.lock().unwrap();
    assert_eq!(options.len(), 2, "{options:?}");
    for sent in options.iter() {
        assert_eq!(sent.get("thinking_budget_tokens"), Some(&json!(crate::developer_brief::BRIEF_THINK_TOKENS)), "{sent:?}");
    }
    assert!(actor.options.lock().unwrap()[0].get("thinking_budget_tokens").is_none());
}

/// Live test 2026-11-30, item 8 «redo» (journal of progetto-74f39de813c2): «Make a JPEG chart of these
/// numbers…» spent 132 s on a brief before Arc's first turn, and the brief turned the request into a
/// command-line program with an optional output path (then run twice, the extra copy removed). A new
/// request for one picture, sound or video is a single file: no brief. In an existing project a change
/// still gets one.
#[test]
fn a_new_request_for_a_media_file_starts_without_a_brief() {
    for (request, files, needs_brief) in [
        ("Make a JPEG chart of these numbers: Jan 12, Feb 18, Mar 9, Apr 22.", vec![], false),
        ("Fammi un grafico PNG delle vendite: gennaio 3, febbraio 5.", vec![], false),
        ("Make a WAV sound file of a 440 Hz tone.", vec![], false),
        ("Make the chart a line chart instead.", vec![("main.py", "# existing")], true),
    ] {
        let ws = MemWs::with(&files);
        let cancel = Flag::default();
        let briefer = Script::new(vec![json!({"raise":"brief_failed"})]);
        let mut h = host(&ws, &cancel, None, None, None);
        h.briefer = Some(&briefer);
        let mut c = contract("python");
        c["request"] = json!(request);
        let attrs = ClassAttrs { brief_first: true, ..ClassAttrs::default() };
        let job = Job::new(Kind { tool_loop: true, review_v2: false }, attrs, cfg(), c, s("fixture-model"), Value::Null);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(1);
        let _result = block(job.run_tool_loop(&h)).unwrap();
        assert_eq!(!briefer.seen.lock().unwrap().is_empty(), needs_brief, "{request}");
    }
}

/// The brief's model call streams to the live view like Arc's turns (founder, 2026-11-30: 1 min 16 s
/// of «preparing the tools» showed nothing in the message while the model's reasoning grew to 7 KB in
/// the engine's counters, because the live sink was turned on only at Arc's first turn).
struct BriefScope {
    live: Mutex<Vec<bool>>,
}

impl Callable for BriefScope {
    fn identity(&self) -> u64 {
        self as *const BriefScope as u64
    }
    fn call<'a>(&'a self, _args: Vec<Value>, _kwargs: Map<String, Value>, scope: Scope) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            self.live.lock().unwrap().push(scope.live);
            Err(JobError::value("brief_failed"))
        })
    }
    fn call_sync(&self, _args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        Ok(Value::Null)
    }
}

#[test]
fn the_brief_streams_its_reasoning_to_the_live_view() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let briefer = BriefScope { live: Mutex::default() };
    let sink = Script::new(vec![]);
    let mut h = host(&ws, &cancel, None, None, None);
    h.briefer = Some(&briefer);
    h.live_sink = Some(&sink);
    let mut c = contract("python");
    c["request"] = json!("Write a tool that reads a single Python file and reports errors.");
    let attrs = ClassAttrs { brief_first: true, ..ClassAttrs::default() };
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, attrs, cfg(), c, s("fixture-model"), Value::Null);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(1);
    let _ = block(job.run_tool_loop(&h));
    assert_eq!(*briefer.live.lock().unwrap(), vec![true], "the brief's call is live");
}

#[test]
fn a_silent_actor_closes_the_live_reasoning_even_on_the_jobs_last_turn() {
    struct Silent<'a>(&'a Replaced, bool);
    impl Callable for Silent<'_> {
        fn identity(&self) -> u64 { self.0.identity() }
        fn call<'a>(&'a self, _: Vec<Value>, _: Map<String, Value>, scope: Scope) -> Fut<'a, JR<Value>> {
            Box::pin(async move {
                assert!(scope.live);
                self.0.call_sync(vec![s("thinking"), s("Considering the scale.")], Map::new())?;
                if self.1 {
                    return Err(JobError::value("thinking_budget"));
                }
                Ok(py::tuple(vec![json!({"thinking":"Considering the scale.","content":"","tool_calls":[],"done_reason":"stop"}), json!({})]))
            })
        }
        fn call_sync(&self, _: Vec<Value>, _: Map<String, Value>) -> JR<Value> { unreachable!() }
    }
    for interrupted in [false, true] {
        let ws = MemWs::with(&[]);
        let cancel = Flag::default();
        let sink = Replaced { value: Value::Null, seen: Mutex::default() };
        let actor = Silent(&sink, interrupted);
        let mut h = host(&ws, &cancel, Some(&actor), None, None);
        h.live_sink = Some(&sink);
        let job = tool_job(contract("python"));
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(1);
        block(job.run_tool_loop(&h)).unwrap();
        let events = sink.seen.lock().unwrap();
        let thought = events.iter().position(|event| event[0] == "thinking").unwrap();
        assert_eq!(events.get(thought + 1), Some(&vec![s("text"), s("")]), "interrupted={interrupted}, {events:?}");
        assert!(job.tool_in_flight(monotonic()).is_null());
        assert!(ws.files.lock().unwrap().is_empty());
    }
}

#[test]
fn a_silent_actor_recovers_once_then_keeps_high_and_the_complete_tool_output() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let source = format!("# {}\nprint(12)\n", "ruler ".repeat(8192));
    let actor = Script::new(vec![
        json!({"thinking":"Considering the scale.","content":"","tool_calls":[],"done_reason":"stop",
               "_metrics":{"earendel_reasoning":{"level":"high","tokens":8192}}}),
        turn(vec![call("write_file", json!({"path":"ruler.py","content":source}))]),
        turn(vec![call("finish", json!({"summary":"Added ruler.py."}))]),
    ]);
    let h = host(&ws, &cancel, Some(&actor), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    job.with_state(|st| st.tl.cfg.think_level = Some("effort:high".into()));
    block(job.run_tool_loop(&h)).unwrap();
    let sent = actor.options.lock().unwrap();
    assert_eq!(sent.iter().map(|options| options["think"].clone()).collect::<Vec<_>>(), [json!("high"), json!(false), json!("high")]);
    assert!(sent.iter().all(|options| options["num_predict"] == options["num_ctx"] && options["think_budget"] == 0));
    assert_eq!(ws.read_file(&json!("ruler.py")).unwrap(), json!(source));
    assert_eq!(job.with_state(|st| st.tl.reasoning.clone().unwrap()["level"].clone()), "high");
}

/// Live test 2026-11-30, jobs 23c, 25c, 26c and c9c: a change to a project made from a one-file or a
/// picture request spent 112-297 s on a brief before Arc's first turn (295 s for «Make it a line chart
/// instead»), and Arc then read the same files itself. A continued request of that kind starts at once;
/// so does any change to a project of one file (dist-alpha-f711d93c: «Aggiungi anche il conteggio delle
/// righe vuote.» spent 418 s of its 26 minutes on a brief whose goal restated the first request; the page
/// changes 15c, 27c and 34c spent 375, 182 and 240 s, and each first turn read index.html again). A
/// change to a project of several files keeps its brief (no journal measured one).
#[test]
fn a_change_to_a_single_file_or_picture_project_starts_without_a_brief() {
    for (request, files, needs_brief) in [
        ("Make a PNG chart of monthly sales: Jan 120, Feb 135.\n\nThe person's next request:\nMake it a line chart instead.",
         vec![("main.py", "# existing"), ("requirements.txt", "matplotlib\n")], false),
        ("Write a single Python file to rename the photos by date.\n\nThe person's next request:\nPut the time in the names too.",
         vec![("main.py", "# existing")], false),
        ("Build a web shop with a server, a database and an admin page.\n\nThe person's next request:\nAdd a login.",
         vec![("server.py", "# existing"), ("db.py", "# existing"), ("admin.html", "<html></html>")], true),
        ("Create a single self-contained HTML page for a chess clock.\n\nThe person's next request:\nAdd a pause button.",
         vec![("clock.html", "<html></html>")], false),
        ("Scrivimi uno script Python che conta le righe, le parole e i caratteri di un file di testo che gli indico.\n\nThe person's next request:\nAggiungi anche il conteggio delle righe vuote.",
         vec![("main.py", "# existing")], false),
    ] {
        let ws = MemWs::with(&files);
        let cancel = Flag::default();
        let briefer = Script::new(vec![json!({"raise":"brief_failed"})]);
        let mut h = host(&ws, &cancel, None, None, None);
        h.briefer = Some(&briefer);
        let mut c = contract("python");
        c["request"] = json!(request);
        c["continues"] = json!(true);
        let attrs = ClassAttrs { brief_first: true, ..ClassAttrs::default() };
        let job = Job::new(Kind { tool_loop: true, review_v2: false }, attrs, cfg(), c, s("fixture-model"), Value::Null);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(1);
        let _result = block(job.run_tool_loop(&h)).unwrap();
        assert_eq!(!briefer.seen.lock().unwrap().is_empty(), needs_brief, "{request}");
    }
}

#[test]
fn write_check_finish_reaches_review_and_export() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let source = "fn main() {}\n#[cfg(test)] mod tests { #[test] fn t() {} }";
    let chat = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "main.rs", "content": source}))]),
        turn(vec![call("run_check", json!({"profile": "rust_build", "path": "main.rs"}))]),
        turn(vec![call("finish", json!({"summary": "Counter with ordered history and tests."}))]),
    ]);
    let reviewer = Script::new(vec![verdict(true, "Traced two ordered sequences.")]);
    // A loose main.rs is the fenced levels' Rust program; the open level's is a Cargo package
    // (finish_checks_a_new_rust_program_with_cargo).
    *ws.level.lock().unwrap() = "protected".into();
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "{result}");
    assert_eq!(ws.files.lock().unwrap()["main.rs"], source);
    assert_eq!(*ws.exports.lock().unwrap(), 1);
    let runs: Vec<String> = ws.runs.lock().unwrap().iter().map(|r| r.0.clone()).collect();
    assert_eq!(runs, ["rust_build", "rust_build", "rust_test"]);
    assert_eq!((result["turns"].clone(), result["finish_attempts"].clone()), (json!(3), json!(1)));
    let seen = chat.seen.lock().unwrap();
    assert_eq!(tool_results(&seen[1])[0]["changed"], json!(true));
}





/// The model's calls, with the person's message arriving while the first turn is generating.
struct CorrectedDuringTurn<'a> {
    inner: &'a Script,
    job: &'a Job,
    text: &'static str,
}

impl Callable for CorrectedDuringTurn<'_> {
    fn identity(&self) -> u64 {
        self.inner.identity()
    }
    fn call<'a>(&'a self, args: Vec<Value>, kwargs: Map<String, Value>, scope: Scope) -> Fut<'a, JR<Value>> {
        if self.inner.seen.lock().unwrap().is_empty() {
            self.job.add_correction(self.text);
        }
        self.inner.call(args, kwargs, scope)
    }
    fn call_sync(&self, args: Vec<Value>, kwargs: Map<String, Value>) -> JR<Value> {
        self.inner.call_sync(args, kwargs)
    }
}

/// final2 (2026-11-25): a correction typed in the job's chat while it ran waited until the job ended.
/// The person's message now enters the model's context at the next turn, as the person's words.
#[test]
fn a_message_sent_while_the_job_runs_reaches_the_model_at_the_next_turn() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let script = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "main.rs", "content": "fn main() {}\n"}))]),
        turn(vec![call("finish", json!({"summary": "Done."}))]),
    ]);
    let job = tool_job(contract("rust"));
    let text = "Le lancette devono essere rosse.";
    let chat = CorrectedDuringTurn { inner: &script, job: &job, text };
    let reviewer = Script::new(vec![verdict(true, "ok")]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let _ = block(job.run_tool_loop(&h));
    let seen = script.seen.lock().unwrap();
    assert!(seen.len() >= 2, "two turns: {}", seen.len());
    assert!(!seen[0].to_string().contains(text), "not before it was sent");
    assert!(seen[1].to_string().contains(text), "the next turn carries it: {}", seen[1]);
    assert_eq!(seen[1].to_string().matches(text).count(), 1, "once");
    assert!(job.history().iter().any(|r| r["phase"] == json!("person_message")), "the history records it");
}

/// The person's message arriving while the second (last) turn is generating.
struct LateCorrection<'a> {
    inner: &'a Script,
    job: &'a Job,
    text: &'static str,
}

impl Callable for LateCorrection<'_> {
    fn identity(&self) -> u64 {
        self.inner.identity()
    }
    fn call<'a>(&'a self, args: Vec<Value>, kwargs: Map<String, Value>, scope: Scope) -> Fut<'a, JR<Value>> {
        if self.inner.seen.lock().unwrap().len() == 1 {
            self.job.add_correction(self.text);
        }
        self.inner.call(args, kwargs, scope)
    }
    fn call_sync(&self, args: Vec<Value>, kwargs: Map<String, Value>) -> JR<Value> {
        self.inner.call_sync(args, kwargs)
    }
}

/// collaudo 6ff8eb92 r4: a page written in one 67 s turn; the person's «Put the yearly overview first»
/// came at second 25 and the delivery said it had not been applied. A message that arrives while the
/// turn that calls finish is generating is read and applied before the delivery.
#[test]
fn a_message_sent_during_the_turn_that_finishes_is_applied_before_the_delivery() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let script = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "main.rs", "content": "fn main() {}\n"}))]),
        turn(vec![call("finish", json!({"summary": "Done."}))]),
        turn(vec![call("apply_edit", json!({"path": "main.rs", "old": "fn main() {}", "new": "fn main() { println!(\"data\"); }"}))]),
        turn(vec![call("finish", json!({"summary": "Done, with the date."}))]),
    ]);
    let job = tool_job(contract("rust"));
    let text = "Aggiungi anche la data.";
    let chat = LateCorrection { inner: &script, job: &job, text };
    let reviewer = Script::new(vec![verdict(true, "ok")]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    let result = block(job.run_tool_loop(&h)).unwrap();
    let seen = script.seen.lock().unwrap();
    let refused = tool_results(&seen[2]).last().unwrap().clone();
    assert_eq!(refused["reason"], json!("person_wrote"), "{refused}");
    assert!(py::str_or_empty(&refused["detail"]).contains(text), "{refused}");
    assert!(ws.files.lock().unwrap()["main.rs"].contains("data"), "applied");
    assert!(!result["acceptance"]["notes"].to_string().contains("non l"), "nothing left unapplied: {result}");
}

/// A message that arrives while the model's last turn is generating (it calls finish) and no turn is
/// left: the delivery names it as not applied, instead of the chat's «lo passo al lavoro» staying unkept.
#[test]
fn a_message_sent_during_the_last_turn_is_named_in_the_delivery() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let script = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "main.rs", "content": "fn main() {}\n"}))]),
        turn(vec![call("finish", json!({"summary": "Done."}))]),
    ]);
    let job = tool_job(contract("rust"));
    let text = "Aggiungi anche la data.";
    let chat = LateCorrection { inner: &script, job: &job, text };
    let reviewer = Script::new(vec![verdict(true, "ok")]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    let result = block(job.run_tool_loop(&h)).unwrap();
    let notes = result["acceptance"]["notes"].to_string();
    assert!(notes.contains(text) && notes.contains("non l"), "{result}");
}

/// final2 (2026-11-25): a stopped job was neither built nor checked, so the person did not know what
/// state the files were in. At a Stop the host's own checks run once on what was written (no rework,
/// no model), and their facts come back; with nothing written, nothing runs.
#[test]
fn a_stopped_job_reports_the_facts_of_the_files_written_so_far() {
    let ws = MemWs::with(&[("main.rs", "fn main() {}\n")]);
    let stopped = Flag::default();
    stopped.set();
    let fresh = Flag::default();
    let job = tool_job(contract("rust"));
    block(job.init(&host(&ws, &stopped, None, None, None), Value::Null)).unwrap();
    job.init_tool_loop(4);
    let facts = block(job.facts_at_stop(&host(&ws, &fresh, None, None, None))).unwrap();
    let runs: Vec<String> = ws.runs.lock().unwrap().iter().map(|r| r.0.clone()).collect();
    assert!(runs.contains(&"rust_build".to_string()), "the build ran on what was written: {runs:?}");
    assert_eq!(facts["state"], json!("facts"));
    assert_eq!(facts["stopped"], json!(true));
    assert!(py::list(&facts["facts"]).iter().any(|f| f["what"].as_str().is_some_and(|w| w.starts_with("rust_build"))), "{facts}");
    let text = crate::developer_checker::facts_lines(py::list(&facts["facts"])).join("\n");
    assert!(text.contains("compila"), "{text}");
    for word in ["verificato", "riserve"] {
        assert!(!text.contains(word), "facts only: {text}");
    }

    let empty = MemWs::with(&[]);
    let job = tool_job(contract("rust"));
    block(job.init(&host(&empty, &fresh, None, None, None), Value::Null)).unwrap();
    let facts = block(job.facts_at_stop(&host(&empty, &fresh, None, None, None))).unwrap();
    assert!(empty.runs.lock().unwrap().is_empty() && py::list(&facts["facts"]).is_empty(), "nothing written, nothing run: {facts}");
    assert_eq!(facts["written"], json!(false));
}

/// Live job 2026-11-03 (47 min): six actor turns reasoned past the thinking budget, ≈ 140 s each, and the
/// history showed none of that time. The lost turn now carries how long it ran.
#[test]
fn a_turn_stopped_at_the_thinking_budget_records_its_time() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let mut chat = Script::new(vec![
        json!({"raise": "thinking_budget"}),
        turn(vec![call("finish", json!({"summary": "Nothing to change."}))]),
    ]);
    chat.delay = Some(0.2);
    let reviewer = Script::new(vec![verdict(true, "Nothing to trace.")]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let _ = block(job.run_tool_loop(&h));
    let history = job.history();
    let lost = history.iter().find(|r| r["phase"] == json!("turn") && r["reason"] == json!("thinking_budget")).expect("the lost turn");
    assert!(lost["elapsed_s"].as_f64().is_some_and(|t| t >= 0.1), "{lost}");
}

/// Live final27, 2026-11-02: «Esegui i test del progetto e dimmi in una riga se passano» ran the tests,
/// then finish's checks (ASCII words in the existing main.py) sent the model to edit for 10 minutes.
/// A run-only job refuses file tools, skips the brief, the acceptance contract, finish's change
/// checks and the review, and delivers its report with no file changed.
#[test]
fn a_run_only_job_changes_no_file_and_delivers_its_report() {
    let source = "import re\nWORDS = re.compile(r'[a-z]+')\nprint(len(WORDS.findall(open(0).read())))\n";
    let ws = MemWs::with(&[("main.py", source)]);
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("run_check", json!({"profile": "python_check", "path": "main.py"}))]),
        turn(vec![call("apply_edit", json!({"path": "main.py", "old": "[a-z]+", "new": "[^\\W\\d_]+"}))]),
        turn(vec![call("finish", json!({"summary": "I controlli passano. Proposta non applicata: leggere le parole con [^\\W\\d_]+."}))]),
    ]);
    let reviewer = Script::new(vec![]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let mut c = contract("python");
    c["request"] = json!("Esegui i test del progetto e dimmi in una riga se passano");
    c["run_only"] = json!(true);
    let attrs = ClassAttrs { brief_first: true, ..ClassAttrs::default() };
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, attrs, cfg(), c, s("fixture-model"), Value::Null);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "{result}");
    assert_eq!(ws.files.lock().unwrap()["main.py"], source);
    let seen = chat.seen.lock().unwrap();
    assert_eq!(seen.len(), 3, "no brief or contract call before the turns");
    let refused = last_result(&seen[2]);
    assert_eq!((refused["ok"].clone(), refused["reason"].clone()), (json!(false), json!("run_only")), "{refused}");
    assert!(reviewer.seen.lock().unwrap().is_empty(), "no review of unchanged code");
    assert_eq!(result["acceptance"]["state"], json!("run_only"), "{result}");
    let headline = crate::developer_checker::headline("controlli", &Value::Null, &result["acceptance"]).unwrap();
    assert!(headline.starts_with("Solo esecuzione") && headline.contains("non ho cambiato nessun file"), "{headline}");
    assert!(result["finish_summary"].as_str().unwrap().contains("Proposta non applicata"));
    // The opening tells the model it only runs and reports.
    let opening = serde_json::to_string(&seen[0]).unwrap();
    assert!(opening.contains("do not change any file"), "{opening}");
}

/// Stop after the first model request failed, while the retry is already waiting.
/// A pending probe stands in for an engine that never returns; no network or model.
fn stop_during_retry(loading: bool) {
    use std::time::Duration;
    struct Offline(AtomicBool);
    impl Transport for Offline {
        fn thinking_supported<'a>(&'a self, _: &'a Value) -> Fut<'a, JR<bool>> {
            Box::pin(async { Ok(true) })
        }
        fn engine_answers<'a>(&'a self, _: f64) -> Fut<'a, JR<bool>> {
            Box::pin(async move {
                self.0.store(true, Ordering::SeqCst);
                std::future::pending().await
            })
        }
    }

    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let offline = Offline(AtomicBool::new(false));
    let chat = Script::new(vec![if loading {
        json!({"raise":"local_model_failed","metrics":{"upstream_status":503}})
    } else {
        json!({"raise":"local_model_unreachable"})
    }]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.transport = &offline;
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    job.with_state(|st| st.tl.cfg.model_wait_poll_s = 30.0);
    block(async {
        let run = job.run_tool_loop(&h);
        tokio::pin!(run);
        let entered = async {
            while !offline.0.load(Ordering::SeqCst) && !job.history().iter().any(|r| r["phase"] == "model_wait") {
                tokio::task::yield_now().await;
            }
        };
        tokio::select! {
            result = &mut run => panic!("job ended before the retry: {result:?}"),
            ready = tokio::time::timeout(Duration::from_secs(3), entered) => ready.expect("retry never began"),
        }
        assert_eq!(offline.0.load(Ordering::SeqCst), !loading);
        cancel.set();
        let result = tokio::time::timeout(Duration::from_secs(1), run).await.expect("Stop left the retry waiting");
        assert!(result.unwrap_err().is_cancelled());
    });
    assert_eq!(chat.seen.lock().unwrap().len(), 1);
    assert!(!job.history().iter().any(|row| row["phase"] == "engine_retry"));
}

#[test]
fn stop_interrupts_the_engine_retry_probe() {
    stop_during_retry(false);
}

#[test]
fn stop_interrupts_the_loading_model_poll_delay() {
    stop_during_retry(true);
}

/// Live final27t, 2026-11-03: a job opened, the engine reloaded Heavy for it and answered 503 while the
/// model waited for memory; the one retry after "the engine answers" failed at once and the job ended
/// in 1.9 s. A 503 is waited out (polled) within the job's time, not counted as a retry.
#[test]
fn a_model_waiting_for_memory_is_waited_for() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let waiting = json!({"raise": "local_model_failed", "metrics": {"upstream_status": 503, "upstream_error": "Arc Heavy aspetta che il Mac liberi memoria"}});
    let chat = Script::new(vec![waiting.clone(), waiting.clone(), waiting,
                                turn(vec![call("finish", json!({"summary": "main.py stampa 1 alla riga 1."}))])]);
    let reviewer = Script::new(vec![]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let mut c = contract("python");
    c["run_only"] = json!(true);
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    job.with_state(|st| st.tl.cfg.model_wait_poll_s = 0.01);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "{result}");
    let waits = job.with_state(|st| st.history.iter().filter(|r| r["phase"] == "model_wait").count());
    job.with_state(|st| assert_eq!(waits, 3, "{:?}", st.history));
}

/// Audit 2026-11-29 (other fixed caps after «no cap cuts a slow model»): a model waiting for memory was
/// waited for at most 600 s whatever time the job had. The wait follows the job's remaining time (its
/// time is given back to the job), and the actor's stream and a failed check's output have no cap
/// below what a turn or the excerpt can hold.
#[test]
fn a_waiting_model_is_waited_for_as_long_as_the_job_has() {
    let cfg = crate::developer_tools::ToolsConfig::default();
    assert!(cfg.model_wait_limit_s.is_infinite(), "no fixed 600 s");
    assert!(crate::developer_tools::TURN_STREAM_BYTES >= 4 * crate::developer_tools::ACTOR_OUTPUT_TOKENS as usize, "a whole context of output fits a turn's stream");
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let waiting = json!({"raise": "local_model_failed", "metrics": {"upstream_status": 503, "upstream_error": "Arc Heavy aspetta che il Mac liberi memoria"}});
    let chat = Script::new(vec![waiting; 40]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    job.with_state(|st| st.tl.cfg.model_wait_poll_s = 1.0);
    // About two and a half seconds of the job's time are left past the 60 s kept for what follows (and
    // the 8% reserve of the limit pass): two polls a turn, where 600 s allowed every one of the 40.
    job.with_state(|st| st.deadline = monotonic() + 68.0);
    let started = std::time::Instant::now();
    let _ = block(job.run_tool_loop(&h));
    let waits = job.with_state(|st| st.history.iter().filter(|r| r["phase"] == "model_wait").count());
    assert!((2..=12).contains(&waits), "bounded by the job's time, not by 600 s of polls: {waits}");
    assert!(started.elapsed().as_secs_f64() < 30.0);
    // A failed check shows the part that names its error, at the excerpt's size.
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    let mut noise: String = (1..=900).map(|i| format!("collecting fixture {i:04}\n")).collect();
    noise.push_str("E   AssertionError: expected 42, got 41\n");
    noise.extend((1..=900).map(|i| format!("teardown {i:04}\n")));
    ws.results.lock().unwrap().insert("python_test".into(), json!({"ok": false, "exit_code": 1, "stdout": noise, "stderr": ""}));
    let check = guarded(&job, &h, "run_check", json!({"profile": "python_test", "path": ""}), 1);
    assert!(py::str_of(&check["stdout"]).contains("AssertionError: expected 42, got 41"), "{}", py::str_of(&check["stdout"]).len());
}

/// Audit 2026-11-29 (the contract decided by word lists): a request the word lists read as only running
/// or checking refused every write, for the whole job, also when the person had asked for a change in
/// words no list holds. The reading is a hint: the first write is refused with the reason, and the model
/// that sends it again is believed; the job then works and delivers as a project, and the delivery says
/// files were changed although the request read as a run.
#[test]
fn a_run_only_reading_is_a_hint_the_model_can_overrule() {
    let source = "import re\nWORDS = re.compile(r\"[a-z]+\")\n";
    let ws = MemWs::with(&[("main.py", source)]);
    let cancel = Flag::default();
    let checks = Fixed { value: json!([{"profile": "python_check", "path": "main.py"}]) };
    let passing = Fixed { value: json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}) };
    let edit = json!({"path": "main.py", "old": "[a-z]+", "new": "[^\\W\\d_]+"});
    let chat = Script::new(vec![
        turn(vec![call("apply_edit", edit.clone())]),
        turn(vec![call("apply_edit", edit)]),
        turn(vec![call("finish", json!({"summary": "Words with accents are read too."}))]),
    ]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &passing);
    let mut c = contract("python");
    c["request"] = json!("Le parole accentate non vengono contate, guarda cosa succede");
    c["run_only"] = json!(true);
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let result = block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap();
    let refused = last_result(&seen[1]);
    assert_eq!(refused.to_string(),
        r#"{"ok":false,"reason":"run_only","detail":"Not done: this request reads as only running or checking the project, so files are not changed. Propose the change in finish's summary instead; if the person did ask for this change, send the same call again: it will be made, and the delivery will say that files were changed."}"#);
    assert!(py::str_of(&refused["detail"]).contains("send the same call again"), "{refused}");
    assert!(ws.files.lock().unwrap()["main.py"].contains("[^\\W\\d_]+"), "the second try was made");
    assert_eq!((result["ok"].clone(), result["run_only"].clone()), (json!(true), json!(false)), "{} {:?}", result["reason"], result["history"]);
    let notes = result["acceptance"]["notes"].to_string();
    assert!(notes.contains("changed files") || notes.contains("cambiato dei file"), "{notes}");
}

/// Audit 2026-11-29 (the contract decided by word lists), the static_format half: a request misread as
/// a page. The model writes the program the person asked for; a second program beside a page is refused
/// once, the model's second word stands, and the finish delivers what it wrote, not held to an HTML file.
#[test]
fn a_misread_page_contract_does_not_hold_the_program_back() {
    let ws = MemWs::with(&[]);
    // The host's browser finds no page to open (there is none).
    *ws.web.lock().unwrap() = Some(json!({"ok": false, "reason": "no_page"}));
    let cancel = Flag::default();
    let script = json!({"path": "report.py", "content": "import csv, sys\nprint(sum(1 for _ in csv.reader(open(sys.argv[1]))))\n"});
    let chat = Script::new(vec![
        turn(vec![call("write_file", script.clone())]),
        turn(vec![call("write_file", script)]),
        turn(vec![call("finish", json!({"summary": "report.py counts the rows of a CSV file."}))]),
    ]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let mut c = contract("python");
    c["request"] = json!("A script that turns a CSV file into an HTML page report");
    c["static_format"] = json!("html");
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert!(ws.files.lock().unwrap().contains_key("report.py"), "the program was written");
    assert_eq!(result["ok"], json!(true), "delivered: {} {:?}", result["reason"], result["history"]);
    assert!(result["delivered_files"].to_string().contains("report.py") || result["payload"].is_string() || result["payload"].is_object(), "{result}");
}

#[test]
fn actor_records_offered_tool_names_even_when_the_generation_fails() {
    for (request, expects_tools) in [
        ("Read the sales data and calculate the margin.", true),
        ("Create a single HTML file named sizes.html showing the size chart.", false),
    ] {
        let ws = MemWs::with(&[]);
        let cancel = Flag::default();
        let chat = Script::new(vec![json!({"raise": "fixture_abort"})]);
        let h = host(&ws, &cancel, Some(&chat), None, None);
        let mut c = contract("python");
        c["request"] = json!(request);
        c["static_format"] = json!(crate::static_delivery::format(request));
        let job = tool_job(c);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(1);
        let root = std::env::temp_dir().join(format!("earendel-tool-offer-{}", crate::journal::new_job_id()));
        std::fs::create_dir(&root).unwrap();
        let journal = Arc::new(crate::journal::Journal::start(&root, "offer", json!({}), &Default::default()).unwrap());
        job.attach_journal(journal.clone());

        let _ = block(job.run_tool_loop(&h));
        let records = crate::journal::read(journal.path()).unwrap().records;
        std::fs::remove_dir_all(root).unwrap();
        let sent = chat.tools.lock().unwrap();
        assert_eq!(sent.len(), 1);
        let names: Vec<_> = sent[0].as_array().unwrap().iter().map(|tool| tool["function"]["name"].as_str().unwrap()).collect();
        assert_eq!(!names.is_empty(), expects_tools, "{request}");
        let offers: Vec<_> = records.iter().filter(|r| r["kind"] == "model_request").collect();
        assert_eq!(offers.len(), 1, "{request}");
        assert_eq!(offers[0]["turn"], 1);
        assert_eq!(offers[0]["role"], "actor");
        assert_eq!(offers[0]["tools"], json!(names));
    }
}

#[test]
fn stop_preserves_run_only_evidence_and_unread_correction() {
    let source = "print(42)\n";
    let ws = MemWs::with(&[("main.py", source)]);
    let fresh = Flag::default();
    let h = host(&ws, &fresh, None, None, None);
    let mut request = contract("python");
    request["run_only"] = json!(true);
    let job = tool_job(request);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let check = guarded(&job, &h, "run_check", json!({"profile":"python_check","path":"main.py"}), 1);
    assert_eq!(check["ok"], true, "{check}");
    let before = job.facts();
    assert!(before.iter().any(|f| f["what"].as_str().is_some_and(|what| what.contains("python_check"))), "{before:?}");
    job.add_correction("Keep the original units");
    let runs = ws.runs.lock().unwrap().len();
    let stopped = block(job.facts_at_stop(&h)).unwrap();
    assert_eq!(ws.runs.lock().unwrap().len(), runs, "Stop must not rerun checks");
    assert_eq!(ws.files.lock().unwrap()["main.py"], source);
    assert_eq!(stopped["facts"], json!(before), "{stopped}");
    assert!(stopped["notes"].to_string().contains("Keep the original units"), "{stopped}");
}

#[test]
fn live_status_reports_a_real_failed_command_and_a_requested_stop() {
    let dir = std::env::temp_dir().join(format!("earendel-live-exit-{}", crate::journal::new_job_id()));
    std::fs::create_dir(&dir).unwrap();
    let config = earendel_sandbox::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let ws = crate::job_runner::RustWs::open(&dir, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
    let flag = Flag::default();
    let sink = Replaced { value: Value::Null, seen: Mutex::default() };
    let mut h = host(&ws, &flag, None, None, None);
    h.live_sink = Some(&sink);
    let status_row = || {
        sink.seen.lock().unwrap().iter().rev()
            .find(|event| event[0] == "call" && event[1]["tool"] == "command_status")
            .expect("live status row")[1].clone()
    };
    let mut request = contract("python");
    request["run_only"] = json!(true);
    let job = tool_job(request);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let start = |cmd, turn| {
        let reply = guarded(&job, &h, "run_command", json!({"command":cmd,"background":"true"}), turn);
        assert!(reply["id"].is_number(), "{reply}");
        reply["id"].to_string()
    };
    let cmd = "echo 'invalid record in /private/tmp/customer/ledger.csv' >&2; exit 2";
    let id = start(cmd, 1);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while job.background_running().is_some() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let args = json!({"id":id});
    let report = guarded(&job, &h, "command_status", args, 2);
    let row = status_row();
    assert_eq!(report["exit_code"], 2, "{report}");
    assert_eq!(row["ok"], false);
    assert!(row["output"].as_str().unwrap().contains("invalid record"));
    assert!(!row.to_string().contains("ledger.csv"), "{row}");
    let id = start("sleep 30", 3);
    let args = json!({"id":id,"stop":"true"});
    let report = guarded(&job, &h, "command_status", args, 4);
    assert_eq!(report["cancelled"], true, "{report}");
    let row = status_row();
    assert_eq!(row["ok"], true);
    assert!(row["name"].as_str().unwrap().contains("fermato su richiesta"), "{row}");
    job.add_correction("Use the April totals");
    let facts = block(job.facts_at_stop(&h)).unwrap();
    assert!(facts["facts"].as_array().unwrap().iter().any(|f| f["exit_code"] == 2), "{facts}");
    assert!(facts["facts"].as_array().unwrap().iter().all(|f| f["what"] != "sleep 30"), "{facts}");
    assert!(facts["notes"].to_string().contains("Use the April totals"), "{facts}");
    std::fs::remove_dir_all(dir).unwrap();
}

fn assert_stop_retains_finished_python(late_command_stop: bool) {
    let dir = std::env::temp_dir().join(format!("earendel-ended-python-{}", crate::journal::new_job_id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("probe.py"), "raise ValueError('invalid row 7')\n").unwrap();
    let config = earendel_sandbox::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let ws = crate::job_runner::RustWs::open(&dir, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut request = contract("python");
    request["run_only"] = json!(true);
    let job = tool_job(request);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let command = "/usr/bin/python3 probe.py";
    let launched = guarded(&job, &h, "run_command", json!({"command":command,"background":"true"}), 1);
    assert!(launched["id"].is_number(), "{launched}");
    let handle = job.with_state(|st| st.tl.background.last().unwrap().handle.clone());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let process = loop {
        if let Some(result) = handle.finished() {
            break result;
        }
        assert!(std::time::Instant::now() < deadline, "Python failed to exit");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(process["exit_code"], 1);
    assert_eq!(process["cancelled"], false);
    assert!(process["stderr"].as_str().unwrap().contains("ValueError: invalid row 7"));
    if late_command_stop {
        let report = guarded(&job, &h, "command_status", json!({"id":launched["id"].to_string(),"stop":"true"}), 2);
        assert_eq!(report["exit_code"], 1, "{report}");
        assert_eq!(report["cancelled"], false, "{report}");
    }
    job.stop_background(&h);
    let stopped = block(job.facts_at_stop(&h)).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let recorded: Vec<_> = stopped["facts"].as_array().unwrap().iter().filter(|f| f["what"] == command).collect();
    assert_eq!(recorded.len(), 1, "{stopped}");
    assert_eq!(recorded[0]["exit_code"], 1);
    assert_eq!(recorded[0]["ok"], false);
    assert!(recorded[0]["excerpt"].as_str().unwrap().contains("invalid row 7"), "{stopped}");
}

#[test]
fn stop_keeps_finished_python_after_a_late_stop_request() {
    assert_stop_retains_finished_python(true);
}

#[test]
fn stop_keeps_finished_python_before_first_status_poll() {
    assert_stop_retains_finished_python(false);
}

#[test]
fn language_neutral_desktop_tool_reaches_the_brief_and_the_actor_without_a_script_recipe() {
    let request = "I keep recipes on my Mac. Build a little tool for my Mac to group them by season.";
    let inputs = earendel_core::developer_intent::routed_contract(request, &json!({"route":"develop","source":"rule","runtime":null,"graphical":false,"desktop":false}));
    let brief = crate::developer_brief::brief_messages_for(&json!(request), &inputs["runtime"], &json!([]), None, true).unwrap();
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(inputs);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(30);
    let opening = job.opening(&h).unwrap();
    for messages in [brief, opening] {
        let prompt = messages.to_string();
        assert!(prompt.contains("choose the language"), "{prompt}");
        assert!(!prompt.contains("python3 main.py"), "{prompt}");
        assert!(!prompt.contains("This is a command-line program"), "{prompt}");
    }
    assert!(ws.files.lock().unwrap().is_empty());
    assert!(!crate::developer_jobs::actor_instruction(&json!("generic")).contains("write main.rs"));
}

#[test]
fn separate_cli_in_a_window_project_has_its_own_actor_opening() {
    let request = "Build a Python window app.\n\nThe person's next request:\nAlongside this game I need a separate Lua command-line utility named echo.lua. The only download I want is echo.lua.";
    let mut inputs = earendel_core::developer_intent::routed_contract(request, &json!({"source":"model","runtime":"python","graphical":true}));
    inputs["continues"] = json!(true);
    let mut ws = MemWs::with(&[("main.py", "print(42)")]);
    ws.zip_exports = true;
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(inputs);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(30);
    let opening = job.opening(&h).unwrap();
    let text = opening[1]["content"].as_str().unwrap();
    assert!(!text.contains("Build the window app"), "{text}");
    assert!(text.contains("<runtime>lua</runtime>"), "{text}");
    assert!(text.contains("command-line program"), "{text}");
    job.note_start_files(&h).unwrap();
    let source = "print(arg[1])";
    ws.write_file(&s("echo.lua"), &s(source)).unwrap();
    assert_eq!(job.mandatory_checks(&h).unwrap(), [json!({"profile":"script_syntax","path":"echo.lua"})]);
    let (_, receipt) = block(job.deliver(&h, 1)).unwrap();
    let receipt = receipt.unwrap();
    assert_eq!(receipt["delivered_files"], json!(["echo.lua"]));
    assert_eq!(py::bytes_of(&receipt["payload"]).unwrap(), source.as_bytes());
    assert_eq!(ws.read_file(&s("main.py")).unwrap(), "print(42)");
}

#[test]
fn an_existing_project_edits_its_sources_and_reproduces_only_reported_failures() {
    let mut inputs = earendel_core::developer_intent::routed_contract("Add CSV export to this tool.", &json!({"source":"model","runtime":"python"}));
    inputs["continues"] = json!(true);
    let ws = MemWs::with(&[("main.py", "print(42)")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(inputs);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(30);
    let opening = job.opening(&h).unwrap();
    let text = opening[1]["content"].as_str().unwrap();
    assert!(text.contains("If the person reports a failure"), "{text}");
    assert!(text.contains("For an addition or change"), "{text}");
}

#[test]
fn live_project_messages_answer_and_continue_with_the_same_job() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let mut job = tool_job(contract("rust"));
    let update = |message: &str| call("send_message_to_user", json!({"message":message}));
    let mut first = turn(vec![update("Ho scelto il formato."), call("list_files", json!({}))]);
    first["thinking"] = json!("PRIVATE_TRACE");
    let script = Script::new(vec![
        first,
        turn(vec![update("Ho pronto il formato, ora scrivo il programma."),
                  call("write_file", json!({"path":"main.rs","content":"fn main() {}\n"}))]),
        turn(vec![call("finish", json!({"summary":"Done."}))]),
    ]);
    let text = "Mi aggiorni su cosa manca?";
    let offered = |job: &Job, h: &Host<'_>| crate::tool_loop::offered_tools(job, h).as_array().unwrap().iter()
        .filter(|t| t["function"]["name"] == "send_message_to_user").count();
    assert_eq!(offered(&job, &host(&ws, &cancel, None, None, None)), 0);
    let sent = Arc::new(Mutex::new(Vec::new()));
    let out = sent.clone();
    job.user_message = Some(Arc::new(move |msg, n| {
        out.lock().unwrap().push((msg.to_string(), n));
        true
    }));
    let chat = CorrectedDuringTurn { inner: &script, job: &job, text };
    let reviewer = Script::new(vec![verdict(true, "ok")]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(6);
    assert_eq!(offered(&job, &h), 1);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(*sent.lock().unwrap(), [("Ho scelto il formato.".to_owned(), 0),
        ("Ho pronto il formato, ora scrivo il programma.".to_owned(), 1)]);
    let seen = script.seen.lock().unwrap();
    assert!(seen[1].to_string().contains(text));
    assert!(seen[1].to_string().contains("send_message_to_user"));
    assert_eq!(result["ok"], true, "{result}");
    assert!(job.history().iter().any(|r| r["tool"] == "write_file" && r["ok"] == true));
}

#[test]
fn live_message_tool_needs_the_native_sink_in_every_toolset() {
    let name = "send_message_to_user";
    for (terminal, shell, small) in [("open", true, true), ("protected", true, false), ("strict", false, true)] {
        let ws = MemWs::with(&[]);
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let mut job = level_job(&ws, terminal, "python");
        {
            let mut attrs = job.attrs.lock().unwrap();
            attrs.shell = shell;
            attrs.small_toolset = small;
        }
        let args = json!({"message":"Controllo il formato."});
        assert!(job.tool_arguments(name, &args).is_err());
        assert!(!job.offered_tool_names(&h).as_array().unwrap().iter().any(|n| n == name));
        job.user_message = Some(Arc::new(|_, _| false));
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(10);
        assert!(job.offered_tool_names(&h).as_array().unwrap().iter().any(|n| n == name));
        assert!(job.opening(&h).unwrap()[0]["content"].as_str().unwrap().contains(name));
        assert!(job.tool_arguments(name, &json!({"message":"ok","conversation_id":"other"})).is_err());
        assert!(job.tool_arguments(name, &json!({"message": 42})).is_err());
        let reply = guarded(&job, &h, name, args, 1);
        assert_eq!(reply["sent"], false);
        assert_eq!(reply["ok"], false);
    }
}
