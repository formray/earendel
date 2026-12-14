/// collaudo-02b1e52a n1 (2026-11-26): the backup script worked from minute 4, the job ran its 80 turns
/// without a finish the host took, and ended «failed» with the working script in the folder. At the
/// turn limit the host delivers what is there with the facts of what ran (a failing check is a fact,
/// never a rework) and says it stopped at the limit.
#[test]
fn a_job_at_its_turn_limit_delivers_the_files_with_the_facts() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let checks = Fixed { value: json!([{"profile": "python_test", "path": "tests"}]) };
    let failing = Fixed { value: json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": "AssertionError: 1 != 2"}) };
    let chat = Script::new(vec![turn(vec![call("write_file", json!({"path": "main.py", "content": "print(2)\n"}))]), turn(vec![call("list_files", json!({}))])]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &failing);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "delivered, not failed: {}", result["reason"]);
    let first = crate::developer_checker::headline("", &Value::Null, &result["acceptance"]).unwrap();
    assert!(first.contains("limite dei turni"), "the delivery says first that it stopped at the limit: {first}");
    assert_eq!(result["acceptance"]["state"], json!("facts"), "the chat prints facts for this state only");
    let facts = crate::developer_checker::facts_lines(py::list(&result["acceptance"]["facts"])).join("\n");
    assert!(facts.contains("test del progetto: uscita 1"), "the failing check is among the facts: {facts} {:?}", result["history"]);
}

/// rc.20 game job (2026-12-13, journal 20261213T012031027Z-41b4f3b5): at the step limit the job's own
/// background command was still running, every final check answered `workspace_busy` in the same
/// millisecond, the command was killed only after them, and the job ended «failed / turn_limit» with the
/// game in the folder. The limit pass ends the job's commands first, as `finish` does, so the checks run
/// on a quiet workspace and the files go out with what really ran.
#[test]
fn a_job_at_its_turn_limit_ends_its_background_command_before_the_final_checks() {
    let temp = std::env::temp_dir().join(format!("earendel-limit-background-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp);
    let config = earendel_sandbox::workspace::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let ws = crate::job_runner::RustWs::open_at(&temp, &config, None, Default::default(), "open").unwrap();
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "main.py", "content": "print(2)\n"}))]),
        turn(vec![call("run_command", json!({"command": "sleep 60", "background": "true"}))]),
    ]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    let started = std::time::Instant::now();
    let result = block(job.run_tool_loop(&h)).unwrap();
    job.stop_background(&h);
    let _ = std::fs::remove_dir_all(&temp);
    assert!(started.elapsed() < std::time::Duration::from_secs(30), "the job waited for its own command to end");
    assert_eq!(result["ok"], json!(true), "delivered at the limit, not failed: {} {:?}", result["reason"], result["history"]);
    let first = crate::developer_checker::headline("", &Value::Null, &result["acceptance"]).unwrap();
    assert!(first.contains("limite dei turni"), "the delivery says first that it stopped at the limit: {first}");
    assert!(!result.to_string().contains("workspace_busy"), "the final checks ran beside the job's own command: {}", result["acceptance"]);
}

