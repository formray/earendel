// The self-check instruction (founder 2026-12-10: Hermes's habit, on by default): the job uses what it
// built as the person will, compares, fixes and uses it again; off, the opening is today's byte for byte.


fn self_check_opening(level: &str, shell: bool, self_check: bool, rules: crate::harness_rules::Rules) -> String {
    let ws = MemWs::with(&[]);
    *ws.level.lock().unwrap() = level.to_string();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut c = contract("python");
    c["request"] = s("Write a Python script that totals a column of a CSV file.");
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    {
        let mut a = job.attrs.lock().unwrap();
        a.self_check = self_check;
        a.rules = rules;
        a.shell = shell;
    }
    job.init_tool_loop(80);
    job.opening(&h).unwrap()[0]["content"].as_str().unwrap().to_string()
}

#[test]
fn on_by_default_the_job_is_told_to_use_compare_fix_and_use_again() {
    assert!(crate::self_check::from_env() || std::env::var(crate::self_check::SWITCH).is_ok(), "on by default");
    assert_eq!(crate::self_check::PASSING, crate::harness_rules::OPENING_CASES[3], "it replaces the sentence that said passing runs are enough");
    for level in ["open", "protected", "strict", "ask"] {
        let on = self_check_opening(level, true, true, crate::harness_rules::Rules::ALL_ON);
        let finishing = on.split("<finishing>").nth(1).unwrap();
        assert!(finishing.contains(crate::self_check::CHECKED) && !on.contains("Passing runs are enough"), "{level}: {finishing}");
        // Off, the opening is what it was before the switch, byte for byte.
        let off = self_check_opening(level, true, false, crate::harness_rules::Rules::ALL_ON);
        assert_eq!(off, on.replace(crate::self_check::CHECKED, crate::self_check::PASSING), "{level}");
        assert!(on.len() <= off.len(), "{level}: never longer than the sentence it replaces");
    }
}

/// Both this switch and «Frasi nate da casi singoli» (OpeningCases) act on the same sentence: each of
/// the four combinations reads one clear text.
#[test]
fn the_four_combinations_with_the_single_case_sentences() {
    let no_cases = crate::harness_rules::Rules::ALL_ON.with(crate::harness_rules::Family::OpeningCases, false);
    let on_cases = self_check_opening("open", true, true, crate::harness_rules::Rules::ALL_ON);
    let on_no_cases = self_check_opening("open", true, true, no_cases);
    let off_cases = self_check_opening("open", true, false, crate::harness_rules::Rules::ALL_ON);
    let off_no_cases = self_check_opening("open", true, false, no_cases);
    assert!(on_cases.contains(crate::self_check::CHECKED) && on_no_cases.contains(crate::self_check::CHECKED), "the self-check is its own switch");
    assert!(off_cases.contains(crate::self_check::PASSING));
    assert!(!off_no_cases.contains(crate::self_check::PASSING) && !off_no_cases.contains(crate::self_check::CHECKED), "both off: neither sentence");
    assert!(!on_no_cases.contains("character by\n   character"), "the other single-case sentences still go");
}

/// The job without a terminal (no run_command) keeps its own opening: it cannot run what it built.
#[test]
fn the_job_without_a_terminal_is_not_told_to_run_it() {
    let on = self_check_opening("open", false, true, crate::harness_rules::Rules::ALL_ON);
    let off = self_check_opening("open", false, false, crate::harness_rules::Rules::ALL_ON);
    assert_eq!(on, off);
    assert!(!on.contains(crate::self_check::CHECKED));
}

/// Founder 2026-12-10 (answer A): with the self-check on, a turn that uses the page or the window
/// (check_web, use_app) is not a quiet turn, so the host does not deliver in the middle of the loop
/// it asks for; off, the board-games rule delivers after the quiet turns as before.
#[test]
fn using_the_page_is_not_a_quiet_turn_while_the_self_check_is_on() {
    let replay = || {
        // The board-games job up to its last edit (turn 10), then only turns that use the page.
        let mut turns = board_games_replay();
        let edit = turns.iter().position(|t| t.to_string().contains("apply_edit")).unwrap();
        turns.truncate(edit + 1);
        for i in 0..6 {
            turns.push(turn(vec![call("check_web", json!({"path": "index.html", "steps": [{"action": "click", "target": format!("Page {i}")}]}))]));
        }
        turns
    };
    for on in [true, false] {
        let ws = MemWs::with(&[]);
        ws.results.lock().unwrap().insert("node_check".into(), json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}));
        ws.results.lock().unwrap().insert("node_test".into(), jest_passed());
        *ws.web.lock().unwrap() = Some(json!({"ok": true, "reason": null, "text": "Games", "console": [], "steps": []}));
        *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "Tests:       20 passed, 20 total\n", "stderr": ""}));
        let replies = replay();
        let count = replies.len();
        let cancel = Flag::default();
        let chat = Script::new(replies);
        let h = host(&ws, &cancel, Some(&chat), None, None);
        let mut c = contract("node");
        c["request"] = s(BOARD_GAMES_REQUEST);
        let job = tool_job(c);
        block(job.init(&h, Value::Null)).unwrap();
        job.attrs.lock().unwrap().self_check = on;
        job.init_tool_loop(count as i64);
        let _ = block(job.run_tool_loop(&h)).unwrap();
        let quiet = job.history().iter().any(|r| r["phase"] == "checks_passed_quiet");
        assert_eq!(quiet, !on, "self_check {on}: quiet delivery {quiet}");
        let told = chat.seen.lock().unwrap().iter().any(|m| m.to_string().contains("Every check you ran passed"));
        assert_eq!(told, !on, "self_check {on}: told to finish while using the page");
    }
}
