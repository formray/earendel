#[test]
fn static_delivery_checks_the_requested_artifact_in_its_own_format() {
    let cancel = Flag::default();
    for (runtime, request, filename, content, profile) in [
        ("node", "Build one standalone HTML page with a button.", "panel.htm", "<button>Start</button>", "check_web"),
        ("python", "Crea una singola pagina HTML offline.", "orari.html", "<main>Orari</main>", "check_web"),
        ("python", "Consegna un singolo file JSON con le categorie richieste.", "categorie.json", "{\"colori\":[]}", "check_static_file"),
    ] {
        let ws = MemWs::with(&[(filename, content)]);
        *ws.web.lock().unwrap() = Some(json!({"ok":false,"reason":"page_errors"}));
        let h = host(&ws, &cancel, None, None, None);
        let routed = earendel_core::developer_intent::routed_contract(request, &json!({"runtime":runtime}));
        let job = tool_job(routed);
        assert!(!job.script_only());
        let brief = crate::developer_brief::brief_messages(&json!(request), &json!(runtime), &Value::Null).unwrap();
        let prompt = brief[1]["content"].as_str().unwrap();
        assert!(prompt.contains("project source tree") && !prompt.contains("The user runs it as"), "{prompt}");
        let checks = job.mandatory_checks(&h).unwrap();
        assert_eq!(checks, [json!({"profile":profile,"path":filename})], "{request}");
        let result = block(job.check(&h, &checks[0], 60.0)).unwrap();
        assert_eq!(result["ok"], profile != "check_web", "{result}");
        if profile == "check_web" {
            ws.log.lock().unwrap().clear();
            block(job.check_web(&h, &json!([]), &json!(""))).unwrap();
            assert_eq!(ws.log.lock().unwrap().last().unwrap(), &format!("web:{filename}"));
        }
        if profile == "check_static_file" {
            ws.write_file(&json!(filename), &json!("{broken")).unwrap();
            assert_eq!(block(job.check(&h, &checks[0], 60.0)).unwrap()["ok"], false);
        }
    }
}

#[test]
fn a_program_that_generates_a_static_file_keeps_program_checks() {
    let cancel = Flag::default();
    let ws = MemWs::with(&[("main.py","print('report')")]);
    let h = host(&ws, &cancel, None, None, None);
    for request in [
        "Write a Python program that generates a single HTML page from a log.",
        "Build a forecast from a JSON file and print a table on stdout.",
        "Use a CSV file as input and write a Python script that sums its rows.",
        "Create a CLI to save an HTML file.",
        "Build a Python program that generates one self-contained file named report.html.",
        "Repair the Python CLI. It reads one standalone file called settings.json.",
        "Create a single HTML page and a Python server for synchronizing the results.",
    ] {
        let c = earendel_core::developer_intent::routed_contract(request, &json!({"runtime":"python"}));
        assert_eq!(tool_job(c).mandatory_checks(&h).unwrap()[0]["profile"], "python_check", "{request}");
    }
}

#[test]
fn a_named_static_page_wins_over_index_and_an_ambiguous_single_delivery_is_refused() {
    let ws = MemWs::with(&[("index.html", "<p>placeholder</p>"), ("report.html","<p>Report</p>")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let make = |request| tool_job(earendel_core::developer_intent::routed_contract(request, &json!({"runtime":"node"})));
    let named = make("Deliver a single HTML file named report.html.");
    assert_eq!(named.mandatory_checks(&h).unwrap()[0]["path"], "report.html");
    for request in [
        "Realizza una pagina HTML autonoma. Consegnami un unico file report.html di almeno 44 KB.",
        "Read the file index.html for reference. Deliver one HTML file `report.html`.",
    ] {
        assert_eq!(make(request).mandatory_checks(&h).unwrap()[0]["path"], "report.html", "{request}");
    }
    let from_input = "Read a single file report.html and create a fresh HTML page.";
    assert_eq!(crate::static_delivery::entry("html", &[], from_input, make(from_input).inputs.named_output()), Some("index.html".into()));
    let unnamed = make("Deliver a single HTML file.");
    let check = unnamed.mandatory_checks(&h).unwrap().remove(0);
    assert_eq!(block(unnamed.check(&h, &check, 60.0)).unwrap().to_string(),
        r#"{"ok":false,"reason":"ambiguous_static_file"}"#);
}

#[test]
fn static_job_names_a_writable_delivery_path_before_generating_the_file() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let request = "Deliver a single HTML file named guide.html.";
    let job = tool_job(earendel_core::developer_intent::routed_contract(request, &json!({"runtime":"python"})));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    let opening = job.opening(&h).unwrap();
    let delivery = opening[1]["content"].as_str().unwrap().split("<delivery>").nth(1).unwrap().split("</delivery>").next().unwrap();
    assert!(delivery.contains("write_file") && delivery.contains("guide.html") && delivery.contains("build/in/"), "{delivery}");
}

include!("interactive_html.rs");

#[test]
fn html_recovery_delivers_the_missing_named_document_after_thinking_budget() {
    let request = "Create a single self-contained HTML page named clock.html for a chess clock.";
    let page = "<!DOCTYPE html><html><title>Clock</title><body>Clock</body></html>";
    for (reply, present) in [
        (json!({"content":page,"tool_calls":[],"done_reason":"stop"}), true),
        (json!({"content":page,"done_reason":"stop"}), true),
        (json!({"content":page,"tool_calls":null,"done_reason":"stop"}), true),
        (json!({"content":page,"tool_calls":[call("list_files",json!({}))],"done_reason":"stop"}), false),
        (json!({"content":page,"tool_calls":{},"done_reason":"stop"}), false),
        (json!({"content":page,"tool_calls":[],"done_reason":"length"}), false),
        (json!({"content":"<html>partial","tool_calls":[],"done_reason":"stop"}), false),
    ] {
        let ws = MemWs::with(&[]);
        let cancel = Flag::default();
        *ws.web.lock().unwrap() = Some(json!({"ok":false,"reason":"page_errors"}));
        let actor = Script::new(vec![turn(vec![]), json!({"raise":"thinking_budget"}), reply, turn(vec![])]);
        let h = host(&ws, &cancel, Some(&actor), None, None);
        let job = tool_job(earendel_core::developer_intent::routed_contract(request, &json!({"runtime":"node"})));
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(4);
        block(job.run_tool_loop(&h)).unwrap();
        assert!(!tool_names(&actor.tools.lock().unwrap()[1]).is_empty());
        assert_eq!(actor.tools.lock().unwrap()[2], json!([]));
        assert_eq!(actor.options.lock().unwrap()[2]["think"], json!(false));
        assert_eq!(crate::developer_checker::source_paths(&ws).contains(&"clock.html".to_owned()), present);
        if present {
            assert_eq!(ws.read_file(&json!("clock.html")).unwrap(), json!(page));
        }
        assert!(tool_names(&actor.tools.lock().unwrap()[3]).contains(&"check_web".to_owned()));
    }
}

#[test]
fn direct_html_preserves_a_complete_literal_page_with_optional_end_tags() {
    let source = "<!doctype html><meta charset=utf-8><title>Scores</title><p>Home 2<p>Away 1";
    let request = format!("Create a single HTML file named score.html. Save this exact source: {source}");
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let actor = Script::new(vec![json!({"content":source,"done_reason":"stop"})]);
    let h = host(&ws, &cancel, Some(&actor), None, None);
    let job = tool_job(earendel_core::developer_intent::routed_contract(&request, &json!({"runtime":"node"})));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(1);
    block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(ws.read_file(&json!("score.html")).unwrap(), json!(source));
}

#[test]
fn html_recovery_starts_new_pages_directly_and_restores_tools_for_checks() {
    let request = "Create a single self-contained HTML page named clock.html for a chess clock.";
    let page = "<!DOCTYPE html><html><title>Clock</title><body>Clock</body></html>";
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let actor = Script::new(vec![json!({"content":page,"tool_calls":[],"done_reason":"stop"}), turn(vec![])]);
    *ws.web.lock().unwrap() = Some(json!({"ok":false,"reason":"page_errors"}));
    let job = tool_job(earendel_core::developer_intent::routed_contract(request, &json!({"runtime":"node"})));
    // Capture what the chat can poll while each actor turn is still generating.
    struct Observe<'a> {
        job: &'a Job,
        actor: &'a Script,
        turns: Mutex<Vec<Value>>,
    }
    impl Callable for Observe<'_> {
        fn identity(&self) -> u64 { self.actor.identity() }
        fn call<'a>(&'a self, args: Vec<Value>, kwargs: Map<String, Value>, scope: Scope) -> Fut<'a, JR<Value>> {
            self.turns.lock().unwrap().push(json!({
                "tool": self.job.tool_in_flight(monotonic()),
                "phase": self.job.progress_snapshot(None)["phase"],
            }));
            self.actor.call(args, kwargs, scope)
        }
        fn call_sync(&self, args: Vec<Value>, kwargs: Map<String, Value>) -> JR<Value> {
            self.actor.call_sync(args, kwargs)
        }
    }
    let observer = Observe { job: &job, actor: &actor, turns: Mutex::default() };
    let h = host(&ws, &cancel, Some(&observer), None, None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    block(job.run_tool_loop(&h)).unwrap();
    let observed = observer.turns.lock().unwrap();
    assert!(observed[0]["tool"].is_null(), "no write has been called while generating HTML: {}", observed[0]);
    assert_eq!(observed[0]["phase"], "generating_content");
    assert!(observed[1]["tool"].is_null(), "the next turn chooses its own tools");
    assert_ne!(observed[1]["phase"], "generating_content");
    assert!(job.tool_in_flight(monotonic()).is_null());
    assert_eq!(actor.tools.lock().unwrap()[0], json!([]));
    assert_eq!(actor.options.lock().unwrap()[0]["think"], json!(false));
    assert_eq!(actor.options.lock().unwrap()[0].get("thinking_budget_tokens"), Some(&json!(0)));
    // Live 2026-11-29 (J1): told `earendel:three/…`, the model delivered a page that was black outside
    // Earendel. It is told the relative path of the project's own copy instead.
    let seen = actor.seen.lock().unwrap()[0].to_string();
    assert!(seen.contains("vendor/three-r187/three.min.js") && seen.contains("vendor/three-r187/three.webgpu.min.js"), "{seen}");
    assert!(seen.contains("vendor/three-r128/three.min.js") && !seen.contains("earendel:three"), "{seen}");
    assert!(actor.options.lock().unwrap()[1].get("thinking_budget_tokens").is_none());
    assert_eq!(ws.read_file(&json!("clock.html")).unwrap(), json!(page));
    assert!(tool_names(&actor.tools.lock().unwrap()[1]).contains(&"check_web".to_owned()));
    assert!(ws.log.lock().unwrap().iter().any(|entry| entry == "web:clock.html"));
    assert!(actor.seen.lock().unwrap()[1].to_string().contains("mandatory_checks"));
}