/// The quiet-turns delivery (checks green, turns that change no file) runs the same final checks: a server the
/// job started in the background must not leave them all `workspace_busy` and the job without its delivery
/// (the model's own finish stops it first too).
#[test]
fn quiet_turns_after_green_checks_end_the_background_command_before_delivering() {
    let temp = std::env::temp_dir().join(format!("earendel-quiet-background-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp);
    let config = earendel_sandbox::workspace::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let ws = crate::job_runner::RustWs::open_at(&temp, &config, None, Default::default(), "open").unwrap();
    let cancel = Flag::default();
    let mut replies = vec![
        turn(vec![call("write_file", json!({"path": "main.py", "content": "print(2)\n"}))]),
        turn(vec![call("run_check", json!({"profile": "python_check", "path": "main.py"}))]),
        turn(vec![call("run_command", json!({"command": "sleep 60", "background": "true"}))]),
    ];
    // Distinct reads, so no call is refused as a repeat: only the quiet-turn rule ends the job here.
    for (name, args) in [("list_files", json!({})), ("read_file", json!({"path": "main.py"})), ("search_files", json!({"pattern": "print"})),
        ("list_files", json!({"path": "."})), ("read_file", json!({"path": "main.py", "page": "1"}))] {
        replies.push(turn(vec![call(name, args)]));
    }
    let count = replies.len() as i64;
    let chat = Script::new(replies);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(count + 5);
    let result = block(job.run_tool_loop(&h)).unwrap();
    job.stop_background(&h);
    let _ = std::fs::remove_dir_all(&temp);
    let history = job.history();
    assert!(history.iter().any(|r| r["phase"] == "checks_passed_quiet"), "the quiet turns were counted: {history:?}");
    assert_eq!(result["ok"], json!(true), "delivered after the quiet turns: {} {history:?}", result["reason"]);
    let passes: Vec<&Value> = history.iter().filter(|r| r["phase"] == "limit_finish").collect();
    assert_eq!(result["acceptance"]["limit"], json!("checks_passed_quiet"), "delivered by the quiet turns, not at a later limit: {passes:?}");
    assert!(!result.to_string().contains("workspace_busy"), "{}", result["acceptance"]);
}

/// The same at the time limit: the job keeps a reserve before its deadline for the final pass, so a
/// job whose turns used up its time delivers its files with the facts instead of «developer_deadline».
#[test]
fn a_job_at_its_time_limit_delivers_the_files_with_the_facts() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let turns = (0..40).map(|i| turn(vec![call("update_plan", json!({"steps": [{"step": format!("Step {i}"), "status": "doing"}]}))])).collect();
    let mut chat = Script::new(turns);
    chat.delay = Some(0.5);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(50);
    job.with_state(|st| st.deadline = monotonic() + 6.0);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "delivered, not failed: {}", result["reason"]);
    let first = crate::developer_checker::headline("", &Value::Null, &result["acceptance"]).unwrap();
    assert!(first.contains("limite di tempo"), "the delivery says first that it stopped at the limit: {first}");
}

/// collaudo-f72833bb e5 (2026-11-26): `finish` refused eight times for `summary_too_long`, each refusal
/// after 17-27 s of generation for a new summary. A summary over the limit is cut by the host, and
/// the delivery goes on.
#[test]
fn a_summary_over_the_limit_is_cut_not_refused() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let long = "word ".repeat(crate::developer_tools::SUMMARY_MAX_CHARS);
    let (refusal, done) = block(job.finish(&h, &s(&long), 1)).unwrap();
    assert!(done.as_ref().is_some_and(|d| d["ok"] == json!(true)), "delivered: {refusal:?}");
    let kept = job.with_state(|st| py::str_of(&st.tl.finish_summary));
    assert!(kept.chars().count() <= crate::developer_tools::SUMMARY_MAX_CHARS && kept.starts_with("word word"), "{}", kept.len());
}

/// e5 again: four `source_creation_required` refusals with no word on what to do. The refusal says to
/// write the program's files first, and after [`crate::tool_loop::SOURCE_REFUSALS`] the job ends with
/// the reason the chat explains («no source was written»), instead of looping to the turn limit.
#[test]
fn finish_without_source_says_what_to_do_and_is_bounded() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let (first, _) = block(job.finish(&h, &s("Done."), 1)).unwrap();
    let first = first.unwrap();
    assert_eq!(first["reason"], json!("source_creation_required"));
    assert!(py::str_of(&first["detail"]).contains("write_file"), "{first}");
    let mut last = None;
    for turn in 2..=crate::tool_loop::SOURCE_REFUSALS as i64 {
        last = block(job.finish(&h, &s("Done."), turn)).unwrap().1;
    }
    let stop = last.expect("the job stops after the bound");
    assert_eq!(stop["ok"], json!(false));
    assert_eq!(stop["reason"], json!("correction_limit"));
    assert!(job.history().iter().any(|r| r["phase"] == "source" && r["reason"] == "source_creation_required"));
}

