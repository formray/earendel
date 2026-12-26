// Each family of the host's steering (harness_rules), turned off alone, really stops what it does,
// and the same job with every family on still does it (docs/research/harness-rules-inventory.md).

fn with_rules(job: &Job, rules: crate::harness_rules::Rules) {
    job.attrs.lock().unwrap().rules = rules;
}

fn rules_without(family: crate::harness_rules::Family) -> crate::harness_rules::Rules {
    crate::harness_rules::Rules::ALL_ON.with(family, false)
}

/// The system message of the first model request.
fn first_system(seen: &[Value]) -> String {
    py::list(&seen[0]).iter().find(|m| m["role"] == "system").and_then(|m| m["content"].as_str()).unwrap_or_default().to_string()
}

/// Runs `replies` as the model's turns on a fresh python job with `rules`; the requests the model got
/// and the job's history.
fn run_with(rules: crate::harness_rules::Rules, ws: &MemWs, replies: Vec<Value>) -> (Value, Vec<Value>, Vec<Value>) {
    let count = replies.len();
    let mut shell = ws.shell.lock().unwrap();
    if shell.is_none() {
        *shell = Some(json!({"ok": true, "exit_code": 0, "stdout": "1\n", "stderr": ""}));
    }
    drop(shell);
    let cancel = Flag::default();
    let chat = Script::new(replies);
    let h = host(ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    with_rules(&job, rules);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(count as i64);
    let result = block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap().clone();
    (result, seen, job.history())
}

#[test]
fn edit_refusals_off_lets_an_existing_file_be_rewritten_and_says_nothing_of_a_refusal() {
    use crate::harness_rules::Family;
    let long: String = (1..=400).map(|i| format!("const line{i} = {i};\n")).collect();
    for (rules, refused) in [(crate::harness_rules::Rules::ALL_ON, true), (rules_without(Family::EditRefusals), false)] {
        let ws = MemWs::with(&[("app.js", long.as_str())]);
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(contract("node"));
        with_rules(&job, rules);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(8);
        job.with_state(|st| st.tl.start_files.insert("app.js".into()));
        let arguments = job.tool_arguments("write_file", &json!({"path": "app.js", "content": long.replace("= 7;", "= 70;")})).unwrap();
        let result = block(job.call_tool(&h, "write_file", &arguments, 1)).unwrap().0.unwrap();
        assert_eq!(result["reason"] == json!("edit_required"), refused, "{rules:?}: {result}");
        // Before its content too: the engine's early refusal asks the same rule.
        job.with_state(|st| st.tl.own_turn = Some(2));
        assert_eq!(job.refuse_rewrite_early(&h, "write_file", "app.js"), refused, "{rules:?}");
        let tools = crate::tool_loop::offered_tools(&job, &h);
        let write = tools.as_array().unwrap().iter().find(|t| t["function"]["name"] == "write_file").unwrap()["function"]["description"].as_str().unwrap().to_string();
        assert_eq!(write.contains("first refused"), refused, "{write}");
        let opening = job.opening(&h).unwrap()[0]["content"].as_str().unwrap().to_string();
        assert_eq!(opening.contains("is refused at first"), refused, "{rules:?}");
    }
}

#[test]
fn stop_rules_off_runs_a_repeated_call_and_never_ends_the_job_early() {
    use crate::harness_rules::Family;
    let same = turn(vec![call("run_command", json!({"command": "python3 main.py"}))]);
    // On: the second identical run is refused, and turns that change nothing end the job.
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let (_, seen, history) = run_with(crate::harness_rules::Rules::ALL_ON, &ws, vec![same.clone(); 20]);
    assert_eq!(tool_results(&seen[2]).last().unwrap()["reason"], json!("repeated_call"));
    assert!(history.iter().any(|r| r["phase"] == "no_progress"), "on: the no-progress stop");
    assert!(seen.len() < 20, "on: ended early, {} turns", seen.len());
    // Off: every run runs, and the job goes to its last turn.
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let (_, seen, history) = run_with(rules_without(Family::StopRules), &ws, vec![same; 20]);
    assert!(seen.iter().all(|m| !m.to_string().contains("repeated_call")), "off: no repeated_call");
    assert!(!history.iter().any(|r| r["phase"] == "no_progress" || r["phase"] == "repeat"), "off: no stop, no repeat row");
    assert_eq!(seen.len(), 20, "off: every turn ran");
    assert!(!first_system(&seen).contains("Never repeat a call"), "off: the opening does not announce the guard");

    // The quiet delivery after every check passed (the board-games job) is a stop rule too.
    let ws = MemWs::with(&[]);
    ws.results.lock().unwrap().insert("node_check".into(), json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}));
    ws.results.lock().unwrap().insert("node_test".into(), jest_passed());
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "Tests:       20 passed, 20 total\n", "stderr": ""}));
    let replies = board_games_replay();
    let count = replies.len();
    let cancel = Flag::default();
    let chat = Script::new(replies);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let mut board_games = contract("node");
    board_games["request"] = s(BOARD_GAMES_REQUEST);
    let job = tool_job(board_games);
    with_rules(&job, rules_without(Family::StopRules));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(count as i64);
    block(job.run_tool_loop(&h)).unwrap();
    assert!(!job.history().iter().any(|r| r["phase"] == "checks_passed_quiet"), "off: no quiet delivery");
    let seen = chat.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), count, "off: the job went to its turn limit");
    assert!(!seen.iter().any(|m| m.to_string().contains("Every check you ran passed")), "off: no note announcing a stop that does not come");
}

