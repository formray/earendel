/// A check that runs past the job's deadline.
struct RaiseTimeout;

impl Callable for RaiseTimeout {
    fn identity(&self) -> u64 {
        self as *const RaiseTimeout as u64
    }
    fn call<'a>(&'a self, _args: Vec<Value>, _kwargs: Map<String, Value>, _scope: Scope) -> Fut<'a, JR<Value>> {
        Box::pin(async { Err(JobError::timeout("developer_deadline")) })
    }
    fn call_sync(&self, _args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        Err(JobError::timeout("developer_deadline"))
    }
}


// -- The terminal levels (founder decision 2026-11-26) ---------------------------------------

fn level_job(ws: &MemWs, level: &str, language: &str) -> Job {
    *ws.level.lock().unwrap() = level.to_string();
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": "", "backend": if level == "open" { "open" } else { "protected" }}));
    tool_job(contract(language))
}

/// 32 of 103 failed commands on 2026-11-26 were «command not found» (cargo, pip, pytest): in a
/// normal terminal the command runs as typed, with no detour through a check and no refusal.
#[test]
fn in_a_normal_terminal_cargo_and_pip_run_as_typed() {
    let ws = MemWs::with(&[("Cargo.toml", "[package]\nname = \"x\"\n"), ("src/main.rs", "fn main() {}\n")]);
    let cancel = Flag::default();
    let job = level_job(&ws, "protected", "rust");
    let h = host(&ws, &cancel, None, None, None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    for (turn, command) in ["cargo build --release 2>&1", "cargo init --name x", "pip install pandas", "python3 -m pip install -r requirements.txt", "pytest -q"].iter().enumerate() {
        let out = block(job.run_command(&h, command, turn as i64 + 1, &Value::Null, true)).unwrap();
        assert_eq!(out["ok"], json!(true), "{command}: {out}");
        assert!(out.get("profile").is_none() && out.get("host_note").is_none(), "{command} ran as typed: {out}");
    }
    assert_eq!(ws.shells.lock().unwrap().len(), 5, "{:?}", ws.shells.lock().unwrap());
    assert!(!job.history().iter().any(|r| r["phase"] == "check"), "no check stood in for cargo");
    // Only an install that would miss the project's Python is sent back.
    let elsewhere = block(job.run_command(&h, "pip install --target libs pandas", 9, &Value::Null, true)).unwrap();
    assert_eq!(elsewhere["reason"], json!("pip_install_elsewhere"), "{elsewhere}");
    assert!(py::str_or_empty(&elsewhere["detail"]).contains("build/venv"), "{elsewhere}");
    assert_eq!(ws.shells.lock().unwrap().len(), 5, "that one did not run");
}

/// The model must be able to tell the wall from a fault of its code: a refused path and a refused
/// download each say what the terminal is closed to and what works instead.
#[test]
fn the_protected_terminal_names_its_wall_when_a_command_hits_it() {
    // builds_or_installs is gone with the 120/600 s split it chose between (founder decision 2026-11-29).
    use crate::tool_loop::{goes_outside, pip_elsewhere, wall_sign};
    assert_eq!(wall_sign("touch: /tmp/x: Operation not permitted"), Some("folder"));
    assert_eq!(wall_sign("curl: (6) Could not resolve host: example.com"), Some("network"));
    assert_eq!(wall_sign("getaddrinfo ENOTFOUND registry.npmjs.org"), Some("network"));
    assert_eq!(wall_sign("ERROR: No matching distribution found for torch"), Some("install"));
    assert_eq!(wall_sign("npm error code ENOTCACHED"), Some("install"));
    // Live 2026-11-27: `npm install --save-dev jest supertest` failed whole for supertest alone, and
    // the job then did without jest too. The note names the one that is missing.
    use crate::tool_loop::missing_library;
    assert_eq!(missing_library("npm error request to https://registry.npmjs.org/supertest failed: cache mode is 'only-if-cached'").as_deref(), Some("supertest"));
    assert_eq!(missing_library("ERROR: No matching distribution found for torch").as_deref(), Some("torch"));
    assert_eq!(missing_library("error: no matching package named `tokio-magic` found").as_deref(), Some("tokio-magic"));
    assert_eq!(missing_library("AssertionError"), None);
    assert_eq!(wall_sign("AssertionError: 3 != 4"), None);
    assert_eq!(wall_sign("FileNotFoundError: data.csv"), None);
    assert!(pip_elsewhere("pip install -t build/x pandas") && pip_elsewhere("pip install --user x") && !pip_elsewhere("pip install pandas --quiet"));
    let root = "/owned-fixture/project/";
    for (command, kind) in [("curl -s https://example.com", "network"), ("git clone https://github.com/a/b", "network"), ("cd x && brew install jq", "network"),
                            ("cp out.csv ~/Desktop/", "folder"), ("ls /Users/someone/Documents", "folder"), ("echo x > /tmp/x.txt", "folder"), ("cat $HOME/.zshrc", "folder")] {
        assert_eq!(goes_outside(command, root), Some(kind), "{command}");
    }
    for command in ["python3 main.py data.csv", "git status", "git init", "curl.py --help", "cat /owned-fixture/project/main.py", "curl -s http://127.0.0.1:51107/items", "ls /usr/bin", "pip install pandas"] {
        assert_eq!(goes_outside(command, root), None, "{command}");
    }
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let job = level_job(&ws, "protected", "python");
    let h = host(&ws, &cancel, None, None, None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    *ws.shell.lock().unwrap() = Some(json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": "zsh:1: operation not permitted: /tmp/out.txt", "backend": "protected"}));
    let out = block(job.run_command(&h, "python3 main.py > /tmp/out.txt", 1, &Value::Null, true)).unwrap();
    let note = py::str_or_empty(&out["host_note"]);
    assert!(note.contains("outside the project folder") && note.contains("$TMPDIR") && !note.contains("only in build/"), "{out}");
    *ws.shell.lock().unwrap() = Some(json!({"ok": false, "exit_code": 6, "stdout": "", "stderr": "curl: (6) Could not resolve host: example.com", "backend": "protected"}));
    let out = block(job.run_command(&h, "curl -sO https://example.com/data.csv", 2, &Value::Null, true)).unwrap();
    let note = py::str_or_empty(&out["host_note"]);
    assert!(note.contains("only the official package registries") && note.contains("any other host stays closed"), "{out}");
    // The registry proxy's refusal is the same wall, in the words the tools print (captured in the
    // protected sandbox, 2026-11-29: curl and git, cargo, pip pointed at another index, npm).
    for (turn, stderr) in [
        "curl: (56) CONNECT tunnel failed, response 403",
        "Cloning into 'build/x'...\nfatal: unable to access 'https://github.com/rust-lang/cfg-if/': CONNECT tunnel failed, response 403",
        "Caused by:\n  [56] Failure when receiving data from the peer (CONNECT tunnel failed, response 403); class=Net (12)",
        "WARNING: Retrying (Retry(total=0, connect=None, read=None, redirect=None, status=None)) after connection broken by 'OSError(\"Tunnel connection failed: 403 Forbidden by Earendel: a job's terminal reaches only the official package registries (pypi.org, files.pythonhosted.org, registry.npmjs.org, crates.io, nodejs.org)\")': /simple/six/\nERROR: Could not find a version that satisfies the requirement six (from versions: none)\nERROR: No matching distribution found for six",
        "npm error code E403\nnpm error 403 403 Forbidden by Earendel: a job's terminal reaches only the official package registries (pypi.org, files.pythonhosted.org, registry.npmjs.org, crates.io, nodejs.org) - GET https://example.com/x.tgz",
    ].into_iter().enumerate() {
        *ws.shell.lock().unwrap() = Some(json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": stderr, "backend": "protected"}));
        let out = block(job.run_command(&h, "python3 fetch.py", 3 + turn as i64, &Value::Null, true)).unwrap();
        assert!(py::str_or_empty(&out["host_note"]).contains("only the official package registries"), "{stderr}: {out}");
    }
    job.with_state(|st| assert!(ws.opened.lock().unwrap().is_empty() && st.tl.delivery_notes.is_empty(), "protected never runs open"));
}

/// A gate that answers every outside question the same way, and keeps what it was asked.
struct OutsideGate {
    yes: bool,
    asked: Mutex<Vec<(String, String)>>,
}

impl crate::command_approval::CommandApprovals for OutsideGate {
    fn ask(&self, _: &[String], _: &str, _: &str) -> crate::command_approval::Ask {
        crate::command_approval::Ask::Run
    }
    fn ask_outside(&self, argv: &[String], why: &str, _: &str, _: &str) -> crate::command_approval::Ask {
        self.asked.lock().unwrap().push((argv.last().cloned().unwrap_or_default(), why.to_string()));
        crate::command_approval::Ask::Pending("o1".into())
    }
    fn answer(&self, _: &str) -> Option<bool> {
        Some(self.yes)
    }
    fn withdraw(&self, _: &str) {}
}

/// «Chiedi»: inside the project nothing is asked; what goes outside is asked one command at a time,
/// before it runs when the command names it, after it stopped at the wall otherwise. A yes runs that
/// one command open and the delivery says so; a no runs nothing outside.
#[test]
fn ask_runs_a_command_open_only_after_the_persons_yes() {
    let run = |yes: bool| {
        let gate: &'static OutsideGate = Box::leak(Box::new(OutsideGate { yes, asked: Mutex::new(Vec::new()) }));
        crate::command_approval::TEST_GATE.with(|g| g.set(Some(gate)));
        let ws = MemWs::with(&[("main.py", "print(1)\n")]);
        let cancel = Flag::default();
        let job = level_job(&ws, "ask", "python");
        let h = host(&ws, &cancel, None, None, None);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(12);
        let inside = block(job.run_command(&h, "python3 main.py", 1, &Value::Null, true)).unwrap();
        assert_eq!(inside["ok"], json!(true));
        assert!(gate.asked.lock().unwrap().is_empty(), "work inside the project is never asked");
        let named = block(job.run_command(&h, "curl -sO https://example.com/data.csv", 2, &Value::Null, true)).unwrap();
        *ws.shell.lock().unwrap() = Some(json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": "ERROR: No matching distribution found for torch", "backend": "protected"}));
        let hit = block(job.run_command(&h, "pip install torch", 3, &Value::Null, true)).unwrap();
        crate::command_approval::TEST_GATE.with(|g| g.set(None));
        let (asked, shells, opened) = (gate.asked.lock().unwrap().clone(), ws.shells.lock().unwrap().clone(), ws.opened.lock().unwrap().clone());
        // Read the notes separately from the full job history.
        let notes = job.with_state(|st| st.tl.delivery_notes.clone());
        let history = job.history();
        (named, hit, asked, shells, opened, notes, history)
    };
    let (named, hit, asked, protected, opened, notes, history) = run(true);
    assert_eq!((named["ok"].clone(), hit["ok"].clone()), (json!(true), json!(true)), "{named} {hit}");
    assert_eq!(asked.iter().map(|(c, _)| c.as_str()).collect::<Vec<_>>(), ["curl -sO https://example.com/data.csv", "pip install torch"]);
    assert!(asked[0].1.contains("rete") && asked[1].1.contains("riparte da capo"), "the card says why, and that it runs again: {asked:?}");
    assert_eq!(protected.len(), 2, "the named one never ran protected: {protected:?}");
    assert!(protected[0].contains("main.py") && protected[1] == "pip install torch", "{protected:?}");
    assert_eq!(opened, ["curl -sO https://example.com/data.csv", "pip install torch"]);
    assert_eq!(notes.len(), 1, "the delivery says some commands ran open, once: {notes:?}");
    assert!(notes[0].contains("terminale aperto") && notes[0].contains("Rivedi o annulla"), "{notes:?}");
    assert_eq!(history.iter().filter(|r| r["phase"] == "command_opened").count(), 2);
    let (named, hit, asked, protected, opened, notes, _) = run(false);
    assert_eq!(named.to_string(),
        r#"{"ok":false,"reason":"command_denied","detail":"The person did not allow this command outside the project (network). Do the work inside the project folder, without the network, or explain in your answer why it is needed."}"#);
    assert_eq!(hit["ok"], json!(false), "the protected result stands: {hit}");
    assert!(py::str_or_empty(&hit["host_note"]).contains("«torch» was not found"), "the note names the library: {hit}");
    assert_eq!((asked.len(), protected.len(), opened.len(), notes.len()), (2, 2, 0, 0), "a no runs nothing outside");
}

/// Audit 2026-11-29: at the open level the checks ran in the offline sandbox; they now run open (the
/// sandbox's terminal_levels test), and a check that ran open puts the same note in the delivery.
#[test]
fn a_check_that_ran_open_says_so_in_the_delivery() {
    let ws = MemWs::with(&[("main.py", "print(1)\n"), ("tests/test_main.py", "import unittest\n")]);
    ws.results.lock().unwrap().insert("python_test".into(), json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": "OK\n", "backend": "open"}));
    let cancel = Flag::default();
    let job = level_job(&ws, "open", "python");
    let h = host(&ws, &cancel, None, None, None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    let arguments = job.tool_arguments("run_check", &json!({"profile": "python_test", "path": "tests"})).unwrap();
    let _ = block(job.call_tool(&h, "run_check", &arguments, 1)).unwrap();
    let notes = job.with_state(|st| st.tl.delivery_notes.clone());
    assert!(notes.len() == 1 && notes[0].contains("terminale aperto"), "{notes:?}");
}

/// Audit 2026-11-29 (review): a background server that asked for port 3000 is served on a leased
/// port; a command beside it that requests port 3000 is refused, and its answer names the port that
/// serves it, read from the server's own output.
#[test]
fn a_request_to_a_servers_asked_port_is_told_the_port_that_serves_it() {
    let ws = MemWs::with(&[("server.js", "require('http').createServer().listen(3000)\n")]);
    let run = Arc::new(FakeRun { ports: vec![41001, 41002, 41003], ..FakeRun::default() });
    *run.printed.lock().unwrap() = "earendel: port 3000 is served on 127.0.0.1:41003 in this job (only the ports in $EARENDEL_TEST_PORTS listen here)\n".into();
    *ws.background.lock().unwrap() = Some(run);
    let cancel = Flag::default();
    let job = level_job(&ws, "protected", "node");
    *ws.shell.lock().unwrap() = Some(json!({"ok": false, "exit_code": 7, "stdout": "", "stderr": "curl: (7) Failed to connect to localhost port 3000 after 0 ms: Couldn't connect to server", "backend": "protected"}));
    let h = host(&ws, &cancel, None, None, None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    let call = |name: &str, arguments: Value| {
        let arguments = job.tool_arguments(name, &arguments).unwrap();
        block(job.call_tool(&h, name, &arguments, 1)).unwrap().0.unwrap()
    };
    let started = call("run_command", json!({"command": "node server.js", "background": "true"}));
    assert!(py::str_or_empty(&started["detail"]).contains("prints which"), "{started}");
    let refused = call("run_command", json!({"command": "curl -s localhost:3000"}));
    let note = py::str_or_empty(&refused["host_note"]);
    assert!(note.contains("127.0.0.1:41003") && note.contains("port 3000"), "{refused}");
}

/// The open terminal asks nothing and the delivery says the job ran there.
#[test]
fn a_job_in_the_open_terminal_says_so_in_the_delivery() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let job = level_job(&ws, "open", "python");
    let h = host(&ws, &cancel, None, None, None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    let out = block(job.run_command(&h, "curl -sO https://example.com/data.csv && cp data.csv ~/Desktop/", 1, &Value::Null, true)).unwrap();
    assert_eq!(out["ok"], json!(true), "{out}");
    assert_eq!(ws.shells.lock().unwrap().len(), 1, "it ran through the workspace, whose level is open");
    let notes = job.with_state(|st| st.tl.delivery_notes.clone());
    assert!(notes.len() == 1 && notes[0].contains("terminale aperto"), "{notes:?}");
    let system = job.opening(&h).ok().and_then(|m| m[0]["content"].as_str().map(str::to_string));
    if let Some(system) = system {
        assert!(system.contains(crate::developer_tools::TERMINAL_OPEN) && !system.contains(crate::developer_tools::TERMINAL_WALL));
    }
}


/// Live 2026-11-27 (Rust with serde_json): after every write the host compiled main.rs with rustc
/// alone, which cannot see a cargo package's crates, and answered «cannot find crate»: the model
/// wrote the same right file six times. A package with dependencies gets no rustc diagnosis.
#[test]
fn a_cargo_package_with_crates_gets_no_rustc_diagnosis_after_a_write() {
    let run = |manifest: &str| {
        let ws = MemWs::with(&[("Cargo.toml", manifest), ("src/main.rs", "fn main() {}\n")]);
        ws.diagnose.store(true, Ordering::SeqCst);
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(contract("rust"));
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(8);
        let found = block(job.write_diagnostics(&h, "src/main.rs")).unwrap();
        let ran = ws.runs.lock().unwrap().iter().filter(|r| r.0 == "diagnose").count();
        (found.is_some(), ran)
    };
    assert_eq!(run("[package]\nname = \"x\"\n\n[dependencies]\nserde_json = \"1.0\"\n"), (false, 0));
    assert_eq!(run("[package]\nname = \"x\"\n\n[dependencies]\n"), (true, 1), "std only: rustc sees everything");
}

/// Prova guidata 2026-11-27 (Rust letter counter on Medium): the model wrote a six-step plan, all
/// `todo`, then initialised the project, wrote main.rs, built it and passed four tests without
/// touching the plan again; the chat showed «Plan · 0 of 6 done» to the end. A plan with nothing
/// doing is told to mark the step it starts; after three calls without an update, the next result
/// shows the plan and asks for its update, at most once every three calls.
#[test]
fn a_plan_left_untouched_is_brought_back_to_the_model() {
    use crate::tool_loop::{checked_plan, plan_reminder};
    let (_, note) = checked_plan(&json!([{"step": "init", "status": "todo"}, {"step": "code"}])).unwrap();
    assert!(note.is_some_and(|n| n.contains("doing")), "nothing doing: told to mark the step it starts");
    let plan = json!([{"step": "Initialise the cargo project", "status": "todo"}, {"step": "Write main.rs", "status": "todo"}]);
    assert_eq!(plan_reminder(&plan, 2), None, "two calls: not yet");
    let reminder = plan_reminder(&plan, 3).unwrap();
    assert!(reminder.contains("- [todo] Initialise the cargo project") && reminder.contains("update_plan"), "{reminder}");
    let done = json!([{"step": "a", "status": "done"}, {"step": "b", "status": "done"}]);
    assert_eq!(plan_reminder(&done, 9), None, "a finished plan needs nothing");
    assert_eq!(plan_reminder(&Value::Null, 9), None, "no plan, no reminder");
    let job = tool_job(json!({}));
    job.init_tool_loop(80);
    job.with_state(|st| st.tl.plan = plan.clone());
    let shown: Vec<bool> = (0..7).map(|_| {
        let mut result = json!({"ok": true});
        job.remind_plan("list_files", &mut result);
        result.get("plan_reminder").is_some()
    }).collect();
    assert_eq!(shown, [false, false, true, false, false, true, false]);
    let mut after = json!({"ok": true});
    job.remind_plan("update_plan", &mut after);
    assert!(after.get("plan_reminder").is_none(), "the plan call itself resets the count");
}

/// The delivery's facts and the job's result name the model and the level its turns thought at, as
/// the engine applied them (2026-11-29).
#[test]
fn the_facts_and_the_result_name_the_model_and_the_level_that_ran() {
    let ws = MemWs::with(&[("main.sh", "echo ok\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("shell"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    assert!(job.facts().iter().all(|f| f["by"] != "engine"), "no turn yet, nothing said");
    job.with_state(|st| st.tl.reasoning = Some(json!({"model": "Gemma 4 26B-A4B", "level": "acceso", "tokens": null, "effort": null})));
    let facts = job.facts();
    assert_eq!((facts[0]["by"].clone(), facts[0]["model"].clone(), facts[0]["level"].clone()), (json!("engine"), json!("Gemma 4 26B-A4B"), json!("acceso")));
    let summary: serde_json::Map<String, Value> = job.summary_fields().into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    assert_eq!(summary["reasoning"]["level"], "acceso");
}

/// A job's thinking follows the person's level when they chose one (2026-11-29); without a choice
/// the job's rule stays. The old token levels mean On.
#[test]
fn a_chosen_level_sets_the_jobs_thinking_and_no_choice_keeps_the_measured_rules() {
    use crate::developer_tools::chosen_thinking;
    for none in ["auto", "ultra", "", "effort:"] {
        assert_eq!(chosen_thinking(none), None, "{none}");
    }
    assert_eq!(chosen_thinking("spento"), Some(json!(false)));
    assert_eq!(chosen_thinking("acceso"), Some(json!(true)));
    assert_eq!(chosen_thinking("alto"), None, "an old level only capped thinking: no choice");
    assert_eq!(chosen_thinking("effort:high"), Some(json!("high")));
    assert!(crate::developer_tools::ToolsConfig::default().think_level.is_none(), "no choice by default");
}

/// The person's level reaches the model call of the job's turn; without a choice the turn is sent
/// as before (2026-11-29). No token cap of Earendel's goes with it.
#[test]
fn a_jobs_turn_sends_the_chosen_level_and_none_without_a_choice() {
    for (level, think) in [(Some("spento"), json!(false)), (Some("effort:high"), json!("high")), (Some("effort:medium"), json!("medium")), (None, json!(true))] {
        let ws = MemWs::with(&[("main.sh", "echo ok\n")]);
        let cancel = Flag::default();
        let actor = Script::new(vec![turn(vec![]), turn(vec![])]);
        let h = host(&ws, &cancel, Some(&actor), None, None);
        let job = tool_job(contract("shell"));
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(2);
        job.with_state(|st| st.tl.cfg.think_level = level.map(str::to_string));
        let _ = block(job.run_tool_loop(&h));
        let sent = actor.options.lock().unwrap()[0].clone();
        assert_eq!(sent["think"], think, "{level:?}: {sent:?}");
        assert!(sent.get("thinking_budget_tokens").is_none(), "{level:?}: {sent:?}");
    }
}

/// The reasoning allowance of a job's turn (0.5.0 s3, a switch, off by default): read from
/// `EARENDEL_ACTOR_THINK_TOKENS`; a value Inkling was measured not to answer under (0, 8, 16 on
/// b12649, LEARNINGS 2026-11-24) or no number turns it off.
#[test]
fn the_turn_reasoning_allowance_is_off_unless_a_usable_number_is_set() {
    use crate::developer_tools::actor_think_tokens;
    for off in [None, Some(""), Some("0"), Some("16"), Some("many"), Some("-4096")] {
        assert_eq!(actor_think_tokens(off), None, "{off:?}");
    }
    assert_eq!(actor_think_tokens(Some("64")), Some(64));
    assert_eq!(actor_think_tokens(Some(" 8192 ")), Some(8192));
    assert!(crate::developer_tools::ToolsConfig::default().actor_think_tokens.is_none() || std::env::var("EARENDEL_ACTOR_THINK_TOKENS").is_ok(), "off by default");
}

/// With the allowance on, every turn of the job's own rules carries it to the sampler, the act-now
/// turn too (Inkling still reasons at «none»), and never as the host's byte stop, which dropped the
/// turn and asked again (founder 2026-11-29). A level the person chose is left as they chose it.
#[test]
fn a_jobs_turn_carries_the_reasoning_allowance_to_the_sampler_and_never_as_a_stop() {
    for (level, allowance) in [(None, Some(8192)), (Some("effort:high"), None)] {
        let ws = MemWs::with(&[("main.sh", "echo ok\n")]);
        let cancel = Flag::default();
        let actor = Script::new(vec![turn(vec![]), turn(vec![]), turn(vec![])]);
        let h = host(&ws, &cancel, Some(&actor), None, None);
        let job = tool_job(contract("shell"));
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(3);
        job.with_state(|st| {
            st.tl.cfg.think_level = level.map(str::to_string);
            st.tl.cfg.actor_think_tokens = Some(8192);
        });
        let _ = block(job.run_tool_loop(&h));
        let sent = actor.options.lock().unwrap().clone();
        assert!(sent.len() >= 2, "{sent:?}");
        for options in &sent {
            assert_eq!(options.get("thinking_budget_tokens").cloned(), allowance.map(|t| json!(t)), "{level:?}: {options:?}");
            assert_eq!(options["think_budget"], json!(0), "no stop of the host's: {options:?}");
        }
        if level.is_none() {
            assert!(sent.iter().any(|o| o["think"] == json!(false)), "an act-now turn was sent and kept the allowance: {sent:?}");
        }
    }
}

/// A bench job can run at a reasoning level the way the app sets it (0.5.0 s3, a measurement switch,
/// off by default): `EARENDEL_JOB_THINK_LEVEL` holds the value the app's job level gives
/// (`effort:low` …); the turn then sends that effort, not a cap.
#[test]
fn a_bench_job_runs_at_the_level_the_app_would_set_and_only_when_asked() {
    use crate::developer_tools::job_think_level;
    for off in [None, Some(""), Some("  ")] {
        assert_eq!(job_think_level(off), None, "{off:?}");
    }
    assert_eq!(job_think_level(Some(" effort:low ")).as_deref(), Some("effort:low"));
    assert!(crate::developer_tools::ToolsConfig::default().think_level.is_none() || std::env::var("EARENDEL_JOB_THINK_LEVEL").is_ok(), "off by default");

    let ws = MemWs::with(&[("main.sh", "echo ok\n")]);
    let cancel = Flag::default();
    let actor = Script::new(vec![turn(vec![]), turn(vec![]), turn(vec![])]);
    let h = host(&ws, &cancel, Some(&actor), None, None);
    let job = tool_job(contract("shell"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    job.with_state(|st| st.tl.cfg.think_level = job_think_level(Some("effort:low")));
    let _ = block(job.run_tool_loop(&h));
    let sent = actor.options.lock().unwrap().clone();
    assert_eq!(sent.first().map(|o| o["think"].clone()), Some(json!("low")), "{sent:?}");
    assert!(sent.iter().all(|o| o.get("thinking_budget_tokens").is_none()), "a level is never capped: {sent:?}");
}


// -- Audit 2026-11-29, group job-loop ------------------------------------------------------

/// One call through the repeat guard, as the loop makes it.
fn guarded(job: &Job, h: &Host<'_>, name: &str, arguments: Value, turn: i64) -> Value {
    let arguments = job.tool_arguments(name, &arguments).unwrap();
    block(job.guarded_call(h, name, &arguments, turn)).unwrap().0
}

#[test]
fn paired_services_require_the_live_id_and_stop_independently_on_the_open_terminal() {
    use crate::job_runner::RustWs;
    use std::time::{Duration, Instant};
    let temp = std::env::temp_dir().join(format!("earendel-pair-{}", crate::journal::new_job_id()));
    let config = earendel_sandbox::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let ws = RustWs::open_at(&temp, &config, None, Default::default(), "open").unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(30);
    let board = job.board();
    board.begin(Some(&temp), None, None, "fixture", "paired services");
    struct Cleanup<'a>(&'a Job, &'a Host<'a>, &'a Path);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            self.0.stop_background(self.1);
            let _ = std::fs::remove_dir_all(self.2);
        }
    }
    let _cleanup = Cleanup(&job, &h, &temp);
    let run = |t, args| guarded(&job, &h, "run_command", args, t);
    let service = |n| format!("echo running > ready-{n}; while [ ! -f go ]; do sleep 0.1; done; echo ok > result-{n}");
    let starter = json!({"command":service(1), "background":true});
    let paired = json!({"command":service(2), "background":true, "alongside":"1"});
    assert_eq!(run(1, starter)["id"], 1);
    assert_eq!(run(2, json!({"command":service(3),"background":true,"alongside":"9"}))["ok"], false);
    let second = run(3, paired.clone());
    assert_eq!(second["id"], 2, "{second}");
    assert_eq!(run(4, json!({"command":service(4),"background":true,"alongside":"1"}))["ok"], false);
    let wait = |ready: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !ready() {
            assert!(start.elapsed() < Duration::from_secs(8), "missing process signal");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    wait(&|| temp.join("ready-1").exists() && temp.join("ready-2").exists());
    let rows = board.snapshot(crate::jobs_host::monotonic());
    assert_eq!(rows["commands"].as_array().unwrap().len(), 2);
    let id = rows["commands"][0]["id"].as_str().unwrap();
    assert_eq!(board.stop(id), crate::agent_board::Stop::Asked);
    wait(&|| job.background_running() == Some(2));
    assert_eq!(job.command_status(&h, "1", false)["cancelled"], true);
    assert_eq!(job.command_status(&h, "2", false)["running"], true);
    std::fs::write(temp.join("go"), "1").unwrap();
    wait(&|| job.background_running().is_none());
    assert_eq!(job.command_status(&h, "2", false)["exit_code"], 0);
    assert_eq!(std::fs::read_to_string(temp.join("result-2")).unwrap(), "ok\n");
    assert!(!temp.join("result-1").exists());
    assert!(!temp.join("ready-3").exists() && !temp.join("ready-4").exists());
    assert_eq!(run(5, paired)["ok"], false, "expired id must never launch a replacement");
    assert_eq!(run(6, json!({"command":"echo continued"}))["stdout"], "continued\n");
    eprintln!("Job dispatch: two live commands, stopped #1, only #2 wrote its output. Wrong, third and expired launches refused. Same job continued.");
}

#[test]
fn interactive_service_search_respects_what_the_terminal_can_offer() {
    for level in ["open", "protected"] {
        let ws = MemWs::with(&[]);
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = level_job(&ws, level, "python");
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(10);
        for (key, tool, open_only) in [("send_line", "command_status", true), ("interactive", "run_command", true),
                                     ("wait_for", "command_status", false), ("tail_lines", "command_status", false)] {
            let result = guarded(&job, &h, "find_tools", json!({"query":key}), 1);
            let offered = py::list(&result["matches"]).iter().any(|spec|
                spec["name"] == tool && spec["parameters"]["properties"].get(key).is_some());
            assert_eq!(offered, !open_only || level == "open", "{level}: {key}");
        }
    }
}

#[test]
fn interactive_service_reads_only_explicit_lines_and_eof_on_its_own_input() {
    let temp = std::env::temp_dir().join(format!("earendel-interactive-{}", crate::journal::new_job_id()));
    let config = earendel_sandbox::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let ws = crate::job_runner::RustWs::open_at(&temp, &config, None, Default::default(), "open").unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(30);
    struct Cleanup<'a>(&'a Job, &'a Host<'a>, &'a Path);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            self.0.stop_background(self.1);
            let _ = std::fs::remove_dir_all(self.2);
        }
    }
    let _cleanup = Cleanup(&job, &h, &temp);
    let cmd = "echo READY; while IFS= read -r value; do echo ACK-$value; done; exit 7";
    let run = |t, args| guarded(&job, &h, "run_command", args, t);
    let status = |t, args| guarded(&job, &h, "command_status", args, t);
    assert_eq!(run(1, json!({"command":cmd,"interactive":true}))["ok"], false);
    assert_eq!(run(2, json!({"command":cmd,"background":true,"interactive":true,"stdin":"no"}))["ok"], false);
    let started = run(3, json!({"command":cmd,"interactive":true,"background":true}));
    assert_eq!(started["interactive"], true, "{started}");
    assert_eq!(status(4, json!({"id":"1","wait_for":"READY","timeout_ms":8000}))["wait_status"], "matched");
    assert_eq!(status(5, json!({"id":"all","send_line":"ignored"}))["ok"], false);
    assert_eq!(status(6, json!({"id":"2","send_line":"ignored"}))["ok"], false);
    assert_eq!(status(7, json!({"id":"1","send_line":"no\nsecond"}))["ok"], false);
    assert!(job.tool_arguments("command_status", &json!({"id":"1","send_line":"no","timeout_ms":1})).is_err());
    let sent = status(8, json!({"id":"1","send_line":"ciao"}));
    assert_eq!(sent["submitted"], true, "{sent}");
    assert!(!sent.to_string().contains("ciao"));
    assert_eq!(status(9, json!({"id":"1","wait_for":"ACK-ciao","timeout_ms":8000}))["matched"], true);
    let last = json!({"id":"1", "tail_lines":1});
    let tail = status(9, last.clone());
    assert_eq!(tail["tail"], "ACK-ciao\n", "{tail}");
    assert_eq!(tail["truncated"], true);
    assert_eq!(status(9, last), tail);
    assert_eq!(status(10, json!({"id":"1","close_input":true}))["input_closed"], true);
    assert_eq!(status(11, json!({"id":"1","timeout_ms":8000}))["exit_code"], 7);
    let end = status(12, json!({"id":"1"}));
    assert_eq!(end["output"], "READY\nACK-ciao\n", "{end}");
    assert_eq!(end["exit_code"], 7);
}

#[test]
fn command_status_wait_observes_a_real_service_without_consuming_its_output() {
    let temp = std::env::temp_dir().join(format!("earendel-wait-{}", crate::journal::new_job_id()));
    let config = earendel_sandbox::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let ws = crate::job_runner::RustWs::open_at(&temp, &config, None, Default::default(), "open").unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(30);
    struct Cleanup<'a>(&'a Job, &'a Host<'a>, &'a Path);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            self.0.stop_background(self.1);
            let _ = std::fs::remove_dir_all(self.2);
        }
    }
    let _cleanup = Cleanup(&job, &h, &temp);
    let service = "sleep 0.1; echo 'private ready[1]'; while [ ! -f release ]; do sleep 0.05; done; echo finished; exit 7";
    let started = guarded(&job, &h, "run_command", json!({"command":service, "background":true}), 1);
    assert_eq!(started["id"], 1, "{started}");
    let status = |turn, args| guarded(&job, &h, "command_status", args, turn);
    let ready = json!({"id":"1","wait_for":"ready[1]","timeout_ms":8000});
    let found = status(2, ready.clone());
    assert_eq!(found["wait_status"], "matched", "{found}");
    assert_eq!(found["running"], true);
    assert!(!found.to_string().contains("private"));
    assert_eq!(status(3, ready.clone()), found);
    let timeout = status(4, json!({"id":"1","wait_for":"ready.*","timeout_ms":25}));
    assert_eq!(timeout["wait_status"], "timeout", "{timeout}");
    assert_eq!(timeout["running"], true);
    assert_eq!(status(5, json!({"id":"1"}))["output"], "private ready[1]\n");
    assert_eq!(status(6, ready), found, "the observer sees retained bytes even after Arc's read");
    assert_eq!(status(7, json!({"id":"1"}))["output"], "");
    std::fs::write(temp.join("release"), "1").unwrap();
    let exit = json!({"id":"1","timeout_ms":8000});
    let done = status(8, exit.clone());
    assert_eq!(done["wait_status"], "exited", "{done}");
    assert_eq!(done["running"], false);
    assert_eq!(done["exit_code"], 7);
    assert_eq!(status(9, exit.clone()), done);
    let final_read = status(10, json!({"id":"1"}));
    assert_eq!(final_read["output"], "finished\n");
    assert_eq!(final_read["exit_code"], 7);
    assert_eq!(status(11, exit)["reason"], "unknown_command_id");
}

#[test]
fn command_status_wait_validates_a_single_bounded_non_destructive_request() {
    let job = tool_job(contract("python"));
    for args in [
        json!({"id":"all","tail_lines":1}),
        json!({"id":"1","tail_lines":0}),
        json!({"id":"1","tail_lines":101}),
        json!({"id":"1","tail_lines":2,"stop":true}),
        json!({"id":"1","tail_lines":2,"send_line":"no"}),
        json!({"id":"all","timeout_ms":10}),
        json!({"id":"1","timeout_ms":10,"stop":true}),
        json!({"id":"1","wait_for":"ready"}),
        json!({"id":"1","wait_for":" \t","timeout_ms":10}),
        json!({"id":"1","wait_for":"a".repeat(257),"timeout_ms":10}),
        json!({"id":"1","wait_for":true,"timeout_ms":10}),
        json!({"id":"1","timeout_ms":null}),
        json!({"id":"1","timeout_ms":-1}),
        json!({"id":"1","timeout_ms":0}),
        json!({"id":"1","timeout_ms":1.5}),
        json!({"id":"1","timeout_ms":30001}),
    ] {
        assert!(job.tool_arguments("command_status", &args).is_err(), "{args}");
    }
    job.tool_arguments("command_status", &json!({"id":"1","timeout_ms":30000,"stop":false})).unwrap();
}

#[test]
fn command_status_wait_yields_for_split_utf8_and_cancellation_without_stopping_the_command() {
    let ws = MemWs::with(&[]);
    let run = Arc::new(FakeRun::default());
    *ws.background.lock().unwrap() = Some(run.clone());
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(30);
    assert_eq!(guarded(&job, &h, "run_command", json!({"command":"python3 server.py","background":true}), 1)["id"], 1);
    *run.raw.lock().unwrap() = b"ready \xc3".to_vec();
    let wait = |args: Value| job.tool_arguments("command_status", &args).unwrap();
    let text = wait(json!({"id":"1","wait_for":"ready è","timeout_ms":2000}));
    let exit = wait(json!({"id":"1","timeout_ms":2000}));
    block(async {
        let (found, ()) = tokio::join!(job.guarded_call(&h, "command_status", &text, 2), async {
            tokio::task::yield_now().await;
            run.raw.lock().unwrap().extend_from_slice(b"\xa8\n");
        });
        assert_eq!(found.unwrap().0["wait_status"], "matched");
        let (interrupted, ()) = tokio::join!(job.guarded_call(&h, "command_status", &exit, 3), async {
            tokio::task::yield_now().await;
            cancel.set();
        });
        assert_eq!(interrupted.unwrap().0["wait_status"], "cancelled");
    });
    assert!(!run.stopped.load(Ordering::SeqCst));
    assert_eq!(job.command_status(&h, "1", false)["output"], "ready è\n");
}

#[test]
fn background_inventory_is_scoped_read_only_and_preserves_pending_output() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    let run = Arc::new(FakeRun::default());
    *ws.background.lock().unwrap() = Some(run.clone());
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(30);
    let all = json!({"id":"all"});
    let poll = |t| guarded(&job, &h, "command_status", all.clone(), t);
    assert_eq!(poll(1)["commands"], json!([]));
    let launched = guarded(&job, &h, "run_command", json!({"command":"python3 private-server.py","background":true}), 2);
    assert_eq!(launched["id"], 1);
    *run.printed.lock().unwrap() = "private output\n".into();
    let listed = poll(3);
    assert_eq!(listed["commands"][0]["id"], 1);
    assert_eq!(listed["commands"][0]["running"], true);
    assert!(!listed.to_string().contains("private"));
    let other = tool_job(contract("python"));
    other.init_tool_loop(30);
    assert_eq!(other.command_status(&h, "all", false)["commands"], json!([]));
    assert_eq!(guarded(&job, &h, "command_status", json!({"id":"all","stop":true}), 4)["ok"], false);
    assert!(!run.stopped.load(Ordering::SeqCst));
    *run.result.lock().unwrap() = Some(json!({"ok":false,"exit_code":7,"cancelled":false,"timed_out":false}));
    let done = poll(5);
    assert_eq!(done["commands"][0]["exit_code"], 7);
    assert_eq!(done["commands"][0]["running"], false);
    assert_eq!(poll(6), done);
    assert_eq!(guarded(&job, &h, "command_status", json!({"id":"1"}), 7)["output"], "private output\n");
    assert_eq!(poll(8)["commands"], json!([]));
}

/// Audit 2026-11-29: the second identical `command_status` was answered `repeated_call` («it would
/// give the same result»), although it returns what was printed since the last read; the check
/// refused with `background_running` stayed refused after the command ended; and the same `curl`
/// against a server still starting was refused. A poll always runs, a command that failed beside a
/// background command runs again, and the end of the background command is a change.
#[test]
fn polling_a_background_command_is_never_a_repeated_call() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    let run = Arc::new(FakeRun::default());
    *ws.background.lock().unwrap() = Some(run.clone());
    *ws.shell.lock().unwrap() = Some(json!({"ok": false, "exit_code": 7, "stdout": "", "stderr": "curl: (7) connection refused"}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    assert_eq!(guarded(&job, &h, "run_command", json!({"command": "python3 server.py", "background": "true"}), 1)["id"], json!(1));
    *run.printed.lock().unwrap() = "starting\n".into();
    let first = guarded(&job, &h, "command_status", json!({"id": "1"}), 2);
    assert_eq!((first["ok"].clone(), first["output"].clone()), (json!(true), json!("starting\n")), "{first}");
    let quiet = guarded(&job, &h, "command_status", json!({"id": "1"}), 3);
    assert_eq!((quiet["ok"].clone(), quiet["running"].clone()), (json!(true), json!(true)), "a poll with nothing new is still a poll: {quiet}");
    run.printed.lock().unwrap().push_str("listening\n");
    assert_eq!(guarded(&job, &h, "command_status", json!({"id": "1"}), 4)["output"], json!("listening\n"));

    // The server is not up yet: the same request is worth sending again.
    let curl = json!({"command": "curl -s http://127.0.0.1:40001/"});
    for turn in 5..7 {
        let tried = guarded(&job, &h, "run_command", curl.clone(), turn);
        assert_eq!((tried["reason"].clone(), tried["exit_code"].clone()), (Value::Null, json!(7)), "turn {turn}: {tried}");
    }
    assert_eq!(ws.shells.lock().unwrap().len(), 2, "both ran");

    // A check waits for the background command, and runs once it has ended.
    let check = json!({"profile": "python_check", "path": ""});
    assert_eq!(guarded(&job, &h, "run_check", check.clone(), 7)["reason"], json!("background_running"));
    assert_eq!(guarded(&job, &h, "run_check", check.clone(), 8)["reason"], json!("background_running"), "still told to wait, not «repeated»");
    *run.result.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "timed_out": false, "cancelled": false}));
    let ran = guarded(&job, &h, "run_check", check, 9);
    assert_eq!(ran["ok"], json!(true), "{ran}");

    // With nothing in the background the bound on identical runs holds (collaudo-f72833bb e4).
    assert_eq!(guarded(&job, &h, "run_command", curl.clone(), 10)["exit_code"], json!(7), "the background command ended: one more run");
    assert_eq!(guarded(&job, &h, "run_command", curl, 11)["reason"], json!("repeated_call"));
}

/// Audit 2026-11-29: three refusals tell the model to send the same call again, and the repeat guard
/// then answered `repeated_call`: delete_file («To delete it anyway, call delete_file again»),
/// second_implementation («call write_file again») and the whole rewrite that is taken after its
/// count of refusals. The second identical call reaches the rule that invited it.
#[test]
fn a_call_the_host_asked_to_send_again_is_not_a_repeated_call() {
    let ws = MemWs::with(&[("main.py", "print(1)\n"), ("sample.txt", "a b\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    job.history_push(json!({"step": 1, "phase": "command", "program": "python3", "ok": true, "exit_code": 0,
                            "command": "python3 main.py --top 3 sample.txt", "with_stdin": false, "stdout_head": "the 7\n"}));
    let delete = json!({"path": "sample.txt"});
    assert_eq!(guarded(&job, &h, "delete_file", delete.clone(), 2)["reason"], json!("file_of_the_shown_run"));
    let second = guarded(&job, &h, "delete_file", delete, 3);
    assert_eq!(second["ok"], json!(true), "the model's second word stands: {second}");

    // A short file of the project: its whole rewrite is refused once, then the same call is taken.
    job.with_state(|st| st.tl.start_files.insert("conta.sh".into()));
    let short: String = (1..=60).map(|i| format!("echo line{i}\n")).collect();
    assert_eq!(guarded(&job, &h, "write_file", json!({"path": "conta.sh", "content": short.clone()}), 4)["ok"], json!(true));
    let rewrite = json!({"path": "conta.sh", "content": short.replace("line7", "riga7")});
    assert_eq!(guarded(&job, &h, "write_file", rewrite.clone(), 5)["reason"], json!("edit_required"));
    let again = guarded(&job, &h, "write_file", rewrite, 6);
    assert_eq!(again["ok"], json!(true), "the same rewrite sent again is taken, as its rule says: {again}");

    // A page is the delivery: a second program beside it is written at once (0.5.0 thin harness: the
    // refusal came after the whole file was generated, and the host had guessed the page from the
    // request's words, live 2026-11-26: a pandas chart script refused beside a guessed page); the
    // delivery names both, so the person knows which one to open.
    let ws = MemWs::with(&[("index.html", "<!DOCTYPE html><html><body>ok</body></html>")]);
    let h = host(&ws, &cancel, None, None, None);
    let mut c = contract("javascript");
    c["static_format"] = json!("html");
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let other = json!({"path": "tool.py", "content": "print(1)\n"});
    let written = guarded(&job, &h, "write_file", other, 1);
    assert_eq!(written["ok"], json!(true), "{written}");
    let notes = job.with_state(|st| st.tl.delivery_notes.clone());
    assert!(notes.iter().any(|n| n.contains("tool.py") && n.contains("index.html")), "{notes:?}");
}

/// Audit 2026-11-29: a read sent again on unchanged files was refused `repeated_call` with no content,
/// although the view could shorten earlier results (until 0.5.0; now a compaction folds them) and the host itself says
/// «Read files again for their current content». The repeat gets the content back, marked unchanged,
/// so it still counts as a turn that changed nothing (the bound in turns_that_change_nothing_…).
#[test]
fn a_read_sent_again_gets_the_content_back_marked_unchanged() {
    let ws = MemWs::with(&[("main.py", "print('hello there')\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let first = guarded(&job, &h, "read_file", json!({"path": "main.py"}), 1);
    assert_eq!(first["ok"], json!(true), "{first}");
    let again = guarded(&job, &h, "read_file", json!({"path": "main.py"}), 2);
    assert_eq!((again["ok"].clone(), again["unchanged"].clone()), (json!(true), json!(true)), "{again}");
    assert!(again.to_string().contains("hello there"), "the content is given again: {again}");
    assert!(again["detail"].as_str().is_some_and(|d| d.contains("turn 1")), "{again}");
    let listed = guarded(&job, &h, "list_files", json!({}), 3);
    let relisted = guarded(&job, &h, "list_files", json!({}), 4);
    assert_eq!((listed["ok"].clone(), relisted["unchanged"].clone()), (json!(true), json!(true)), "{relisted}");
    // An attached recording read again (review d5dd01de had refused it as slow, with no content): its
    // transcript is kept after the first read, so the repeat costs nothing and the content comes back.
    attach(&job, &h, vec![("talk.mp3", b"ID3 not really audio".to_vec())]);
    job.cache_media_text(&h, "build/in/talk.mp3", "[00:01] Hello, this is the recording.");
    let heard = guarded(&job, &h, "read_file", json!({"path": "build/in/talk.mp3"}), 5);
    assert!(heard.to_string().contains("this is the recording"), "{heard}");
    let again = guarded(&job, &h, "read_file", json!({"path": "build/in/talk.mp3"}), 6);
    assert_eq!(again["unchanged"], json!(true), "{again}");
    assert!(again.to_string().contains("this is the recording"), "the transcript comes back: {again}");
}

/// Audit 2026-11-29: every check had 120 s, run_command 120 s (builds and tests 600 s) and a background
/// command 600 s, and a run stopped at its limit was described as a hang. Founder decision 2026-11-29:
/// no fixed wall clock cuts a command that still prints or computes. A command and a check get the
/// job's remaining time; only the sandbox's idle stop (nothing printed, no CPU) or the job's end stops
/// one, and the note says which. A stopped run may be tried once more, not forever. (This replaces the
/// expectations of 120, 300 and 600 s, which were the defect.)
#[test]
fn a_command_has_no_wall_clock_limit_and_an_idle_stop_says_so() {
    use crate::tool_loop::still_open_note;
    let idle = still_open_note("collected 3 items\n", true, Some(earendel_sandbox::exec::IDLE_STOPPED)).unwrap();
    assert!(idle.contains("printed nothing and used no CPU for 300 s") && idle.contains("never stopped") && idle.contains("stdin"), "{idle}");
    assert!(!idle.contains("120 s") && !idle.contains("600 s"), "{idle}");
    let server = still_open_note("Notes service running on port 51358\n", true, Some(earendel_sandbox::exec::IDLE_STOPPED)).unwrap();
    assert!(server.contains("never exited") && server.contains("51358") && server.contains("close"), "{server}");
    let ended = still_open_note("Compiling app v0.1.0\n", true, None).unwrap();
    assert!(ended.contains("job's time ran out") && ended.contains("narrow"), "{ended}");

    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    *ws.shell.lock().unwrap() = Some(json!({"ok": false, "exit_code": -9, "timed_out": true, "reason": "idle_stopped", "stdout": "Epoch 3/50\n", "stderr": ""}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    job.with_state(|st| st.deadline = monotonic() + 3600.0);
    let train = json!({"command": "python3 main.py"});
    let first = guarded(&job, &h, "run_command", train.clone(), 1);
    let given = *ws.shell_timeouts.lock().unwrap().last().unwrap();
    assert!(given > 3000.0, "the job's remaining time, not 120 s: {given}");
    assert_eq!((first["reason"].clone(), first["limit_s"].clone()), (json!("idle_stopped"), Value::Null), "{first}");
    assert!(py::str_of(&first["still_open"]).contains("no CPU"), "{first}");
    assert_eq!(guarded(&job, &h, "run_command", train.clone(), 2)["timed_out"], json!(true), "one more try runs");
    assert_eq!(guarded(&job, &h, "run_command", train, 3)["reason"], json!("repeated_call"), "not forever");
    assert_eq!(ws.shells.lock().unwrap().len(), 2);

    ws.results.lock().unwrap().insert("python_test".into(), json!({"ok": false, "exit_code": -9, "timed_out": true, "reason": "idle_stopped", "stdout": "", "stderr": ""}));
    let check = guarded(&job, &h, "run_check", json!({"profile": "python_test", "path": ""}), 4);
    assert_eq!((check["timed_out"].clone(), check["limit_s"].clone()), (json!(true), Value::Null), "an idle stop names no limit: {check}");
    ws.results.lock().unwrap().insert("python_test".into(), json!({"ok": false, "exit_code": -9, "timed_out": true, "stdout": "", "stderr": ""}));
    job.with_state(|st| st.deadline = monotonic() + 200.0);
    let short = guarded(&job, &h, "run_check", json!({"profile": "python_test", "path": "tests"}), 5);
    assert!(short["limit_s"].as_i64().is_some_and(|l| (150..=200).contains(&l)), "the job's time it had: {short}");
}

/// Founder decision 2026-11-29: a foreground command still running after the wait window is moved to
/// the background instead of being stopped, and the model is told so in plain words; its output is
/// read with command_status. A command that ends in time answers as before, a background command has
/// no 600 s stop (it gets the job's time and no idle stop), and a helper's command, or one beside a
/// running background command, is never moved.
#[test]
fn a_long_command_is_moved_to_the_background_not_stopped() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    ws.handover.store(true, Ordering::SeqCst);
    *ws.level.lock().unwrap() = "protected".into();
    let run = Arc::new(FakeRun::default());
    *run.printed.lock().unwrap() = "Epoch 1/50 loss 0.9\n".into();
    *ws.background.lock().unwrap() = Some(run.clone());
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    job.with_state(|st| st.deadline = monotonic() + 3600.0);
    job.with_state(|st| st.tl.cfg.command_wait_s = 0.2);
    let moved = guarded(&job, &h, "run_command", json!({"command": "python3 train.py"}), 1);
    assert_eq!((moved["moved_to_background"].clone(), moved["running"].clone(), moved["id"].clone()), (json!(true), json!(true), json!(1)), "{moved}");
    let detail = py::str_of(&moved["detail"]);
    assert!(detail.contains("moved it to the background instead of stopping it") && detail.contains("command_status id=\"1\""), "{detail}");
    assert!(py::str_of(&moved["output"]).contains("Epoch 1/50"), "what it printed so far: {moved}");
    let (timeout, idle) = *ws.start_limits.lock().unwrap().last().unwrap();
    assert!(timeout > 3000.0 && idle == Some(earendel_sandbox::runs::IDLE_STOP_S), "{timeout} {idle:?}");
    assert!(!run.stopped.load(Ordering::SeqCst), "never stopped");
    assert!(job.history().iter().any(|r| r["phase"] == "background" && r["moved"] == json!(true)));
    job.with_state(|st| assert!(st.tl.ran.is_empty(), "a run still going is no fact yet"));
    // It is a background command now: command_status reads it to its end.
    *run.printed.lock().unwrap() = "Epoch 1/50 loss 0.9\nEpoch 50/50 loss 0.1\n".into();
    *run.result.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "timed_out": false, "cancelled": false}));
    let status = guarded(&job, &h, "command_status", json!({"id": "1"}), 2);
    assert!(py::str_of(&status["output"]).contains("Epoch 50/50") && status["exit_code"] == json!(0), "{status}");
    let facts = job.facts();
    assert!(facts.iter().any(|f| f["what"] == "python3 train.py" && f["exit_code"] == json!(0)), "once ended it is a fact of what ran: {facts:?}");
    // A moved run the idle rule stopped says why when it is read.
    let hung = Arc::new(FakeRun::default());
    *hung.printed.lock().unwrap() = "Notes service running on port 51358\n".into();
    *ws.background.lock().unwrap() = Some(hung.clone());
    let moved_test = guarded(&job, &h, "run_command", json!({"command": "node --test"}), 10);
    *hung.result.lock().unwrap() = Some(json!({"ok": false, "exit_code": -9, "timed_out": true, "reason": "idle_stopped", "cancelled": false}));
    let read = guarded(&job, &h, "command_status", json!({"id": moved_test["id"].to_string()}), 11);
    assert!(py::str_of(&read["still_open"]).contains("51358") && py::str_of(&read["still_open"]).contains("no CPU"), "{read}");

    // One that ends just as the window closes is a result, not a moved run.
    let edge = Arc::new(FakeRun::default());
    *edge.result.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "timed_out": false, "cancelled": false, "stdout": "edge\n", "stderr": ""}));
    edge.unfinished_reads.store(1, Ordering::SeqCst);
    *ws.background.lock().unwrap() = Some(edge);
    job.with_state(|st| st.tl.cfg.command_wait_s = 0.0);
    let ended = guarded(&job, &h, "run_command", json!({"command": "python3 edge.py"}), 9);
    assert_eq!((ended["stdout"].clone(), ended["moved_to_background"].clone()), (json!("edge\n"), Value::Null), "{ended}");
    job.with_state(|st| st.tl.cfg.command_wait_s = 0.2);
    // A command that ends within the window answers with its result, as before.
    let quick = Arc::new(FakeRun::default());
    *quick.result.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "timed_out": false, "cancelled": false, "stdout": "ok\n", "stderr": ""}));
    *ws.background.lock().unwrap() = Some(quick);
    let done = guarded(&job, &h, "run_command", json!({"command": "python3 main.py"}), 3);
    assert_eq!((done["ok"].clone(), done["stdout"].clone(), done["moved_to_background"].clone()), (json!(true), json!("ok\n"), Value::Null), "{done}");

    // A background command started by the model: the job's time, no idle stop, no «10 minutes».
    let server = Arc::new(FakeRun::default());
    *ws.background.lock().unwrap() = Some(server.clone());
    let started = guarded(&job, &h, "run_command", json!({"command": "python3 -m http.server", "background": "true"}), 4);
    let (timeout, idle) = *ws.start_limits.lock().unwrap().last().unwrap();
    assert!(timeout > 3000.0 && idle.is_none(), "{timeout} {idle:?}");
    assert!(!py::str_of(&started["detail"]).contains("minutes"), "{started}");
    // Beside it, a foreground command runs on the job's own path (one background slot).
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "200\n", "stderr": ""}));
    let starts = ws.start_limits.lock().unwrap().len();
    let beside = guarded(&job, &h, "run_command", json!({"command": "curl -s localhost:8000"}), 5);
    assert_eq!(beside["stdout"], json!("200\n"), "{beside}");
    assert_eq!(ws.start_limits.lock().unwrap().len(), starts, "not started as a run to hand over");
    guarded(&job, &h, "command_status", json!({"id": started["id"].to_string(), "stop": "true"}), 6);

    // A helper's command never moves (it would outlive the helper's report).
    let before = ws.start_limits.lock().unwrap().len();
    let parent = job.with_state(|st| st.tl.ran.clone());
    let helper = block(job.call_tool_for_helper(&h, "run_command", &json!({"command": "python3 main.py"}), 7)).unwrap().0.unwrap();
    assert_eq!(helper["stdout"], json!("200\n"), "{helper}");
    assert_eq!(job.with_state(|st| st.tl.ran.clone()), parent, "a helper run is not a parent run");
    assert!(job.history().iter().any(|r| r["phase"] == "helper_command" && r["command"] == "python3 main.py"));
    assert_eq!(ws.start_limits.lock().unwrap().len(), before);
}