/// A media request's opening says the host checks the file at finish: a finish with no picture,
/// sound or video made (the script never ran, or wrote nothing) is refused once with what to do, and
/// a finish once the file is there goes on to the checks. Other requests are not asked for one.
#[test]
fn a_media_request_finishes_only_once_its_file_exists() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut c = contract("python");
    c["request"] = json!("Make a JPEG chart of these numbers: Jan 12, Feb 18, Mar 9, Apr 22.");
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let (refused, _) = block(job.finish(&h, &s("Done: chart.jpg."), 1)).unwrap();
    let refused = refused.expect("refused without the file");
    assert_eq!(refused["reason"], json!("media_file_required"), "{refused}");
    assert!(py::str_of(&refused["detail"]).contains("run_command"), "{refused}");
    ws.files.lock().unwrap().insert("chart.jpg".into(), "\u{ff}JPEG".into());
    let (after, _) = block(job.finish(&h, &s("Done: chart.jpg."), 2)).unwrap();
    assert!(after.as_ref().is_none_or(|r| r["reason"] != json!("media_file_required")), "{after:?}");

    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let (other, _) = block(job.finish(&h, &s("Done."), 1)).unwrap();
    assert!(other.as_ref().is_none_or(|r| r["reason"] != json!("media_file_required")), "{other:?}");
}

/// collaudo-f72833bb e5: 39 identical `update_plan` calls answered `repeated_call`, which reads as an
/// error to fix by calling again. An unchanged plan is answered as unchanged, with the next step to do.
#[test]
fn an_unchanged_plan_is_not_an_error() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let steps = json!({"steps": [{"step": "Write main.py", "status": "doing"}]});
    let chat = Script::new(vec![turn(vec![call("update_plan", steps.clone())]), turn(vec![call("update_plan", steps)]), turn(vec![])]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap();
    let answer = tool_results(&seen[2])[1].clone();
    assert_eq!(answer["ok"], json!(true), "{answer}");
    assert_eq!(answer["unchanged"], json!(true), "{answer}");
}

/// collaudo-f72833bb e4: the same `run_command` refused as `repeated_call` 62 times in a row, then
/// the job went on. Turns that change nothing are bounded: the model is told two turns before, and
/// after [`crate::tool_loop::NO_PROGRESS_TURNS`] the files are delivered as they are, with the facts.
#[test]
fn turns_that_change_nothing_end_in_a_delivery() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let chat = Script::new(vec![turn(vec![call("read_file", json!({"path": "main.py"}))]); 40]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(40);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "delivered: {}", result["reason"]);
    let asked = chat.seen.lock().unwrap().len();
    assert!(asked <= crate::tool_loop::NO_PROGRESS_TURNS + 1, "ended after the bound, not at the turn limit: {asked} turns");
    let warned = chat.seen.lock().unwrap().iter().any(|m| m.to_string().contains("After two more such turns"));
    assert!(warned, "the model was told before the end");
    let first = crate::developer_checker::headline("", &Value::Null, &result["acceptance"]).unwrap();
    assert!(first.contains("rifiutate o ripetute di fila"), "{first}");
}

const BOARD_GAMES_REQUEST: &str = "Set up a small Node service with Express where friends can lend each other board games: add a game, lend it to someone, give it back, and list who has what. Write jest tests that call the real routes.";

/// The jest output the node checks gave in job 20261129T221332791Z-fab8adc4 (both passed, turns 25-26).
fn jest_passed() -> Value {
    json!({"ok": true, "exit_code": 0, "stdout": "ℹ tests 20\nℹ fail 0\n",
           "stderr": "PASS tests/games.spec.js\nTest Suites: 1 passed, 1 total\nTests:       20 passed, 20 total\nRan all test suites.\n"})
}