#[test]
fn host_notes_off_adds_no_advice_but_keeps_the_stops() {
    use crate::harness_rules::Family;
    // The quiet delivery still happens (a stop rule), without the note before it.
    let ws = MemWs::with(&[]);
    ws.results.lock().unwrap().insert("node_check".into(), json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}));
    ws.results.lock().unwrap().insert("node_test".into(), jest_passed());
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "Tests:       20 passed, 20 total\n", "stderr": ""}));
    let replies = board_games_replay();
    let count = replies.len();
    let cancel = Flag::default();
    let chat = Script::new(replies);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let mut board_games = contract("node");
    board_games["request"] = s(BOARD_GAMES_REQUEST);
    let job = tool_job(board_games);
    with_rules(&job, rules_without(Family::HostNotes));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(count as i64);
    block(job.run_tool_loop(&h)).unwrap();
    assert!(job.history().iter().any(|r| r["phase"] == "checks_passed_quiet"), "the stop rule still delivers");
    let seen = chat.seen.lock().unwrap().clone();
    assert!(!seen.iter().any(|m| m.to_string().contains("Every check you ran passed")), "no note");

    // Turns left: on, the note comes when 10 are left; off, never. The no-progress warning likewise.
    let reads = || (0..12).map(|i| turn(vec![call("run_command", json!({"command": format!("echo {i}")}))])).collect::<Vec<_>>();
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let (_, seen, _) = run_with(crate::harness_rules::Rules::ALL_ON, &ws, reads());
    assert!(seen.iter().any(|m| m.to_string().contains("turns are left")), "on: told");
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let (_, seen, _) = run_with(rules_without(Family::HostNotes), &ws, reads());
    assert!(!seen.iter().any(|m| m.to_string().contains("turns are left")), "off: not told");

    // Failed checks: `reflect` every third failure, `same_failure` on an identical output.
    let failing = |rules| {
        let ws = MemWs::with(&[("main.py", "print(1)\n")]);
        ws.results.lock().unwrap().insert("python_test".into(), json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": "AssertionError: 1 != 2\n"}));
        let replies: Vec<Value> = (0..4).flat_map(|i| [
            turn(vec![call("write_file", json!({"path": "app.py", "content": format!("print({i})\n")}))]),
            turn(vec![call("run_check", json!({"profile": "python_test", "path": ""}))]),
        ]).collect();
        run_with(rules, &ws, replies).1
    };
    let on = failing(crate::harness_rules::Rules::ALL_ON);
    assert!(on.iter().any(|m| m.to_string().contains("Stop editing for one turn")), "on: reflect");
    assert!(on.iter().any(|m| m.to_string().contains("Same failure as your run")), "on: same_failure");
    let off = failing(rules_without(Family::HostNotes));
    assert!(!off.iter().any(|m| m.to_string().contains("Stop editing for one turn")), "off: no reflect");
    assert!(!off.iter().any(|m| m.to_string().contains("Same failure as your run")), "off: no same_failure");
}