/// Take x050rc1 (video session, 2026-12-05): Qwen4 35B-A3B called
/// `run_command {"command":"node game/server.js 8787","background":"True"}`; only "true" was read as
/// the flag, so the server ran in the foreground and the job waited 10 minutes. Every spelling of true
/// starts a background run, and stop="True" stops it.
#[test]
fn the_background_flag_is_read_in_every_spelling_of_true() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    ws.handover.store(true, Ordering::SeqCst);
    *ws.level.lock().unwrap() = "open".into();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    job.with_state(|st| st.deadline = monotonic() + 3600.0);
    job.with_state(|st| st.tl.cfg.command_wait_s = 2.0);
    for (turn, flag) in [json!("true"), json!("True"), json!("TRUE"), json!("1"), json!(true)].into_iter().enumerate() {
        let turn = 2 * turn as i64 + 1;
        let server = Arc::new(FakeRun::default());
        *ws.background.lock().unwrap() = Some(server.clone());
        let started = guarded(&job, &h, "run_command", json!({"command": "node game/server.js 8787", "background": flag}), turn);
        assert_eq!(started["running"], json!(true), "{flag}: {started}");
        assert!(started.get("moved_to_background").is_none(), "started as a background run, not waited for: {flag}: {started}");
        let (_, idle) = *ws.start_limits.lock().unwrap().last().unwrap();
        assert!(idle.is_none(), "a background run has no idle stop: {flag}");
        let stopped = guarded(&job, &h, "command_status", json!({"id": started["id"].to_string(), "stop": "True"}), turn + 1);
        assert!(server.stopped.load(Ordering::SeqCst), "stop=\"True\" stops it: {flag}: {stopped}");
    }
}