/// The board-games job (2026-11-29, Inkling 2 Mini, 20261129T221332791Z-fab8adc4) from its first write:
/// four files, three own runs, run_check node_check and node_test both passed (turns 25-26), one edit of
/// the tests (27), then only commands that ran and exited 0, each different (jest again, curl against
/// the server, the port handling, `node main.js` in the foreground). Every one counted as progress, so
/// the no-progress bound never moved, `finish` was never called and the job went on until the person
/// stopped it. Here the replies go on to turn 30.
fn board_games_replay() -> Vec<Value> {
    let mut turns = vec![
        turn(vec![call("write_file", json!({"path": "main.js", "content": "const express = require('express');\nconst app = express();\napp.use(express.json());\nconst games = [];\napp.get('/games', (req, res) => res.json(games));\nmodule.exports = app;\n"}))]),
        turn(vec![call("write_file", json!({"path": "package.json", "content": "{\"name\": \"board-games\", \"scripts\": {\"test\": \"jest\"}}\n"}))]),
        turn(vec![call("write_file", json!({"path": "tests/games.spec.js", "content": "const app = require('../main.js');\nafterAll(() => {});\ntest('lists games', async () => {});\n"}))]),
        turn(vec![call("write_file", json!({"path": "tests/server.test.js", "content": "test('server starts', () => {});\n"}))]),
        turn(vec![call("run_command", json!({"command": "rm -rf build/probe build/probe2 && node --check main.js && echo \"syntax ok\""}))]),
        turn(vec![call("run_command", json!({"command": "npx jest 2>&1 | tail -40"}))]),
        turn(vec![call("run_command", json!({"command": "jest 2>&1 | tail -8; echo \"=== node --test ===\"; node --test tests/ 2>&1 | tail -15"}))]),
        turn(vec![
            call("update_plan", json!({"steps": [{"step": "Run checks (node_check, jest, node_test) and fix issues", "status": "doing"},
                                                  {"step": "Run the service as the user would and verify end-to-end", "status": "todo"}]})),
            call("run_check", json!({"profile": "node_check", "path": "main.js"})),
        ]),
        turn(vec![call("run_check", json!({"profile": "node_test"}))]),
        turn(vec![call("apply_edit", json!({"path": "tests/games.spec.js", "old": "afterAll(() => {});", "new": "afterAll(() => { /* close the server */ });"}))]),
        turn(vec![call("run_command", json!({"command": "jest 2>&1 | tail -10"}))]),
        turn(vec![call("run_command", json!({"command": "PORT=$(echo \"$EARENDEL_TEST_PORTS\" | cut -d, -f1)\nnode main.js $PORT > build/server.log 2>&1 &\ncurl -s 127.0.0.1:$PORT/games"}))]),
        turn(vec![call("run_command", json!({"command": "node main.js not-a-port 2>&1; echo \"exit=$?\""}))]),
        turn(vec![call("run_command", json!({"command": "PORT=$PORT node main.js > build/envport.log 2>&1 &\ncat build/envport.log"}))]),
        turn(vec![call("run_command", json!({"command": "node main.js 2>&1; echo \"exit=$?\""}))]),
    ];
    for i in 0..15 {
        turns.push(turn(vec![call("run_command", json!({"command": format!("curl -s 127.0.0.1:$PORT/games?page={i}")}))]));
    }
    turns
}

fn board_games_job(ws: &MemWs, replies: Vec<Value>) -> (Value, Vec<Value>, Vec<Value>) {
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "Tests:       20 passed, 20 total\n", "stderr": ""}));
    let count = replies.len();
    let cancel = Flag::default();
    let chat = Script::new(replies);
    let h = host(ws, &cancel, Some(&chat), None, None);
    let mut board_games = contract("node");
    board_games["request"] = s(BOARD_GAMES_REQUEST);
    let job = tool_job(board_games);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(count as i64);
    let result = block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap().clone();
    (result, seen, job.history())
}

/// The board-games job: once the checks pass and the model's next turns change no file, the host
/// delivers the files with the facts of what ran, instead of letting distinct commands that exit 0
/// keep the job going. The model is told at the first such turn that it can call finish.
#[test]
fn checks_passed_and_turns_that_change_no_file_end_in_a_delivery() {
    let ws = MemWs::with(&[]);
    ws.results.lock().unwrap().insert("node_check".into(), json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}));
    ws.results.lock().unwrap().insert("node_test".into(), jest_passed());
    let (result, seen, history) = board_games_job(&ws, board_games_replay());
    assert_eq!(result["ok"], json!(true), "delivered: {}", result["reason"]);
    // Turns 1-9 write and check, turn 10 edits, then QUIET_TURNS_AFTER_PASS turns change no file.
    let expected = 10 + crate::tool_loop::QUIET_TURNS_AFTER_PASS;
    assert_eq!(seen.len(), expected, "delivered after the quiet turns, not at the turn limit");
    assert!(history.iter().any(|r| r["phase"] == "checks_passed_quiet"), "the history says why it stopped");
    assert!(history.iter().any(|r| r["phase"] == "check" && r["origin"] == "finish"), "the delivery ran the checks on the files as they are");
    // node_test first ran at turn 9 and turn 10 edited: turn 11 is the first that changed no file
    // with both profiles the finish runs passed, and the note rides on its result (request 12).
    let told = seen[11].to_string();
    assert!(told.contains("Every check you ran passed") && told.contains("call finish"), "told at the first quiet turn: {told}");
    assert_eq!(seen.iter().filter(|m| m.to_string().contains("Every check you ran passed")).count(), 3, "told once, kept in the later requests");
    let first = earendel_i18n::in_english(|| crate::developer_checker::headline("", &Value::Null, &result["acceptance"]).unwrap());
    // A delivery like any other (live 2026-11-30, G3); why it stopped stays in its acceptance, for the details.
    assert!(first.starts_with("Done."), "{first}");
    assert_eq!(result["acceptance"]["limit"], json!("checks_passed_quiet"));
}

