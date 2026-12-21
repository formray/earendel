// Serialized replies in the original tool loop. Test through dispatch so that the
// guard order, field order, and the next call after each kind of refusal are visible.
use super::*;

const INVALID_COMMAND: &str = r#"{"ok":false,"reason":"invalid_command","detail":"The command line could not be read: give one command line with balanced quotes, such as python3 main.py \"a b\"."}"#;
const INVALID_STDIN: &str = r#"{"ok":false,"reason":"invalid_command_input","detail":"stdin is the text the program reads, as one string."}"#;

fn initialized(h: &Host<'_>, inputs: Value, attrs: ClassAttrs) -> Job {
    let job = Job::new(
        Kind {
            tool_loop: true,
            review_v2: false,
        },
        attrs,
        cfg(),
        inputs,
        s("fixture-model"),
        Value::Null,
    );
    block(job.init(h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    job
}

fn reply(job: &Job, h: &Host<'_>, name: &str, args: Value) -> Value {
    block(job.call_tool(h, name, &args, 1)).unwrap().0.unwrap()
}

#[test]
fn command_arguments_and_background_availability() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    *ws.shell.lock().unwrap() = Some(json!({"ok":true,"exit_code":0,"stdout":"ok"}));
    let no_shell = initialized(
        &h,
        contract("python"),
        ClassAttrs {
            shell: false,
            ..ClassAttrs::default()
        },
    );
    let args = json!({"command":"printf ok","background":"true"});
    assert_eq!(
        reply(&no_shell, &h, "run_command", args.clone()).to_string(),
        r#"{"ok":false,"reason":"background_unavailable","detail":"This job runs one program at a time without a shell: run the command without background."}"#
    );
    assert_eq!(reply(&no_shell, &h, "run_command", json!({"command":"python3 '"})).to_string(), INVALID_COMMAND);

    let job = initialized(&h, contract("python"), ClassAttrs::default());
    let run = |args| reply(&job, &h, "run_command", args);
    assert_eq!(
        run(args).to_string(),
        r#"{"ok":false,"reason":"background_unavailable","detail":"This workspace cannot run commands in the background: run the command without background."}"#
    );
    assert_eq!(run(json!({"command":" ","background":"true"})).to_string(), INVALID_COMMAND);
    for background in ["false", "true"] {
        assert_eq!(
            run(json!({"command":"printf ok","background":background,"stdin":["a"]})).to_string(),
            INVALID_STDIN
        );
    }
    assert_eq!(run(json!({"command":"printf ok","stdin":"a"}))["ok"], true);
}

#[test]
fn run_guards_allow_the_corrected_check() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = initialized(&h, contract("python"), ClassAttrs::default());
    let call = |name, args| reply(&job, &h, name, args);
    for tool in ["run_check", "run_command"] {
        assert_eq!(
            call(tool, json!({"on":"new"})).to_string(),
            r#"{"ok":false,"reason":"invalid_on","allowed":["current","previous"]}"#
        );
    }
    assert_eq!(
        call("run_check", json!({"profile":"unknown"})).to_string(),
        r#"{"ok":false,"reason":"unsupported_profile","allowed":["node_check","node_test","python_check","python_test","rust_build","rust_test","cargo_build","cargo_test","shell_check","shell_test"]}"#
    );
    assert_eq!(
        call("run_check", json!({"on":"previous","profile":"cargo_build"})).to_string(),
        r#"{"ok":false,"reason":"previous_only_for_tests_and_commands"}"#
    );
    assert_eq!(
        call("run_command", json!({"on":"previous","command":"build/app"})).to_string(),
        r#"{"ok":false,"reason":"previous_only_for_tests_and_commands","detail":"build/app is built from the current files; use run_check rust_test with on=previous to run tests on the old code."}"#
    );
    assert_eq!(call("run_check", json!({"on":"current","profile":"node_check"}))["ok"], true);
}