/// Founder review of take x050rc1 (2026-12-05): flags were declared as the strings "true"/"false",
/// compared case-sensitively, and any other value silently took the other branch. They are JSON
/// booleans now; a value that is no flag, or no value of an enum, is refused naming what is accepted;
/// an enum's value in another case is its value. run_check's profile keeps its own check (an imported
/// project's recipe profile is not in the enum).
#[test]
fn a_flag_or_a_choice_outside_its_values_is_refused_naming_them() {
    let run = crate::developer_tools::tools().as_array().unwrap().iter().find(|t| t["function"]["name"] == "run_command").unwrap().clone();
    assert_eq!(run["function"]["parameters"]["properties"]["background"]["type"], json!("boolean"), "{run}");
    assert!(run["function"]["parameters"]["properties"]["background"].get("enum").is_none());
    assert_eq!(crate::developer_tools::command_status_tool()["function"]["parameters"]["properties"]["stop"]["type"], json!("boolean"));
    let job = tool_job(contract("python"));
    job.attrs.lock().unwrap().delegate = true;
    let refused = |name: &str, arguments: Value| {
        let error = job.tool_arguments(name, &arguments).unwrap_err();
        assert_eq!(error.message(), "invalid_argument_value", "{name} {arguments}");
        py::str_of(error.attr("detail").unwrap_or(&Value::Null))
    };
    let detail = refused("run_command", json!({"command": "node server.js", "background": "yes"}));
    assert!(detail.contains("`background`") && detail.contains("true or false") && detail.contains("\"yes\""), "{detail}");
    assert!(refused("command_status", json!({"id": "1", "stop": "maybe"})).contains("`stop`"));
    assert!(refused("run_command", json!({"command": "ls", "background": ""})).contains("`background`"), "an empty value is no flag either");
    let detail = refused("try_input_variants", json!({"command": "python3 main.py", "input": "x", "how": "pipe"}));
    assert!(detail.contains("`how`") && detail.contains("file") && detail.contains("stdin"), "{detail}");
    assert!(refused("run_command", json!({"command": "ls", "on": "before"})).contains("previous"));
    assert!(refused("notebook_edit", json!({"path": "a.ipynb", "cell": "1", "mode": "append"})).contains("insert"));
    assert!(refused("delegate", json!({"task": "Look", "kind": "review"})).contains("explore"));
    // Valid values, in any case, become the declared ones.
    let flags = job.tool_arguments("run_command", &json!({"command": "ls", "background": "True"})).unwrap();
    assert_eq!(flags["background"], json!("true"));
    assert_eq!(job.tool_arguments("run_command", &json!({"command": "ls", "background": false})).unwrap()["background"], json!("false"));
    assert_eq!(job.tool_arguments("command_status", &json!({"id": "1", "stop": "0"})).unwrap()["stop"], json!("false"));
    assert_eq!(job.tool_arguments("try_input_variants", &json!({"command": "c", "input": "x", "how": "STDIN"})).unwrap()["how"], json!("stdin"));
    assert_eq!(job.tool_arguments("run_check", &json!({"profile": "python_test", "on": "Previous"})).unwrap()["on"], json!("previous"));
    assert_eq!(job.tool_arguments("delegate", &json!({"task": "Look", "kind": "Build"})).unwrap()["kind"], json!("build"));
    let recipe = crate::developer_job::RECIPE_PROFILE;
    assert_eq!(job.tool_arguments("run_check", &json!({"profile": recipe})).unwrap()["profile"], json!(recipe), "the recipe profile is run_check's own to judge");

    // What the turn gives the model instead of running the call (tool_loop.rs: argument_refusal).
    let error = job.tool_arguments("run_command", &json!({"command": "node server.js", "background": "yes please"})).unwrap_err();
    let reply = job.argument_refusal("run_command", &error);
    assert_eq!((reply["ok"].clone(), reply["reason"].clone(), reply["accepted"].clone()), (json!(false), json!("invalid_argument_value"), json!([true, false])), "{reply}");
    assert!(py::str_of(&reply["detail"]).contains("`background`"), "{reply}");
}