/// The same rule never ends a job that has not written its program (turns 1-17 of the board-games job
/// probed the Mac with commands only), nor one whose last check failed.
#[test]
fn quiet_turns_end_a_job_only_after_its_program_is_written_and_its_checks_pass() {
    let probes: Vec<Value> = (0..12).map(|i| turn(vec![call("run_command", json!({"command": format!("ls build/node_modules | head -{i}")}))])).collect();
    let ws = MemWs::with(&[]);
    let (_, seen, history) = board_games_job(&ws, probes);
    assert_eq!(seen.len(), 12, "commands before any file are not cut");
    assert!(!history.iter().any(|r| r["phase"] == "checks_passed_quiet"));

    // One syntax check of one file is not the project's tests: install, list and read turns after it
    // (turns 10-17 of the same journal came before any file only by chance) are not cut.
    let mut half: Vec<Value> = vec![
        turn(vec![call("write_file", json!({"path": "main.js", "content": "const express = require('express');\n"}))]),
        turn(vec![call("run_check", json!({"profile": "node_check", "path": "main.js"}))]),
    ];
    half.extend((0..10).map(|i| turn(vec![call("run_command", json!({"command": format!("npm ls --prefix build | head -{i}")}))])));
    let ws = MemWs::with(&[]);
    ws.results.lock().unwrap().insert("node_check".into(), json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}));
    let (_, seen, history) = board_games_job(&ws, half);
    assert_eq!(seen.len(), 12, "a half-written program with only a syntax check is not delivered");
    assert!(!history.iter().any(|r| r["phase"] == "checks_passed_quiet"));

    let ws = MemWs::with(&[]);
    ws.results.lock().unwrap().insert("node_check".into(), json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}));
    ws.results.lock().unwrap().insert("node_test".into(), json!({"ok": false, "exit_code": 1, "stdout": "ℹ tests 20\nℹ fail 3\n", "stderr": "Tests:       3 failed, 17 passed, 20 total\n"}));
    let replies = board_games_replay();
    let count = replies.len();
    let (_, seen, history) = board_games_job(&ws, replies);
    assert!(!history.iter().any(|r| r["phase"] == "checks_passed_quiet"), "a failed check is not a passed one");
    assert!(seen.len() > 10 + crate::tool_loop::QUIET_TURNS_AFTER_PASS, "not ended by this rule: {} of {count}", seen.len());
}

/// When the delivery at quiet turns gives nothing (here no source has content), the job goes on as
/// before, not as one stopped at a limit: the limit is cleared and the quiet turns count again.
#[test]
fn quiet_turns_that_deliver_nothing_leave_the_job_going() {
    let mut replies = vec![
        turn(vec![call("write_file", json!({"path": "main.js", "content": "\n"}))]),
        turn(vec![call("run_check", json!({"profile": "node_check", "path": "main.js"}))]),
        turn(vec![call("run_check", json!({"profile": "node_test"}))]),
    ];
    replies.extend((0..10).map(|i| turn(vec![call("run_command", json!({"command": format!("cat main.js | head -{i}")}))])));
    let ws = MemWs::with(&[]);
    ws.results.lock().unwrap().insert("node_check".into(), json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}));
    ws.results.lock().unwrap().insert("node_test".into(), jest_passed());
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "\n", "stderr": ""}));
    let cancel = Flag::default();
    let chat = Script::new(replies);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let mut board_games = contract("node");
    board_games["request"] = s(BOARD_GAMES_REQUEST);
    let job = tool_job(board_games);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    let _ = block(job.run_tool_loop(&h));
    let quiet: Vec<Value> = job.history().iter().filter(|r| r["phase"] == "checks_passed_quiet").map(|r| r["step"].clone()).collect();
    assert_eq!(quiet, vec![json!(7), json!(11)], "counted again after the empty delivery: {quiet:?}");
    job.with_state(|st| assert!(!py::truthy(&st.tl.finish_summary), "no host sentence kept from a delivery that did not happen"));
    assert_eq!(chat.seen.lock().unwrap().len(), 12, "the job went on to its turn limit");
}