// The end-of-job rule (lavori-veloci, 2026-11-24). Rework only for a defect the host observed in the
// delivered artifact and the model can act on, once, within a window as long as the time to the first
// finish; anything else is delivered at once, «non verificato» with its reason. Built from the live
// spinning-top job (journal 20261124T180850681Z-a6c09041: three good finishes refused because the
// contract, written before the page existed, clicked «topo») and from tempi-lavori's ranking
// (identical refusals repeated, checks that do not apply to the delivery).


fn contract_for(request: &str) -> Value {
    earendel_core::developer_intent::routed_contract(request, &json!({"runtime": "python"}))
}






/// A hook that answers the same value, called either way.
struct Fixed {
    value: Value,
}

impl Callable for Fixed {
    fn identity(&self) -> u64 {
        self as *const Fixed as u64
    }
    fn call<'a>(&'a self, _args: Vec<Value>, _kwargs: Map<String, Value>, _scope: Scope) -> Fut<'a, JR<Value>> {
        let value = self.value.clone();
        Box::pin(async move { Ok(value) })
    }
    fn call_sync(&self, _args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        Ok(self.value.clone())
    }
}

fn finish_stage(job: &Job, h: &Host<'_>, turn: i64) -> Value {
    match block(job.finish(h, &s("Fatto."), turn)) {
        Ok((Some(tool), None)) => tool["stage"].clone(),
        Ok((_, Some(done))) if done["ok"] == json!(true) => json!("delivered"),
        Ok((_, Some(done))) => json!(format!("stopped: {}", py::str_or_empty(&done["reason"]))),
        Ok((None, None)) => json!("none"),
        Err(error) => json!(format!("error: {}", error.message())),
    }
}





/// tempi-lavori: 22 jobs, 82 min rewriting a whole valid file to change a few lines (the live
/// spinning top: 4,521 tokens in 863 s after a refusal). While a rework is open, rewriting an existing
/// file of 40 lines or more is refused once with a pointer to apply_edit; new and small files, and a
/// second try, go through.
#[test]
fn a_rework_is_answered_with_an_edit_not_a_rewrite() {
    let long: String = (1..=400).map(|i| format!("const line{i} = {i};\n")).collect();
    let ws = MemWs::with(&[("app.js", long.as_str()), ("small.js", "let a = 1;\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("node"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    let call = |name: &str, arguments: Value, turn: i64| {
        let arguments = job.tool_arguments(name, &arguments).unwrap();
        block(job.call_tool(&h, name, &arguments, turn)).unwrap().0.unwrap()
    };
    // app.js and small.js were in the project when the job started.
    job.with_state(|st| st.tl.start_files.extend(["app.js".to_string(), "small.js".to_string()]));
    let rewritten = long.replace("const line7 = 7;", "const line7 = 70;");
    // Final build, football: a long existing file is refused a whole rewrite every time, not once.
    assert_eq!(call("write_file", json!({"path": "app.js", "content": rewritten.clone()}), 1)["reason"], json!("edit_required"));
    job.with_state(|st| st.tl.rework_open = true);
    let refused = call("write_file", json!({"path": "app.js", "content": long.clone()}), 2);
    assert_eq!(refused["reason"], json!("edit_required"), "{refused}");
    assert!(refused["detail"].as_str().unwrap().contains("apply_edit"), "{refused}");
    assert_eq!(call("write_file", json!({"path": "small.js", "content": "let a = 2;\n"}), 3)["ok"], json!(true));
    assert_eq!(call("write_file", json!({"path": "new.js", "content": long.clone()}), 4)["ok"], json!(true));
    // final2: a reason the model writes itself (copied from the refusal) does not unlock it.
    let with_reason = call("write_file", json!({"path": "app.js", "content": long.replace("= 3;", "= 30;"), "rewrite_reason": "riscrittura richiesta dalla persona"}), 6);
    assert_eq!(with_reason["reason"], json!("edit_required"), "a model's own reason is refused: {with_reason}");
    let detail = with_reason["detail"].as_str().unwrap();
    assert!(detail.contains("apply_edit") && !detail.contains("rewrite_reason"), "no way out offered: {detail}");
    // The model knows before writing: the tool's description says so.
    let write = crate::developer_tools::tools().as_array().unwrap().iter().find(|f| f["function"]["name"] == "write_file").cloned().unwrap();
    let description = write["function"]["description"].as_str().unwrap();
    assert!(description.contains("use apply_edit") && description.contains("person asked"), "{write}");
}

/// final2 (progetto-465069ed0c5c): a whole write_file refused after 228 s, then the same rewrite
/// with a rewrite_reason accepted after 237 s more. A long existing file is rewritten whole only
/// when the person's latest message asks for a rewrite, in Italian or English.
#[test]
fn a_long_file_is_rewritten_whole_only_when_the_person_asked() {
    use crate::tool_loop::person_asked_rewrite as asked;
    for yes in ["Riscrivi app.js da capo", "rifai il gioco da zero", "riscrivilo tutto", "Ricomincia da capo, non mi piace",
                "Please rewrite the parser", "start over with a cleaner design", "redo it from scratch", "Rifallo da capo"] {
        assert!(asked(yes), "{yes}");
    }
    for no in ["Cambia il colore del pulsante", "fix the score counter", "aggiungi una riga al README",
               "la scrittura del file è lenta", "write a test for the parser", "riscontro un errore",
               "il contatore parte da zero", "va a capo dopo ogni riga"] {
        assert!(!asked(no), "{no}");
    }
    // A continued request: only the latest reply counts, not an earlier «riscrivi».
    let label = earendel_core::developer_intent::FOLLOW_LABEL;
    assert!(!asked(&format!("Riscrivi app.js da capo{label}ora cambia il colore")));
    assert!(asked(&format!("Fai un gioco{label}riscrivilo da zero")));

    let long: String = (1..=60).map(|i| format!("const line{i} = {i};\n")).collect();
    let ws = MemWs::with(&[("app.js", long.as_str())]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut c = contract("node");
    c["request"] = json!(format!("Fai un contatore{label}riscrivi app.js da capo, è troppo confuso"));
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    let arguments = job.tool_arguments("write_file", &json!({"path": "app.js", "content": long.replace("= 3;", "= 30;")})).unwrap();
    let written = block(job.call_tool(&h, "write_file", &arguments, 1)).unwrap().0.unwrap();
    assert_eq!(written["ok"], json!(true), "the person asked: {written}");
}


/// Founder decision 2026-11-25: no verdict. finish runs the host's checks (here the syntax check)
/// and delivers at once, with what ran as facts: the host's checks and the model's own last run, its
/// exit code and output. No contract, checker or review runs, and nothing is called verified.
/// collaudo-finale i1, 2026-11-26: the delivery quoted the model's own shell comments among the facts
/// («# Wait, why is TOTALE…»). A comment line is not a fact: a command keeps only what ran, and a
/// command made of comments only is no fact at all.
#[test]
fn the_models_shell_comments_are_not_facts() {
    let ws = MemWs::with(&[("main.sh", "echo ok\n")]);
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "ok\n", "stderr": ""}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("shell"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    for command in ["# Wait, why is the total 1000?\n# I miscounted in my head.\n",
                    "# Now check the output again.\nmkdir -p build/run && bash main.sh build/run  # the real run\n# done"] {
        let arguments = job.tool_arguments("run_command", &json!({"command": command})).unwrap();
        block(job.call_tool(&h, "run_command", &arguments, 1)).unwrap();
    }
    let facts = job.facts();
    let shown: Vec<&str> = facts.iter().filter(|f| f["by"] == "model").map(|f| f["what"].as_str().unwrap()).collect();
    assert_eq!(shown, vec!["mkdir -p build/run && bash main.sh build/run"], "{facts:?}");
    assert_eq!(crate::developer_tools::without_comments("echo '# kept' \"a # b\" x#y # gone"), "echo '# kept' \"a # b\" x#y");
    assert_eq!(crate::developer_tools::without_comments("cat > a.py <<EOF\n# kept in the file\nEOF"), "cat > a.py <<EOF\n# kept in the file\nEOF");
}

/// Live 2026-11-29 (J1): a page naming `earendel:three/…` worked only inside Earendel. finish brings
/// the library into the project before its checks, so they and the delivery see the page as delivered.
#[test]
fn finish_brings_the_page_libraries_in_before_the_checks() {
    let page = "<!DOCTYPE html><html><title>Planet</title><body>Planet</body></html>";
    let ws = MemWs::with(&[("index.html", page)]);
    *ws.web.lock().unwrap() = Some(json!({"ok": true}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(earendel_core::developer_intent::routed_contract("Create a single self-contained HTML page named index.html with a 3D planet.", &json!({"runtime":"node"})));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    finish_stage(&job, &h, 1);
    let log = ws.log.lock().unwrap().clone();
    let brought = log.iter().position(|l| l.ends_with(":bring_libraries")).unwrap_or_else(|| panic!("not brought: {log:?}"));
    let checked = log.iter().position(|l| l.starts_with("web:")).unwrap_or_else(|| panic!("not checked: {log:?}"));
    assert!(brought < checked, "{log:?}");
}

#[test]
fn finish_delivers_at_once_with_the_facts_of_what_ran() {
    check_finish_facts(tool_job(contract("python")));
    let shipping = crate::job_runner::JobClass::tools(None, true, true);
    check_finish_facts(Job::new(shipping.kind, shipping.attrs, cfg(), contract("python"), s("fixture-model"), Value::Null));
}

fn check_finish_facts(job: Job) {
    let ws = MemWs::with(&[("main.py", "import sys\nprint('Ciao', sys.argv[1])\n")]);
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "Ciao 3\n", "stderr": ""}));
    let cancel = Flag::default();
    let checks = Fixed { value: json!([{"profile": "python_check", "path": ""}]) };
    let passed = Fixed { value: json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}) };
    let reviewer = Script::new(vec![]);
    let mut h = host(&ws, &cancel, None, Some(&reviewer), None);
    h.review_v2_generate = Some(&reviewer);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &passed);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    job.with_state(|st| st.tl.start_state = Some("before".into()));
    let arguments = job.tool_arguments("run_command", &json!({"command": "python3 main.py 3"})).unwrap();
    block(job.call_tool(&h, "run_command", &arguments, 1)).unwrap();
    let (tool, done) = block(job.finish(&h, &s("Saluta."), 2)).unwrap();
    let done = done.unwrap_or_else(|| panic!("finish did not deliver: {tool:?}"));
    assert_eq!((done["ok"].clone(), tool.unwrap()["verified"].clone()), (json!(true), json!(false)));
    assert!(reviewer.seen.lock().unwrap().is_empty(), "finish asked the reviewer");
    assert!(done.get("review_concerns").is_none(), "{done}");
    let acceptance = &done["acceptance"];
    assert_eq!(acceptance["state"], json!("facts"), "{acceptance}");
    let facts = acceptance["facts"].as_array().unwrap();
    assert!(facts.iter().any(|f| f["by"] == "host" && f["what"] == "python_check" && f["ok"] == true), "{acceptance}");
    assert!(facts.iter().any(|f| f["by"] == "model" && f["what"] == "python3 main.py 3" && f["exit_code"] == 0 && f["excerpt"] == "Ciao 3"), "{acceptance}");
    assert!(!job.history().iter().any(|r| ["checker", "review_skipped", "review_unavailable", "acceptance_spec"].contains(&r["phase"].as_str().unwrap_or(""))), "{:?}", job.history());
    assert_eq!(crate::developer_checker::headline("", &Value::Null, acceptance).unwrap(), "Fatto.");
    let text = crate::developer_checker::facts_text(acceptance);
    assert!(text.contains("`python3 main.py 3`: uscita 0 — «Ciao 3»") && text.contains("controllo della sintassi: uscita 0"), "{text}");
    assert!(!text.contains("verificat") && !text.contains("riserve"), "{text}");
    assert!(!crate::developer_checker::labelled_verified(&done));
    // Nothing ran: said plainly.
    let none = crate::developer_checker::facts_text(&json!({"state": "facts", "facts": []}));
    assert!(none.starts_with("Non l\u{2019}ho eseguito"), "{none}");
}