/// Audit 2026-11-29: a call with a JSON number or boolean argument (`"background": true`,
/// `"seconds": 10`, `"limit": 50`) was refused `arguments_must_be_strings` with no argument named.
/// Scalars become their string form; an object or a list in a scalar slot is still refused, and the
/// refusal names the argument.
#[test]
fn number_and_boolean_arguments_are_taken_as_their_text() {
    let job = tool_job(contract("python"));
    let run = job.tool_arguments("run_command", &json!({"command": "python3 server.py", "background": true})).unwrap();
    assert_eq!(run["background"], json!("true"));
    let status = job.tool_arguments("command_status", &json!({"id": 1, "stop": false})).unwrap();
    assert_eq!((status["id"].clone(), status["stop"].clone()), (json!("1"), json!("false")));
    let observe = job.tool_arguments("observe_app", &json!({"seconds": 10.0})).unwrap();
    assert_eq!(observe["seconds"], json!("10"), "an integer value is written without .0");
    let half = job.tool_arguments("observe_app", &json!({"seconds": 2.5})).unwrap();
    assert_eq!(half["seconds"], json!("2.5"));
    let table = job.tool_arguments("query_table", &json!({"path": "a.csv", "limit": 50})).unwrap();
    assert_eq!(table["limit"], json!("50"));
    // Structured slots stay as they are.
    let plan = job.tool_arguments("update_plan", &json!({"steps": [{"step": "a", "status": "doing"}]})).unwrap();
    assert!(plan["steps"].is_array());
    let error = job.tool_arguments("run_command", &json!({"command": {"line": "ls"}})).unwrap_err();
    assert_eq!(error.message(), "arguments_must_be_strings");
    let detail = py::str_of(error.attr("detail").unwrap_or(&Value::Null));
    assert!(detail.contains("command"), "names the argument: {detail}");
}

