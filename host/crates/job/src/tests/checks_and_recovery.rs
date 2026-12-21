/// The newest tool result the model saw in one request.
fn last_result(messages: &Value) -> Value {
    tool_results(messages).pop().expect("a tool result")
}

/// Diagnostics after a write: the compiler's errors for the written file come back with the
/// write itself (a clean file gets one short line: write_diagnostics::tests); a checker over budget is named, and after
/// two in a row that language is no longer tried in this job.
#[test]
fn a_write_returns_the_compilers_errors_for_that_file() {
    let ws = MemWs::with(&[]);
    ws.diagnose.store(true, Ordering::SeqCst);
    let errors = "/owned-fixture/project/main.rs:2:24: error[E0308]: mismatched types: expected `i32`, found `&str`\nerror: aborting due to 1 previous error\n";
    ws.results.lock().unwrap().insert("diagnose".into(), json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": errors, "timed_out": false, "cancelled": false}));
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "main.rs", "content": "fn main() {\n    let x: i32 = \"a\";\n}\n"}))]),
        turn(vec![call("write_file", json!({"path": "notes.md", "content": "# notes\n"}))]),
    ]);
    let reviewer = Script::new(vec![]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap();
    let written = &last_result(&seen[1]);
    assert_eq!(written["ok"], json!(true));
    assert_eq!(written["diagnostics"]["errors"], json!(1), "{written}");
    assert_eq!(written["diagnostics"]["lines"], json!(["main.rs:2:24: error[E0308]: mismatched types: expected `i32`, found `&str`"]));
    assert_eq!(written["diagnostics"]["tool"], json!("rustc --emit=metadata"));
    // A file no checker reads gets nothing, and nothing runs for it.
    assert!(last_result(&seen[2]).get("diagnostics").is_none(), "{}", last_result(&seen[2]));
    // Only the write ran it (the job's own checks at the end are other profiles).
    let runs: Vec<(String, String)> = ws.runs.lock().unwrap().iter().filter(|r| r.0 == "diagnose").cloned().collect();
    assert_eq!(runs, [("diagnose".to_string(), "main.rs".to_string())]);
}

#[test]
fn a_slow_checker_is_named_then_dropped_for_the_job() {
    let ws = MemWs::with(&[]);
    ws.diagnose.store(true, Ordering::SeqCst);
    ws.results.lock().unwrap().insert("diagnose".into(), json!({"ok": false, "exit_code": null, "stdout": "", "stderr": "", "timed_out": true, "cancelled": false}));
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "a.cpp", "content": "int main() {}\n"}))]),
        turn(vec![call("write_file", json!({"path": "a.cpp", "content": "int main() { return 0; }\n"}))]),
        turn(vec![call("write_file", json!({"path": "a.cpp", "content": "int main() { return 1; }\n"}))]),
    ]);
    let reviewer = Script::new(vec![]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap();
    let skipped: Vec<Value> = (1..=3).map(|i| last_result(&seen[i])["diagnostics"]["skipped"].clone()).collect();
    assert_eq!(skipped, [json!("over_budget"), json!("over_budget"), json!("over_budget_earlier")]);
    assert_eq!(ws.runs.lock().unwrap().iter().filter(|r| r.0 == "diagnose").count(), 2);
}

#[test]
fn diagnostics_stay_off_without_the_profile_or_when_switched_off() {
    for (offered, switch) in [(false, None), (true, Some("off"))] {
        let ws = MemWs::with(&[]);
        ws.diagnose.store(offered, Ordering::SeqCst);
        let cancel = Flag::default();
        let chat = Script::new(vec![turn(vec![call("write_file", json!({"path": "main.py", "content": "print(1)\n"}))])]);
        let reviewer = Script::new(vec![]);
        let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
        let job = tool_job(contract("python"));
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(2);
        let _guard = switch.map(|value| EnvGuard::set(crate::write_diagnostics::SWITCH_ENV, value));
        block(job.run_tool_loop(&h)).unwrap();
        let seen = chat.seen.lock().unwrap();
        assert!(last_result(&seen[1]).get("diagnostics").is_none());
        assert!(ws.runs.lock().unwrap().iter().all(|(profile, _)| profile != "diagnose"));
    }
}

/// Sets an environment variable for one test and restores it.
struct EnvGuard(&'static str, Option<String>);

impl EnvGuard {
    fn set(key: &'static str, value: &str) -> EnvGuard {
        let old = std::env::var(key).ok();
        std::env::set_var(key, value);
        EnvGuard(key, old)
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.1 {
            Some(old) => std::env::set_var(self.0, old),
            None => std::env::remove_var(self.0),
        }
    }
}

#[test]
fn repeated_call_on_unchanged_source_is_not_run() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "main.rs", "content": "fn main() {}\n"}))]),
        turn(vec![call("run_check", json!({"profile": "rust_build", "path": "main.rs"}))]),
        turn(vec![call("run_check", json!({"profile": "rust_build", "path": "main.rs"}))]),
    ]);
    let reviewer = Script::new(vec![]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap();
    assert_eq!(tool_results(&seen[3]).last().unwrap()["reason"], json!("repeated_call"));
}

/// Collaudo final build, 2026-11-25 (server job, 915 s): `node_test` failed three times in a row with
/// the same output apart from the times (10 tests, each ended at its own 5 s wait, «Timeout avvio
/// server»), 50 s per run, while the model kept editing the test file. Recorded outputs of runs 1 and 3.
const SERVER_TIMEOUT_RUN_1: &str = include_str!("../fixtures/node-test-server-timeout-2.txt");
const SERVER_TIMEOUT_RUN_3: &str = include_str!("../fixtures/node-test-server-timeout-4.txt");