/// Turns 1-17 of the board-games job (20261129T221332791Z-fab8adc4, 54 minutes) wrote no file: they
/// asked node and npm for their versions (`node --version; npm --version`), looked for MANIFEST.md, then
/// parsed manifest.json three times to find express and jest, asked jest for its version, and thought
/// 7.5 minutes and ran two experiments on what `node --test` does with jest files. The opening now
/// carries those facts: the tools with their versions, the mirror's packages the request names and
/// where the list is, and what node_test runs.
#[test]
fn the_opening_carries_what_the_first_turns_probed_for() {
    let dir = std::env::temp_dir().join(format!("earendel-opening-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("manifest.json");
    std::fs::write(&manifest, json!({"npm": [{"name": "@jest/core", "version": "30.5.2", "ok": true}, {"name": "express", "version": "5.3.0", "ok": true},
        {"name": "jest", "version": "30.5.2", "ok": true}, {"name": "supertest", "version": "7.3.2", "ok": true}]}).to_string()).unwrap();
    let ws = MemWs::with(&[]);
    *ws.level.lock().unwrap() = "strict".into(); // about the fenced workspace
    *ws.commands.lock().unwrap() = Some(json!({"commands": {"node": true, "python3": true, "rustc": true, "ffmpeg": false},
        "versions": {"node": "v26.13.1", "npm": "11.20.0", "python3": "Python 3.12.12"},
        "mirror_manifest": manifest.to_string_lossy()}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut board_games = contract("node");
    board_games["request"] = s(BOARD_GAMES_REQUEST);
    let job = tool_job(board_games);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let opening = job.opening(&h).unwrap();
    let text = opening[1]["content"].as_str().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(text.contains("node v26.13.1") && text.contains("npm 11.20.0") && text.contains("python3 Python 3.12.12"), "versions: {text}");
    assert!(text.contains("not installed: ffmpeg"), "{text}");
    assert!(text.contains("express 5.3.0, jest 30.5.2") && !text.contains("supertest"), "the request's packages: {text}");
    assert!(text.contains("$EARENDEL_OFFLINE_PACKAGES/manifest.json"), "where the full list is: {text}");
    assert!(text.contains("node_test runs jest"), "what node_test runs: {text}");
    let rules = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/developer-skills/sandbox-rules.md")).unwrap();
    let row = rules.lines().find(|l| l.starts_with("| `node_test`")).unwrap();
    assert!(row.contains("jest"), "the guide no longer says node_test is only node --test: {row}");
    let packages = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/developer-skills/offline-packages.md")).unwrap();
    assert!(!packages.contains("MANIFEST.md") && packages.contains("manifest.json"), "the guide names the file that exists");
}

/// collaudo ce4ad10e g1: `build/venv/bin/python bakery_analysis.py` failed on a missing library, the
/// library was installed, and the same command was then refused as `repeated_call` thirty times
/// («no file changed since»): the project's files had not changed, but what the command meets had.
/// A command or an install that succeeded in between makes the same call worth running again.
#[test]
fn a_call_runs_again_after_another_command_or_install_succeeded() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "done\n", "stderr": ""}));
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("run_command", json!({"command": "python3 main.py"}))]),
        turn(vec![call("run_command", json!({"command": "python3 main.py"}))]),
        turn(vec![call("run_command", json!({"command": "mkdir -p build/out"}))]),
        turn(vec![call("run_command", json!({"command": "python3 main.py"}))]),
    ]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap();
    assert_eq!(tool_results(&seen[2]).last().unwrap()["reason"], json!("repeated_call"), "at once, the same call is still refused");
    let again = tool_results(&seen[4]).last().unwrap().clone();
    assert_eq!(again["ok"], json!(true), "after another command it runs again: {again}");
    assert_eq!(ws.shells.lock().unwrap().iter().filter(|c| c.contains("main.py")).count(), 2);
}