/// Coordinator's rule, 2026-11-25: a gate that guesses a form never refuses finish. Tonight ascii_words
/// then data_helper refused four correct jobs back to back (334 s); now what they find is a note in
/// the delivery, and the first finish delivers.
#[test]
fn a_guessing_gate_is_a_note_in_the_delivery_not_a_refusal() {
    let ws = MemWs::with(&[("main.py", "import re, sys\n# 跳过\nprint(len(re.findall(r'[a-z]+', sys.argv[1])))\n")]);
    let cancel = Flag::default();
    let checks = Fixed { value: json!([{"profile": "python_check", "path": ""}]) };
    let passed = Fixed { value: json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}) };
    let mut h = host(&ws, &cancel, None, None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &passed);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    job.with_state(|st| st.tl.start_state = Some("before".into()));
    let (tool, done) = block(job.finish(&h, &s("Conta le parole."), 1)).unwrap();
    let done = done.unwrap_or_else(|| panic!("refused: {tool:?}"));
    let notes: Vec<String> = done["acceptance"]["notes"].as_array().unwrap().iter().map(py::str_of).collect();
    assert!(notes.iter().any(|n| n.contains("ASCII")) && notes.iter().any(|n| n.contains("cinese")), "{notes:?}");
    let text = crate::developer_checker::facts_text(&done["acceptance"]);
    assert!(text.contains("Da guardare quando lo provi:\n- main.py"), "{text}");
}

/// Build 22, m3: `cargo build` in run_command got exit 127 (cargo is not a program the sandbox starts).
/// It runs as the cargo check; `cargo run -- x` builds, then runs build/app with its arguments.
#[test]
fn cargo_in_run_command_runs_as_the_cargo_check() {
    use crate::tool_loop::cargo_verb;
    assert_eq!(cargo_verb("cargo build 2>&1"), Some(("build", String::new())));
    assert_eq!(cargo_verb("cd . && cargo run --release -- Ciao Mondo"), Some(("run", "Ciao Mondo".to_string())));
    assert_eq!(cargo_verb("cargo test"), Some(("test", String::new())));
    assert_eq!(cargo_verb("cargo add rand"), None);
    assert_eq!(cargo_verb("python3 main.py"), None);
    let ws = MemWs::with(&[("Cargo.toml", "[package]\nname = \"x\"\n"), ("src/main.rs", "fn main() {}\n")]);
    *ws.level.lock().unwrap() = "strict".into(); // about the fenced workspace
    let cancel = Flag::default();
    let passed = Fixed { value: json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}) };
    let mut h = host(&ws, &cancel, None, None, None);
    h.overrides.insert("check".into(), &passed);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    let arguments = job.tool_arguments("run_command", &json!({"command": "cargo build 2>&1"})).unwrap();
    let out = block(job.call_tool(&h, "run_command", &arguments, 1)).unwrap().0.unwrap();
    assert_eq!(out["profile"], json!("cargo_build"), "{out}");
    assert!(out["host_note"].as_str().unwrap().contains("run_check cargo_build"), "{out}");
    assert!(job.history().iter().any(|r| r["phase"] == "check" && r["profile"] == "cargo_build"), "{:?}", job.history());
}