#[test]
fn two_recorded_runs_that_differ_only_in_their_times_have_one_failure_signature() {
    let a = crate::tool_loop::failure_signature(SERVER_TIMEOUT_RUN_1);
    let b = crate::tool_loop::failure_signature(SERVER_TIMEOUT_RUN_3);
    assert_eq!(a, b);
    assert_ne!(a, crate::tool_loop::failure_signature("✖ GET /somma → 200 (12.1ms)\n  AssertionError: 7 !== 8\n"));
    // A value the program computes is not blanked: a model that moves 211 to 213 is changing something.
    let got = |n: i32| crate::tool_loop::failure_signature(&format!("✖ converts 100 (3.2ms)\n  AssertionError: expected 212, got {n}\n    at test.js:{n}:7\n"));
    assert_ne!(got(211), got(213));
    assert_eq!(crate::tool_loop::failure_signature("FAIL in 0.31s at 127.0.0.1:49302"), crate::tool_loop::failure_signature("FAIL in 1.07s at 127.0.0.1:51877"));
    let waited = crate::tool_loop::waited_note(SERVER_TIMEOUT_RUN_1).unwrap();
    assert!(waited.contains("Error: Timeout avvio server"), "{waited}");
    assert!(waited.contains("10 failing tests") && waited.contains("5.0 s"), "{waited}");
    assert!(crate::tool_loop::waited_note("✖ adds (1.2ms)\n  AssertionError: 1 !== 2\n").is_none());
}