/// collaudo-02b1e52a n3: three `node_test` runs killed at 120 s. Every test had failed within 8 s, but
/// the server the test file started («Notes service running on port 51358») kept the process open, and
/// the answer said only `exit_code: -9`. A run stopped at its limit says that it never exited, what
/// stayed open and how to end it.
#[test]
fn a_run_stopped_at_its_limit_says_what_stayed_open() {
    let ws = MemWs::with(&[("main.js", "require('http').createServer().listen(3000);\n")]);
    let cancel = Flag::default();
    let killed = Fixed { value: json!({"ok": false, "exit_code": -9, "timed_out": true,
        "stdout": "Notes service running on port 51358\n▶ Notes Service\n  ✖ should create a note (7809.2ms)\n", "stderr": ""}) };
    let chat = Script::new(vec![turn(vec![call("run_check", json!({"profile": "node_test"}))]), turn(vec![])]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.overrides.insert("check".into(), &killed);
    let job = tool_job(contract("node"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap();
    let answer = tool_results(&seen[1]).last().unwrap().clone();
    let note = py::str_of(&answer["still_open"]);
    assert!(note.contains("never exited"), "{answer}");
    assert!(note.contains("Notes service running on port 51358"), "names what stayed open: {note}");
    assert!(note.contains("close") && note.contains("background"), "says how to end it: {note}");
    assert!(crate::tool_loop::still_open_note("✖ adds (1.2ms)\n", false, None).is_none(), "only for a run stopped at its limit");
}

/// collaudo-02b1e52a n2 and every page job in one-model mode: `view_image` was tried, waited 59 s and
/// failed (the vision model cannot load beside the worker). The refusal says not to call it again and
/// what to use instead: check_web's `drawing` for a page, the data for a chart. (The tool list stays the
/// same from turn 1, so the prompt's cached prefix holds; whether it is offered at all is decided at
/// job start, host/src/task_loop/runtime_env.rs.)
#[test]
fn view_image_refusal_says_what_to_use_instead() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    ws.outputs.lock().unwrap().insert("build/chart.png".into(), b"\x89PNG fake".to_vec());
    let cancel = Flag::default();
    let broken = SeeFake { calls: Mutex::new(vec![]), fail: true };
    let chat = Script::new(vec![turn(vec![call("view_image", json!({"path": "build/chart.png"}))]), turn(vec![])]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.vision = Some(&broken);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    block(job.run_tool_loop(&h)).unwrap();
    let refusal = tool_results(&chat.seen.lock().unwrap()[1]).last().unwrap().clone();
    assert_eq!(refusal["reason"], json!("vision_unavailable"));
    assert!(py::str_of(&refusal["detail"]).contains("drawing") && py::str_of(&refusal["detail"]).contains("do not call view_image again"), "{refusal}");
}

/// collaudo-02b1e52a n2 and f72833bb e2: the host's own `leggi_dati.py`, unused by the program, stayed in
/// the delivered project with a «worth a look» note about it. A helper the program does not use is the
/// host's file, not the person's: it is removed at delivery and never noted.
#[test]
fn an_unused_data_helper_is_removed_and_never_noted() {
    let ws = MemWs::with(&[("main.py", "total = sum(float(x) for x in ['1.5', '2'])\nprint(total)\n"), ("leggi_dati.py", "def load_table(path):\n    return [], []\n")]);
    let cancel = Flag::default();
    let checks = Fixed { value: json!([]) };
    let mut h = host(&ws, &cancel, None, None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    job.with_state(|st| st.tl.start_state = Some("before".into()));
    job.with_state(|st| st.tl.data_helper = s("leggi_dati.py"));
    let (tool, done) = block(job.finish(&h, &s("Done."), 1)).unwrap();
    let done = done.unwrap_or_else(|| panic!("refused: {tool:?}"));
    assert!(!ws.files.lock().unwrap().contains_key("leggi_dati.py"), "the unused helper is not delivered");
    assert!(!done["acceptance"]["notes"].to_string().contains("leggi_dati"), "{}", done["acceptance"]["notes"]);
}

/// collaudo-f72833bb e4: «the data saved in a JSON file» in a Python project; the facts said «file
/// output.json: no — missing_static_file», a name nobody asked for. With no file of that format and no
/// name in the request there is no static deliverable to check.
#[test]
fn no_static_file_check_for_a_name_the_host_invented() {
    let mut c = contract("python");
    c["static_format"] = json!("json");
    c["request"] = json!("A command line for my library, with the data saved in a JSON file.");
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(c.clone());
    block(job.init(&h, Value::Null)).unwrap();
    let checks = job.mandatory_checks(&h).unwrap();
    assert!(!checks.iter().any(|c| c["profile"] == "check_static_file"), "{checks:?}");

    let ws = MemWs::with(&[("main.py", "print(1)\n"), ("books.json", "[]")]);
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    let checks = job.mandatory_checks(&h).unwrap();
    assert!(checks.iter().any(|c| c["profile"] == "check_static_file" && c["path"] == "books.json"), "{checks:?}");
}

/// Every refusal says what to send instead (the night's review of tool_loop.rs: these answered with a
/// bare reason, so a model could only guess or call again).
#[test]
fn bare_refusals_say_what_to_send() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let refusals = vec![
        block(job.check_web(&h, &json!([]), &Value::Null)).unwrap(),
        block(job.observe_app(&h, &s("6"), &Value::Null, &Value::Null, &Value::Null, 1)).unwrap(),
        block(job.run_command_with(&h, "python3 main.py", 1, &json!(3), false, true)).unwrap(),
    ];
    for refusal in refusals {
        assert_eq!(refusal["ok"], json!(false), "{refusal}");
        assert!(py::str_of(&refusal["detail"]).len() > 20, "a refusal with nothing to act on: {refusal}");
    }
}

/// The limit pass's own checks can run out of time too (a hung test, a long build; the reserve is at
/// most two minutes). Then the files still go out, with what ran before and a note, never «failed».
#[test]
fn a_limit_pass_whose_checks_run_out_of_time_still_delivers() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let checks = Fixed { value: json!([{"profile": "python_test", "path": "tests"}]) };
    let hung = RaiseTimeout;
    let chat = Script::new(vec![turn(vec![call("list_files", json!({}))])]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &hung);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(1);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "delivered, not failed: {}", result["reason"]);
    let first = crate::developer_checker::headline("", &Value::Null, &result["acceptance"]).unwrap();
    assert!(first.contains("limite dei turni"), "{first}");
    assert!(result["acceptance"]["notes"].to_string().contains("non sono finiti in tempo"), "{}", result["acceptance"]);
}

#[test]
fn restoring_an_alternating_project_warns_before_the_next_probe_and_allows_repair() {
    let a = "fn main() { println!(\"A\"); }\n";
    let b = "fn main() { println!(\"B\"); }\n";
    let c = "fn main() { println!(\"C\"); }\n";
    let write = |content: &str| turn(vec![call("write_file", json!({"path":"main.rs","content":content}))]);
    let check = || turn(vec![call("run_check", json!({"profile":"rust_build","path":"main.rs"}))]);
    let reordered = || turn(vec![call("run_check", json!({"path":"main.rs","profile":"rust_build"}))]);
    let ws = MemWs::with(&[]);
    *ws.pass_when.lock().unwrap() = Some(c.to_string());
    let cancel = Flag::default();
    let chat = Script::new(vec![
        write(a), write(b), check(), write(a), write(b), reordered(), check(),
        write(a), write(b), write(c), check(), turn(vec![call("finish", json!({"summary":"Built."}))]),
    ]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(30);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(ws.files.lock().unwrap()["main.rs"], c);
    let seen = chat.seen.lock().unwrap();
    let marker = "You restored a project version";
    assert!(!seen[4].to_string().contains(marker));
    assert!(seen[5].to_string().contains(marker), "warn before the repeated check is generated");
    let history = job.history();
    let notes: Vec<_> = history.iter().filter(|r| r["phase"] == "restored_check_advice").collect();
    assert_eq!(notes.len(), 1, "same cached probe and alternating pair");
    assert_eq!(notes[0]["of_turn"], 3);
}