/// Football on build 23: the score rose with no input and the timer stood still, and the model never saw
/// it. check_web says which numbers changed in each step, and a refused step lists the accepted ones.
#[test]
fn check_web_says_what_changed_on_its_own_and_how_to_write_steps() {
    use crate::tool_loop::number_changes;
    assert_eq!(number_changes("CASA 0 - 0 OSPITI  0:04", "CASA 0 - 3 OSPITI  0:04"), Some("0 → 3".to_string()));
    assert_eq!(number_changes("Tempo 0:04", "Tempo 0:04"), Some("nothing changed (0:04)".to_string()));
    assert_eq!(number_changes("GIOCA", "GIOCA"), None);
    let ws = MemWs::with(&[("index.html", "<canvas></canvas>")]);
    *ws.web.lock().unwrap() = Some(json!({"ok": true, "reason": null, "text": "CASA 0 - 3 OSPITI 0:04", "text_before": "CASA 0 - 0 OSPITI 0:04", "frames": 90, "console": [],
        "steps": [{"step": 1, "action": "wait", "target": "", "text": "", "seconds": 3, "ok": true, "page_text": "CASA 0 - 3 OSPITI 0:04"}]}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let request = "Crea una singola pagina HTML con un gioco.";
    let mut c = contract_for(request);
    c["request"] = json!(request);
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let arguments = job.tool_arguments("check_web", &json!({"steps": [{"action": "wait", "seconds": 3}]})).unwrap();
    let out = block(job.call_tool(&h, "check_web", &arguments, 1)).unwrap().0.unwrap();
    assert_eq!(out["changes"], json!(["step 1: 0 → 3 in 3 s without input"]), "{out}");
    *ws.web.lock().unwrap() = Some(json!({"ok": false, "reason": "invalid_steps", "detail": "14 steps, at most 10 per call: split them over two calls"}));
    let out = block(job.call_tool(&h, "check_web", &arguments, 2)).unwrap().0.unwrap();
    assert_eq!(out["detail"], json!("14 steps, at most 10 per call: split them over two calls"), "{out}");
    assert!(out["accepted"].as_str().unwrap().contains("{\"action\":\"press\",\"text\":\"Space\"}"), "{out}");
}

/// collaudo-app, build 23: a link error sat after 10 KB of warnings; the model saw only the warnings.
/// A failed build's error and linker lines come first.
#[test]
fn a_failed_build_shows_its_errors_before_its_warnings() {
    let warnings: String = (0..300).map(|i| format!("warning: function `f{i}` is never used\n")).collect();
    let stderr = format!("{warnings}error: linking with `cc` failed: exit status: 1\n  = note: ld: framework 'AppKitt' not found\nerror: aborting due to 1 previous error\n");
    let ws = MemWs::with(&[("main.rs", "fn main() {}\n")]);
    let cancel = Flag::default();
    let failed = Fixed { value: json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": stderr}) };
    let mut h = host(&ws, &cancel, None, None, None);
    h.overrides.insert("check".into(), &failed);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let arguments = job.tool_arguments("run_check", &json!({"profile": "rust_build", "path": "main.rs"})).unwrap();
    let out = block(job.call_tool(&h, "run_check", &arguments, 1)).unwrap().0.unwrap();
    assert_eq!(out["error_lines"], json!(["error: linking with `cc` failed: exit status: 1", "= note: ld: framework 'AppKitt' not found", "error: aborting due to 1 previous error"]), "{out}");
}

/// A later run of the same program replaces the earlier one among the facts; other files keep theirs.
#[test]
fn the_facts_keep_the_last_run_of_each_program() {
    assert_eq!(crate::tool_loop::ran_key("cd build/try && python3 ../../main.py aggiungi \"latte\""), "../../main.py");
    assert_eq!(crate::tool_loop::ran_key("ls -la"), "ls -la");
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.note_ran("main.py", "python3 main.py a", &json!({"ok": false, "exit_code": 1, "stderr": "Traceback"}));
    job.note_ran("other.py", "python3 other.py", &json!({"ok": true, "exit_code": 0, "stdout": "x"}));
    job.note_ran("main.py", "python3 main.py b", &json!({"ok": true, "exit_code": 0, "stdout": "ok"}));
    let whats: Vec<Value> = job.facts().iter().map(|f| f["what"].clone()).collect();
    assert_eq!(whats, vec![json!("python3 other.py"), json!("python3 main.py b")]);
}

/// The person iterates in the chat («non funziona, cambia X»): a file the project already had when the
/// job started is changed with apply_edit, not rewritten whole; a second try goes through.
#[test]
fn an_iteration_edits_the_existing_file_instead_of_rewriting_it() {
    let long: String = (1..=400).map(|i| format!("const line{i} = {i};\n")).collect();
    let ws = MemWs::with(&[("app.js", long.as_str())]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("node"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    job.with_state(|st| st.tl.start_files.insert("app.js".into()));
    let call = |name: &str, arguments: Value, turn: i64| {
        let arguments = job.tool_arguments(name, &arguments).unwrap();
        block(job.call_tool(&h, name, &arguments, turn)).unwrap().0.unwrap()
    };
    let refused = call("write_file", json!({"path": "app.js", "content": long.replace("= 7;", "= 70;")}), 1);
    assert_eq!(refused["reason"], json!("edit_required"), "{refused}");
    assert!(refused["detail"].as_str().unwrap().contains("the person asked for a change"), "{refused}");
    assert_eq!(call("write_file", json!({"path": "new.js", "content": long.clone()}), 2)["ok"], json!(true), "a new file is written");
    let second = call("write_file", json!({"path": "app.js", "content": long.replace("= 8;", "= 80;")}), 3);
    assert_eq!(second["reason"], json!("edit_required"), "a long file: refused again: {second}");
    assert!(second["detail"].as_str().unwrap().contains("\"old\": \"<the exact lines to change>\""), "an example apply_edit: {second}");
    // Aider pilot, scale-generator: a 9-line stub the project had, rewritten whole, lost its signature.
    // A file that existed at the start is changed with apply_edit whatever its size, from the first write.
    let stub = "class Scale:\n    def __init__(self, tonic):\n        pass\n";
    let ws = MemWs::with(&[("scale_generator.py", stub)]);
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    job.with_state(|st| st.tl.start_files.insert("scale_generator.py".into()));
    let arguments = job.tool_arguments("write_file", &json!({"path": "scale_generator.py", "content": "class ScaleGenerator:\n    pass\n"})).unwrap();
    let refused = block(job.call_tool(&h, "write_file", &arguments, 1)).unwrap().0.unwrap();
    assert_eq!(refused["reason"], json!("edit_required"), "{refused}");

    // A file Arc wrote earlier in this same job is its own draft: it may be rewritten whole, long or
    // short (founder decision 2026-11-29; it was refused «you already wrote it» after it was generated).
    let ws = MemWs::with(&[]);
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("node"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    let call = |name: &str, arguments: Value, turn: i64| {
        let arguments = job.tool_arguments(name, &arguments).unwrap();
        block(job.call_tool(&h, name, &arguments, turn)).unwrap().0.unwrap()
    };
    assert_eq!(call("write_file", json!({"path": "game.js", "content": long.clone()}), 1)["ok"], json!(true));
    let again = call("write_file", json!({"path": "game.js", "content": long.replace("= 9;", "= 90;")}), 2);
    assert_eq!(again["ok"], json!(true), "{again}");
    // Once the work came back for a problem, its own file is changed with apply_edit too.
    job.with_state(|st| st.tl.rework_open = true);
    let reworked = call("write_file", json!({"path": "game.js", "content": long.replace("= 10;", "= 100;")}), 5);
    assert_eq!(reworked["reason"], json!("edit_required"), "{reworked}");
    job.with_state(|st| st.tl.rework_open = false);
    assert_eq!(call("write_file", json!({"path": "small.js", "content": "let a = 1;\n"}), 3)["ok"], json!(true));
    assert_eq!(call("write_file", json!({"path": "small.js", "content": "let a = 2;\n"}), 4)["ok"], json!(true), "a short file may be rewritten");
}

/// Audit 2026-11-29: a turn ran at most four tool calls, reads included, so a turn that read six files
/// got two «not_executed» and cost another slow model turn. Reads (read_file, list_files, search_files,
/// read_skill, command_status, …) do not count against the actions; up to 16 reads run per turn.
/// 0.5.0 thin harness: four actions was a bound for weaker models; each call beyond it cost a whole
/// model turn to send again. A turn now runs up to 12 actions (EARENDEL_MAX_CALLS_PER_TURN=4 restores).
#[test]
fn reads_do_not_count_against_the_actions_of_a_turn() {
    assert_eq!(crate::developer_tools::max_calls_per_turn(None), 12);
    assert_eq!(crate::developer_tools::max_calls_per_turn(Some("4")), 4);
    assert_eq!(crate::developer_tools::max_calls_per_turn(Some("x")), 12);
    let files: Vec<(String, String)> = (1..=7).map(|i| (format!("m{i}.py"), format!("X{i} = {i}\n"))).collect();
    let refs: Vec<(&str, &str)> = files.iter().map(|(p, c)| (p.as_str(), c.as_str())).collect();
    let ws = MemWs::with(&refs);
    let cancel = Flag::default();
    let mut calls: Vec<Value> = (1..=7).map(|i| call("read_file", json!({"path": format!("m{i}.py")}))).collect();
    calls.extend((1..=13).map(|i| call("write_file", json!({"path": format!("n{i}.py"), "content": format!("Y = {i}\n")}))));
    let chat = Script::new(vec![turn(calls), turn(vec![])]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    let _ = block(job.run_tool_loop(&h));
    let seen = chat.seen.lock().unwrap();
    let results = tool_results(&seen[1]);
    assert_eq!(results.len(), 20);
    assert!(results[..7].iter().all(|r| r["ok"] == json!(true)), "all seven reads ran: {results:?}");
    assert!(results[7..19].iter().all(|r| r["ok"] == json!(true)), "twelve actions ran: {results:?}");
    assert_eq!(results[19]["reason"], json!("not_executed"), "the thirteenth action waits: {}", results[19]);
    let detail = py::str_of(&results[19]["detail"]);
    assert!(detail.contains("12") && detail.contains("16"), "{detail}");
    let instruction = crate::developer_tools::TOOL_INSTRUCTION;
    assert!(instruction.contains("at most 12 tool calls that change or run something") && instruction.contains("16 reads"), "the opening says the same");
}

/// A chat whose first turn names a write_file of `path` before its content, as the embedded engine's
/// `earendel_call` frame does: the job's sink hook decides, and a refusal ends the turn there.
struct NamesWrite<'a> {
    job: &'a Job,
    ws: &'a MemWs,
    cancel: &'a Flag,
    path: &'static str,
    named: AtomicBool,
    then: Script,
}

impl Callable for NamesWrite<'_> {
    fn identity(&self) -> u64 {
        self as *const _ as *const u8 as u64
    }
    fn call<'b>(&'b self, args: Vec<Value>, kwargs: Map<String, Value>, scope: Scope) -> Fut<'b, JR<Value>> {
        Box::pin(async move {
            if !self.named.swap(true, Ordering::SeqCst) {
                let h = host(self.ws, self.cancel, None, None, None);
                if self.job.refuse_rewrite_early(&h, "write_file", self.path) {
                    self.then.seen.lock().unwrap().push(args.get(1).cloned().unwrap_or(Value::Null));
                    return Err(JobError::value(crate::tool_loop::EARLY_REFUSAL));
                }
            }
            self.then.call(args, kwargs, scope).await
        })
    }
    fn call_sync(&self, _args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        Ok(Value::Null)
    }
}

/// Audit 2026-11-29 (a whole-file rewrite was refused only after the model had generated it, minutes
/// of a slow model's time): a write_file the rewrite rule refuses is refused when the engine names it,
/// before its content; the model reads the refusal as the answer to that call and goes on with
/// apply_edit. Only Arc's own turns, and only files the rule covers: a file the model created in this
/// job is never refused (founder decision: the rule that lets a strong model work).
#[test]
fn a_rewrite_the_rule_refuses_is_refused_before_its_content() {
    let long: String = (1..=400).map(|i| format!("const line{i} = {i};\n")).collect();
    let ws = MemWs::with(&[("app.js", long.as_str())]);
    let cancel = Flag::default();
    let job = tool_job(contract("node"));
    let checks = Fixed { value: json!([{"profile": "node_check", "path": "app.js"}]) };
    let passing = Fixed { value: json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}) };
    let chat = NamesWrite { job: &job, ws: &ws, cancel: &cancel, path: "app.js", named: AtomicBool::new(false), then: Script::new(vec![
        turn(vec![call("apply_edit", json!({"path": "app.js", "old": "const line7 = 7;", "new": "const line7 = 70;"}))]),
        turn(vec![call("finish", json!({"summary": "line7 is 70."}))]),
    ]) };
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &passing);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(10);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "{} {:?}", result["reason"], result["history"]);
    assert!(ws.files.lock().unwrap()["app.js"].contains("const line7 = 70;"));
    let seen = chat.then.seen.lock().unwrap();
    let answer = tool_results(&seen[1]).last().unwrap().clone();
    assert_eq!((answer["reason"].clone(), answer["refused_before_content"].clone()), (json!("edit_required"), json!(true)), "{answer}");
    assert!(job.history().iter().any(|r| r["reason"] == json!(crate::tool_loop::EARLY_REFUSAL) && r["path"] == json!("app.js")));

    // Outside Arc's own turn (a helper), and for a file the model created, nothing is refused early.
    let ws = MemWs::with(&[("app.js", long.as_str())]);
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("node"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(10);
    job.with_state(|st| st.tl.start_files.insert("app.js".into()));
    assert!(!job.refuse_rewrite_early(&h, "write_file", "app.js"), "not during a helper's turn");
    job.with_state(|st| st.tl.own_turn = Some(1));
    assert!(job.refuse_rewrite_early(&h, "write_file", "app.js"), "a file of the project, long");
    ws.files.lock().unwrap().insert("made.js".into(), long.clone());
    assert!(!job.refuse_rewrite_early(&h, "write_file", "made.js"), "a file the job made");
    assert!(!job.refuse_rewrite_early(&h, "apply_edit", "app.js") && !job.refuse_rewrite_early(&h, "write_file", "new.js"));
}

#[test]
fn live_file_preparation_ends_before_dispatch_and_never_exposes_arguments() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let mut h = host(&ws, &cancel, None, None, None);
    let progress = Replaced { value: Value::Null, seen: Mutex::default() };
    h.progress_observer = Some(&progress);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    job.progress_event(&h, Some("first_action"), true, vec![("round", json!(1))]);
    let phase = || job.progress_snapshot(None)["phase"].clone();
    assert!(!job.refuse_rewrite_early(&h, "write_file", "private.py"));
    assert_eq!(phase(), "first_action", "a helper is not the actor");
    let before = progress.seen.lock().unwrap().len();
    job.file_advanced(&h);
    assert_eq!(progress.seen.lock().unwrap().len(), before);
    job.with_state(|st| st.tl.own_turn = Some(1));
    assert!(!job.refuse_rewrite_early(&h, "write_file", "private.py"));
    // On the Ollama wire there may be no more text frames until the entire file arrives.
    assert_eq!(progress.seen.lock().unwrap().last().unwrap()[0]["phase"], "preparing_file");
    job.stream_progress(&h, &json!({"outputbytes": 456, "thinkingbytes": 18}));
    let p = job.progress_snapshot(None);
    assert_eq!(p["phase"], "preparing_file");
    assert_eq!((p["round"].as_i64(), p["output_bytes"].as_i64()), (Some(1), Some(456)));
    assert!(!p.to_string().contains("private"));
    job.with_state(|st| st.progress_emitted_at = None);
    let before = progress.seen.lock().unwrap().len();
    job.file_advanced(&h);
    let seen = progress.seen.lock().unwrap();
    assert_eq!(seen.len(), before + 1);
    let just_now = &seen.last().unwrap()[0];
    assert_eq!(just_now["phase"], "preparing_file");
    assert_eq!(just_now["output_bytes"], 456);
    assert!(!just_now.to_string().contains("private"));
    drop(seen);
    assert!(!job.refuse_rewrite_early(&h, "update_plan", ""));
    assert_eq!(phase(), "first_action", "a different call in the same response");
    for edit in ["apply_edit", "notebook_edit"] {
        assert!(!job.refuse_rewrite_early(&h, edit, ""));
        assert_eq!(phase(), "preparing_edit", "file path not yet known");
        job.end_named_call();
        assert_eq!(phase(), "first_action");
    }
    assert!(ws.files.lock().unwrap().is_empty(), "nothing was executed");
}