#[test]
fn plan_reminders_off_never_shows_the_plan_again_nor_asks_for_one() {
    use crate::harness_rules::Family;
    let replies = || {
        let mut turns = vec![turn(vec![call("update_plan", json!({"steps": [{"step": "write", "status": "doing"}, {"step": "run", "status": "todo"}]}))])];
        turns.extend((0..5).map(|i| turn(vec![call("run_command", json!({"command": format!("echo {i}")}))])));
        turns
    };
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let (_, seen, _) = run_with(crate::harness_rules::Rules::ALL_ON, &ws, replies());
    assert!(seen.iter().any(|m| m.to_string().contains("plan_reminder")), "on: reminded");
    assert!(first_system(&seen).contains("Plan first"));
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let (_, seen, _) = run_with(rules_without(Family::PlanReminders), &ws, replies());
    assert!(!seen.iter().any(|m| m.to_string().contains("plan_reminder")), "off: never reminded");
    assert!(!first_system(&seen).contains("Plan first"), "off: the opening does not ask for a plan");
    assert!(first_system(&seen).contains("0. Read the skills"), "off: the rest of the line stays");
}

#[test]
fn opening_cases_off_sends_the_opening_without_its_case_sentences() {
    use crate::harness_rules::Family;
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let (_, on, _) = run_with(crate::harness_rules::Rules::ALL_ON, &ws, vec![turn(vec![])]);
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let (_, off, _) = run_with(rules_without(Family::OpeningCases), &ws, vec![turn(vec![])]);
    let (on, off) = (first_system(&on), first_system(&off));
    for sentence in crate::harness_rules::OPENING_CASES {
        // «Passing runs are enough» is read only with the self-check switch off (on by default,
        // 2026-12-10); in its place the job reads the self-check sentence, its own switch.
        let read = if sentence == crate::self_check::PASSING && crate::self_check::from_env() { crate::self_check::CHECKED } else { sentence };
        assert!(on.contains(read), "on: {read:?}");
        assert!(!off.contains(sentence), "off: {sentence:?}");
    }
    assert!(off.contains("5. Make at most") && on.contains("6. Make at most"));
    assert!(off.contains("Plan first") && off.contains("is refused at first"), "other families' sentences stay");
}

#[test]
fn rework_off_never_sends_a_finish_back() {
    use crate::harness_rules::Family;
    let job = tool_job(contract("python"));
    job.init_tool_loop(4);
    assert!(job.rework_allowed(1, "mandatory_checks", "SyntaxError line 3", true), "on: one rework");
    let job = tool_job(contract("python"));
    with_rules(&job, rules_without(Family::Rework));
    job.init_tool_loop(4);
    assert!(!job.rework_allowed(1, "mandatory_checks", "SyntaxError line 3", true), "off: none");
    assert!(job.history().iter().any(|r| r["phase"] == "rework_declined" && r["why"] == "rule_off"), "{:?}", job.history());
}

#[test]
fn all_off_from_the_environment_value_turns_every_family_off() {
    let rules = crate::harness_rules::Rules::from_env_value(Some("all")).unwrap();
    for family in crate::harness_rules::Family::ALL {
        assert!(!rules.on(family), "{family:?}");
    }
}



