// Study 2026-12-08 (proposal 4): `report_environment` and the turn clock, two switches off by default.

fn offered_names(job: &Job, h: &Host<'_>) -> Vec<String> {
    py::list(&crate::tool_loop::offered_tools(job, h)).iter().map(|t| py::str_of(&t["function"]["name"])).collect()
}

/// Off (the default): the tool is not offered and a call to it is an unknown tool, as before the switch.
#[test]
fn report_environment_is_absent_while_its_switch_is_off() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    assert!(!job.a().env_report && !job.a().turn_clock, "both off by default");
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(10);
    assert!(!offered_names(&job, &h).iter().any(|n| n == crate::env_report::NAME));
    let refused = job.tool_arguments(crate::env_report::NAME, &json!({"problem": "dd: command not found"})).unwrap_err();
    assert_eq!(refused.message(), "unknown_tool");
    let system = py::str_of(&job.opening(&h).unwrap()[0]["content"]);
    assert!(!system.contains(crate::env_report::NAME), "the opening is unchanged");
}

/// On: offered; each distinct report is a fact of the delivery in Arc's name (once, however often it
/// is repeated), every report is a row of the job, the call is never refused and the job goes on.
#[test]
fn report_environment_is_listed_in_the_delivery_when_its_switch_is_on() {
    let ws = MemWs::with(&[("main.sh", "dd if=/dev/zero of=build/x bs=1 count=1\n")]);
    *ws.level.lock().unwrap() = "open".into();
    let cancel = Flag::default();
    let checks = Fixed { value: json!([{"profile": "shell_check", "path": ""}]) };
    let passed = Fixed { value: json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}) };
    let mut h = host(&ws, &cancel, None, None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &passed);
    for english in [false, true] {
        earendel_i18n::in_language(english, || {
            let job = tool_job(contract("shell"));
            job.attrs.lock().unwrap().env_report = true;
            block(job.init(&h, Value::Null)).unwrap();
            job.init_tool_loop(8);
            job.with_state(|st| st.tl.start_state = Some("before".into()));
            assert!(offered_names(&job, &h).iter().any(|n| n == crate::env_report::NAME));
            let report = |problem: &str, turn: i64| {
                let arguments = job.tool_arguments(crate::env_report::NAME, &json!({"problem": problem})).unwrap();
                block(job.call_tool(&h, crate::env_report::NAME, &arguments, turn)).unwrap()
            };
            let (result, done) = report("dd:  command not found\n(exit 127)", 1);
            assert!(done.is_none(), "the job goes on");
            assert_eq!(result.unwrap()["ok"], json!(true));
            let _ = report("dd: command not found (exit 127)", 2);
            let (empty, _) = report("   ", 3);
            assert_eq!(empty.unwrap()["reason"], json!("invalid_arguments"), "nothing to report is said as such");
            let arguments = job.tool_arguments("finish", &json!({"summary": "Writes one byte with dd."})).unwrap();
            let (_, done) = block(job.call_tool(&h, "finish", &arguments, 4)).unwrap();
            let done = done.expect("delivered");
            let notes: Vec<String> = done["acceptance"]["notes"].as_array().unwrap().iter().map(py::str_of).collect();
            let head = if english { "Environment problem reported by Arc: " } else { "Problema dell’ambiente segnalato da Arc: " };
            let wanted = format!("{head}dd: command not found (exit 127)");
            assert_eq!(notes.iter().filter(|n| **n == wanted).count(), 1, "listed once: {notes:?}");
            let facts = crate::developer_checker::facts_text(&done["acceptance"]);
            assert!(facts.contains(&wanted), "among the delivery's facts: {facts}");
            let rows = job.with_state(|st| st.history.iter().filter(|r| r["phase"] == "environment_report").count());
            assert_eq!(rows, 2, "each report is a row of the job");
        });
    }
}

/// A job may list at most [`crate::env_report::LISTED_PER_JOB`] distinct reports; later ones are kept
/// in the job's rows and the model is told it was not listed, never refused.
#[test]
fn reports_past_the_listed_bound_stay_in_the_rows() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    job.attrs.lock().unwrap().env_report = true;
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(10);
    let bound = crate::env_report::LISTED_PER_JOB;
    for i in 0..=bound {
        let (result, _) = block(job.call_tool(&h, crate::env_report::NAME, &json!({"problem": format!("port 80{i} refused")}), 1)).unwrap();
        assert_eq!(result.unwrap()["listed"], json!(i < bound), "{i}");
    }
    let listed = job.with_state(|st| st.tl.delivery_notes.len());
    assert_eq!(listed, bound);
    let rows = job.with_state(|st| st.history.iter().filter(|r| r["phase"] == "environment_report").count());
    assert_eq!(rows, bound + 1);
}