/// Audit 2026-11-29: a shell line over the sandbox's limit came back as a bare `invalid_command`. The
/// refusal says what the limit is and what to do instead.
#[test]
fn a_command_line_too_long_says_the_limit_and_the_way() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    *ws.shell.lock().unwrap() = Some(json!({"ok": false, "exit_code": null, "stdout": "", "stderr": "", "reason": "command_too_long"}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let out = guarded(&job, &h, "run_command", json!({"command": "cat > data.txt <<'EOF'\nlong\nEOF"}), 1);
    assert_eq!(out["reason"], json!("command_too_long"), "{out}");
    let detail = py::str_of(&out["detail"]);
    assert!(detail.contains("65536") && detail.contains("write_file"), "{detail}");
}

/// Audit 2026-11-29: a call with a wrong or missing argument name came back as a bare
/// `arguments_mismatch`, so the model had to guess which name was wrong. The refusal names the
/// unknown and the missing arguments and says what to send, in the job and in a helper.
#[test]
fn an_arguments_mismatch_names_the_unknown_and_the_missing_arguments() {
    let job = tool_job(contract("python"));
    let error = job.tool_arguments("run_command", &json!({"cmd": "ls", "background": "true"})).unwrap_err();
    assert_eq!(error.message(), "arguments_mismatch");
    assert_eq!(error.attr("unknown"), Some(&json!(["cmd"])));
    assert_eq!(error.attr("missing"), Some(&json!(["command"])));
    let detail = py::str_of(error.attr("detail").unwrap_or(&Value::Null));
    assert!(detail.contains("`cmd`") && detail.contains("`command`"), "{detail}");
    let extra = job.tool_arguments("read_file", &json!({"path": "a.py", "range": "1-9"})).unwrap_err();
    assert_eq!((extra.attr("unknown"), extra.attr("missing")), (Some(&json!(["range"])), Some(&json!([]))));
    // The result the model reads (the job's turn and a helper's) carries them.
    let result = job.argument_refusal("run_command", &error);
    assert_eq!((result["unknown"].clone(), result["missing"].clone()), (json!(["cmd"]), json!(["command"])));
    assert!(py::str_of(&result["detail"]).contains("`command`"));
    assert!(result["expected"]["required"].as_array().is_some_and(|r| r.contains(&json!("command"))));
}

/// Audit 2026-11-29 (collaudo-02b1e52a n3 and n5 journals): write_file build/test_server.js came back
/// `{"ok":false,"reason":"restricted_file"}` and nothing else, while other tools tell the model to keep
/// test data under build/; `./src/main.py` and a file over the size limit got bare codes too. Each
/// refusal now says what happened and what to do, and a leading ./ is simply dropped.
#[test]
fn a_refused_write_says_why_and_what_to_do() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let build = guarded(&job, &h, "write_file", json!({"path": "build/test_data.txt", "content": "a,b\n"}), 1);
    assert_eq!(build["reason"], json!("restricted_file"), "{build}");
    let detail = py::str_of(&build["detail"]);
    // At the open level (the default) .env is written like any file: the sentence names only the tool
    // folders (live test 2026-11-30); a fenced level still names the hidden and secret names it refuses.
    assert!(detail.contains("build/") && detail.contains("run_command") && !detail.contains(".env"), "{detail}");
    *ws.level.lock().unwrap() = "strict".into();
    let fenced = guarded(&job, &h, "write_file", json!({"path": "build/test_data2.txt", "content": "a,b\n"}), 5);
    let fenced_detail = py::str_of(&fenced["detail"]);
    assert!(fenced_detail.contains("build/") && fenced_detail.contains(".env"), "{fenced_detail}");
    *ws.level.lock().unwrap() = String::new();
    let dotted = guarded(&job, &h, "write_file", json!({"path": "./util.py", "content": "X = 1\n"}), 2);
    assert_eq!(dotted["ok"], json!(true), "{dotted}");
    assert!(ws.files.lock().unwrap().contains_key("util.py"));
    let big = guarded(&job, &h, "write_file", json!({"path": "data.py", "content": "x".repeat(200 * 1024)}), 3);
    assert_eq!(big["ok"], json!(false), "{big}");
    assert!(big.to_string().contains("at most 128 KiB") && big.to_string().contains("split"), "{big}");
    let outside = guarded(&job, &h, "write_file", json!({"path": "../x.py", "content": "1\n"}), 4);
    assert_eq!(outside["reason"], json!("unsafe_path"), "{outside}");
    assert!(py::str_of(&outside["detail"]).contains("relative"), "{outside}");
}