/// The engine can name the intended Python file before the writer has been called.
#[test]
fn a_call_the_engine_named_is_preparing_arguments_until_dispatch() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    assert!(job.tool_in_flight(monotonic()).is_null());
    job.with_state(|st| st.tl.own_turn = Some(1));
    assert!(!job.refuse_rewrite_early(&h, "write_file", "md2html.py"));
    let seen = job.tool_in_flight(monotonic());
    assert_eq!((seen["name"].clone(), seen["subject"].clone()), (json!("write_file"), json!("md2html.py")), "{seen}");
    assert_eq!(seen["preparing"], true, "the writer has not run yet");
    assert!(!job.refuse_rewrite_early(&h, "ask_person", ""));
    assert_eq!(job.tool_in_flight(monotonic())["subject"], json!("md2html.py"), "a call named without a file is not said early");
    job.end_named_call();
    assert!(!job.refuse_rewrite_early(&h, "finish", ""));
    assert!(job.tool_in_flight(monotonic()).is_null(), "{}", job.tool_in_flight(monotonic()));
    assert!(!job.refuse_rewrite_early(&h, "apply_edit", "main.py"));
    assert_eq!(job.tool_in_flight(monotonic())["subject"], json!("main.py"));
    job.end_named_call();
    assert!(job.tool_in_flight(monotonic()).is_null(), "gone once the turn's generation ended");
}

