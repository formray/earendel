use super::*;

#[test]
fn failed_project_compile_still_allows_one_independent_inspection_per_source() {
    use earendel_core::developer_skill_learning::{experience, Ctx};
    let root = std::env::temp_dir().join(format!("earendel-recheck-{}", crate::journal::new_job_id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("ok.py"), "x = 1\n").unwrap();
    std::fs::write(root.join("item.py"), "def item():\nreturn 1\n").unwrap();
    let config = earendel_sandbox::HostConfig { python: "python3".into(), support_dir: None };
    let ws = crate::job_runner::RustWs::open(&root, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let chat = Script::new(vec![
        turn(vec![call("run_check", json!({"profile":"python_check"}))]),
        turn(vec![call("read_file", json!({"path":"ok.py"}))]),
        turn(vec![call("read_file", json!({"path":"item.py"}))]),
        turn(vec![call("read_file", json!({"path":"item.py"}))]),
        turn(vec![call("apply_edit", json!({"path":"item.py","old":"return 1","new":"    return 1"}))]),
        turn(vec![call("run_check", json!({"profile":"python_check","path":"item.py"}))]),
        turn(vec![call("finish", json!({"summary":"Repaired item.py."}))]),
    ]);
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let mut job = tool_job(contract("python"));
    job.experience = Some(Ctx { learned_dir: Some(root.join("guides").display().to_string()), ..Ctx::default() });
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(7);
    let result = block(job.run_tool_loop(&h));
    let history = job.with_state(|st| st.history.clone());
    std::fs::remove_dir_all(&root).unwrap();

    result.unwrap();
    assert!(history.iter().any(|r| r["phase"] == "check" && r["profile"] == "python_check"
        && r["path"] == "" && r["ok"] == false && r["exit_code"] == 1), "{history:?}");
    let checks: Vec<_> = history.iter().filter(|r| r["origin"] == "inspection").collect();
    assert_eq!(checks.len(), 1, "{history:?}");
    assert_eq!(checks[0]["path"], "item.py");
    assert!(history.iter().any(|r| r["phase"] == "check" && r["path"] == "item.py" && r["ok"] == true), "{history:?}");
    let read = history.iter().position(|r| r["step"] == 3 && r["tool"] == "read_file").unwrap();
    let hint = experience::matching_check(&history[..=read], 3).unwrap();
    assert_eq!(hint.name(), "repair-python-indentation");
}

#[test]
fn original_read_skips_redundant_and_interrupted_python_checks() {
    for (path, result, expected_runs) in [
        ("", json!({"ok":false,"exit_code":1}), 1),
        ("main.py", json!({"ok":false,"exit_code":1}), 0),
        ("", json!({"ok":true,"exit_code":0}), 0),
        ("", json!({"ok":false,"exit_code":1,"cancelled":true}), 0),
        ("", json!({"ok":false,"exit_code":1,"timed_out":true}), 0),
        ("", json!({"ok":false,"exit_code":1,"unobserved":true}), 0),
        ("", json!({"ok":false,"reason":"denied"}), 0),
    ] {
        let ws = MemWs::with(&[("main.py", "print(1)\n")]);
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let mut job = tool_job(contract("python"));
        job.experience = Some(Default::default());
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(4);
        job.note_start_files(&h).unwrap();
        job.history_push(py::merge(&json!({"phase":"check","profile":"python_check","path":path}), &result));
        for step in [2, 3] {
            let read = guarded(&job, &h, "read_file", json!({"path":"main.py"}), step);
            assert_eq!(read["ok"], true, "{read}");
        }
        assert_eq!(ws.runs.lock().unwrap().len(), expected_runs, "{path} {result}");
    }
}

#[test]
fn feedback_preserves_legacy_status_and_field_order() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    let check = json!({"profile":"python_check","path":"main.py"});
    let failed = r#"{"profile":"python_check","path":"main.py","ok":false,"exit_code":null,"timed_out":false}"#;
    let passed = r#"{"profile":"python_check","path":"main.py","ok":true,"exit_code":null,"timed_out":false,"output":"none","passed":"yes: this check passed. When the program also ran as the person will run it, call finish."}"#;
    for (result, expected) in [
        (json!({}), failed),
        (json!({"ok":null}), failed),
        (json!({"ok":false}), failed),
        (json!({"ok":true}), passed),
        (json!({"ok":0}), failed),
        (json!({"ok":-1}), passed),
        (json!({"ok":"0"}), passed),
        (json!({"ok":[]}), failed),
        (json!({"ok":[false]}), passed),
        (json!({"ok":{}}), failed),
        (json!({"ok":{"key":null}}), passed),
        (json!({"ok":{"\u{0}py":"tuple","items":[]}}), failed),
        (json!({"ok":{"\u{0}py":"tuple","items":[false]}}), passed),
        (json!({"ok":{"\u{0}py":"bytes","hex":""}}), failed),
        (json!({"ok":{"\u{0}py":"float","repr":"nan"}}), passed),
        (json!({"\u{0}py":"dict","items":[["ok",true]],"ok":true,"exit_code":3}), failed),
    ] {
        let reply = job.check_feedback(&h, &check, &result).unwrap();
        assert_eq!(reply.to_string(), expected, "{result}");
    }
}

#[test]
fn feedback_uses_the_same_legacy_status_in_rust_diagnostics() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("rust"));
    for (profile, result, expected) in [
        (
            "rust_build",
            json!({"ok":"0","stderr":"warning: unused value"}),
            r#"{"profile":"rust_build","path":"","ok":true,"exit_code":null,"timed_out":false,"stderr":"warning: unused value","built":"build/app, compiled with rustc --edition=2021 main.rs (debug: no -O)","warnings":1,"passed":"yes: this check passed. When the program also ran as the person will run it, call finish."}"#,
        ),
        (
            "rust_build",
            json!({"ok":null,"stderr":"error: bad value"}),
            r#"{"profile":"rust_build","path":"","ok":false,"exit_code":null,"timed_out":false,"error_lines":["error: bad value"],"compiler_errors":[{"code":null,"message":"bad value","locations":[],"details":[],"profiles":["rust_build"]}],"omitted_error_count":0,"stderr":"error: bad value"}"#,
        ),
        (
            "rust_test",
            json!({"ok":{"\u{0}py":"tuple","items":[]},"stdout":"running 2 tests"}),
            r#"{"profile":"rust_test","path":"","ok":false,"exit_code":null,"timed_out":false,"stdout":"running 2 tests","detail":"The test process ended before the test summary: a test or the code it calls exited the process (std::process::exit, abort, a panic outside a test)."}"#,
        ),
        (
            "rust_test",
            json!({"ok":true,"timed_out":true,"stdout":"running 2 tests"}),
            r#"{"profile":"rust_test","path":"","ok":true,"exit_code":null,"timed_out":true,"stdout":"running 2 tests"}"#,
        ),
    ] {
        let check = json!({"profile":profile,"path":""});
        let reply = job.check_feedback(&h, &check, &result).unwrap();
        assert_eq!(reply.to_string(), expected, "{result}");
    }
}