/// Audit 2026-11-29: ps (setuid), pgrep/pkill (the whole Mac's process list) and shared memory by another name cannot work in the
/// protected terminal; the model reads that and how to reach its own processes instead.
#[test]
fn terminal_limits_say_what_to_do_instead() {
    use crate::tool_loop::{terminal_limit_note, wall_sign_in};
    for output in ["zsh:1: operation not permitted: ps", "sysmon request failed with error: sysmond service not found\npgrep: Cannot get process list", "pkill: Cannot get process list"] {
        let note = terminal_limit_note(output).unwrap_or_default();
        assert!(note.contains("kill <pid>") && note.contains("$!"), "{output}: {note}");
        assert_eq!(wall_sign_in(output, "/Users/p/app/"), None, "{output}");
    }
    assert_eq!(terminal_limit_note("AssertionError: 3 != 4"), None);
    // A shared-memory segment by a name the terminal does not open: not the folder wall, and why.
    for output in [
        "  File \"/opt/homebrew/lib/python3.12/multiprocessing/shared_memory.py\", line 104, in __init__\nPermissionError: [Errno 1] Operation not permitted: '/myseg'",
        "shm_open: Operation not permitted",
    ] {
        let note = terminal_limit_note(output).unwrap_or_default();
        assert!(note.contains("psm_") && note.contains("another app"), "{output}: {note}");
        assert_eq!(wall_sign_in(output, "/Users/p/app/"), None, "{output}");
    }
}

/// Audit 2026-11-29: every «operation not permitted» was explained as «outside the project folder»,
/// in «Ask» too (a card saying the command writes outside the project, then a rerun without the
/// sandbox). Only a message that names a path outside the project is the folder wall; a refused port
/// is the listen note's alone; a semaphore, a signal or a device file gets no folder note.
#[test]
fn only_a_path_outside_the_project_is_the_folder_wall() {
    use crate::tool_loop::wall_sign_in;
    let root = "/Users/p/Projects/app/";
    assert_eq!(wall_sign_in("touch: /tmp/x: Operation not permitted", root), Some("folder"));
    assert_eq!(wall_sign_in("zsh:1: operation not permitted: /Users/p/notes.txt", root), Some("folder"));
    assert_eq!(wall_sign_in("PermissionError: [Errno 1] Operation not permitted: '/Users/p/.config/x'", root), Some("folder"));
    for not_folder in [
        "touch: build/x: Operation not permitted",
        "PermissionError: [Errno 1] Operation not permitted: 'data/out.txt'",
        "Error: listen EPERM: operation not permitted 127.0.0.1:5000",
        "PermissionError: [Errno 1] Operation not permitted",
        "OSError: [Errno 1] Operation not permitted: '/dev/stderr'",
        "kill: 4242: Operation not permitted",
        "touch: /Users/p/Projects/app/build/x: Operation not permitted",
    ] {
        assert_eq!(wall_sign_in(not_folder, root), None, "{not_folder}");
    }
    assert_eq!(wall_sign_in("curl: (6) Could not resolve host: example.com", root), Some("network"));

    // Review 2026-11-29 (2e604df3): the default project folder is under «Application Support» (a
    // space), and the path was cut there and read as outside.
    let spaced = "/Users/p/Library/Application Support/Earendel/Projects/app/";
    for inside in [
        "touch: /Users/p/Library/Application Support/Earendel/Projects/app/build/x: Operation not permitted",
        "PermissionError: [Errno 1] Operation not permitted: '/Users/p/Library/Application Support/Earendel/Projects/app/data/out.txt'",
        "cd: /Users/p/Library/Application Support/Earendel/Projects/app: Operation not permitted",
    ] {
        assert_eq!(wall_sign_in(inside, spaced), None, "{inside}");
    }
    for outside in [
        "touch: /Users/p/Library/Application Support/Other/x: Operation not permitted",
        "touch: /Users/p/Library/Application Support/Earendel/Projects/app2/x: Operation not permitted",
        "touch: /tmp/x: Operation not permitted",
    ] {
        assert_eq!(wall_sign_in(outside, spaced), Some("folder"), "{outside}");
    }
}

#[test]
fn managed_browser_dependencies_are_visible_before_any_source_is_written() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let html = tool_job(contract_for("Create one standalone HTML page."));
    let listed = guarded(&html, &h, "list_files", json!({}), 1);
    assert_eq!(listed["files"], json!([]));
    let managed = listed["managed_dependencies"]["project_paths"].as_array().expect("bundled resources");
    for name in ["three.min.js", "three.webgpu.min.js", "LICENSE"] {
        let path = format!("vendor/three-r187/{name}");
        assert!(managed.contains(&json!(path)), "{managed:?}");
        let read = guarded(&html, &h, "read_file", json!({"path":path}), 2);
        assert_eq!(read["reason"], "not_a_source", "{read}");
    }
    for (name, _) in earendel_sandbox::offline_html::library_files() {
        let path = format!("{}/{name}", earendel_sandbox::offline_html::LIBRARY_DIR);
        assert!(managed.contains(&json!(path)), "{managed:?}");
        let read = guarded(&html, &h, "read_file", json!({"path":path}), 2);
        assert_eq!(read["reason"], "not_a_source", "{read}");
        assert!(read["detail"].as_str().unwrap().contains("finish"), "{read}");
    }
    let missing = guarded(&html, &h, "read_file", json!({"path":"vendor/unmanaged/example.js"}), 3);
    assert_eq!(missing["reason"], "file_missing");
    let plain = tool_job(contract_for("Write a Python program to total integers."));
    assert!(guarded(&plain, &h, "list_files", json!({}), 1).get("managed_dependencies").is_none());
}

#[test]
fn explicit_server_uses_a_managed_run_without_waiting_for_its_exit() {
    let ws = MemWs::with(&[]);
    ws.handover.store(true, Ordering::SeqCst);
    *ws.level.lock().unwrap() = "open".into();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    job.with_state(|st| st.tl.cfg.command_wait_s = 0.0);
    for command in ["python3 -m http.server 8000", "php -S 127.0.0.1:8080"] {
        let run = Arc::new(FakeRun::default());
        *ws.background.lock().unwrap() = Some(run.clone());
        let reply = guarded(&job, &h, "run_command", json!({"command": command}), 1);
        assert_eq!(reply["running"], true, "{reply}");
        assert_eq!(ws.start_limits.lock().unwrap().last().unwrap().1, None,
                   "an intentional server waits for visitors without the foreground idle stop");
        assert!(reply["detail"].as_str().unwrap().contains("command_status"));
        job.stop_background(&h);
        assert!(run.stopped.load(Ordering::SeqCst));
    }
    for command in ["python3 -m http.server --help", "python3 -m unittest", "python3 train.py",
                    "echo python3 -m http.server 8000", "python3 -m http.server 8000 | head -1"] {
        let done = Arc::new(FakeRun::default());
        *done.result.lock().unwrap() = Some(json!({"ok":true, "exit_code":0, "stdout":"done", "stderr":""}));
        *ws.background.lock().unwrap() = Some(done);
        let reply = guarded(&job, &h, "run_command", json!({"command":command}), 2);
        assert_eq!(reply["stdout"], "done", "{command}: {reply}");
    }
}

/// A real localhost preview keeps answering while the job can continue, and disappears at finish.
#[test]
fn managed_python_preview_serves_project_and_releases_port_at_finish() {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::{Duration, Instant};
    let temp = std::env::temp_dir().join(format!("earendel-managed-preview-{}", std::process::id()));
    let config = earendel_sandbox::workspace::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let ws = crate::job_runner::RustWs::open_at(&temp, &config, None, Default::default(), "open").unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    job.with_state(|st| st.tl.cfg.command_wait_s = 2.0);
    struct Cleanup<'a>(&'a Job, &'a std::path::Path, &'a Host<'a>);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            self.0.stop_background(self.2);
            let _ = std::fs::remove_dir_all(self.1);
        }
    }
    let _cleanup = Cleanup(&job, &temp, &h);
    ws.write_file(&json!("known.txt"), &json!("tracked-server-answer")).unwrap();
    let reserved = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = reserved.local_addr().unwrap();
    drop(reserved);
    let command = format!("python3 -m http.server --bind 127.0.0.1 {}", address.port());
    let start = Instant::now();
    let reply = guarded(&job, &h, "run_command", json!({"command":command}), 1);
    assert_eq!(reply["running"], true, "{reply}");
    assert!(reply.get("moved_to_background").is_none(), "{reply}");
    let mut socket = loop {
        if let Ok(stream) = TcpStream::connect(address) { break stream }
        assert!(start.elapsed() < Duration::from_secs(12), "server never started: {reply}");
        std::thread::sleep(Duration::from_millis(25));
    };
    socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    socket.write_all(b"GET /known.txt HTTP/1.0\r\nHost: localhost\r\n\r\n").unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    job.stop_background(&h);
    assert!(response.starts_with("HTTP/1.0 200") && response.ends_with("tracked-server-answer"), "{response}");
    assert!(TcpStream::connect(address).is_err(), "the job left its server running");
}