/// collaudo-app, build 20: after a passing check_web the model called it six more times typing other
/// values, because only the final page came back. The result says what the page showed before any step
/// and after each step.
#[test]
fn check_web_tells_the_model_what_each_step_did() {
    let ws = MemWs::with(&[("index.html", "<input aria-label=Celsius><p id=o>—</p>")]);
    *ws.web.lock().unwrap() = Some(json!({"ok": true, "reason": null, "text": "100 °C = 212.00 °F", "text_before": "—", "frames": 60, "console": [],
        "steps": [{"step": 1, "action": "type", "target": "Celsius", "text": "100", "ok": true, "page_text": "100 °C = 212.00 °F"}]}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let request = "Crea una singola pagina HTML che converte Celsius in Fahrenheit.";
    let mut c = contract_for(request);
    c["request"] = json!(request);
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    let result = block(job.check_web(&h, &json!([{"action": "type", "target": "Celsius", "text": "100"}]), &json!("index.html"))).unwrap();
    assert_eq!(result["page_before"], json!("—"), "{result}");
    assert_eq!(result["after_each_step"][0]["page_after"], json!("100 °C = 212.00 °F"), "{result}");
    assert_eq!(result["after_each_step"][0]["text"], json!("100"), "{result}");
}

#[test]
fn check_web_reports_blob_downloads_even_when_the_page_then_throws() {
    let ws = MemWs::with(&[("index.html", "<button>Export</button>")]);
    let downloads = json!([{"name":"lab.csv","state":"received","bytes":18,"sha256":"abc"}]);
    *ws.web.lock().unwrap() = Some(json!({"ok":false, "reason":"page_errors", "downloads":downloads,
        "console":[{"kind":"exception","text":"receipt failed"}], "steps":[{"step":1,"action":"click","ok":true}]}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract_for("Build a JavaScript web page."));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let result = block(job.check_web(&h, &json!([{"action":"click","target":"Export"}]), &json!("index.html"))).unwrap();
    assert_eq!(result["downloads"], downloads, "{result}");
    assert_eq!(result["reason"], "page_errors");
    assert_eq!(result["console"][0]["text"], "receipt failed");
}

#[test]
fn check_web_reports_actual_waits_and_transient_matches() {
    let ws = MemWs::with(&[("index.html", "<p>Pending</p>")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract_for("Build a JavaScript web page."));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let call = |steps: Value| block(job.check_web(&h, &steps, &json!("index.html"))).unwrap();
    *ws.web.lock().unwrap() = Some(json!({"ok":true, "steps":[
        {"step":1,"action":"wait","ok":true,"waited_ms":5001,"page_text":"Pending"}]}));
    let result = call(json!([{"action":"wait","seconds":5},{"action":"wait","seconds":5}]));
    assert_eq!(result["after_each_step"][0]["waited_ms"], 5001);
    assert!(result["wait_note"].as_str().unwrap().contains("wait_for"));
    *ws.web.lock().unwrap() = Some(json!({"ok":true, "steps":[
        {"step":1,"action":"wait_for","ok":true,"waited_ms":652,"matched":"Saved 4 records","page_text":"Ready"}]}));
    let result = call(json!([{"action":"wait_for","text":"Saved 4 records","seconds":8}]));
    assert_eq!(result["after_each_step"][0]["matched"], "Saved 4 records");
    assert!(result.get("wait_note").is_none());
    assert!(crate::developer_tools::web_tool()["function"]["parameters"]["properties"]["steps"]["items"]["properties"]["action"]["enum"]
        .as_array().unwrap().contains(&json!("wait_for")));
}

/// collaudo-app, build 20: view_image waited 50 s for a vision model that could not load in «one». Once
/// it failed in a job, later calls are refused at once and never reach the vision model again.
#[test]
fn a_vision_model_that_failed_once_is_not_waited_for_again() {
    let ws = MemWs::with(&[("index.html", "<p>x</p>")]);
    ws.outputs.lock().unwrap().insert("build/web-check/screenshot.png".into(), b"\x89PNG fake".to_vec());
    let cancel = Flag::default();
    let broken = SeeFake { calls: Mutex::new(vec![]), fail: true };
    let h = host(&ws, &cancel, Some(&broken), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let call = |turn: i64| {
        let arguments = job.tool_arguments("view_image", &json!({"path": "build/web-check/screenshot.png"})).unwrap();
        block(job.call_tool(&h, "view_image", &arguments, turn)).unwrap().0.unwrap()
    };
    assert_eq!(call(1)["reason"], json!("vision_unavailable"));
    let second = call(2);
    assert_eq!(second["reason"], json!("vision_unavailable"), "{second}");
    assert!(second["detail"].as_str().unwrap().contains("check_web"), "{second}");
    assert_eq!(broken.calls.lock().unwrap().len(), 1, "the second call never waited for the vision model");
}


/// final2 (2026-11-25): view_image was offered and called twice with no vision model installed.
/// Without the vision model the tool is not offered, and a call is refused at once.
#[test]
fn a_job_without_the_vision_model_is_not_offered_view_image() {
    let ws = MemWs::with(&[]);
    ws.outputs.lock().unwrap().insert("build/shot.png".into(), b"\x89PNG fake".to_vec());
    let cancel = Flag::default();
    let chat = Script::new(vec![turn(vec![call("view_image", json!({"path": "build/shot.png"}))])]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("rust"));
    job.attrs.lock().unwrap().vision = false;
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    let _ = block(job.run_tool_loop(&h));
    let offered = tool_names_offered(&chat.tools.lock().unwrap()[0]);
    assert!(!offered.iter().any(|n| n == "view_image"), "{offered:?}");
    assert!(offered.iter().any(|n| n == "read_file"), "{offered:?}");
    let seen = chat.seen.lock().unwrap();
    let refused = tool_results(&seen[1]).last().unwrap().clone();
    assert_eq!(refused["reason"], json!("vision_unavailable"), "{refused}");
}

/// collaudo-unica, 2026-11-25: a bash script request became a Python script. A shell contract gets
/// the shell brief and rules, the host checks its syntax and runs its test scripts, and a clean
/// `bash script.sh ARGS` run is the delivery's example.
#[test]
fn a_shell_script_job_is_checked_and_tested_as_shell() {
    let cancel = Flag::default();
    let ws = MemWs::with(&[("conta.sh", "#!/bin/bash\ngrep -c \"$1\" \"$2\"\n")]);
    let h = host(&ws, &cancel, None, None, None);
    let request = "Scrivimi uno script bash che conta le righe che contengono una parola";
    let routed = earendel_core::developer_intent::routed_contract(request, &json!({"runtime": "python"}));
    assert_eq!(routed["runtime"], "shell", "{routed}");
    let job = tool_job(routed);
    let checks = job.mandatory_checks(&h).unwrap();
    assert_eq!(checks, [json!({"profile": "shell_check", "path": ""}), json!({"profile": "shell_test", "path": ""})]);
    assert!(crate::developer_tools::TOOL_PROFILES.contains(&"shell_check") && crate::developer_tools::TOOL_PROFILES.contains(&"shell_test"));
    let brief = crate::developer_brief::brief_messages(&json!(request), &json!("shell"), &Value::Null).unwrap();
    assert!(brief[1]["content"].as_str().unwrap().contains("bash main.sh"), "{brief}");
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    let opening = job.opening(&h).unwrap();
    let user = opening[1]["content"].as_str().unwrap();
    assert!(user.contains("<runtime>shell</runtime>") && user.contains("shell_check (default), shell_test (default)") && user.contains("<shell>") && user.contains("tests/*.sh"), "{user}");
    let example = crate::developer_tools::example("run_command", &json!({"command": "bash conta.sh mela dati.txt"}), &json!({"ok": true, "exit_code": 0, "stdout": "2\n"}));
    assert_eq!(example, Some(json!({"command": "bash conta.sh mela dati.txt", "output": "2"})));
}

/// collaudo-unica, 2026-11-25 (Rust word count): the job wrote sample.txt, ran the program on it,
/// deleted it and delivered «./build/app --top 3 sample.txt», which failed for the person. The file
/// of the run the delivery will quote is not deleted without a word; a second call deletes it.
#[test]
fn the_file_of_the_shown_run_is_kept_until_asked_twice() {
    let ws = MemWs::with(&[("main.py", "print(1)\n"), ("sample.txt", "a b\n"), ("scratch.txt", "x\n")]);
    let cancel = Flag::default();
    let chat = Script::new(vec![]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    job.history_push(json!({"step": 1, "phase": "command", "program": "python3", "ok": true, "exit_code": 0,
                            "command": "python3 main.py --top 3 sample.txt", "with_stdin": false, "stdout_head": "the 7\n"}));
    let first = job.delete_file(&h, &json!("sample.txt"), 2).unwrap();
    assert_eq!(first.to_string(),
        r#"{"ok":false,"reason":"file_of_the_shown_run","path":"sample.txt","detail":"The person will be shown your run `python3 main.py --top 3 sample.txt` as the example to repeat, and it needs sample.txt. Keep the file, or run the program on a file that stays. To delete it anyway, call delete_file again."}"#);
    assert!(first["detail"].as_str().unwrap().contains("python3 main.py --top 3 sample.txt"), "{first}");
    assert!(ws.files.lock().unwrap().contains_key("sample.txt"));
    assert_eq!(job.delete_file(&h, &json!("scratch.txt"), 2).unwrap()["ok"], json!(true), "any other file goes at once");
    assert_eq!(job.delete_file(&h, &json!("sample.txt"), 3).unwrap()["ok"], json!(true), "the model's second word stands");
    assert!(!ws.files.lock().unwrap().contains_key("sample.txt"));
}

/// collaudo-f72833bb, 2026-11-26 (Gemma 4 26B-A4B Q8, a 70-line bash script, 2 KB): the whole
/// rewrite of a file the job had written was refused twelve times in a row. The model could not
/// place its apply_edit (edit_source_missing), kept sending the same text with a new reason, and the
/// job ran to its limit with a half-edited script. A refusal that the model cannot act on must end:
/// a short file is refused once (rewriting 2 KB costs seconds), a long one three times at most.
#[test]
fn a_refused_rewrite_is_not_refused_for_ever() {
    let short: String = (1..=60).map(|i| format!("echo line{i}\n")).collect();
    let long: String = (1..=400).map(|i| format!("const line{i} = {i};\n")).collect();
    assert!(short.len() < crate::tool_loop::LONG_REWRITE_BYTES && long.len() >= crate::tool_loop::LONG_REWRITE_BYTES);
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("shell"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    // Files of the project from before the job (a file the job made itself may be rewritten).
    job.with_state(|st| st.tl.start_files.extend(["conta.sh".to_string(), "game.js".to_string()]));
    let call = |name: &str, arguments: Value, turn: i64| {
        let arguments = job.tool_arguments(name, &arguments).unwrap();
        block(job.call_tool(&h, name, &arguments, turn)).unwrap().0.unwrap()
    };
    assert_eq!(call("write_file", json!({"path": "conta.sh", "content": short.clone()}), 1)["ok"], json!(true));
    assert_eq!(call("write_file", json!({"path": "conta.sh", "content": short.replace("line7", "riga7")}), 2)["reason"], json!("edit_required"));
    let second = call("write_file", json!({"path": "conta.sh", "content": short.replace("line8", "riga8")}), 3);
    assert_eq!(second["ok"], json!(true), "a short file: the second try is written: {second}");
    assert!(ws.files.lock().unwrap()["conta.sh"].contains("riga8"));

    assert_eq!(call("write_file", json!({"path": "game.js", "content": long.clone()}), 4)["ok"], json!(true));
    for turn in 5..8 {
        let refused = call("write_file", json!({"path": "game.js", "content": long.replace("= 9;", &format!("= {turn};"))}), turn);
        assert_eq!(refused["reason"], json!("edit_required"), "a long file, try {}: {refused}", turn - 4);
    }
    let fourth = call("write_file", json!({"path": "game.js", "content": long.replace("= 9;", "= 99;")}), 8);
    assert_eq!(fourth["ok"], json!(true), "after three refusals the rewrite is taken: {fourth}");
    job.with_state(|st| assert!(st.history.iter().any(|r| r["phase"] == json!("rewrite_after_refusals") && r["path"] == json!("game.js")), "the history says why"));
}

#[test]
fn cli_boundary_advice_follows_the_self_check_switch() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    for (shell, check) in [(true, true), (true, false), (false, true)] {
        let job = tool_job(contract("python"));
        block(job.init(&h, Value::Null)).unwrap();
        {
            let mut attrs = job.attrs.lock().unwrap();
            attrs.shell = shell;
            attrs.self_check = check;
        }
        job.init_tool_loop(4);
        let opening = job.opening(&h).unwrap()[1]["content"].as_str().unwrap().to_string();
        assert_eq!(opening.contains("out-of-domain"), shell && check);
    }
}

/// Revisione 2026-11-29: a command-line job read "The host runs it on real input again at finish"
/// with no file of the person's to run on; the host re-runs the last command only on such a file.
#[test]
fn the_opening_promises_a_run_at_finish_only_on_the_persons_file() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let opening = job.opening(&h).unwrap().to_string();
    assert!(opening.contains("<verification>This is a command-line program"), "{opening}");
    assert!(!opening.contains("again at finish") && !opening.contains("once more"), "{opening}");
}

/// Revisione 2026-11-29: the refusal said a whole rewrite "is accepted only when the person asks for
/// one", while the host takes it after one refusal (a short file) or three (a long one). The model
/// reads how many more tries it takes, and the tool descriptions and instructions say the same.
#[test]
fn an_edit_required_refusal_says_when_a_rewrite_is_taken() {
    let short: String = (1..=60).map(|i| format!("echo line{i}\n")).collect();
    let long: String = (1..=400).map(|i| format!("const line{i} = {i};\n")).collect();
    // The project had both files when the job started: a file the job wrote itself is its own draft
    // and may be rewritten whole (c33fac16, founder decision 2026-11-29).
    let ws = MemWs::with(&[("conta.sh", short.as_str()), ("game.js", long.as_str())]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("shell"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    job.with_state(|st| st.tl.start_files.extend(["conta.sh".to_string(), "game.js".to_string()]));
    let call = |name: &str, arguments: Value, turn: i64| {
        let arguments = job.tool_arguments(name, &arguments).unwrap();
        block(job.call_tool(&h, name, &arguments, turn)).unwrap().0.unwrap()
    };
    let detail = |v: &Value| v["detail"].as_str().unwrap_or_default().to_string();
    let refused = call("write_file", json!({"path": "conta.sh", "content": short.replace("line7", "riga7")}), 2);
    assert_eq!(refused.to_string(),
        r#"{"ok":false,"reason":"edit_required","path":"conta.sh","detail":"conta.sh already exists (60 lines) and the person asked for a change to it: change only the lines that must change with apply_edit, for example {\"path\": \"conta.sh\", \"old\": \"<the exact lines to change>\", \"new\": \"<their new text>\"}; several apply_edit calls for several places. If the whole file really must be rewritten, the next write_file of this file is accepted, at the cost of minutes of generation."}"#);
    let first = detail(&call("write_file", json!({"path": "game.js", "content": long.replace("= 9;", "= 5;")}), 4));
    assert!(first.contains("accepted after 2 more refusals"), "{first}");
    call("write_file", json!({"path": "game.js", "content": long.replace("= 9;", "= 6;")}), 5);
    let third = detail(&call("write_file", json!({"path": "game.js", "content": long.replace("= 9;", "= 7;")}), 6));
    assert!(third.contains("the next write_file of this file is accepted"), "{third}");
    for text in [crate::developer_tools::TOOL_INSTRUCTION, crate::developer_tools::NO_SHELL_INSTRUCTION] {
        assert!(!text.contains("400 lines") && !text.contains("cut off and lost"), "no output cap since 2026-11-29");
        assert!(!text.contains("refused unless the person asked"), "a rewrite is refused at first, not for ever");
    }
    for table in [crate::developer_tools::tools(), crate::developer_tools::no_shell_tools()] {
        let write = py::list(table).iter().find(|t| t["function"]["name"] == json!("write_file")).unwrap()["function"]["description"].as_str().unwrap().to_string();
        assert!(write.contains("first refused unless the person asked"), "{write}");
    }
}

/// Revisione 2026-11-29: after a failed turn the model read "keep each write_file under about 400
/// lines", whatever the failure, and after a cut-off turn a "262144-token output limit" that is no
/// longer Earendel's (the bound is the served context). The note now says what happened.
#[test]
fn a_failed_or_cut_off_turn_note_says_what_happened() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let actor = Script::new(vec![
        turn(vec![call("list_files", json!({}))]),
        json!({"raise": "model_output_invalid"}),
        json!({"content": "", "tool_calls": [call("list_files", json!({}))], "done_reason": "length"}),
        turn(vec![]),
    ]);
    let h = host(&ws, &cancel, Some(&actor), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let _ = block(job.run_tool_loop(&h));
    let seen = actor.seen.lock().unwrap().clone();
    let after_failure = seen[2].to_string();
    assert!(after_failure.contains("failed on the host (model_output_invalid)"), "{after_failure}");
    assert!(!after_failure.contains("400 lines"), "{after_failure}");
    let after_cut = seen[3].to_string();
    assert!(after_cut.contains("filled the model's context"), "{after_cut}");
    assert!(!after_cut.contains("output limit"), "{after_cut}");
}

/// collaudo b3c3e7b4 i6 (Gemma 4 26B-A4B Q8, a 12 KB page): an apply_edit whose `old` did not occur
/// in the file was sent again nine times, 40 s of generation each, each answered `repeated_call`:
/// seven of the job's eleven minutes. Two edits that miss the file mean the model cannot quote it:
/// the answer then names the two ways out, and the whole rewrite is taken at once.
#[test]
fn two_edits_that_miss_the_file_open_the_whole_rewrite() {
    let long: String = (1..=400).map(|i| format!("const line{i} = {i};\n")).collect();
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("node"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    let call = |name: &str, arguments: Value, turn: i64| {
        let arguments = job.tool_arguments(name, &arguments).unwrap();
        block(job.call_tool(&h, name, &arguments, turn)).unwrap().0.unwrap()
    };
    assert_eq!(call("write_file", json!({"path": "game.js", "content": long.clone()}), 1)["ok"], json!(true));
    let first = call("apply_edit", json!({"path": "game.js", "old": "const lin7 = 7;", "new": "const line7 = 70;"}), 2);
    assert_eq!(first["ok"], json!(false), "{first}");
    assert!(first.get("way_out").is_none(), "one miss: did_you_mean is enough: {first}");
    // i5 on 83bc1000 (Qwen3.6 35B): after one miss the whole rewrite, 148 s of generation, was refused.
    let after_one = call("write_file", json!({"path": "game.js", "content": long.replace("= 5;", "= 55;")}), 2);
    assert_eq!(after_one["ok"], json!(true), "after one missed edit the rewrite is taken: {after_one}");
    let second = call("apply_edit", json!({"path": "game.js", "old": "const lin8 = 8;", "new": "const line8 = 80;"}), 3);
    let way_out = second["way_out"].as_str().unwrap_or_default();
    assert!(way_out.contains("write_file") && way_out.contains("one to three lines"), "after two misses the answer names the ways out: {second}");
    assert!(ws.files.lock().unwrap()["game.js"].contains("const line5 = 55;"));
}

/// 0.5.0 thin harness: an `old` that differs from the file only in whitespace (trailing spaces, one
/// indentation level less) or typographic quotes is placed, once, and the answer says where and by
/// which rule; the file keeps its indentation. A miss always shows the current text with line
/// numbers, also when nothing in the file looks like `old`.
#[test]
fn an_edit_off_by_whitespace_lands_and_a_miss_shows_the_current_lines() {
    let source = "class Cart:\n    def total(self):  \n        s = 0\n        for p in self.items:\n            s += p\n        return s\n";
    let ws = MemWs::with(&[("cart.py", source)]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    let call = |name: &str, arguments: Value, turn: i64| {
        let arguments = job.tool_arguments(name, &arguments).unwrap();
        block(job.call_tool(&h, name, &arguments, turn)).unwrap().0.unwrap()
    };
    let edited = call("apply_edit", json!({"path": "cart.py",
        "old": "def total(self):\n    s = 0\n    for p in self.items:\n        s += p",
        "new": "def total(self):\n    s = 0\n    for p in self.items:\n        s += p.price"}), 1);
    assert_eq!(edited["ok"], json!(true), "{edited}");
    assert_eq!(edited["matched"], json!("indentation"), "{edited}");
    assert_eq!(edited["line"], json!(2), "{edited}");
    assert_eq!(ws.files.lock().unwrap()["cart.py"].as_str(),
        "class Cart:\n    def total(self):\n        s = 0\n        for p in self.items:\n            s += p.price\n        return s\n");

    let missed = call("apply_edit", json!({"path": "cart.py", "old": "def checkout(self, card):", "new": "def pay(self):"}), 2);
    assert_eq!(missed["ok"], json!(false), "{missed}");
    let current = missed["current"].as_str().unwrap_or_default();
    assert!(current.contains("    1| class Cart:") && current.contains("    6|         return s"), "the file as it is now: {missed}");
}

/// collaudo b3c3e7b4 i2: the job ran `python3 -m pip install --target build/venv pandas matplotlib`,
/// which leaves no Python in build/venv; the delivery then told the person `python3 main.py`, and
/// their python3 has no pandas. Libraries are installed with install_package, which prepares the
/// Python the delivery names.
#[test]
fn a_pip_install_typed_as_a_command_is_sent_to_install_package() {
    let ws = MemWs::with(&[("main.py", "import pandas\n")]);
    *ws.level.lock().unwrap() = "strict".into(); // about the fenced workspace
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    for command in ["python3 -m pip install --target build/venv pandas matplotlib", "pip install pandas", "build/venv/bin/pip3 install -r requirements.txt", "cd build && pip install requests"] {
        let refused = block(job.run_command_with(&h, command, 1, &Value::Null, false, true)).unwrap();
        assert_eq!(refused["reason"], json!("use_install_package"), "{command}: {refused}");
        assert!(py::str_or_empty(&refused["detail"]).contains("install_package"), "{refused}");
    }
    assert!(ws.shells.lock().unwrap().is_empty(), "nothing ran");
    let listed = block(job.run_command_with(&h, "python3 -m pip list", 2, &Value::Null, false, true)).unwrap();
    assert_ne!(listed["reason"], json!("use_install_package"), "listing is not installing: {listed}");
}

/// collaudo 83bc1000 i4: an apply_edit that succeeded was sent again eight times, each answered
/// «it would give the same result»: the job ended on refused calls with a program that worked.
#[test]
fn an_edit_already_applied_is_said_to_be_done() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let edit = json!({"path": "main.py", "old": "print(1)", "new": "print(2)"});
    let chat = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "main.py", "content": "print(1)\n"}))]),
        turn(vec![call("apply_edit", edit.clone())]),
        turn(vec![call("apply_edit", edit.clone())]),
    ]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap();
    let again = tool_results(&seen[3]).last().unwrap().clone();
    assert_eq!(again.to_string(),
        r#"{"ok":false,"reason":"repeated_call","detail":"Already done in turn 2: main.py contains this change now. Do not send it again. Go on to the next step: run the program to see the change, or finish."}"#);
}

/// collaudo b3c3e7b4 i4: one edit missed, then the very same call came back three times.
#[test]
fn the_same_missed_edit_sent_again_opens_the_whole_rewrite() {
    let long: String = (1..=400).map(|i| format!("const line{i} = {i};\n")).collect();
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let edit = json!({"path": "game.js", "old": "const lin7 = 7;", "new": "const line7 = 70;"});
    let chat = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "game.js", "content": long.clone()}))]),
        turn(vec![call("apply_edit", edit.clone())]),
        turn(vec![call("apply_edit", edit.clone())]),
        turn(vec![call("write_file", json!({"path": "game.js", "content": long.replace("= 9;", "= 99;")}))]),
    ]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("node"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap();
    let again = tool_results(&seen[3]).last().unwrap().clone();
    assert!(again["way_out"].as_str().unwrap_or_default().contains("write_file"), "{again}");
    let rewrite = tool_results(&seen[4]).last().unwrap().clone();
    assert_eq!(rewrite["ok"], json!(true), "{rewrite}");
}