/// The views a three-turn job sends, with the turn clock `on` or off.
fn clock_views(on: bool) -> Vec<Value> {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let checks = Fixed { value: json!([{"profile": "python_check", "path": "main.py"}]) };
    let passing = Fixed { value: json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}) };
    let chat = Script::new(vec![
        turn(vec![call("read_file", json!({"path": "main.py"}))]),
        turn(vec![call("write_file", json!({"path": "main.py", "content": "print(2)\n"}))]),
        turn(vec![call("finish", json!({"summary": "main.py prints 2."}))]),
    ]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &passing);
    let job = tool_job(contract("python"));
    job.attrs.lock().unwrap().turn_clock = on;
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "{result}");
    let seen = chat.seen.lock().unwrap().clone();
    seen
}

/// Off: no turn line anywhere (the notes at 10 and 3 turns left are a separate path, unchanged
/// either way). On: from the second turn the
/// newest tool result ends with «turn N of 20 · elapsed Ss»; no user message is added, every view
/// is the previous one plus new messages (the engine's cached prefix stays valid), and the line is
/// never on the system text.
#[test]
fn the_turn_clock_rides_on_the_newest_tool_result_only_when_on() {
    let off = clock_views(false);
    assert_eq!(off.len(), 3);
    assert!(!off.iter().any(|v| v.to_string().contains(" · elapsed ")), "off: no turn line");
    let on = clock_views(true);
    assert_eq!(on.len(), 3);
    let messages = |v: &Value| py::list(v).to_vec();
    let roles = |v: &Value| messages(v).iter().map(|m| py::str_of(&m["role"])).collect::<Vec<_>>();
    for n in 0..3 {
        assert_eq!(roles(&on[n]), roles(&off[n]), "turn {}: the same messages, no new user message", n + 1);
    }
    assert!(!on[0].to_string().contains(" · elapsed "), "the first turn has no tool result to carry it");
    for (n, view) in on.iter().enumerate().skip(1) {
        let list = messages(view);
        let last = list.last().unwrap();
        assert_eq!(last["role"], "tool", "{last}");
        let content = py::str_of(&last["content"]);
        let line = content.lines().last().unwrap();
        let prefix = format!("[host] turn {} of 20 · elapsed ", n + 1);
        assert!(line.starts_with(&prefix) && line.ends_with('s'), "{line}");
        assert!(!py::str_of(&list[0]["content"]).contains(" · elapsed "), "never on the system text");
        // The cached prefix: the previous view's messages come back byte for byte.
        let before = messages(&on[n - 1]);
        assert_eq!(&list[..before.len()], &before[..], "turn {}: the previous view is a prefix", n + 1);
    }
}

/// Study 2026-12-09 (delost, point 4): the job's real opening names web pages among the data only when
/// «Pagine web come dati» is on, and the web tools only when the job has them; off, it is the opening of
/// before the switch, byte for byte.
#[test]
fn the_web_data_switch_reaches_the_jobs_opening_only_when_on() {
    use crate::developer_tools as dt;
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let mut config = earendel_web::Config::new(Vec::new());
    config.allow_private = true;
    let web: &'static earendel_web::Web = Box::leak(Box::new(earendel_web::Web::new(config)));
    for with_web in [false, true] {
        let mut h = host(&ws, &cancel, None, None, None);
        if with_web {
            h.web = Some(web);
        }
        let opening = |on: bool| {
            let job = tool_job(contract("python"));
            assert!(!job.a().web_data, "off by default");
            job.attrs.lock().unwrap().web_data = on;
            block(job.init(&h, Value::Null)).unwrap();
            job.init_tool_loop(10);
            py::str_of(&job.opening(&h).unwrap()[0]["content"])
        };
        let (off, on) = (opening(false), opening(true));
        let before = dt::instruction_with(dt::TOOL_INSTRUCTION, &ws.terminal(), with_web);
        assert!(off.contains(dt::DATA_SENTENCE) && !off.contains("web pages"), "web={with_web}: off is today's sentence");
        assert_eq!(on, dt::web_pages_are_data(&off, with_web), "web={with_web}: on changes that sentence only");
        assert!(on.contains("web pages") && !on.contains(dt::DATA_SENTENCE), "web={with_web}: {on}");
        assert_eq!(on.contains("read_web_page) and\n  web_search results"), with_web, "web={with_web}");
        assert!(before.contains(dt::DATA_SENTENCE));
    }
}