#[test]
fn occupied_background_slot_can_be_released() {
    let ws = MemWs::with(&[]);
    *ws.background.lock().unwrap() = Some(Arc::new(FakeRun::default()));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = initialized(&h, contract("python"), ClassAttrs::default());
    let call = |name, args| reply(&job, &h, name, args);
    let args = json!({"command":"printf ok","background":"true"});
    assert_eq!(call("run_command", args.clone())["id"], 1);
    assert_eq!(
        call("run_command", args).to_string(),
        r#"{"ok":false,"reason":"background_running","detail":"Background command 1 is still running: read it with command_status, or stop it first."}"#
    );
    for tool in ["run_check", "try_input_variants"] {
        assert_eq!(
            call(tool, json!({})).to_string(),
            r#"{"ok":false,"reason":"background_running","id":1,"detail":"Background command 1 is still running; only run_command can run beside it: read it with command_status, or stop it with command_status stop=\"true\"."}"#
        );
    }
    assert_eq!(
        call("command_status", json!({"id":"99"})).to_string(),
        r#"{"ok":false,"reason":"unknown_command_id","running":[1]}"#
    );
    assert_eq!(call("command_status", json!({"id":"1","stop":"true"}))["running"], false);
    assert_eq!(
        call("command_status", json!({"id":"1"})).to_string(),
        r#"{"ok":false,"reason":"unknown_command_id","running":[]}"#
    );
    assert_eq!(call("run_check", json!({"profile":"node_check"}))["ok"], true);
}

#[test]
fn observe_prerequisites_and_duration() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut inputs = contract("rust");
    let cli = initialized(&h, inputs.clone(), ClassAttrs::default());
    let refused = reply(&cli, &h, "observe_app", json!({}));
    assert_eq!(refused["reason"], "observation_unavailable");
    assert!(refused["detail"].as_str().unwrap().contains("host_support"));
    inputs["needs_launch"] = json!(true);
    inputs["window_app"] = json!(true);
    let job = initialized(&h, inputs, ClassAttrs::default());
    job.prepare_support(&h, false).unwrap();
    let observe = |seconds| reply(&job, &h, "observe_app", json!({"seconds":seconds,"keys":"","screen":"","screen_after":""}));
    assert_eq!(observe("6"), refused, "no workspace probe");
    *ws.observed.lock().unwrap() = Some(json!({"ok":true,"frames":[]}));
    assert_eq!(
        observe("six").to_string(),
        r#"{"ok":false,"reason":"invalid_seconds","detail":"seconds is a number, such as \"6\"."}"#
    );
    assert_eq!(observe("6")["ok"], true);
}