/// collaudo-f72833bb, 2026-11-26: the tests of an Express API started a real server and every run
/// ended in «listen EPERM». The failed run now says which ports the sandbox gives.
#[test]
fn a_run_that_could_not_listen_says_which_ports_the_sandbox_gives() {
    let node = "node:internal/test_runner/harness:124\n      throw err;\nError: listen EPERM: operation not permitted 127.0.0.1\n    at Server.setupListenHandle [as _listen2] (node:net:2368:21)\n";
    let note = crate::tool_loop::listen_note(node).unwrap();
    assert!(note.contains("EARENDEL_TEST_PORTS") && note.contains("Not a fault of the code"), "{note}");
    let python = "  File \"/usr/lib/python3.12/socketserver.py\", line 473, in server_bind\n    self.socket.bind(self.server_address)\nPermissionError: [Errno 1] Operation not permitted\n";
    assert!(crate::tool_loop::listen_note(python).is_some());
    assert!(crate::tool_loop::listen_note("mkdir: test_logs: Operation not permitted\n").is_none(), "a write outside build/ is another rule");
    assert!(crate::tool_loop::listen_note("AssertionError: 1 !== 2\n").is_none());
}

/// collaudo-f72833bb, 2026-11-26: a request for a new Rust tool was marked run_only by its words
/// («tests that run with cargo test»), and every write was refused for eighty turns in an empty
/// project. With no file at the start there is nothing to only run.
#[test]
fn an_empty_project_is_never_run_only() {
    let cancel = Flag::default();
    let mut only = contract("python");
    only["run_only"] = json!(true);
    for (files, expected) in [(vec![], false), (vec![("main.py", "print(1)\n")], true)] {
        let ws = MemWs::with(&files);
        let chat = Script::new(vec![turn(vec![])]);
        let h = host(&ws, &cancel, Some(&chat), None, None);
        let job = tool_job(only.clone());
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(1);
        let _ = block(job.run_tool_loop(&h));
        assert_eq!(job.run_only(), expected, "{files:?}");
    }
}