#[test]
fn refused_long_write_keeps_creation_available_for_unrelated_files() {
    use crate::harness_rules::{Family, Rules};
    let long: String = (1..=400).map(|i| format!("const line{i} = {i};\n")).collect();
    for (rules, source, refused) in [
        (Rules::ALL_ON, long.as_str(), true),
        (rules_without(Family::EditRefusals), long.as_str(), false),
        (Rules::ALL_ON, "const line7 = 7;\n", false),
    ] {
        let ws = MemWs::with(&[("app.js", source)]);
        let cancel = Flag::default();
        let chat = Script::new(vec![
            turn(vec![call("write_file", json!({"path":"app.js","content":source.replace("= 7;", "= 70;")}))]),
            turn(vec![call("write_file", json!({"path":"more.js","content":"const ok = true;\n"}))]),
            turn(vec![call("apply_edit", json!({"path":"app.js","old":"const line7 = 7;","new":"const line7 = 71;"}))]),
        ]);
        let h = host(&ws, &cancel, Some(&chat), None, None);
        let job = tool_job(contract("node"));
        with_rules(&job, rules);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(3);
        block(job.run_tool_loop(&h)).unwrap();
        let menus = chat.tools.lock().unwrap();
        let offered = |i: usize, tool: &str| tool_names(&menus[i]).iter().any(|name| name == tool);
        assert!(offered(0, "write_file"));
        assert!(offered(1, "apply_edit") && offered(1, "read_file"));
        assert!(offered(1, "write_file"), "a refusal on app.js must not hide creation of more.js");
        assert_eq!(h.workspace.read_file(&s("more.js")).unwrap(), s("const ok = true;\n"));
        assert!(offered(2, "write_file"));
        if refused {
            assert_eq!(h.workspace.read_file(&s("app.js")).unwrap(), s(&source.replace("= 7;", "= 71;")));
        }
    }
}

/// Distinct shell reads used to reset idle_turns indefinitely on an unchanged project.
#[test]
fn inspection_streak_guides_an_edit_without_blocking_other_work() {
    use crate::harness_rules::{Family, Rules};
    let read = |i| turn(vec![call("run_command", json!({"command": format!("sed -n '{i}p' main.py")}))]);
    let reads = || (1..=7).map(read).collect::<Vec<_>>();
    let ws = || MemWs::with(&[("main.py", "print(1)\n")]);
    let (_, seen, history) = run_with(Rules::ALL_ON, &ws(), reads());
    assert_eq!(seen.len(), 7);
    assert!(seen[6].to_string().contains("inspection turns"), "six distinct reads should surface the lack of edits");
    assert_eq!(history.iter().filter(|r| r["phase"] == "inspection_streak").count(), 1);
    assert!(!history.iter().any(|r| r["phase"] == "no_progress"));
    let (_, seen, _) = run_with(rules_without(Family::HostNotes), &ws(), reads());
    assert!(!seen[6].to_string().contains("inspection turns"));
    for action in [
        call("write_file", json!({"path":"second.py", "content":"print(2)\n"})),
        call("run_command", json!({"command":"python3 main.py"})),
    ] {
        let mut replies = reads();
        replies[4] = turn(vec![action]);
        let (_, seen, _) = run_with(Rules::ALL_ON, &ws(), replies);
        assert!(!seen[6].to_string().contains("inspection turns"));
    }

    let ws = ws();
    *ws.shell.lock().unwrap() = Some(json!({"ok":true,"exit_code":0,"stdout":"1\n","stderr":""}));
    let cancel = Flag::default();
    let chat = Script::new(reads());
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let mut terms = contract("python");
    terms["source_readonly"] = json!(true);
    let job = tool_job(terms);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(7);
    block(job.run_tool_loop(&h)).unwrap();
    assert!(!chat.seen.lock().unwrap().iter().any(|v| v.to_string().contains("inspection turns")));
}