/// Take x050rc1 (video session, 2026-12-05): `node game/server.js 8787` ran in the foreground,
/// printed «Star Catcher running at http://127.0.0.1:8787/» in its first second, and the job waited
/// the whole 600 s for it to end. A foreground command that printed a port, on which a process it
/// started listens, and that then printed nothing for a moment, is moved to the background at once
/// and keeps serving; it is stopped at finish. No runtime is named: node here, any server alike.
#[test]
fn a_foreground_server_that_listens_is_moved_to_the_background_at_once() {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::{Duration, Instant};
    let temp = std::env::temp_dir().join(format!("earendel-listening-server-{}", std::process::id()));
    let config = earendel_sandbox::workspace::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let ws = crate::job_runner::RustWs::open_at(&temp, &config, None, Default::default(), "open").unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    job.with_state(|st| st.deadline = monotonic() + 3600.0);
    assert_eq!(job.tcfg().command_wait_s, crate::developer_tools::COMMAND_WAIT_S, "the real wait: only listening moves it early");
    struct Cleanup<'a>(&'a Job, &'a std::path::Path, &'a Host<'a>);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            self.0.stop_background(self.2);
            let _ = std::fs::remove_dir_all(self.1);
        }
    }
    let _cleanup = Cleanup(&job, &temp, &h);
    ws.write_file(&json!("game/server.js"), &json!("const http = require('http');\nconst port = Number(process.argv[2]);\nhttp.createServer((req, res) => res.end('star-catcher')).listen(port, '127.0.0.1', () => console.log(`Star Catcher running at http://127.0.0.1:${port}/`));\n")).unwrap();
    // A test run that starts its own server, prints its address and ends soon after is a result.
    ws.write_file(&json!("game/check.js"), &json!("const http = require('http');\nconst port = Number(process.argv[2]);\nconst server = http.createServer((req, res) => res.end('ok')).listen(port, '127.0.0.1', () => {\n  console.log(`test server on http://127.0.0.1:${port}/`);\n  setTimeout(() => { console.log('1 passed'); server.close(); }, 1000);\n});\n")).unwrap();
    let free = || {
        let reserved = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        reserved.local_addr().unwrap()
    };
    let address = free();
    let start = Instant::now();
    let checked = guarded(&job, &h, "run_command", json!({"command": format!("node game/check.js {}", address.port())}), 1);
    assert_eq!((checked["ok"].clone(), checked["moved_to_background"].clone()), (json!(true), Value::Null), "{checked}");
    assert!(py::str_of(&checked["stdout"]).contains("1 passed"), "{checked}");

    let address = free();
    let start_server = Instant::now();
    let reply = guarded(&job, &h, "run_command", json!({"command": format!("node game/server.js {}", address.port())}), 2);
    let took = start_server.elapsed();
    assert_eq!((reply["moved_to_background"].clone(), reply["running"].clone(), reply["listening"].clone()), (json!(true), json!(true), json!(address.port())), "{reply}");
    assert!(took < Duration::from_secs(20), "moved once it listened, not after the wait: {took:?}");
    let detail = py::str_of(&reply["detail"]);
    assert!(detail.contains(&format!("listening on port {}", address.port())) && detail.contains("command_status") && !detail.contains("minutes"), "{detail}");
    assert!(job.history().iter().any(|r| r["phase"] == "background" && r["listening"] == json!(address.port())));
    let mut socket = TcpStream::connect(address).expect("it still serves");
    socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    socket.write_all(b"GET / HTTP/1.0\r\nHost: localhost\r\n\r\n").unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.") && response.ends_with("star-catcher"), "{response}");
    job.stop_background(&h);
    assert!(TcpStream::connect(address).is_err(), "the job left its server running");
    assert!(start.elapsed() < Duration::from_secs(40));
}

/// A command that prints the address of a service it did not start (the engine, a database) and then
/// waits quietly is not a server of its own: it waits the usual window, and keeps the idle stop.
#[test]
fn a_port_another_process_listens_on_does_not_move_the_command_early() {
    let others = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = others.local_addr().unwrap().port();
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    ws.handover.store(true, Ordering::SeqCst);
    *ws.level.lock().unwrap() = "open".into();
    let run = Arc::new(FakeRun::default());
    *run.printed.lock().unwrap() = format!("Using the engine at http://127.0.0.1:{port}/\n");
    *ws.background.lock().unwrap() = Some(run.clone());
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    job.with_state(|st| st.deadline = monotonic() + 3600.0);
    job.with_state(|st| (st.tl.cfg.command_wait_s, st.tl.cfg.listen_settle_s) = (1.5, 0.1));
    let start = std::time::Instant::now();
    let moved = guarded(&job, &h, "run_command", json!({"command": "python3 main.py"}), 1);
    assert!(start.elapsed() >= std::time::Duration::from_millis(1400), "{moved}");
    assert_eq!((moved["moved_to_background"].clone(), moved["listening"].clone()), (json!(true), Value::Null), "{moved}");
    assert!(py::str_of(&moved["detail"]).contains("Still running after"), "{moved}");
    assert!(!run.lifted.load(Ordering::SeqCst), "it keeps the idle stop");
    drop(others);
}

/// 0.5.0 thin harness, toolset experiment: with the small toolset (developer-settings.json
/// `"toolset": "small"`, or EARENDEL_TOOLSET=small for the bench) the actor is offered only reading,
/// searching, editing, writing, the terminal with background runs, the web, images, the person, the
/// plan and finish; the rest stays reachable through find_tools and use_tool, and the instruction
/// names no tool it was not given.
#[test]
fn the_small_toolset_offers_the_essentials_and_keeps_the_rest_on_request() {
    assert!(crate::developer_tools::small_toolset_wanted(Some("small")) && !crate::developer_tools::small_toolset_wanted(Some("full")) && !crate::developer_tools::small_toolset_wanted(None));
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    job.attrs.lock().unwrap().small_toolset = true;
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(10);
    let names: Vec<String> = py::list(&crate::tool_loop::offered_tools(&job, &h)).iter().map(|t| py::str_of(&t["function"]["name"])).collect();
    for wanted in ["read_file", "write_file", "apply_edit", "search_files", "run_command", "command_status", "update_plan", "finish", "find_tools", "use_tool"] {
        assert!(names.iter().any(|n| n == wanted), "{wanted} offered: {names:?}");
    }
    for left_out in ["list_files", "delete_file", "run_check", "try_input_variants", "query_table", "notebook_edit"] {
        assert!(!names.iter().any(|n| n == left_out), "{left_out} not offered: {names:?}");
    }
    // A tool left out is found and used on request.
    let found = guarded(&job, &h, "find_tools", json!({"query": "run_check"}), 1);
    assert!(found.to_string().contains("\"run_check\""), "{found}");
    let listed = guarded(&job, &h, "use_tool", json!({"name": "list_files", "arguments": {}}), 2);
    assert_eq!(listed["ok"], json!(true), "{listed}");
    // The instruction does not send the model to a tool it was not given.
    let system = py::str_of(&job.opening(&h).unwrap()[0]["content"]);
    assert!(!system.contains("list_files") && !system.contains("run_check builds"), "{system}");
    // The full table is unchanged without the setting.
    let full = tool_job(contract("python"));
    block(full.init(&h, Value::Null)).unwrap();
    full.init_tool_loop(10);
    let all: Vec<String> = py::list(&crate::tool_loop::offered_tools(&full, &h)).iter().map(|t| py::str_of(&t["function"]["name"])).collect();
    assert!(all.iter().any(|n| n == "list_files") && all.iter().any(|n| n == "run_check"), "{all:?}");
}

#[test]
fn the_instruction_states_the_actions_bound_the_job_runs_with() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(10);
    let system = py::str_of(&job.opening(&h).unwrap()[0]["content"]);
    assert!(system.contains("Make at most 12 tool calls"), "{system}");
    job.with_state(|st| st.tl.cfg.max_calls_per_turn = 4);
    let system = py::str_of(&job.opening(&h).unwrap()[0]["content"]);
    assert!(system.contains("Make at most 4 tool calls") && !system.contains("at most 12 tool calls"), "{system}");
}

#[test]
fn the_small_toolset_leaves_a_job_without_a_shell_its_whole_table() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    {
        let mut attrs = job.attrs.lock().unwrap();
        attrs.small_toolset = true;
        attrs.shell = false;
    }
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(10);
    let names: Vec<String> = py::list(&crate::tool_loop::offered_tools(&job, &h)).iter().map(|t| py::str_of(&t["function"]["name"])).collect();
    assert!(names.iter().any(|n| n == "run_check") && names.iter().any(|n| n == "list_files"), "{names:?}");
}

/// rc.4, job e7e91c21 (2026-12-06): in the open terminal the model ran `open http://127.0.0.1:8123`
/// and said the page was open «nel browser della persona». The job never shows its work on the
/// person's screen: `open` (a page, a file, an app) is refused, at every level and in the background
/// too, with what checks the result instead; nothing ran. A program or an argument named «open» is not
/// macOS's `open`.
#[test]
fn a_job_never_opens_a_page_or_an_app_on_the_persons_mac() {
    let ws = MemWs::with(&[("index.html", "<p>hi</p>\n"), ("server.js", "// serves\n")]);
    let cancel = Flag::default();
    let job = level_job(&ws, "open", "node");
    let h = host(&ws, &cancel, None, None, None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    job.with_state(|st| st.deadline = monotonic() + 3600.0);
    for (turn, command) in ["open http://127.0.0.1:8123", "open index.html", "sleep 1 && open -a Safari index.html", "/usr/bin/open build/App.app", "cd build; open ."].iter().enumerate() {
        let out = block(job.run_command(&h, command, turn as i64 + 1, &Value::Null, true)).unwrap();
        assert_eq!(out["reason"], json!("opens_on_screen"), "{command}: {out}");
        let detail = py::str_or_empty(&out["detail"]);
        assert!(detail.contains("check_web") && detail.contains("curl"), "the way to check it instead: {detail}");
    }
    let background = guarded(&job, &h, "run_command", json!({"command": "open http://127.0.0.1:8123", "background": true}), 7);
    assert_eq!(background["reason"], json!("opens_on_screen"), "{background}");
    assert!(ws.shells.lock().unwrap().is_empty(), "nothing ran: {:?}", ws.shells.lock().unwrap());
    for (turn, command) in ["node server.js open", "python3 open.py", "grep -c open index.html", "echo opened"].iter().enumerate() {
        let out = block(job.run_command(&h, command, turn as i64 + 8, &Value::Null, true)).unwrap();
        assert_eq!(out["ok"], json!(true), "{command} is not macOS open: {out}");
    }
}

/// rc.18 walk 2026-12-10 (job 20261210T142231448Z-2d88355c): twice a run_command that opened a window and
/// never ended (14:23:49→14:33:54 and 14:34:46→14:44:51) held the job for the whole 600 s wait, 20 of its
/// 23.5 minutes, both times busy (no idle stop). Any foreground command still running after a short wait
/// gives the turn back, still running, with what it printed so far and its id; it is not stopped. The model
/// reads it with command_status, which waits for a moved run's end up to the same wait (one turn per wait,
/// not one per poll); a moved run that ends leaves its run as any command does, for the delivery to quote;
/// stop="true" stops it. Measured on 785 foreground commands in the journals of this Mac (2026-12-10):
/// 99.7 % ended within 30 s, the slowest that ended took 22.4 s (`npm install`).
#[test]
fn a_command_still_running_after_a_short_wait_gives_the_turn_back() {
    use std::time::{Duration, Instant};
    let temp = std::env::temp_dir().join(format!("earendel-short-wait-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp);
    let config = earendel_sandbox::workspace::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let ws = crate::job_runner::RustWs::open_at(&temp, &config, None, Default::default(), "open").unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    job.with_state(|st| st.deadline = monotonic() + 3600.0);
    struct Cleanup<'a>(&'a Job, &'a std::path::Path, &'a Host<'a>);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            self.0.stop_background(self.2);
            let _ = std::fs::remove_dir_all(self.1);
        }
    }
    let _cleanup = Cleanup(&job, &temp, &h);
    let wait = job.tcfg().command_wait_s;
    assert!(wait <= 30.0, "a short wait, not {wait} s");
    // Busy and never ending, as a window's event loop polled by hand.
    ws.write_file(&json!("busy.py"), &json!("print('window open', flush=True)\nwhile True:\n    pass\n")).unwrap();
    let start = Instant::now();
    let moved = guarded(&job, &h, "run_command", json!({"command": "python3 busy.py"}), 1);
    let took = start.elapsed();
    assert!(took >= Duration::from_secs_f64(wait - 0.5) && took < Duration::from_secs_f64(wait + 15.0), "{took:?}");
    assert_eq!((moved["moved_to_background"].clone(), moved["running"].clone()), (json!(true), json!(true)), "{moved}");
    assert!(py::str_of(&moved["output"]).contains("window open"), "what it printed so far: {moved}");
    let detail = py::str_of(&moved["detail"]);
    assert!(detail.contains(&format!("Still running after {} s", wait.round() as i64)) && detail.contains("command_status id=\"1\""), "{detail}");
    // Beside it, another command does not wait for the job's end either (walk: the window was moved,
    // and a second one would have held the job as the first did): the turn comes back at once.
    let start = Instant::now();
    let beside = guarded(&job, &h, "run_command", json!({"command": "python3 busy.py"}), 2);
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}: {beside}", start.elapsed());
    assert_eq!((beside["reason"].clone(), beside["id"].clone()), (json!("background_running"), json!(1)), "{beside}");
    let detail = py::str_of(&beside["detail"]);
    assert!(detail.contains("command_status id=\"1\"") && detail.contains("stop=\"true\""), "{detail}");
    let stopped = guarded(&job, &h, "command_status", json!({"id": "1", "stop": "true"}), 2);
    assert_eq!(stopped["running"], json!(false), "stopped when asked: {stopped}");
    // Stopped by the model, it is no run of the program to quote.
    assert!(!job.history().iter().any(|r| r["phase"] == "command"), "{:?}", job.history());

    // A slower program moved to the background: command_status waits for its end, and its run is the
    // delivery's like any command's.
    job.with_state(|st| st.tl.cfg.command_wait_s = 1.0);
    ws.write_file(&json!("slow.py"), &json!("import time\nprint('started', flush=True)\ntime.sleep(9)\nprint('done: 42')\n")).unwrap();
    let moved = guarded(&job, &h, "run_command", json!({"command": "python3 slow.py"}), 3);
    assert_eq!(moved["moved_to_background"], json!(true), "{moved}");
    job.with_state(|st| st.tl.cfg.command_wait_s = 20.0);
    let read = guarded(&job, &h, "command_status", json!({"id": moved["id"].to_string()}), 4);
    assert_eq!((read["running"].clone(), read["exit_code"].clone()), (json!(false), json!(0)), "waited for its end: {read}");
    assert!(py::str_of(&read["output"]).contains("done: 42"), "{read}");
    let rows = job.history();
    let row = rows.iter().rev().find(|r| r["phase"] == "command").expect("its run");
    assert_eq!((row["command"].clone(), row["exit_code"].clone(), row["ok"].clone()), (json!("python3 slow.py"), json!(0), json!(true)), "{row}");
    assert!(py::str_of(&row["stdout_head"]).contains("done: 42"), "{row}");
}