/// collaudo-livelli l3, 2026-11-27: in an empty project the host writes its own leggi_dati.py first,
/// and that file made the project look non-empty, so a run-only contract delivered nothing. The
/// host's own helper is not the person's project.
#[test]
fn the_hosts_own_data_helper_does_not_make_a_project_runnable() {
    let cancel = Flag::default();
    let mut only = contract("python");
    only["run_only"] = json!(true);
    let ws = MemWs::with(&[("leggi_dati.py", "def load_table(path):\n    return [], []\n")]);
    let chat = Script::new(vec![turn(vec![])]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(only);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(1);
    job.with_state(|st| st.tl.data_helper = s("leggi_dati.py"));
    let _ = block(job.run_tool_loop(&h));
    assert!(!job.run_only());
}

#[test]
fn named_single_html_deliveries_write_the_requested_name_and_open_its_bytes() {
    for (request, filename) in [
        ("Prepara una guida per il museo con ricerca per sala. Consegnami un unico file museo.html.", "museo.html"),
        ("Make me a game I can download as a single file called flight.html and play offline.", "flight.html"),
    ] {
        let page = "<!doctype html><html><title>Museo</title><body>Sale</body></html>";
        let ws = MemWs::with(&[]);
        let cancel = Flag::default();
        let actor = Script::new(vec![json!({"content":page,"tool_calls":[],"done_reason":"stop"}),turn(vec![])]);
        *ws.web.lock().unwrap() = Some(json!({"ok":true,"console":[]}));
        let h = host(&ws,&cancel,Some(&actor),None,None);
        let job = tool_job(earendel_core::developer_intent::routed_contract(request,&json!({"runtime":"python"})));
        block(job.init(&h,Value::Null)).unwrap();
        job.init_tool_loop(4);
        block(job.run_tool_loop(&h)).unwrap();
        assert_eq!(ws.read_file(&json!(filename)).unwrap(), json!(page));
        assert!(ws.log.lock().unwrap().iter().any(|entry| entry==&format!("web:{filename}")));
        assert_eq!(actor.tools.lock().unwrap()[0], json!([]));
    }
}

#[test]
fn an_open_technology_project_checks_the_files_the_actor_chose() {
    let cancel = Flag::default();
    for (files, expected) in [
        (vec![("service.py", "print(1)")], vec!["python_check"]),
        (vec![("src/service.mjs", "export const active = true")], vec!["node_check"]),
        (vec![("bin/load.sh", "echo ready")], vec!["shell_check"]),
        (vec![("Cargo.toml", "[package]"), ("src/main.rs", "fn main() {}")], vec!["cargo_build", "cargo_test"]),
        (vec![("index.html", "<main>Ready</main>"), ("view.css", "main {}")], vec!["check_web"]),
        (vec![("package.json", r#"{"scripts":{"test":"npm run smoke"}}"#)], vec!["node_test"]),
        (vec![("package.json", r#"{"scripts":{"test":"echo no test specified && exit 1"}}"#)], vec![]),
        (vec![("service.py", "print(1)"), ("tests/test_service.py", "def test_ready(): pass")], vec!["python_check", "python_test"]),
        (vec![("main.go", "package main"), ("help.htm", "<p>Help</p>")], vec![]),
        (vec![("guide.HTM", "<p>Help</p>")], vec!["check_web"]),
        (vec![("Cargo.toml", "[package]"), ("tool.py", ""), ("build.sh", "true"), ("tests/feature.rs", ""), ("assets/helper.cjs", ""), ("tests/fixtures/util.mjs", "")],
            vec!["cargo_build", "cargo_test", "python_check", "shell_check", "node_check", "node_check"]),
        (vec![("foo.test.mjs", "export {}")], vec!["node_check", "node_test"]),
        (vec![("rows.json", "[]")], vec![]),
    ] {
        let ws = MemWs::with(&[]);
        let h = host(&ws, &cancel, None, None, None);
        let mut wire = contract("generic");
        wire["request"] = json!("Create a project to display the delivery schedule with unit tests.");
        let job = tool_job(wire);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(4);
        job.note_start_files(&h).unwrap();
        for (name, body) in &files {
            ws.write_file(&s(name), &s(body)).unwrap();
        }
        let checks = job.mandatory_checks(&h).unwrap();
        let actual: Vec<_> = checks.iter().map(|c| c["profile"].as_str().unwrap()).collect();
        assert_eq!(actual, expected, "{files:?}");
    }
}

#[test]
fn an_explicit_runtime_and_an_imported_recipe_keep_their_own_checks() {
    let ws = MemWs::with(&[("src/widget.js", "export const id=1;")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut python = contract("python");
    python["request"] = json!("Write a Python service to load a schedule.");
    assert_eq!(tool_job(python).mandatory_checks(&h).unwrap()[0]["profile"], "python_check");

    let unchanged = tool_job(contract("generic")).mandatory_checks(&h).unwrap();
    assert_eq!(unchanged, [json!({"profile":"node_check", "path":"src/widget.js"})]);
    *ws.recipe.lock().unwrap() = Some(json!({"commands":{"build":["make"],"test":["make", "check"]}}));
    let checks = tool_job(contract("generic")).mandatory_checks(&h).unwrap();
    assert_eq!(checks, [json!({"profile":"recipe","path":"build"}), json!({"profile":"recipe","path":"test"})]);
}

#[test]
fn an_open_technology_project_can_finish_with_an_unprofiled_toolchain() {
    let mut ws = MemWs::with(&[]);
    ws.zip_exports = true;
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut wire = contract("generic");
    wire["request"] = json!("Create a project to summarize a weekly schedule.");
    let job = tool_job(wire);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    job.note_start_files(&h).unwrap();
    ws.write_file(&s("Report.swift"), &s("print(7)")).unwrap();
    job.note_ran("Report.swift", "swift Report.swift", &json!({"ok":true, "exit_code":0, "stdout":"7\n"}));
    assert!(!job.script_only());
    let (retry, artifact) = block(job.finish(&h, &s("Report ready."), 1)).unwrap();
    let artifact = artifact.unwrap_or_else(|| panic!("Unexpected follow-up work: {retry:?}"));
    assert_eq!(artifact["delivered_files"], json!(["Report.swift"]));
    assert!(!job.history().iter().any(|r| r["phase"] == "check" && r["profile"] == "python_check"));
}

#[test]
fn the_same_graphical_game_brief_delivers_the_stack_each_actor_chose() {
    let request = "Create a game where the player clicks a moving star to score points.";
    let contract = earendel_core::developer_intent::routed_contract(request, &json!({"source":"model","runtime":"python","role":"frontend"}));
    assert_eq!(contract["runtime"], "generic", "{contract}");
    assert!(contract["static_format"].is_null(), "{contract}");
    let actors = [
        ("index.html", "<!doctype html><title>Star</title><style>@keyframes slide{to{transform:translateX(12em)}}button{animation:slide 2s infinite alternate}</style><button onclick='this.textContent=++score'>★</button><script>let score=0</script>", None),
        ("Game.swift", "import AppKit
let app = NSApplication.shared
let window = NSWindow(contentRect: NSRect(x:0,y:0,width:400,height:300), styleMask: [.titled,.closable], backing:.buffered,defer:false)
let star = NSButton(title:\"★\", target:nil, action:nil)
final class Game:NSObject { var score=0; @objc func hit(){score+=1; star.title=String(score); star.frame.origin.x=CGFloat.random(in:0...320)} }
let game=Game(); star.target=game; star.action=#selector(Game.hit); window.contentView?.addSubview(star); window.makeKeyAndOrderFront(nil); app.run()", Some("swiftc -typecheck Game.swift")),
    ];
    for (path, source, command) in actors {
        let ws = MemWs { zip_exports: true, ..MemWs::default() };
        *ws.web.lock().unwrap() = Some(json!({"ok":true,"console":[]}));
        *ws.shell.lock().unwrap() = Some(json!({"ok":true,"exit_code":0,"stdout":"","stderr":""}));
        let mut turns = vec![turn(vec![call("write_file", json!({"path":path,"content":source}))])];
        if let Some(command) = command {
            turns.push(turn(vec![call("run_command", json!({"command":command}))]));
        }
        turns.push(turn(vec![call("finish",json!({"summary":"Ready to play."}))]));
        let actor = Script::new(turns);
        let cancel = Flag::default();
        let h = host(&ws, &cancel, Some(&actor), None, None);
        let job = tool_job(contract.clone());
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(8);
        let delivered = block(job.run_tool_loop(&h)).unwrap();
        assert_eq!(delivered["ok"], true, "{delivered}");
        assert_eq!(delivered["delivered_files"], json!([path]), "{delivered}");
        assert_eq!(ws.read_file(&s(path)).unwrap(), source);
        let facts = delivered["acceptance"]["facts"].as_array().unwrap();
        assert_eq!(ws.log.lock().unwrap().iter().any(|e| e == "web:index.html"), command.is_none(), "{facts:?}");
        if let Some(command) = command {
            assert!(facts.iter().any(|f| f["what"] == command && f["exit_code"] == 0), "{facts:?}");
        }
        assert!(!facts.iter().any(|f| f["what"] == "python_check"), "{facts:?}");
    }
}

#[test]
fn an_open_technology_project_distinguishes_inputs_from_the_implementation() {
    let cancel = Flag::default();
    for (new_files, expected) in [
        (vec![("main.lua", "print(2)")], vec!["script_syntax"]),
        (vec![("Game.swift", "print(2)"), ("docs/manual.html", "<p>Open the app</p>")], vec![]),
        (vec![("index.html", "<p>Ready</p>"), ("app.webmanifest", "{}")], vec!["check_web"]),
        (vec![("service.py", "print(2)"), ("ui.mjs", "export const id=1;")], vec!["python_check", "node_check"]),
    ] {
        let ws = MemWs::with(&[("sample.py", "not a python program"), ("reference.sh", "example")]);
        let h = host(&ws, &cancel, None, None, None);
        let wire = earendel_core::developer_intent::routed_contract("Create a project named almanac to organize saved recipes.", &json!({"source":"rule","runtime":"python"}));
        assert_eq!(wire["project_slug"], "almanac");
        let job = tool_job(wire);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(4);
        job.note_start_files(&h).unwrap();
        ws.write_file(&s("build/in/example.cjs"), &s("reference")).unwrap();
        for (path, body) in new_files {
            ws.write_file(&s(path), &s(body)).unwrap();
        }
        let checks = job.mandatory_checks(&h).unwrap();
        let actual: Vec<_> = checks.iter().map(|c| c["profile"].as_str().unwrap()).collect();
        assert_eq!(actual, expected, "{checks:?}");
        if expected.contains(&"python_check") {
            assert_eq!(checks[0]["path"], "service.py", "the syntax check must not sweep sample.py");
        }
    }
}

#[test]
fn an_open_technology_project_preserves_the_sources_of_an_existing_project() {
    let ws = MemWs::with(&[("service.py", "print(2)"), ("tests/test_service.py", "def test_status(): pass")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut wire = contract("generic");
    wire["continues"] = json!(true);
    let job = tool_job(wire);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    job.note_start_files(&h).unwrap();
    ws.write_file(&s("dashboard.mjs"), &s("export const active=true")).unwrap();
    // The project's suite passed when the job started (`existing_tests`): it is held at finish. The
    // unchanged service.py is not compiled again: its syntax is its text (S5 live 2026-12-04).
    job.with_state(|st| st.tl.existing_tests = Some((vec!["tests/test_service.py".into()], 1.0)));
    let checks = job.mandatory_checks(&h).unwrap();
    let profiles: Vec<_> = checks.iter().map(|c| c["profile"].as_str().unwrap()).collect();
    assert_eq!(profiles, ["python_test", "node_check"]);
    // A suite that did not pass at the start is not this job's to fix: only the new source is checked.
    job.with_state(|st| st.tl.existing_tests = None);
    let checks = job.mandatory_checks(&h).unwrap();
    let profiles: Vec<_> = checks.iter().map(|c| c["profile"].as_str().unwrap()).collect();
    assert_eq!(profiles, ["node_check"]);
}

#[test]
fn final_newline_is_observable_without_changing_written_bytes() {
    let root = std::env::temp_dir().join(format!("earendel-newlines-{}", crate::journal::new_job_id()));
    std::fs::create_dir(&root).unwrap();
    let config = earendel_sandbox::HostConfig { python: "python3".into(), support_dir: None };
    let ws = crate::job_runner::RustWs::open(&root, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    for (i, (source, ending)) in [("α\nβ", "none"), ("α\nβ\n", "LF"), ("α\r\nβ\r\n", "CRLF"), ("α\rβ\r", "CR")].iter().enumerate() {
        let path = format!("sample{i}.txt");
        let args = json!({"path":path,"content":source});
        let write = block(job.call_tool(&h, "write_file", &args, 1)).unwrap().0.unwrap();
        assert_eq!(write["ok"], true, "{write}");
        assert_eq!(write["final_newline"], *ending, "{write}");
        let read = block(job.call_tool(&h, "read_file", &json!({"path":path}), 2)).unwrap().0.unwrap();
        assert_eq!(read["final_newline"], *ending, "{read}");
        assert_eq!(std::fs::read(root.join(&path)).unwrap(), source.as_bytes());
    }
    let edit = json!({"path":"sample0.txt", "old":"β", "new":"γ\n"});
    let after = block(job.call_tool(&h, "apply_edit", &edit, 3)).unwrap().0.unwrap();
    assert_eq!(after["final_newline"], "LF", "{after}");
    assert_eq!(std::fs::read(root.join("sample0.txt")).unwrap(), "α\nγ\n".as_bytes());
    std::fs::remove_dir_all(root).unwrap();
}