#[test]
fn a_check_that_fails_the_same_way_after_an_edit_says_so_and_what_timed_out() {
    let ws = MemWs::with(&[("main.js", "require('http')\n"), ("tests/test.js", "// v1\n")]);
    ws.results.lock().unwrap().insert("node_test".into(), json!({"ok": false, "exit_code": 1, "stdout": SERVER_TIMEOUT_RUN_1, "stderr": "", "timed_out": false, "cancelled": false}));
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("run_check", json!({"profile": "node_test", "path": "tests"}))]),
        turn(vec![call("apply_edit", json!({"path": "tests/test.js", "old": "// v1", "new": "// v2"}))]),
        turn(vec![call("run_check", json!({"profile": "node_test", "path": "tests"}))]),
    ]);
    let reviewer = Script::new(vec![]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let job = tool_job(contract("node"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap();
    let first = tool_results(&seen[1]).last().unwrap().clone();
    assert!(first.get("same_failure").is_none(), "{first}");
    let again = tool_results(&seen[3]).last().unwrap().clone();
    assert_eq!(again["ok"], json!(false), "{again}");
    let note = again["same_failure"].as_str().unwrap_or_else(|| panic!("{again}"));
    assert!(note.contains("turn 1"), "{note}");
    assert!(note.contains("Timeout avvio server") && note.contains("5.0 s"), "{note}");
}

#[test]
fn a_repeated_call_shows_the_earlier_output_instead_of_running_again() {
    let ws = MemWs::with(&[("main.js", "require('http')\n"), ("tests/test.js", "// v1\n")]);
    ws.results.lock().unwrap().insert("node_test".into(), json!({"ok": false, "exit_code": 1, "stdout": SERVER_TIMEOUT_RUN_1, "stderr": "", "timed_out": false, "cancelled": false}));
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("run_check", json!({"profile": "node_test", "path": "tests"}))]),
        turn(vec![call("run_check", json!({"profile": "node_test", "path": "tests"}))]),
    ]);
    let reviewer = Script::new(vec![]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let job = tool_job(contract("node"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(ws.runs.lock().unwrap().iter().filter(|(p, _)| p == "node_test").count(), 1, "not run again");
    let seen = chat.seen.lock().unwrap();
    let refused = tool_results(&seen[2]).last().unwrap().clone();
    assert_eq!(refused["reason"], json!("repeated_call"), "{refused}");
    let earlier = py::str_or_empty(&refused["earlier"]["stdout"]);
    assert!(earlier.contains("Timeout avvio server"), "{refused}");
}

/// test_developer_review_flow.test_outer_owner_deadline_cancels_reviewer_ignoring_inner_timeout:
/// the owner's deadline cancels a reviewer that ignores its own timeout (Rust generator: the
/// tokio deadline drops it).
#[test]
fn outer_owner_deadline_cancels_reviewer_ignoring_inner_timeout() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let actor = Script::new(vec![json!({"files": [{"path": "main.rs", "content": "fn main() {}"}], "checks": [], "finish": true, "summary": "Done."})]);
    let mut reviewer = Script::new(vec![verdict(true, "fine")]);
    reviewer.delay = Some(3.0);
    let closed = reviewer.dropped.clone();
    let h = host(&ws, &cancel, None, Some(&reviewer), Some(&actor));
    let job = plan_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    // Python gives the job 1.02 s; a debug build needs more than 20 ms to reach the review.
    job.with_state(|st| st.deadline = monotonic() + 1.5);
    let result = block(job.run_plan(&h)).unwrap();
    assert_eq!(result["reason"], json!("developer_deadline"), "{result}");
    assert_eq!(result["review_status"], json!("incomplete"));
    assert!(closed.load(Ordering::SeqCst), "{:?}", job.history());
    assert_eq!(*ws.exports.lock().unwrap(), 0);
}

/// test_developer_large_context.test_large_passed_python_context_retains_completed_reconsideration_repair
/// (sets _review_attempt and the reconsideration sets): a completed reconsideration of the same
/// unchanged concern requires repair, and the context says so.
#[test]
fn completed_reconsideration_requires_repair_in_context() {
    let ws = MemWs::with(&[("main.py", "print('total')\n")]);
    let cancel = Flag::default();
    let reviewer = Script::new(vec![]);
    let h = host(&ws, &cancel, None, Some(&reviewer), None);
    let job = plan_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.with_state(|st| st.feedback = vec![json!({"profile": "python_check", "path": "", "ok": true, "exit_code": 0, "stdout": "", "stderr": ""})]);
    let messages = job.review_messages(&h).unwrap();
    let identity = job.review_identity(&messages).unwrap();
    let fingerprint = earendel_core::developer_context::decode_context(&messages[1]["content"], &cfg().ws).unwrap();
    let report = json!({"state": "model_review_completed", "finish": false, "summary": "The total ignores refunds.",
                        "acceptance_verified": false, "execution_observed": false, "model": "fixture",
                        "review_fingerprint": fingerprint["review_fingerprint"], "source_fingerprint": fingerprint["source_fingerprint"],
                        "request_sha256": fingerprint["request_sha256"], "summary_sha256": "x"});
    let checks = job.check_identity(&h).unwrap();
    job.with_state(|st| {
        st.review_report = report.clone();
        st.report_gen += 1;
        st.review_status = "concern".into();
        st.review_attempt = Some(crate::developer_job::ReviewAttempt {
            identity: identity.clone(),
            checks,
            report_gen: st.report_gen,
            report,
            reviewer: Some(reviewer.identity()),
            actor_summary_sha256: String::new(),
        });
        st.review_reconsidered.insert(identity.clone());
        st.review_reconsideration_completed.insert(identity);
    });
    assert!(job.review_repair_required(&h).unwrap());
    let context: Value = serde_json::from_str(job.context(&h).unwrap()[1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(context["review_repair_required"], json!(true));
    assert_eq!(context["task_phase"], json!("repair"));
    assert!(context["current_task"].as_str().unwrap().contains("Independent reconsideration completed"));
    assert_eq!(context["model_review"]["finish"], json!(false));
}

/// A source of `n` bytes that JSON escapes into about twice as many.
fn escaped_source(n: usize) -> String {
    let line = "print(\"a\\\"b\")  # \"quoted\" \\ text\n";
    line.repeat(n / line.len() + 1)[..n].to_string()
}

/// test_developer_context_feedback frozen-terminal tests (they patch actor_instruction to the
/// Rust instruction): the established representations overflow, and only the Node/Python
/// framed fallback fits, keeping every source byte. Here the runtime selects the instruction.
#[test]
fn established_context_overflows_and_only_the_framed_fallback_fits() {
    // 20000 bytes against the old 27648-byte budget: the same share of today's budget, in two
    // files because one file is at most 128 KiB.
    let source = escaped_source(dj::CONTEXT_BYTES * 20000 / 27648 / 2);
    let cancel = Flag::default();
    let reviewer = Script::new(vec![]);
    for (runtime, path, other, fits) in [("rust", "main.rs", "lib.rs", false), ("node", "main.js", "lib.js", true), ("python", "main.py", "lib.py", true)] {
        let ws = MemWs::with(&[(path, &source), (other, &source)]);
        let h = host(&ws, &cancel, None, Some(&reviewer), None);
        let job = plan_job(contract(runtime));
        block(job.init(&h, Value::Null)).unwrap();
        job.with_state(|st| st.feedback = vec![json!({"profile": "node_check", "path": path, "ok": false, "exit_code": 1, "stdout": "", "stderr": "boom"})]);
        match job.context(&h) {
            Ok(messages) => {
                assert!(fits, "{runtime} should overflow");
                let content = messages[1]["content"].as_str().unwrap();
                assert!(content.starts_with(earendel_core::developer_context::FRAME_PREFIX));
                let decoded = earendel_core::developer_context::decode_context(&messages[1]["content"], &cfg().ws).unwrap();
                assert_eq!((&decoded["source"][path], &decoded["source"][other]), (&json!(source), &json!(source)));
                assert!(earendel_core::developer_context::context_size(&messages).unwrap() <= dj::CONTEXT_BYTES);
                job.with_state(|st| assert!(st.host_context_prerequisites.is_some()));
            }
            Err(error) => {
                assert!(!fits, "{runtime}: {error:?}");
                assert_eq!(error.message(), "project_context_too_large");
            }
        }
    }
}

/// test_developer_context_feedback.test_last_fallback_is_independent_of_external_executable_path_lengths
/// (patches compact_actor_prerequisites): the fallback shows tool availability, never the host's
/// executable paths, so their length cannot change whether the context fits; the exact
/// prerequisites stay in provenance.
#[test]
fn last_fallback_is_independent_of_executable_path_lengths() {
    // 20000 bytes against the old 27648-byte budget: the same share of today's budget, in two
    // files because one file is at most 128 KiB.
    let source = escaped_source(dj::CONTEXT_BYTES * 20000 / 27648 / 2);
    let cancel = Flag::default();
    let reviewer = Script::new(vec![]);
    let mut contexts = Vec::new();
    for path_length in [10, 4000] {
        let ws = MemWs::with(&[("main.js", &source), ("lib.js", &source)]);
        let tool = format!("/{}", "x".repeat(path_length));
        *ws.prerequisites.lock().unwrap() = json!({"tools": {"node": tool, "python3": null, "empty_host_tool": ""}});
        let h = host(&ws, &cancel, None, Some(&reviewer), None);
        let job = plan_job(contract("node"));
        block(job.init(&h, Value::Null)).unwrap();
        job.with_state(|st| st.feedback = vec![json!({"profile": "node_check", "path": "main.js", "ok": false, "stderr": "boom"})]);
        let messages = job.context(&h).unwrap();
        let decoded = earendel_core::developer_context::decode_context(&messages[1]["content"], &cfg().ws).unwrap();
        assert_eq!(decoded["prerequisites"]["tools_available"], json!({"node": true, "python3": false, "empty_host_tool": false}));
        assert!(get(&decoded["prerequisites"], "tools").is_null());
        job.with_state(|st| assert_eq!(st.host_context_prerequisites.clone().unwrap()["tools"]["node"], json!(tool)));
        contexts.push(messages[1]["content"].clone());
    }
    assert_eq!(contexts[0], contexts[1]);
}

/// test_developer_large_context.test_actual_passed_python_tests_and_static_concern_fit_without_promoting_or_discarding_source
/// (patches compact_migration_feedback): a successful python_test report has a lossless
/// projection, unknown or failing reports keep their excerpts.
#[test]
fn compact_migration_feedback_projects_only_complete_successful_reports() {
    let binding = json!({"data_id": "d", "generation": 1, "original_sha256": "o", "current": {"user_version": 1, "sha256": "o"}});
    let ok = "test_a (tests.test_x.T.test_a) ... ok\ntest_b (tests.test_x.T.test_b) ... ok\n\n".to_string() + &"-".repeat(70) + "\nRan 2 tests in 0.001s\n\nOK\n";
    let item = json!({"profile": "python_test", "path": "", "ok": true, "exit_code": 0, "timed_out": false, "cancelled": false, "stdout": "", "stderr": ok});
    let bounded = json!({"profile": "python_test", "path": "", "ok": true, "exit_code": 0, "timed_out": false, "cancelled": false, "stdout": "", "stderr": ok, "stderr_sha256": "h"});
    let (view, compacted) = dj::compact_migration_feedback(&item, &bounded, &binding, &Map::new());
    assert!(compacted);
    assert_eq!(view, json!({"profile": "python_test", "path": "", "stderr_counts": {"tests": 2, "pass": 2, "skipped": 0},
                            "stderr_raw_bytes": ok.len(), "stderr_sha256": py::sha256_hex(ok.as_bytes())}));
    for broken in [ok.replace("Ran 2", "Ran 3"), ok.replace("... ok\n\n", "... skipped 'x'\n\n"), "FAILED".to_string()] {
        let item = json!({"profile": "python_test", "path": "", "ok": true, "exit_code": 0, "timed_out": false, "cancelled": false, "stdout": "", "stderr": broken});
        let (view, compacted) = dj::compact_migration_feedback(&item, &bounded, &binding, &Map::new());
        assert!(!compacted);
        assert_eq!(view, bounded);
    }
    let (view, compacted) = dj::compact_migration_feedback(&item, &bounded, &Value::Null, &Map::new());
    assert!(!compacted);
    assert_eq!(view, bounded);
}

#[test]
fn guard_test_result_requires_the_runner_summary() {
    let pass = json!({"ok": true, "stdout": "test result: ok. 2 passed; 0 failed", "stderr": ""});
    assert_eq!(dj::guard_test_result(&s("rust_test"), &pass), pass);
    let none = dj::guard_test_result(&s("rust_test"), &json!({"ok": true, "stdout": "", "stderr": ""}));
    assert_eq!(none["reason"], json!("no_test_summary"));
    // pytest's summary counts too (the python_test check runs pytest when the venv has it).
    assert_eq!(dj::test_evidence("python_test", "...                                                                      [100%]\n3 passed in 0.02s\n"), Some((3, 0)));
    assert_eq!(dj::test_evidence("python_test", "F..\n=========== short test summary info ===========\nFAILED tests/test_a.py::test_x\n1 failed, 2 passed in 0.10s\n"), Some((3, 1)));
    assert_eq!(dj::test_evidence("python_test", "========================= 2 passed, 1 warning in 1.20s =========================\n"), Some((2, 0)));
    assert_eq!(dj::test_evidence("python_test", "no tests ran in 0.00s\n"), None);
    // collaudo 2026-11-26 (fixed build, a bash backup script): the recorded passing run of shell_test.
    let shell = json!({"ok": true, "exit_code": 0, "stdout": "== tests/main_test.sh\n=== Test 1: No arguments ===\n\n--- Results: 10 passed, 0 failed ---\n", "stderr": ""});
    assert_eq!(dj::guard_test_result(&s("shell_test"), &shell), shell, "a shell test file that ran and exited 0 is a pass");
    assert_eq!(dj::test_evidence("shell_test", "== tests/a.sh\nok\n== tests/b.sh\nok\n"), Some((2, 0)));
    assert_eq!(dj::guard_test_result(&s("shell_test"), &json!({"ok": true, "stdout": "", "stderr": ""}))["reason"], json!("no_test_summary"), "no test file ran");
    let zero = dj::guard_test_result(&s("python_test"), &json!({"ok": true, "stdout": "Ran 0 tests in 0.0s\n\nOK"}));
    assert_eq!(zero["reason"], json!("no_tests_executed"));
    let failed = dj::guard_test_result(&s("node_test"), &json!({"ok": true, "stdout": "\u{2139} tests 3\n\u{2139} fail 1"}));
    assert_eq!(failed["reason"], json!("tests_failed_despite_exit_0"));
    assert_eq!(dj::guard_test_result(&s("rust_build"), &json!({"ok": true})), json!({"ok": true}));
}

#[test]
fn validate_plan_reports_bounded_field_errors() {
    let bad = |v: Value| dj::validate_plan(&v, false, dj::MAX_PLAN_BYTES).unwrap_err();
    let e = bad(json!({"files": [], "checks": []}));
    assert_eq!(e.attr("plan_error").unwrap(), &json!({"field": "finish", "reason": "missing_field"}));
    let e = bad(json!({"files": [], "checks": [{"profile": "sqlite_migrate", "path": ""}], "finish": true, "summary": ""}));
    assert_eq!(e.attr("plan_error").unwrap()["reason"], json!("unsupported_value"));
    assert!(dj::validate_plan(&json!({"files": [], "checks": [{"profile": "sqlite_migrate", "path": ""}], "finish": true, "summary": ""}), true, dj::MAX_PLAN_BYTES).is_ok());
    let e = bad(json!({"files": [{"path": "a", "content": ""}, {"path": "A", "content": ""}], "checks": [], "finish": true, "summary": ""}));
    assert_eq!(e.attr("plan_error").unwrap(), &json!({"field": "files[1].path", "reason": "duplicate_path"}));
}

#[test]
fn turn_limit_follows_the_measured_speed() {
    let cfg = crate::developer_tools::ToolsConfig::default();
    use crate::developer_tools::{turn_limit_for, ACTOR_TURN_FLOOR_S, ACTOR_TURN_LIMIT_S};
    assert_eq!(turn_limit_for(None, 0, &cfg), ACTOR_TURN_LIMIT_S);
    // Long enough for a full-length turn at the measured speed (founder, 2026-11-29: the model's
    // maximum output), and still below the first turn's limit at a faster speed.
    let fast = turn_limit_for(Some(40.0), 0, &cfg);
    assert!(fast as f64 >= crate::developer_tools::ACTOR_OUTPUT_TOKENS as f64 / 40.0 && fast < ACTOR_TURN_LIMIT_S, "{fast}");
    assert_eq!(turn_limit_for(Some(8.0), 0, &cfg), ACTOR_TURN_LIMIT_S);
    let quick = turn_limit_for(Some(1000.0), 0, &cfg);
    assert!(quick >= ACTOR_TURN_FLOOR_S && quick as f64 >= crate::developer_tools::ACTOR_OUTPUT_TOKENS as f64 / 1000.0, "{quick}");
    assert_eq!(turn_limit_for(Some(f64::NAN), 0, &cfg), ACTOR_TURN_LIMIT_S);
}

/// test_developer_migration_jobs.MigrationJobs.test_failed_recovery_records_observed_pointer_without_claiming_durability,
/// the job's part: `_publish` fails after the pointer replace and recovery fails too. The job
/// re-raises the DataError, records the observed pointer as `publication_pending` (never as a
/// durable result), and `close_migration` discards the stage. The store's part (the real
/// pointer on disk, then the host rollback) is earendel-data's
/// `workspace_store::tests::migration_jobs_failed_recovery_records_observed_pointer_without_claiming_durability`.
#[test]
fn test_failed_recovery_records_observed_pointer_without_claiming_durability() {
    let ws = MemWs::with(&[("main.rs", "fn main() {}\n"), ("migration.sql", "ALTER TABLE contacts ADD COLUMN note TEXT;\n")]);
    let v1 = json!({"file": "v1.sqlite", "sha256": "1".repeat(64), "user_version": 1});
    let binding = json!({"data_id": "d".repeat(32), "generation": 1, "original_sha256": "0".repeat(64), "current": v1});
    let mut receipt = binding.clone();
    receipt["previous"] = Value::Null;
    *ws.data.lock().unwrap() = Some(receipt);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut terms = contract("rust");
    terms["needs_migration"] = json!(true);
    // The plan engine, as the Python test's DeveloperJob: its promotion is bound by the static review
    // fingerprint set below (the tool loop binds it by the sources its finish staged).
    let job = plan_job(terms);
    block(job.init(&h, binding.clone())).unwrap();
    let candidate = json!({"file": "v2.sqlite", "sha256": "2".repeat(64), "user_version": 2});
    let stage = json!({"token": "stage-token", "proof": {"candidate": candidate}});
    let messages = job.review_messages(&h).unwrap();
    let current = earendel_core::developer_context::decode_context(&messages[1]["content"], &job.cfg().ws).unwrap();
    job.with_state(|st| {
        st.migration_ready = true;
        st.migration_stage = stage.clone();
        st.review_report = json!({"review_fingerprint": current["review_fingerprint"].clone()});
    });
    let error = block(job.commit_migration(&h)).unwrap_err();
    assert!(error.is("DataError") && error.message() == "receipt_publication_failed", "{error:?}");
    let observed = ws.data_inspect(&binding["data_id"]).unwrap();
    assert_eq!(observed["current"]["user_version"], json!(2));
    let result = job.with_state(|st| st.migration_result.clone());
    assert_eq!(result["publication_pending"], json!(true));
    assert_eq!(result["generation"], json!(2));
    assert_eq!(result["current"], candidate);
    job.close_migration(&h).unwrap();
    assert_eq!(*ws.discarded.lock().unwrap(), [stage]);
    job.with_state(|st| assert!(!st.migration_ready));
}

/// A replaced module function (the parity proxy's `patch('developer_jobs.<name>', ...)`): returns
/// a fixed value and records its arguments.
struct Replaced {
    value: Value,
    seen: Mutex<Vec<Vec<Value>>>,
}

impl Callable for Replaced {
    fn identity(&self) -> u64 {
        self as *const Replaced as u64
    }
    fn call<'a>(&'a self, _args: Vec<Value>, _kwargs: Map<String, Value>, _scope: Scope) -> Fut<'a, JR<Value>> {
        Box::pin(async { Ok(Value::Null) })
    }
    fn call_sync(&self, args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        self.seen.lock().unwrap().push(args);
        Ok(self.value.clone())
    }
}

/// tests/test_developer_context_feedback.py and test_developer_large_context.py patch
/// `developer_jobs.actor_instruction` and `compact_actor_prerequisites`: the job calls the
/// replacement where Python calls the module function, so the established context is built
/// from the replaced pieces (and falls back exactly as Python does).
#[test]
fn context_calls_replaced_module_functions_where_python_does() {
    let ws = MemWs::with(&[("main.py", "print('total')\n")]);
    let cancel = Flag::default();
    let job = plan_job(contract("python"));
    let instruction = Replaced { value: json!("REPLACED INSTRUCTION"), seen: Mutex::default() };
    let mut h = host(&ws, &cancel, None, None, None);
    block(job.init(&h, Value::Null)).unwrap();
    h.overrides.insert("actor_instruction".into(), &instruction);
    let messages = job.context(&h).unwrap();
    assert_eq!(messages[0]["content"], json!("REPLACED INSTRUCTION"));
    assert_eq!(instruction.seen.lock().unwrap()[0], vec![json!("python")]);
}

/// The job's own progress snapshot keeps the tool loop's round and limit past 12 (MAX_TURNS 80;
/// design session 2026-10-29: "di 80" never showed and the counter vanished after round 12).
#[test]
fn progress_snapshot_keeps_the_tool_loops_round_and_limit() {
    let safe = dj::clean_job_progress(&json!({"phase": "generation", "round": 13, "round_limit": 80}));
    assert_eq!((get(&safe, "round"), get(&safe, "round_limit")), (&json!(13), &json!(80)), "{safe}");
    let huge = dj::clean_job_progress(&json!({"phase": "generation", "round": 1_000_000_000_i64}));
    assert!(get(&huge, "round").is_null(), "{huge}");
}

/// 2026-10-29 S4 (LEARNINGS): the sandbox reports what a Rust test run left in its own working
/// directory; Arc is told what that means and what to use instead.
#[test]
fn a_check_that_left_files_in_its_working_directory_says_why_it_failed() {
    let ws = MemWs::with(&[]);
    ws.results.lock().unwrap().insert("rust_test".into(), json!({"ok": false, "exit_code": 0, "stdout": PASSING, "stderr": "",
        "reason": "working_directory_writes", "working_directory_writes": ["spese.dat"]}));
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "main.rs", "content": "fn main() {}\n"}))]),
        turn(vec![call("run_check", json!({"profile": "rust_test", "path": "main.rs"}))]),
    ]);
    let reviewer = Script::new(vec![]);
    let h = host(&ws, &cancel, Some(&chat), Some(&reviewer), None);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap();
    let feedback = tool_results(&seen[2]).last().unwrap().clone();
    assert_eq!(feedback["ok"], json!(false), "{feedback}");
    assert_eq!(feedback["working_directory_writes"], json!(["spese.dat"]));
    assert_eq!(feedback["detail"], json!(crate::developer_tools::WORKING_DIRECTORY_NOTE));
}