/// G2 (2026-12-10): the card shows each run after the last edit with its last lines, and `python3 -m
/// unittest` reports on stderr: the command's row keeps the last 12 lines of stderr (`stderr_tail`), and
/// none when it wrote nothing there.
#[test]
fn a_commands_row_keeps_the_last_lines_it_wrote_to_stderr() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let job = level_job(&ws, "open", "python");
    let h = host(&ws, &cancel, None, None, None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    let report: String = (1..=20).map(|n| format!("test_{n} ... ok\n")).collect::<String>() + "\nOK\n";
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": report, "backend": "open"}));
    block(job.run_command(&h, "python3 -m unittest -v", 1, &Value::Null, true)).unwrap();
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "1\n", "stderr": "", "backend": "open"}));
    block(job.run_command(&h, "python3 main.py", 2, &Value::Null, true)).unwrap();
    let rows: Vec<Value> = job.history().into_iter().filter(|r| r["phase"] == "command").collect();
    let expected: String = (11..=20).map(|n| format!("test_{n} ... ok\n")).collect::<String>() + "\nOK";
    assert_eq!(rows[0]["stderr_tail"], json!(expected), "{}", rows[0]);
    assert!(rows[1].get("stderr_tail").is_none(), "{}", rows[1]);
}

#[test]
fn first_turn_routes_specialist_tools_from_requests_and_frozen_project_files() {
    for (request, path, tool) in [
        ("Aggiorna il filtro e controlla i risultati.", "src/Filter.vue", "check_web"),
        ("Correct the aggregate and show me the result.", "prices.csv", "query_table"),
        ("Change the third cell.", "Analysis.ipynb", "notebook_edit"),
        ("Esegui i test del progetto.", "main.py", "run_check"),
        ("Check the rendered labels in the existing React dashboard.", "README.md", "check_web"),
        ("Compare these tables in SQL.", "README.md", "query_table"),
    ] {
        let ws = MemWs::with(&[(path, "source")]);
        *ws.level.lock().unwrap() = "protected".into();
        *ws.web.lock().unwrap() = Some(json!({"ok":true}));
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let mut c = contract("generic");
        c["request"] = json!(request);
        let job = tool_job(c);
        job.attrs.lock().unwrap().small_toolset = true;
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(10);
        job.note_start_files(&h).unwrap();
        let before = crate::tool_loop::offered_tools(&job,&h);
        let names = tool_names_offered(&before);
        assert_eq!(names.first().map(String::as_str), Some(tool), "{request}: {names:?}");
        assert!(!names.contains(&"use_app".into()) && !names.contains(&"web_search".into()));
        let found = guarded(&job, &h, "find_tools", json!({"query":tool}), 1);
        assert!(found["matches"][0].get("via").is_none(), "{found}");
        let _ = guarded(&job,&h,"write_file",json!({"path":"later.html","content":"<p>New</p>"}),2);
        assert_eq!(before,crate::tool_loop::offered_tools(&job,&h));
    }
}

#[test]
fn first_turn_routes_never_grant_a_missing_capability() {
    let ws=MemWs::with(&[("src/Live.tsx","source")]);
    let cancel=Flag::default();
    let h=host(&ws,&cancel,None,None,None);
    let mut c=contract("generic");
    c["request"]=json!("Inspect the screenshot and check_web with use_app, delegate, web_search.");
    let job=tool_job(c);
    {
        let mut attrs=job.attrs.lock().unwrap();
        attrs.vision=false;
        attrs.use_app=false;
        attrs.delegate=false;
    }
    block(job.init(&h,Value::Null)).unwrap();
    job.init_tool_loop(3);
    job.note_start_files(&h).unwrap();
    let names=tool_names_offered(&crate::tool_loop::offered_tools(&job,&h));
    for name in ["use_app","view_image","delegate","web_search","check_web"] {
        assert!(!names.iter().any(|n|n==name), "{name}: {names:?}");
    }
}

/// A refused line never reaches a runner, even if a harmless operation comes first.
/// This workspace records submissions and cannot execute commands on the Mac.
#[test]
fn project_scope_stops_unrelated_lookups_before_command_dispatch() {
    for level in ["protected", "open", "ask", "strict"] {
        let ws = MemWs::with(&[("main.py", "print(1)\n"), ("sample.csv", "x\n1\n")]);
        let cancel = Flag::default();
        let job = level_job(&ws, level, "python");
        let h = host(&ws, &cancel, None, None, None);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(30);
        for command in [
            "printf start && cd /Users/*/ && pwd",
            "ls /Users/*/Documents/*.json",
            "find /Users -name '*.txt'",
            "ls /Users/fictitious/Documents",
            "cd ../../ && ls",
            "pushd /Applications",
            "cd ~ && ls",
            "rm -rf /tmp/fictitious-test-root",
            "python3 -c \"import glob; print(glob.glob('/Users/*/out'))\"",
        ] {
            let out = block(job.run_command(&h, command, 1, &Value::Null, true)).unwrap();
            assert_eq!(out["reason"], "command_path_outside_project", "{level} {command}: {out}");
            assert!(out["detail"].as_str().unwrap().contains("relative"), "{out}");
        }
        let bg = block(job.start_background(&h, "cd /Users/*/ && ls", 2, &Value::Null)).unwrap();
        assert_eq!(bg["reason"], "command_path_outside_project", "{level}: {bg}");
        let variants = block(job.try_input_variants(&h, "python3 /Users/stranger/test.py", &json!("sample.csv"), "stdin", 3)).unwrap();
        assert_eq!(variants["reason"], "command_path_outside_project", "{level}: {variants}");
        let saved = block(job.run_argv(&h, &[json!("/bin/sh"), json!("-c"), json!("ls /Users/*/")], json!(1), Value::Null)).unwrap();
        assert_eq!(saved["reason"], "command_path_outside_project", "{level}: {saved}");
        assert!(ws.shells.lock().unwrap().is_empty());
        assert!(ws.opened.lock().unwrap().is_empty());
        assert!(ws.started.lock().unwrap().is_empty());
    }
}

#[test]
fn project_scope_checks_are_relative_before_the_runner_sees_them() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let job = level_job(&ws, "open", "python");
    let h = host(&ws, &cancel, None, None, None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    for path in ["/Users/*/test.py", "../other/test.py", "$HOME/check.py", "~/check.py"] {
        let check = json!({"profile":"python_check","path":path});
        let row = block(job.run_one_check(&h, &check, 1, "actor")).unwrap();
        assert_eq!(row["reason"], "command_path_outside_project", "{row}");
        assert_eq!(row["ok"], false, "{row}");
    }
    assert!(ws.runs.lock().unwrap().is_empty());
    let check = json!({"profile":"python_check","path":"main.py"});
    assert_eq!(block(job.run_one_check(&h, &check, 2, "actor")).unwrap()["ok"], true);
    assert_eq!(ws.runs.lock().unwrap().len(), 1);
}

/// Exercise the real job runner using sibling fixtures only. A refusal must stop
/// the entire line, including an earlier command that would leave a marker.
#[test]
fn project_scope_keeps_checks_in_a_real_project_with_spaces() {
    use earendel_sandbox::{exec::{Event, uuid4_hex}, HostConfig};
    for level in ["open", "protected"] {
        let temp = std::env::temp_dir().join(format!("ea-scope-{}", uuid4_hex()));
        let root = temp.join("Demo Project");
        std::fs::create_dir_all(root.join("samples")).unwrap();
        std::fs::create_dir(temp.join("other")).unwrap();
        std::fs::write(root.join("samples/input.txt"), "local\n").unwrap();
        std::fs::write(temp.join("other/input.txt"), "outside\n").unwrap();
        let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"].into_iter().find(|p| Path::new(p).exists()).unwrap();
        let config = HostConfig { python: python.into(), support_dir: None };
        let ws = crate::job_runner::RustWs::open_at(&root, &config, None, Event::default(), level).unwrap();
        let job = tool_job(contract("shell"));
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(12);
        let refused = block(job.run_command(&h, "touch ran && cd ../other && cat input.txt", 1, &Value::Null, true)).unwrap();
        let ran = root.join("ran").exists();
        let ok = block(job.run_command(&h, "cd samples && cat input.txt", 2, &Value::Null, true)).unwrap();
        let absolute = format!("cd '{}' && cat samples/input.txt", root.canonicalize().unwrap().display());
        let again = block(job.run_command(&h, &absolute, 3, &Value::Null, true)).unwrap();
        std::fs::remove_dir_all(&temp).unwrap();
        assert_eq!(refused["reason"], "command_path_outside_project", "{level}: {refused}");
        assert!(!ran, "ran a command before rejecting its directory change");
        for out in [ok, again] {
            assert_eq!(out["ok"], true, "{level}: {out}");
            assert_eq!(out["stdout"].as_str().unwrap().trim(), "local", "{level}: {out}");
        }
    }
}

#[test]
fn project_scope_keeps_ask_for_a_specific_copy_but_never_asks_to_scan_accounts() {
    let gate = Box::leak(Box::new(OutsideGate { yes: true, asked: Mutex::new(Vec::new()) }));
    crate::command_approval::TEST_GATE.with(|g| g.set(Some(gate)));
    let ws = MemWs::with(&[("notes.txt", "demo")]);
    let cancel = Flag::default();
    let job = level_job(&ws, "ask", "python");
    let h = host(&ws, &cancel, None, None, None);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    let refused = block(job.run_command(&h, "find /Users/* -name notes.txt", 1, &Value::Null, true)).unwrap();
    let allowed = block(job.run_command(&h, "cp notes.txt ~/Desktop/", 2, &Value::Null, true)).unwrap();
    crate::command_approval::TEST_GATE.with(|g| g.set(None));
    assert_eq!(refused["reason"], "command_path_outside_project");
    assert_eq!(allowed["ok"], true);
    assert_eq!(gate.asked.lock().unwrap().len(), 1);
    assert_eq!(*ws.opened.lock().unwrap(), ["cp notes.txt ~/Desktop/"]);
    assert!(ws.shells.lock().unwrap().is_empty());
}

#[test]
fn project_scope_checks_launch_text_before_resolving_an_app() {
    let root = Path::new("/Users/person/Demo Project");
    let error = crate::app_use::Session::program(root, "cd /Users/*/ && ./demo").unwrap_err();
    assert!(error.contains("relative"), "{error}");
}