#[test]
fn variant_inputs_and_original_output_can_be_corrected() {
    let ws = MemWs::with(&[("a.csv", "name,score\nA,1\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = initialized(&h, contract("python"), ClassAttrs::default());
    let run = |how, input, command| reply(&job, &h, "try_input_variants", json!({"how":how,"input":input,"command":command}));
    assert_eq!(
        run("other", "a.csv", "cat").to_string(),
        r#"{"ok":false,"reason":"invalid_how","allowed":["file","stdin"]}"#
    );
    assert_eq!(
        run("file", "missing", "cat missing").to_string(),
        r#"{"ok":false,"reason":"file_missing","files":["a.csv"],"detail":"input must be a project file or a text file you wrote under build/."}"#
    );
    assert_eq!(run("file", "a.csv", "cat '").to_string(), INVALID_COMMAND);
    assert_eq!(
        run("file", "a.csv", "cat a.csv.bak").to_string(),
        r#"{"ok":false,"reason":"input_not_in_command","detail":"a.csv must appear as its own argument of command, or pass how=stdin."}"#
    );
    *ws.shell.lock().unwrap() = Some(json!({"ok":false,"exit_code":2,"reason":"command_failed","stderr":"problem"}));
    assert_eq!(
        run("stdin", "a.csv", "cat").to_string(),
        r#"{"ok":false,"reason":"original_input_failed","exit_code":2,"timed_out":false,"run_reason":"command_failed","stderr":"problem","detail":"The program must first work on this input and print its result: this tool compares what it prints on the original input with what it prints on each variant."}"#
    );
    *ws.shell.lock().unwrap() = Some(json!({"ok":true,"exit_code":0,"stdout":""}));
    assert_eq!(
        run("stdin", "a.csv", "cat").to_string(),
        r#"{"ok":false,"reason":"no_output","exit_code":0,"timed_out":false,"stderr":"","detail":"The program must first work on this input and print its result: this tool compares what it prints on the original input with what it prints on each variant."}"#
    );
    *ws.shell.lock().unwrap() = Some(json!({"ok":true,"stdout":"constant\n"}));
    let recovered = run("file", "a.csv", "cat a.csv");
    assert_eq!(recovered["ok"], true, "{recovered}");
    assert!(recovered["variants"].as_str().unwrap().contains(" | same | "));
}

#[test]
fn stdlib_only_stops_python_installs_before_the_shell_even_in_open_jobs() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    *ws.shell.lock().unwrap() = Some(json!({"ok":true,"exit_code":0,"stdout":"ok"}));
    for (role, request) in [
        ("development", "In Python usa solo la libreria standard. Scrivi ed esegui i test."),
        ("development", "Usa solo la libreria standard senza dipendenze esterne e includi test."),
        ("backend", "Use only the standard library without installing packages."),
        ("backend", "Standard library only. Tests may not use third-party dependencies."),
        ("development", "Usa solo la libreria standard e includi test."),
        ("backend", "Build a Python service using only the standard library, including the tests."),
        ("development", "Python 3, stdlib-only. Include tests."),
        ("backend", "Scrivi il backend Python con la sola libreria standard."),
    ] {
        let mut inputs = contract("python");
        inputs["request"] = s(request);
        inputs["role"] = s(role);
        let job = initialized(&h, inputs, ClassAttrs::default());
        for (tool, args) in [
            ("run_command", json!({"command":"source .venv/bin/activate && pip install tomli"})),
            ("run_command", json!({"command":"python3 -m pip install wheel","background":true})),
            ("run_command", json!({"command":"cd src&&.venv/bin/pip3 install click","on":"previous"})),
            ("try_input_variants", json!({"command":"pip install colorama","input":"data.csv"})),
        ] {
            let result = reply(&job, &h, tool, args);
            assert_eq!(result["reason"], "python_stdlib_only", "{request} {tool}: {result}");
        }
        let helper = block(job.call_tool_for_helper(&h, "run_command", &json!({"command":"pip install wheel"}), 2)).unwrap().0.unwrap();
        assert_eq!(helper["reason"], "python_stdlib_only");
    }
    assert!(ws.shells.lock().unwrap().is_empty() && ws.opened.lock().unwrap().is_empty());
}

#[test]
fn stdlib_only_honors_the_original_on_resume_and_the_offline_package_tool() {
    let ws = MemWs::with(&[]);
    *ws.shell.lock().unwrap() = Some(json!({"ok":true,"exit_code":0,"stdout":"ok"}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let original = "Build a Python file converter. Standard library only.";
    let mut inputs = crate::job_runner::contract_for(&json!({"language":"python"}), original).unwrap();
    inputs["continues"] = json!(true);
    inputs["resume_context"] = json!({"tracked":1,"last_plan":"install an extra package"});
    let job = initialized(&h, inputs, ClassAttrs::default());
    for level in ["open", "ask", "strict", "protected"] {
        *ws.level.lock().unwrap() = level.into();
        let result = reply(&job, &h, "run_command", json!({"command":"pip install rich"}));
        assert_eq!(result["reason"], "python_stdlib_only", "{level}: {result}");
        if level != "open" {
            let offline = reply(&job, &h, "install_package", json!({"name":"rich","ecosystem":"pip"}));
            assert_eq!(offline["reason"], "python_stdlib_only", "{level}: {offline}");
        }
    }
}

#[test]
fn stdlib_only_leaves_explicit_test_exceptions_negations_and_other_commands_alone() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    *ws.shell.lock().unwrap() = Some(json!({"ok":true,"exit_code":0,"stdout":"ok"}));
    for request in [
        "Use Python and install dependencies as needed.",
        "Non usare solo la libreria standard. Installa le dipendenze.",
        "Do not limit this to the standard library only.",
        "Use not only the standard library but also a testing framework.",
        "Python stdlib only except for test dependencies.",
        "Usa solo la libreria standard. Per i test puoi installare librerie esterne.",
        "Usa solo la libreria standard, per i test è ammesso un pacchetto esterno.",
        "Usa solo la libreria standard, per i test è consentita una libreria esterna.",
        "Usa solo la libreria standard se possibile.",
        "Don't restrict this to only the standard library.",
        "Use only the standard library if possible.",
        "Standard library only for production. You may use packages for tests.",
    ] {
        let mut inputs = contract("python");
        inputs["request"] = s(request);
        let job = initialized(&h, inputs, ClassAttrs::default());
        let result = reply(&job, &h, "run_command", json!({"command":"pip install rich"}));
        assert_eq!(result["ok"], true, "{request}: {result}");
    }
    let mut inputs = contract("python");
    inputs["request"] = s("Only use Python's standard library.");
    let job = initialized(&h, inputs, ClassAttrs::default());
    for command in ["python3 -m unittest", "python3 -m pip list", "pip install --help", "echo 'example: pip install a'", "pwd # pip install b"] {
        let result = reply(&job, &h, "run_command", json!({"command":command}));
        assert_eq!(result["ok"], true, "{command}: {result}");
    }
    assert_eq!(reply(&job, &h, "run_command", json!({"command":"pip install rich"}))["reason"], "python_stdlib_only");
    let mut other = contract("node");
    other["request"] = s("Use only the standard library for the JavaScript part.");
    let other = initialized(&h, other, ClassAttrs::default());
    assert_eq!(reply(&other, &h, "run_command", json!({"command":"pip install rich"}))["ok"], true);
}

#[test]
fn pip_install_guard_reflects_the_terminal_level() {
    let ws = MemWs::with(&[]);
    *ws.shell.lock().unwrap() = Some(json!({"ok":true,"exit_code":0,"stdout":""}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = initialized(&h, contract("python"), ClassAttrs::default());
    let run = |command| reply(&job, &h, "run_command", json!({"command":command}));
    let plain = "pip install wheel";
    let elsewhere = "pip install --target vendor wheel";
    for level in ["protected", "ask"] {
        *ws.level.lock().unwrap() = level.into();
        assert_eq!(
            run(elsewhere).to_string(),
            r#"{"ok":false,"reason":"pip_install_elsewhere","detail":"Install with a plain `pip install NAME` (no --target, --user or --prefix): it goes into the project's own Python, build/venv, which is the python3 of this terminal and the one the person is told to use."}"#
        );
    }
    *ws.level.lock().unwrap() = "strict".into();
    assert_eq!(
        run(plain).to_string(),
        r#"{"ok":false,"reason":"use_install_package","detail":"Install libraries with the install_package tool (ecosystem \"pip\", one name per call), not with pip in a command: it prepares build/venv with its own Python, and the person is told to run the program with build/venv/bin/python3. Then run your program with build/venv/bin/python3 too."}"#
    );
    assert!(ws.shells.lock().unwrap().is_empty());
    *ws.level.lock().unwrap() = "protected".into();
    assert_eq!(run(plain)["ok"], true);
    assert_eq!(ws.shells.lock().unwrap().len(), 1);
}

#[test]
fn variant_io_refusals_recover_after_the_workspace_is_available() {
    let ws = MemWs::with(&[("a.csv", "name,score\nA,1\n")]);
    *ws.shell.lock().unwrap() = Some(json!({"ok":true,"stdout":"constant\n"}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = initialized(&h, contract("python"), ClassAttrs::default());
    let run = || reply(&job, &h, "try_input_variants", json!({"command":"cat a.csv","input":"a.csv","how":"file"}));

    *ws.unreadable_source.lock().unwrap() = Some("a.csv".into());
    assert_eq!(run().to_string(), r#"{"ok":false,"reason":"unreadable_input"}"#);
    assert!(ws.shells.lock().unwrap().is_empty());
    *ws.unreadable_source.lock().unwrap() = None;

    // The original loop exposes the first 200 characters of the filesystem error.
    let prefix = "à".repeat(200);
    *ws.output_write_error.lock().unwrap() = Some(format!("{prefix}more"));
    let expected = format!(r#"{{"ok":false,"reason":"variants_not_written","detail":"{prefix}"}}"#);
    assert_eq!(run().to_string(), expected);
    assert_eq!(ws.shells.lock().unwrap().len(), 1);
    *ws.output_write_error.lock().unwrap() = None;

    let recovered = run();
    assert_eq!(recovered["ok"], true, "{recovered}");
    assert!(recovered["variants"].as_str().unwrap().contains(" | same | "));
}