/// tempi-lavori: a turbine job refused 23 times in a row by a node_check on a main.js the page did
/// not need. A mandatory check that does not apply to the delivery (its file is missing) never
/// sends the work back; an observed failure goes back once, never with the same detail twice.
#[test]
fn mandatory_checks_send_work_back_only_for_an_observed_failure_once() {
    let ws = MemWs::with(&[("index.html", "<p>ok</p>"), ("app.js", "let x = 1;\n")]);
    let cancel = Flag::default();
    let checks = Fixed { value: json!([{"profile": "node_check", "path": "main.js"}]) };
    let missing = Fixed { value: json!({"ok": false, "reason": "file_missing"}) };
    let mut h = host(&ws, &cancel, None, None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &missing);
    let job = tool_job(contract("node"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    job.with_state(|st| st.tl.start_state = Some("before".into()));
    assert_ne!(finish_stage(&job, &h, 1), json!("mandatory_checks"), "a check of a file the delivery lacks never blocks");
    assert!(job.history().iter().any(|r| r["phase"] == "rework_declined" && r["stage"] == "mandatory_checks"), "{:?}", job.history());

    let ws = MemWs::with(&[("main.js", "let x = ;\n")]);
    let failing = Fixed { value: json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": "SyntaxError: Unexpected token ';'"}) };
    let mut h = host(&ws, &cancel, None, None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &failing);
    let job = tool_job(contract("node"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    job.with_state(|st| st.tl.start_state = Some("before".into()));
    assert_eq!(finish_stage(&job, &h, 1), json!("mandatory_checks"), "an observed failure goes back once");
    assert_ne!(finish_stage(&job, &h, 2), json!("mandatory_checks"), "never twice with the same detail");
    job.with_state(|st| assert!(st.tl.declined_failure.is_some(), "the second failure is delivered with its facts, not sent back"));
}

/// The end-of-job rule as it stays (2026-11-25): one rework, for an actionable failure, never with a
/// detail already given, and only within the time it took to reach the first finish.
#[test]
fn one_rework_for_a_real_failure_never_the_same_detail_twice() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    assert!(!job.rework_allowed(1, "mandatory_checks", "missing file", false), "not actionable: never");
    assert!(job.rework_allowed(1, "mandatory_checks", "SyntaxError line 3", true));
    assert!(!job.rework_allowed(2, "mandatory_checks", "SyntaxError line 3", true), "the same detail: never again");
    assert!(!job.rework_allowed(3, "real_input", "Traceback", true), "one rework per job");
}

/// The universal persistence check: a window app whose observed run saved into its own working
/// directory keeps data no later run can read (the Finder starts it in "/"). The model is told when
/// it observes; the delivery says it to the person.
#[test]
fn a_window_app_that_saves_into_its_working_directory_is_delivered_with_a_note() {
    // Coordinator's rule, 2026-11-25: data written where the app starts is observed but is not an
    // error, so finish is not refused for it; the person reads it in the delivery.
    let ws = MemWs::with(&[]);
    *ws.observed.lock().unwrap() = Some(json!({"ok": true, "frames": [{"t": 0.2, "width": 400.0, "height": 300.0, "items": []}],
        "captures": [], "exit_code": 0, "timed_out": false, "stderr": "", "working_directory_writes": ["spese.dat"]}));
    let cancel = Flag::default();
    let turns = vec![
        turn(vec![call("write_file", json!({"path": "main.rs", "content": "fn main() {}\n"}))]),
        turn(vec![call("run_check", json!({"profile": "rust_build", "path": "main.rs"}))]),
        turn(vec![call("observe_app", json!({"seconds": "3"}))]),
        turn(vec![call("finish", json!({"summary": "Expenses window app."}))]),
    ];
    let chat = Script::new(turns);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let mut window = contract("rust");
    window["needs_launch"] = json!(true);
    let job = tool_job(window);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(6);
    let result = block(job.run_tool_loop(&h)).unwrap();
    let seen = chat.seen.lock().unwrap();
    let observed = tool_results(&seen[3]).last().unwrap().clone();
    assert_eq!(observed["working_directory_writes"], json!(["spese.dat"]), "{observed}");
    assert_eq!(observed["detail"], json!(crate::developer_tools::WORKING_DIRECTORY_NOTE));
    assert_eq!(result["ok"], json!(true), "the first finish delivers: {result}");
    let notes = result["acceptance"]["notes"].as_array().cloned().unwrap_or_default();
    assert!(notes.iter().any(|n| n.as_str().unwrap_or("").contains("spese.dat")), "{result}");
}

#[test]
fn equivalent_checks_share_only_unchanged_current_inputs() {
    let ws = MemWs::with(&[("main.rs", "fn main() {}\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let check = |args, turn| guarded(&job, &h, "run_check", args, turn);
    let base = json!({"profile":"rust_build"});
    let explicit = json!({"profile":"rust_build", "on":"current", "path":""});
    let _ = check(base.clone(), 1);
    let again = check(explicit.clone(), 2);
    let third = check(json!({"profile":"rust_build","path":""}), 3);
    let fourth = check(json!({"profile":"rust_build","on":"Current"}), 4);
    assert_eq!(ws.runs.lock().unwrap().len(), 1);
    for result in [again, third, fourth] {
        assert_eq!(result["reason"], "repeated_call", "{result}");
    }
    ws.files.lock().unwrap().insert("main.rs".into(), "fn main() {} ".into());
    let _ = check(explicit, 5);
    let _ = check(json!({"profile":"rust_build", "path":"main.rs"}), 6);
    assert_eq!(ws.runs.lock().unwrap().len(), 3);
    assert_eq!(check(json!({"profile":"rust_build","on":"previous"}), 7)["reason"], "previous_only_for_tests_and_commands");
}

#[test]
fn equivalent_edit_after_whitespace_matching_skips_writes_and_diagnostics() {
    let ws = MemWs::with(&[("main.py", "print(42)")]);
    ws.diagnose.store(true, Ordering::SeqCst);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let edit = |old: &str, new: &str, turn| guarded(&job, &h, "apply_edit", json!({"path":"main.py", "old":old, "new":new}), turn);
    let first = edit("print(42) ", "print(42)", 1);
    let second = edit("print(42)\n", "print(42)", 2);
    assert!(ws.log.lock().unwrap().is_empty(), "{first} {second}");
    assert!(ws.runs.lock().unwrap().is_empty(), "{first} {second}");
    for result in [first, second] {
        assert_eq!(result["reason"], "no_change", "{result}");
        assert_eq!(result["final_newline"], "none");
        assert_eq!(result["bytes"], 9);
    }
    let changed = edit("print(42)", "print(42)\n", 3);
    assert_eq!(changed["ok"], true, "{changed}");
    assert_eq!(changed["final_newline"], "LF");
    assert_eq!(ws.log.lock().unwrap().len(), 1);
    assert_eq!(ws.runs.lock().unwrap().len(), 1);
    assert_eq!(ws.files.lock().unwrap()["main.py"], "print(42)\n");
}

#[test]
fn equivalent_checks_do_not_cache_an_external_edit_as_checked() {
    // Change the file after the first command returns but before the guard stores its result.
    struct EditOnReceipt<'a>(&'a MemWs);
    impl Callable for EditOnReceipt<'_> {
        fn identity(&self) -> u64 { self as *const Self as u64 }
        fn call<'a>(&'a self, args: Vec<Value>, kwargs: Map<String, Value>, _scope: Scope) -> Fut<'a, JR<Value>> {
            Box::pin(async move { self.call_sync(args, kwargs) })
        }
        fn call_sync(&self, args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
            if args.first().and_then(Value::as_str) == Some("call") {
                self.0.files.lock().unwrap().insert("main.rs".into(), "fn main() {} ".into());
            }
            Ok(Value::Null)
        }
    }
    let ws = MemWs::with(&[("main.rs", "fn main() {}\n")]);
    let cancel = Flag::default();
    let sink = EditOnReceipt(&ws);
    let mut h = host(&ws, &cancel, None, None, None);
    h.live_sink = Some(&sink);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    for turn in 1..=3 {
        let _ = guarded(&job, &h, "run_check", json!({"profile":"rust_build"}), turn);
    }
    assert_eq!(ws.runs.lock().unwrap().len(), 2);
}

#[test]
fn equivalent_writes_show_the_actual_unchanged_bytes_in_the_loop() {
    let ws = MemWs::with(&[("a.txt", "è\r\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let duplicate = guarded(&job, &h, "write_file", json!({"path":"a.txt","content":"è\r\n"}), 1);
    assert_eq!(duplicate["reason"], "no_change");
    assert_eq!(duplicate["bytes"], 4);
    assert_eq!(duplicate["final_newline"], "CRLF");
    ws.files.lock().unwrap().insert("a.txt".into(), "è!".into());
    let edit = guarded(&job, &h, "apply_edit", json!({"path":"a.txt","old":"è","new":"è"}), 2);
    assert_eq!(edit["reason"], "no_change");
    assert_eq!(edit["bytes"], 3);
    assert_eq!(edit["final_newline"], "none");
    assert!(ws.log.lock().unwrap().is_empty());
}

#[test]
fn equivalent_writes_keep_byte_evidence_when_the_guard_stops_a_repeat() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let write = json!({"path":"a.txt","content":"hello"});
    let unchanged = json!({"path":"a.txt","old":"hello","new":"hello"});
    for (name, args, turn) in [("write_file", write, 1), ("apply_edit", unchanged, 3)] {
        let _ = guarded(&job, &h, name, args.clone(), turn);
        let repeated = guarded(&job, &h, name, args, turn + 1);
        assert_eq!(repeated["reason"], "repeated_call", "{repeated}");
        assert_eq!(repeated["earlier"]["bytes"], 5, "{repeated}");
        assert_eq!(repeated["earlier"]["final_newline"], "none");
    }
    assert_eq!(ws.log.lock().unwrap().len(), 1);
    assert_eq!(ws.files.lock().unwrap()["a.txt"], "hello");
}

#[test]
fn equivalent_checks_preserve_the_timeout_retry_and_prior_output() {
    let ws = MemWs::with(&[("main.rs", "fn main() {}\n")]);
    ws.results.lock().unwrap().insert("rust_build".into(), json!({"ok":false, "timed_out":true, "stderr":"build interrupted"}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("rust"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let check = |args, turn| guarded(&job, &h, "run_check", args, turn);
    let first = check(json!({"profile":"rust_build"}), 1);
    let second = check(json!({"profile":"rust_build","path":""}), 2);
    let third = check(json!({"profile":"rust_build","on":"current"}), 3);
    assert_eq!(first["timed_out"], true, "{first}");
    assert_eq!(second["timed_out"], true, "{second}");
    assert_eq!(third["reason"], "repeated_call", "{third}");
    assert_eq!(third["earlier"]["stderr"], "build interrupted");
    assert_eq!(ws.runs.lock().unwrap().len(), 2);
}

#[test]
fn equivalent_checks_on_disk_observe_an_external_same_length_syntax_error() {
    let root = std::env::temp_dir().join(format!("earendel-recheck-{}", crate::journal::new_job_id()));
    std::fs::create_dir(&root).unwrap();
    let config = earendel_sandbox::HostConfig { python: "python3".into(), support_dir: None };
    let ws = crate::job_runner::RustWs::open(&root, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("shell"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let source = "#!/bin/bash\necho ok\n";
    let broken = "#!/bin/bash\necho 'k\n";
    assert_eq!(source.len(), broken.len());
    let file = root.join("run.sh");
    let write = guarded(&job, &h, "write_file", json!({"path":"run.sh","content":source}), 1);
    assert_eq!(write["ok"], true, "{write}");
    let check = |args, turn| guarded(&job, &h, "run_check", args, turn);
    let first = check(json!({"profile":"shell_check"}), 2);
    assert_eq!(first["ok"], true, "{first}");
    let repeat = check(json!({"profile":"shell_check","on":"current","path":""}), 3);
    assert_eq!(repeat["reason"], "repeated_call", "{repeat}");
    std::fs::write(&file, broken).unwrap();
    let second = check(json!({"profile":"shell_check","path":""}), 4);
    assert_eq!(second["exit_code"], 1, "{second}");
    assert_eq!(job.history().iter().filter(|row| row["phase"] == "check").count(), 2);
    assert_eq!(std::fs::read(&file).unwrap(), broken.as_bytes());
    std::fs::remove_dir_all(root).unwrap();
}
