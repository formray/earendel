/// Everything a job is told and offered at `level`, for the board-games request with a mirror that
/// holds express and jest: the system text, the first user message, the offered tool table, and each
/// guide the opening lists, as read_skill serves it.
fn what_the_model_reads(level: &str) -> (String, String, Value, Vec<(String, String)>) {
    what_the_model_reads_for(level, "node", BOARD_GAMES_REQUEST)
}

fn what_the_model_reads_for(level: &str, runtime: &str, request: &str) -> (String, String, Value, Vec<(String, String)>) {
    let mut job_contract = contract(runtime);
    job_contract["request"] = s(request);
    what_the_model_reads_with_contract(level, job_contract)
}

fn what_the_model_reads_with_contract(level: &str, job_contract: Value) -> (String, String, Value, Vec<(String, String)>) {
    // One folder per call: two tests reading the same level at once removed each other's manifest
    // (the strict pin then lacked its <packages> line, now and then).
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("earendel-reads-{level}-{}-{call}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("manifest.json");
    std::fs::write(&manifest, json!({"npm": [{"name": "express", "version": "5.3.0", "ok": true}, {"name": "jest", "version": "30.5.2", "ok": true}]}).to_string()).unwrap();
    let ws = MemWs::with(&[]);
    *ws.level.lock().unwrap() = level.to_string();
    *ws.web.lock().unwrap() = Some(json!({"ok":true}));
    *ws.commands.lock().unwrap() = Some(json!({"commands": {"node": true, "python3": true, "cargo": true, "ffmpeg": false},
        "versions": {"node": "v26.13.1", "npm": "11.20.0", "python3": "Python 3.12.12", "cargo": "cargo 1.95.0"},
        "mirror_manifest": manifest.to_string_lossy()}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(job_contract);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let opening = job.opening(&h).unwrap();
    let system = opening[0]["content"].as_str().unwrap().to_string();
    let user = opening[1]["content"].as_str().unwrap().to_string();
    let tools = crate::tool_loop::offered_tools(&job, &h);
    let listed: Vec<String> = user
        .split("<skills>\n").nth(1).map(|rest| rest.split("\n</skills>").next().unwrap_or("").lines().filter_map(|l| l.strip_prefix("- ")?.split(':').next().map(str::to_string)).collect())
        .unwrap_or_default();
    let guides = listed.into_iter().map(|name| {
        let read = guarded(&job, &h, "read_skill", json!({"name": name}), 1);
        (name, read["content"].as_str().unwrap_or("").to_string())
    }).collect();
    let _ = std::fs::remove_dir_all(&dir);
    (system, user, tools, guides)
}

/// Rule 3 of the 2026-11-30 change: the fenced levels keep what they were told. Pinned byte for byte
/// on 2026-11-30, before the open level was cleaned (EARENDEL_PIN_WRITE=1 writes the pins again).
#[test]
fn the_fenced_levels_read_what_they_read_before() {
    let pins = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/fixtures/fenced");
    let write = std::env::var_os("EARENDEL_PIN_WRITE").is_some();
    std::fs::create_dir_all(&pins).unwrap();
    for level in ["protected", "ask", "strict"] {
        let (system, user, tools, guides) = what_the_model_reads(level);
        let mut texts = vec![
            ("system".to_string(), system),
            ("system-web".to_string(), crate::developer_tools::instruction_with(crate::developer_tools::TOOL_INSTRUCTION, level, true)),
            ("user".to_string(), user),
            ("tools".to_string(), serde_json::to_string_pretty(&tools).unwrap()),
        ];
        texts.extend(guides.into_iter().map(|(name, body)| (format!("guide-{name}"), body)));
        for (what, text) in texts {
            let pin = pins.join(format!("{level}-{what}.txt"));
            if write {
                std::fs::write(&pin, &text).unwrap();
            }
            let pinned = std::fs::read_to_string(&pin).unwrap_or_else(|_| panic!("no pin {}", pin.display()));
            assert!(pinned == text, "{level} {what} changed:\n{text}");
        }
    }
}

/// What only the fence has (founder, 2026-11-30): the local package copy, install_package, the
/// host-made venv, leased ports, `--prefix build`, restricted paths, «offline», the proxy.
pub(crate) const FENCE_TERMS: &[&str] = &[
    "offline", "mirror", "install_package", "build/venv", "build/node_modules", "--prefix build", "EARENDEL_OFFLINE_PACKAGES",
    "EARENDEL_TEST_PORTS", "leased", "proxy", "sandbox", "read-only for commands", "outside the project it reaches only", "is closed",
    "offline-packages", "sandbox-rules",
];

/// The founder's question of 2026-11-30: at the open level, why is installing a package more than
/// `npm install express`? The open level's opening, tool table and guides mention nothing of the
/// fence, name the ordinary commands, and are shorter than they were (system 7,440 bytes and user
/// 3,849 bytes on 2026-11-30, before this change).
#[test]
fn the_open_terminal_is_told_only_the_ordinary_commands() {
    let (system, user, tools, guides) = what_the_model_reads("open");
    let table = serde_json::to_string(&tools).unwrap();
    let mut texts = vec![("system".to_string(), system.clone()), ("user".to_string(), user.clone()), ("tools".to_string(), table.clone())];
    texts.extend(guides.iter().map(|(name, body)| (name.clone(), body.clone())));
    for (fenced, _) in crate::developer_brief::OPEN_BRIEF_PASSAGES {
        assert!(crate::developer_brief::BRIEF_INSTRUCTION.contains(fenced), "the brief's passage is gone: {fenced}");
    }
    // What the brief (a model call before the job) reads at the open level.
    for runtime in ["node", "python", "rust", "shell"] {
        let brief = crate::developer_brief::brief_messages_for(&json!("Write the program the person asked for."), &json!(runtime), &Value::Null, None, true).unwrap();
        texts.push((format!("{runtime} brief"), brief.to_string()));
    }
    // The other runtimes' openings too (their checks, Rust's and Python's passages, the shell rules).
    for (runtime, request) in [("python", "Read sales.csv with pandas and print the total per month, with tests."), ("rust", "A Rust CLI with clap that counts words, with tests."), ("shell", "A shell script that renames photos by date.")] {
        let (system, user, tools, _) = what_the_model_reads_for("open", runtime, request);
        texts.push((format!("{runtime} system"), system));
        texts.push((format!("{runtime} user"), user));
        texts.push((format!("{runtime} tools"), serde_json::to_string(&tools).unwrap()));
    }
    let mut found = Vec::new();
    for (what, text) in &texts {
        for term in FENCE_TERMS {
            for line in text.lines().filter(|l| l.contains(term)) {
                found.push(format!("{what} «{term}»: {line}"));
            }
        }
    }
    assert!(found.is_empty(), "the open level mentions the fence:\n{}", found.join("\n"));
    let skills = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/developer-skills");
    for (skill, fenced, _) in crate::developer_tools::OPEN_SKILL_PASSAGES {
        let text = std::fs::read_to_string(skills.join(format!("{skill}.md"))).unwrap();
        assert!(text.contains(fenced), "{skill}: the passage the open level swaps is no longer there: {fenced}");
    }
    assert!(!py::list(&tools).iter().any(|t| t["function"]["name"] == "install_package"), "install_package is not offered");
    for command in ["npm install", "npm test", "pip install", "cargo add", "cargo test"] {
        assert!(system.contains(command), "the opening names `{command}`: {system}");
    }
    assert!(user.contains("node v26.13.1") && user.contains("npm 11.20.0"), "the tools with their versions: {user}");
    assert!(system.len() < 7440 && user.len() < 3849, "shorter than before: system {} user {}", system.len(), user.len());
}

/// The default level is the open one (founder decision 2026-11-30: the terminal is the Mac's own;
/// a fenced level is an option the person turns on in Settings), and so is a test workspace that
/// names no level.
#[test]
fn the_default_terminal_is_the_open_one() {
    assert_eq!(earendel_sandbox::terminal::DEFAULT_LEVEL, "open");
    assert_eq!(earendel_sandbox::terminal::Terminal::of_setting(""), earendel_sandbox::terminal::Terminal::Open);
    assert_eq!(MemWs::with(&[]).terminal(), "open");
    assert_eq!(crate::job_runner::bench_level(None), "open");
}

/// Live, 2026-11-30: this request was delivered as one loose main.rs with no Cargo.toml, so the person
/// could not `cargo run` or `cargo test` it.
const RUST_CLI_REQUEST: &str = "Write a small command-line tool in Rust that counts words in a text file.";

fn checks_named(user: &str) -> &str {
    user.split("<mandatory_checks>").nth(1).and_then(|rest| rest.split("</mandatory_checks>").next()).unwrap_or("")
}

/// At the open level a Rust program is a Cargo package, and every part of the opening says so: the
/// checks, the instruction, the brief's environment and the Rust guides. Node already says package.json
/// and `npm test` there.
#[test]
fn a_rust_program_at_the_open_level_is_a_cargo_project() {
    let (system, user, _, guides) = what_the_model_reads_for("open", "rust", RUST_CLI_REQUEST);
    assert_eq!(checks_named(&user), "cargo_build (default), cargo_test (default)", "{user}");
    assert!(user.contains("cargo_test runs cargo test") && !user.contains("rust_test") && !user.contains("in one main.rs"), "{user}");
    assert!(system.contains("src/main.rs") && system.contains("cargo run") && !system.contains("the application is main.rs"), "{system}");
    let guide = |name: &str| guides.iter().find(|(n, _)| n == name).map(|(_, body)| body.clone()).unwrap_or_else(|| panic!("no guide {name}"));
    let cli = guide("rust-cli");
    assert!(cli.contains("Cargo package") && cli.contains("cargo run") && !cli.contains("The project is a single `main.rs`"), "{cli}");
    let tests = guide("rust-tests");
    assert!(tests.contains("`cargo test` runs them") && !tests.contains("in the same file"), "{tests}");
    let brief = crate::developer_brief::brief_messages_for(&json!(RUST_CLI_REQUEST), &json!("rust"), &Value::Null, None, true).unwrap();
    let environment = brief[1]["content"].as_str().unwrap();
    assert!(environment.contains("Cargo package") && environment.contains("cargo run") && !environment.contains("by default one main.rs"), "{environment}");
    // Node at the open level: unchanged, it already names package.json and npm test.
    let node = crate::developer_brief::brief_messages_for(&json!("A Node CLI that counts words."), &json!("node"), &Value::Null, None, true).unwrap();
    assert!(node[1]["content"].as_str().unwrap().contains("package.json") && system.contains("npm test"), "{node}");
}

/// The fenced levels keep the single main.rs compiled by rustc, for the same request.
#[test]
fn a_rust_program_at_a_fenced_level_stays_one_main_rs() {
    for level in ["protected", "ask"] {
        let (system, user, _, _) = what_the_model_reads_for(level, "rust", RUST_CLI_REQUEST);
        assert_eq!(checks_named(&user), "rust_build main.rs, rust_test main.rs", "{level}: {user}");
        assert!(system.contains("the application is main.rs") && !system.contains("cargo run"), "{level}: {system}");
    }
}

/// A request for one main.rs keeps it at every level: the bench's Rust tasks say so, and their verifiers
/// compile main.rs with rustc. So does a window app on the host's macOS module.
#[test]
fn a_request_for_one_main_rs_keeps_it_at_the_open_level() {
    use crate::developer_job::rust_single_file;
    let one = "Write a command-line Rust program (main.rs, no external crates) that counts words in a text file.";
    for level in ["open", "protected"] {
        let (_, user, _, _) = what_the_model_reads_for(level, "rust", one);
        assert_eq!(checks_named(&user), "rust_build main.rs, rust_test main.rs", "{level}: {user}");
    }
    assert!(!rust_single_file(RUST_CLI_REQUEST) && !rust_single_file("Put the program in src/main.rs.") && !rust_single_file("Reads the domain.rs file."));
    for asks in ["Scrivi un singolo file Rust che conta le parole.", "A single-file Rust tool that counts words.", "Write a Rust CLI in a single file that sorts lines.", "Write a single rust file that sums numbers."] {
        assert!(rust_single_file(asks), "{asks}");
    }
    for writes in ["A Rust CLI that merges the logs into a single file.", "Un programma Rust che unisce i log in un solo file.", "Write a Rust tool that saves the report as a single file per day."] {
        assert!(!rust_single_file(writes), "{writes}");
    }
    // Every Rust task of the bench with a verifier, routed as the bench routes it, keeps one main.rs at
    // the open level: the verifiers compile main.rs with rustc (requests only: never bench/gate/).
    let tasks = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../bench/tasks");
    let mut kept = Vec::new();
    for entry in std::fs::read_dir(&tasks).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let (Ok(task), Ok(request)) = (std::fs::read_to_string(entry.path().join("task.json")), std::fs::read_to_string(entry.path().join("request.txt"))) else { continue };
        let task: Value = serde_json::from_str(&task).unwrap();
        let verified = task["verifier"].as_str().is_some_and(|v| entry.path().join(v).is_file());
        if task["language"] != "rust" || !verified {
            continue;
        }
        let ws = MemWs::with(&[]);
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(crate::job_runner::contract_for(&task, &request).unwrap_or_else(|| panic!("{name}: no contract")));
        block(job.init(&h, Value::Null)).unwrap();
        job.prepare_support(&h, false).unwrap();
        let profiles: Vec<String> = job.mandatory_checks(&h).unwrap().iter().map(|c| py::str_of(&c["profile"])).collect();
        assert_eq!(profiles, ["rust_build", "rust_test"], "{name}");
        kept.push(name);
    }
    for task in ["sys-hexdump-rust", "hw-cobs-rust", "sw-line-diff-rust", "ml-logreg-rust", "ml-kohonen-screen-colors-v2"] {
        assert!(kept.iter().any(|n| n == task), "{task}: {kept:?}");
    }
    // A window app: one main.rs beside the host's module.
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut window = contract("rust");
    window["request"] = s("A small Rust app with a window that counts the colours on the screen.");
    window["needs_launch"] = json!(true);
    let job = tool_job(window);
    block(job.init(&h, Value::Null)).unwrap();
    job.prepare_support(&h, false).unwrap();
    let profiles: Vec<String> = job.mandatory_checks(&h).unwrap().iter().map(|c| py::str_of(&c["profile"])).collect();
    assert_eq!(profiles, ["rust_build", "rust_test"], "{:?}", ws.files.lock().unwrap().keys());
}

/// Finish on a Cargo package at the open level runs cargo's build and tests; a loose main.rs written
/// against an opening that said Cargo is still checked with cargo, so it does not pass as before.
#[test]
fn finish_checks_a_new_rust_program_with_cargo() {
    let finish_with = |files: &[(&str, &str)]| {
        let ws = MemWs::with(&[]);
        let cancel = Flag::default();
        let job = level_job(&ws, "open", "rust");
        let h = host(&ws, &cancel, None, None, None);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(12);
        job.note_start_files(&h).unwrap();
        for (path, text) in files {
            ws.files.lock().unwrap().insert(path.to_string(), text.to_string());
        }
        let stage = finish_stage(&job, &h, 1);
        let runs: Vec<String> = ws.runs.lock().unwrap().iter().map(|(profile, _)| profile.clone()).collect();
        (stage, runs)
    };
    let (stage, runs) = finish_with(&[
        ("Cargo.toml", "[package]\nname = \"wc\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("src/main.rs", "fn count(t: &str) -> usize { t.split_whitespace().count() }\nfn main() { println!(\"{}\", count(\"a b\")); }\n#[cfg(test)]\nmod tests { use super::*; #[test] fn two() { assert_eq!(count(\"a b\"), 2); } }\n"),
    ]);
    assert_eq!(stage, json!("delivered"), "{runs:?}");
    assert!(runs.contains(&"cargo_build".to_string()) && runs.contains(&"cargo_test".to_string()) && !runs.iter().any(|r| r.starts_with("rust_")), "{runs:?}");
    let (_, runs) = finish_with(&[("main.rs", "fn main() {}\n")]);
    assert!(runs.contains(&"cargo_build".to_string()) && !runs.iter().any(|r| r.starts_with("rust_")), "{runs:?}");
}

#[test]
fn finish_delivers_cargo_sources_when_the_executable_only_fits_locally() {
    let ws = MemWs { zip_exports: true, ..MemWs::default() };
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut inputs = contract("rust");
    inputs["needs_launch"] = json!(true);
    let job = tool_job(inputs);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(12);
    job.note_start_files(&h).unwrap();
    ws.write_file(&s("Cargo.toml"), &s("[package]\nname = \"large\"\nversion = \"0.1.0\"\n")).unwrap();
    ws.write_file(&s("src/main.rs"), &s("fn main() {}")).unwrap();
    ws.results.lock().unwrap().insert("cargo_build".into(), json!({
        "ok": true, "exit_code": 0, "local_executable": "target/debug/large"
    }));

    let (retry, done) = block(job.finish(&h, &s("Ready"), 1)).unwrap();
    let done = done.unwrap_or_else(|| panic!("expected source delivery at first finish: {retry:?}"));
    assert_eq!(done["delivered_files"], json!(["Cargo.toml", "src/main.rs"]));
    assert!(done["acceptance"]["notes"].to_string().contains("target/debug/large"), "{done}");
    assert!(!ws.log.lock().unwrap().iter().any(|entry| entry == "package_app"));
}

/// At the open level an install that finds no network is told of the local copy, with its real path
/// (the open terminal has no EARENDEL_* variable) and the flags that read it; nothing else is.
#[test]
fn an_install_without_network_is_told_of_the_local_copy() {
    let dir = std::env::temp_dir().join(format!("earendel-copy-{}", std::process::id()));
    for sub in ["python/cp312", "npm/cache", "cargo/vendor"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    std::fs::write(dir.join("manifest.json"), "{}").unwrap();
    let run = |level: &str, stderr: &str, command: &str| {
        let ws = MemWs::with(&[("main.js", "\n")]);
        let job = level_job(&ws, level, "node");
        *ws.shell.lock().unwrap() = Some(json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": stderr, "backend": level}));
        *ws.commands.lock().unwrap() = Some(json!({"commands": {"node": true}, "versions": {"python3": "Python 3.12.12"}, "mirror_manifest": dir.join("manifest.json").to_string_lossy()}));
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(12);
        block(job.run_command(&h, command, 1, &Value::Null, true)).unwrap()
    };
    let offline = "npm ERR! code ENOTFOUND\nnpm ERR! request to https://registry.npmjs.org/express failed, reason: getaddrinfo ENOTFOUND registry.npmjs.org";
    let told = run("open", offline, "npm install express");
    let note = told["host_note"].as_str().unwrap_or_else(|| panic!("{told}"));
    assert!(note.contains(&dir.join("npm/cache").display().to_string()) && note.contains("--offline") && note.contains("--find-links"), "{note}");
    assert!(!note.contains("EARENDEL_"), "{note}");
    assert!(run("open", "npm ERR! code E404\nnpm ERR! 404 Not Found - GET https://registry.npmjs.org/expresss", "npm install expresss").get("host_note").is_none(), "online, a wrong name is npm's own answer");
    assert!(run("open", offline, "node main.js").get("host_note").is_none(), "not an install");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `npm test` at the open level prints its runner's own summary: jest's, vitest's or mocha's is read
/// as node --test's is, so a passing run passes and a failing one fails.
#[test]
fn npm_test_summaries_are_read() {
    use crate::developer_jobs::test_evidence;
    assert_eq!(test_evidence("node_test", "PASS tests/a.test.js\nTests:       3 passed, 3 total\nTime: 0.4 s"), Some((3, 0)));
    assert_eq!(test_evidence("node_test", "Tests:       1 failed, 2 passed, 3 total"), Some((3, 1)));
    assert_eq!(test_evidence("node_test", "      Tests  1 failed | 2 passed (3)\n"), Some((3, 1)));
    assert_eq!(test_evidence("node_test", "      Tests  4 passed (4)\n"), Some((4, 0)));
    assert_eq!(test_evidence("node_test", "  2 passing (5ms)\n  1 failing\n"), Some((3, 1)));
    assert_eq!(test_evidence("node_test", "\u{2139} tests 2\n\u{2139} fail 0\n"), Some((2, 0)));
    assert_eq!(test_evidence("node_test", "nothing here"), None);
}

/// Live test 2026-11-30, item 7 (job 20261130T004110500Z-c95a0bd7, «a Python script that renames every
/// .jpg in a folder to its date taken»): 34 minutes and 26 tool calls for a 9 KB standard-library script.
/// The program ran right at turn 15 (its sample folder renamed, a second run renamed nothing); turns 16-24
/// (6.8 min) built new test folders for cases the request never named (same-date collisions,
/// big-endian EXIF, upper-case, truncated and empty files), ran the same runs again, and ran
/// `py_compile` right after a python_check that had passed with «output: none». The guide it read
/// first said «After the examples pass, run at least these» (empty, malformed, missing file, bad option,
/// 300,000-line input, boundaries), and nothing said that passing runs are enough. What the model reads
/// now: once the program runs as the person will and its checks pass, finish; nothing that already
/// passed is run again; a passing check says it passed. Since 2026-12-10 (founder) that sentence is
/// read with the self-check switch off; on, the default, the job uses what it built, fixes and uses it
/// again, and tries one input the request implies, not a list (tests/self_check.rs).
#[test]
fn the_model_is_told_that_passing_checks_are_enough_to_finish() {
    for level in ["open", "protected", "strict"] {
        let (system, _, _, guides) = what_the_model_reads_for(level, "python", "Write a Python script that renames every .jpg in a folder to its date taken.");
        let finishing = system.split("<finishing>").nth(1).unwrap_or("");
        let sentence = if crate::self_check::from_env() { crate::self_check::CHECKED } else { crate::self_check::PASSING };
        assert!(finishing.contains(sentence), "{level}: {finishing}");
        assert!(finishing.contains("also once on an input") || finishing.contains("Do not run again what already passed"), "{level}: {finishing}");
        let verify = &guides.iter().find(|(name, _)| name == "verify-like-the-user").expect("the guide is offered").1;
        assert!(!verify.contains("run at least these"), "{level}: the guide still asks for every edge case");
        assert!(verify.contains("call finish"), "{level}: {verify}");
    }
    // A check that passed says so in words.
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    ws.results.lock().unwrap().insert("python_check".into(), json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}));
    let check = guarded(&job, &h, "run_check", json!({"profile": "python_check", "path": ""}), 1);
    assert!(py::str_of(&check["passed"]).starts_with("yes"), "{check}");
    ws.results.lock().unwrap().insert("python_check".into(), json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": "SyntaxError"}));
    let check = guarded(&job, &h, "run_check", json!({"profile": "python_check", "path": "main.py"}), 2);
    assert!(check.get("passed").is_none(), "{check}");
}

/// Live test 2026-11-30, item 8: the job made for «Make a JPEG chart…» is told the file is the delivery:
/// one short script, run it, finish naming the file, no tests unless asked. Other requests are not.
#[test]
fn a_media_request_is_told_the_file_is_the_delivery() {
    let (_, user, _, _) = what_the_model_reads_for("open", "python", "Make a JPEG chart of these numbers: Jan 12, Feb 18, Mar 9, Apr 22.");
    assert!(user.contains(crate::tool_loop::MEDIA_NOTE), "{user}");
    let (_, user, _, _) = what_the_model_reads_for("open", "python", "Write a Python script that renames every .jpg in a folder to its date taken.");
    assert!(!user.contains("<deliverable>"), "{user}");
}

/// Live test 2026-11-30, item 8 «redo»: told to «look at the result», Arc tried view_image on the chart
/// (refused outside build/), copied it into build/, tried again (no vision model), then checked it with
/// PIL: 95 s after the chart existed. And each chart made its own .venv and installed matplotlib, after
/// three turns finding out it was missing. A media request's opening says the host checks the file at
/// finish (no viewing, no tests, no options or extra copies) and, at the open level, names one Python
/// environment kept for such files, so the second chart installs nothing.
#[test]
fn a_media_request_is_not_sent_to_look_at_the_picture_and_keeps_one_python_environment() {
    let (_, user, _, _) = what_the_model_reads_for("open", "python", "Make a JPEG chart of these numbers: Jan 12, Feb 18, Mar 9, Apr 22.");
    assert!(!user.contains("look at the result"), "{user}");
    assert!(user.contains("the host checks the file"), "{user}");
    let kept = earendel_address::support_dir().join("media/python");
    assert!(user.contains(&crate::tool_loop::media_env_note(&kept)), "{user}");
    let kept = kept.to_string_lossy();
    assert!(user.contains(&format!("\"{kept}/bin/python3\" -m pip install")), "{user}");
    let (_, user, _, _) = what_the_model_reads_for("open", "python", "Write a Python script that renames every .jpg in a folder to its date taken.");
    assert!(!user.contains("<python_env"), "{user}");
}

/// Job-speed timelines of 2026-11-30, row 4: picture jobs spent ≈940 s probing which Python and which
/// packages exist, and two runs failed with exit 127 because the kept environment's path, which has a
/// space («Application Support»), was typed unquoted (copied from the note's bare `path` attribute). The
/// note names the environment only in a quoted command that runs as written, and lists the packages
/// really installed there, read when the note is built, in one line.
#[test]
fn the_kept_python_is_named_quoted_with_the_packages_it_really_has() {
    // A long folder in the path, as a long TMPDIR or support folder gives (rc.14 targeted run, 2026-12-09:
    // the note was over 600 characters only because of where the test ran).
    let base = std::env::temp_dir().join(format!("earendel-kept python {}", std::process::id()));
    let kept = base.join("a".repeat(200)).join("media/python");
    let missing = crate::tool_loop::media_env_note(&kept);
    assert!(missing.contains(&format!("python3 -m venv \"{}\"", kept.display())), "{missing}");
    let site = kept.join("lib/python3.15/site-packages");
    for dir in ["numpy-2.5.5.dist-info", "matplotlib-3.11.2.dist-info", "pip-26.2.2.dist-info", "pillow-13.0.0.dist-info", "numpy"] {
        std::fs::create_dir_all(site.join(dir)).unwrap();
    }
    std::fs::create_dir_all(kept.join("bin")).unwrap();
    let python = kept.join("bin/python3");
    std::fs::write(&python, "#!/bin/sh\necho ran \"$@\"\n").unwrap();
    std::fs::set_permissions(&python, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let note = crate::tool_loop::media_env_note(&kept);
    // Short is the note's own text: the path is the Mac's, and its length is not the note's.
    let own = note.replace(&kept.display().to_string(), "KEPT");
    assert!(!note.contains('\n') && own.len() < 600, "one short line: {own}");
    assert!(note.contains("matplotlib, numpy, pillow"), "the installed packages, sorted, pip left out: {note}");
    assert!(!note.contains("path=") && !note.contains("-m venv"), "no bare path to copy, nothing to create: {note}");
    // The command as the note writes it runs as written in a shell, the space in the path included.
    let quoted = format!("\"{}/bin/python3\"", kept.display());
    assert!(note.contains(&quoted), "{note}");
    let out = std::process::Command::new("/bin/sh").arg("-c").arg(format!("{quoted} make.py")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ran make.py");
    std::fs::remove_dir_all(&base).unwrap();
}

/// Live test 2026-11-30, item 7 (turns T8-T9, 4.7 min): at the open level `write_file build/make_sample.py`
/// was refused with a sentence naming `.env` and secret-looking names (written freely at that level), and
/// nothing had said before that write_file never writes in build/. The opening says where test data
/// goes, and the open level's refusal says in one sentence why and where to put the file instead.
#[test]
fn a_write_under_build_is_explained_before_and_after_at_the_open_level() {
    let (system, _, _, _) = what_the_model_reads_for("open", "python", "Write a Python script that renames every .jpg in a folder to its date taken.");
    assert!(system.contains("write_file never writes in build/") && system.contains("tests/data/"), "{system}");
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let build = guarded(&job, &h, "write_file", json!({"path": "build/make_sample.py", "content": "print(2)\n"}), 1);
    assert_eq!(build["reason"], json!("restricted_file"), "{build}");
    let detail = py::str_of(&build["detail"]);
    assert!(detail.contains("tests/data/") && detail.contains("run_command") && !detail.contains(".env"), "{detail}");
}

/// Live test 2026-11-30, item 25 (defect 20): «Point it to https://example.org/menu instead.» delivered a new
/// qr.png and the earlier qr-code.png byte for byte as before, and nothing said so. The host does not judge
/// the picture; it says the fact: once to the model before it finishes (after the file check had already
/// used the job's one rework), then in the delivery when it finishes anyway. A first job is told nothing.
#[test]
fn a_change_that_leaves_a_delivered_picture_byte_identical_is_told_so() {
    let asked = "Make a QR code PNG that opens https://example.org.\n\nThe person's next request:\nPoint it to https://example.org/menu instead.";
    let ws = MemWs::with(&[("make_qr.py", "print(1)\n"), ("qr-code.png", "\u{89}PNG old")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut c = contract("python");
    c["request"] = json!(asked);
    c["continues"] = json!(true);
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    // What run_turns records when the job starts.
    let rows = ws.list_files().unwrap();
    job.with_state(|st| st.tl.start_hashes = py::list(&rows).iter().map(|r| (py::str_of(&r["path"]), py::str_of(&r["sha256"]))).collect());
    let (refused, _) = block(job.finish(&h, &s("Done."), 1)).unwrap();
    assert_eq!(refused.expect("no new picture yet").to_string(),
        r#"{"ok":false,"reason":"media_file_required","detail":"The file the person asked for (a picture, a sound, a video, a database, an archive…) was not made in the project folder during this job. Run the script with run_command so it writes the file, then call finish naming it."}"#);
    ws.files.lock().unwrap().insert("qr.png".into(), "\u{89}PNG new".into());
    let (told, _) = block(job.finish(&h, &s("Done: qr.png."), 2)).unwrap();
    let told = told.expect("told once that qr-code.png is as delivered before");
    assert_eq!(told.to_string(),
        r#"{"ok":false,"reason":"media_unchanged","detail":"qr-code.png is byte for byte the same as delivered before this job. If the change asks for it to change, run the script again so it writes it; then call finish. If it stays as it is, the delivery says so."}"#);
    assert_eq!(job.history().into_iter().find(|row| row["phase"] == "media_unchanged").unwrap().to_string(),
        r#"{"step":2,"phase":"media_unchanged","files":["qr-code.png"]}"#);
    let (again, _) = block(job.finish(&h, &s("Done: qr.png."), 3)).unwrap();
    assert!(again.as_ref().is_none_or(|r| r["reason"] != json!("media_unchanged")), "once: {again:?}");
    let notes = earendel_i18n::in_english(|| job.delivered_facts(&h)).unwrap()["notes"].clone();
    assert!(py::list(&notes).iter().any(|n| py::str_of(n) == "qr-code.png is unchanged since the last delivery (byte-identical)"), "{notes}");
    // Rewritten with new bytes, it is not named.
    ws.files.lock().unwrap().insert("qr-code.png".into(), "\u{89}PNG menu".into());
    let notes = earendel_i18n::in_english(|| job.delivered_facts(&h)).unwrap()["notes"].clone();
    assert!(!py::list(&notes).iter().any(|n| py::str_of(n).contains("qr-code.png")), "{notes}");

    // A first job over files already there is not a change: nothing is said.
    let ws = MemWs::with(&[("make_qr.py", "print(1)\n"), ("logo.png", "\u{89}PNG logo")]);
    let h = host(&ws, &cancel, None, None, None);
    let mut c = contract("python");
    c["request"] = json!("Make a QR code PNG that opens https://example.org.");
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    // What run_turns records when the job starts.
    let rows = ws.list_files().unwrap();
    job.with_state(|st| st.tl.start_hashes = py::list(&rows).iter().map(|r| (py::str_of(&r["path"]), py::str_of(&r["sha256"]))).collect());
    ws.files.lock().unwrap().insert("qr.png".into(), "\u{89}PNG new".into());
    let (first, _) = block(job.finish(&h, &s("Done: qr.png."), 1)).unwrap();
    assert!(first.as_ref().is_none_or(|r| r["reason"] != json!("media_unchanged")), "{first:?}");
}

/// Live test 2026-11-30, item 19: a database, an archive or a binary file asked for is the delivery as a
/// picture is: the opening says so and asks the answer to keep what else the request asks (how to open
/// it), and finish waits for the file (a .db made during the job counts).
#[test]
fn a_database_request_is_told_the_file_is_the_delivery_and_finishes_once_it_exists() {
    let asked = "Create a SQLite database of a small library: books, members, loans, with some sample rows, and tell me how to open it.";
    let (_, user, _, _) = what_the_model_reads_for("open", "python", asked);
    assert!(user.contains(crate::tool_loop::MEDIA_NOTE) && crate::tool_loop::MEDIA_NOTE.contains("how to open"), "{user}");
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut c = contract("python");
    c["request"] = json!(asked);
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let (refused, _) = block(job.finish(&h, &s("Done: library.db."), 1)).unwrap();
    assert_eq!(refused.expect("refused without the file")["reason"], json!("media_file_required"));
    ws.files.lock().unwrap().insert("library.db".into(), "SQLite format 3\u{0}".into());
    let (after, _) = block(job.finish(&h, &s("Done: library.db."), 2)).unwrap();
    assert!(after.as_ref().is_none_or(|r| r["reason"] != json!("media_file_required")), "{after:?}");
    // The kind asked for counts: a chart request is not done by a database.
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let h = host(&ws, &cancel, None, None, None);
    let mut c = contract("python");
    c["request"] = json!("Make a JPEG chart of these numbers: Jan 12, Feb 18, Mar 9, Apr 22.");
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    ws.files.lock().unwrap().insert("data.db".into(), "SQLite format 3\u{0}".into());
    let (refused, _) = block(job.finish(&h, &s("Done: chart.jpg."), 1)).unwrap();
    assert_eq!(refused.expect("a .db is not the chart")["reason"], json!("media_file_required"));
}

/// Live 2026-11-30 (dist-alpha-f711d93c: the Italian change job, the backup script): a run was recorded
/// cut at 200 characters with its lines joined, so the delivery found no usable run in a long `&&` chain,
/// and a two-line command read as one with extra arguments. The history keeps each run as typed.
#[test]
fn a_run_is_recorded_whole_where_the_delivery_reads_it() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "Righe: 3\n", "stderr": ""}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let call = |name: &str, arguments: Value| {
        let arguments = job.tool_arguments(name, &arguments).unwrap();
        block(job.call_tool(&h, name, &arguments, 1)).unwrap().0.unwrap()
    };
    let long = format!("mkdir -p build/samples && printf 'a\\n\\nb\\n' > build/samples/blank_lines.txt && {} && python3 main.py build/samples/blank_lines.txt",
                       (0..8).map(|i| format!("printf 'x{i}' > build/samples/s{i}.txt")).collect::<Vec<_>>().join(" && "));
    assert!(long.chars().count() > 200);
    let two_lines = "python3 main.py a.txt\npython3 main.py b.txt";
    for command in [long.as_str(), two_lines] {
        call("run_command", json!({"command": command}));
    }
    let recorded: Vec<String> = job.history().iter().filter(|r| r["phase"] == "command").map(|r| py::str_of(&r["command"])).collect();
    assert_eq!(recorded, vec![long.clone(), two_lines.to_string()]);
}

/// Live 2026-11-30 (E1, the backup script): the job ended on checks_passed_quiet without calling finish,
/// so the answer had no «What I did» at all. The host says in one sentence what it knows was made: the
/// files Arc wrote and the checks that ran, in the job's language.
#[test]
fn a_quiet_delivery_says_what_was_made() {
    for english in [false, true] {
        let ws = MemWs::with(&[]);
        ws.results.lock().unwrap().insert("node_check".into(), json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}));
        ws.results.lock().unwrap().insert("node_test".into(), jest_passed());
        let (result, _, history) = earendel_i18n::in_language(english, || board_games_job(&ws, board_games_replay()));
        assert!(history.iter().any(|r| r["phase"] == "checks_passed_quiet"));
        let summary = py::str_of(&result["finish_summary"]);
        let (wrote, passed) = if english { ("I wrote", "Checks that passed") } else { ("Ho scritto", "Controlli passati") };
        assert!(summary.starts_with(wrote) && summary.contains("main.js") && summary.contains("tests/games.spec.js"), "{summary}");
        assert!(summary.contains(passed) && summary.contains("node_check") && summary.contains("node_test"), "{summary}");
        assert_eq!(result["acceptance"]["summary_by_host"], json!(true), "the answer says it as what was made, not as Arc's account");
    }
}

/// Live 2026-11-30 (E1, the backup script): the job tried the script only on sample folders it made, as
/// the open terminal tells it to, but nothing told the person it had not run on the real Documents.
/// finish takes what Arc did not run and why (at the open level), and the delivery lists it among its
/// facts; a second finish replaces it.
#[test]
fn finish_says_what_was_not_run() {
    let field = |table: &Value| py::list(table).iter().find(|t| t["function"]["name"] == "finish").map(|t| t["function"]["parameters"]["properties"]["not_run"].is_object());
    assert_eq!(field(crate::developer_tools::open_tools()), Some(true), "offered at the open level");
    assert_eq!(field(crate::developer_tools::tools()), Some(false), "the fenced tables stay as pinned");
    let ws = MemWs::with(&[("main.sh", "zip -r \"$HOME/Desktop/d.zip\" \"$HOME/Documents\"\n")]);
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
            block(job.init(&h, Value::Null)).unwrap();
            job.init_tool_loop(8);
            job.with_state(|st| st.tl.start_state = Some("before".into()));
            let finish = |not_run: &str| {
                let arguments = job.tool_arguments("finish", &json!({"summary": "Backs up Documents.", "not_run": not_run})).unwrap();
                block(job.call_tool(&h, "finish", &arguments, 1)).unwrap()
            };
            let _ = finish("an earlier draft");
            let (_, done) = finish("the real backup of ~/Documents: it would zip 40 GB; I ran it on build/sample only.");
            let done = done.expect("delivered");
            let notes: Vec<String> = done["acceptance"]["notes"].as_array().unwrap().iter().map(py::str_of).collect();
            let head = if english { "What Arc did not run: " } else { "Cosa Arc non ha eseguito: " };
            assert!(notes.contains(&format!("{head}the real backup of ~/Documents: it would zip 40 GB; I ran it on build/sample only.")), "{notes:?}");
            assert!(!notes.iter().any(|n| n.contains("an earlier draft")), "replaced: {notes:?}");
        });
    }
}

#[test]
fn page_facts_are_offered_once_and_only_final_observations_are_delivered() {
    let request = "Make a single printable HTML page with my CV.";
    earendel_i18n::in_english(|| for fixed in [true, false] {
        let ws = MemWs::with(&[("index.html", "<main>CV</main>")]);
        *ws.web.lock().unwrap() = Some(json!({"ok":false,"reason":"page_errors","flat_colour":true,
            "drawing":[{"canvas":1,"context":"none"}], "console":[{"kind":"console","text":"fixture error"}],
            "webgpu":["GPUOutOfMemoryError"], "missing":["/photo.jpg"], "print":{"pages":2,"last_nearly_empty":true}}));
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(earendel_core::developer_intent::routed_contract(request, &json!({"runtime":"node"})));
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(20);
        let (feedback, _) = block(job.finish(&h, &s("CV."), 1)).unwrap();
        let feedback = feedback.unwrap();
        assert_eq!(feedback["reason"], "page_facts", "{feedback}");
        for fact in ["fixture error", "/photo.jpg", "canvas", "2", "gpuoutofmemoryerror"] {
            assert!(feedback["observations"].to_string().to_lowercase().contains(fact), "{feedback}");
        }
        if fixed {
            *ws.web.lock().unwrap() = Some(json!({"ok":true,"print":{"pages":1,"last_nearly_empty":false}}));
        }
        let (again, delivery) = block(job.finish(&h, &s("CV."), 2)).unwrap();
        assert_eq!(again.unwrap()["ok"], true);
        let delivery = delivery.expect("the page is delivered on the next finish");
        assert_eq!(delivery["ok"], true);
        let text = crate::developer_checker::facts_text(&delivery["acceptance"]);
        assert!(text.contains(if fixed {"A4 pages: 1"} else {"A4 pages: 2"}), "{text}");
        assert_eq!(text.contains("fixture error"), !fixed, "{text}");
        assert_eq!(text.contains("GPUOutOfMemoryError"), !fixed, "{text}");
        assert_eq!(text.contains("nearly empty"), !fixed, "{text}");
    });
}

#[test]
fn page_facts_already_observed_with_check_web_are_only_listed_at_delivery() {
    let ws = MemWs::with(&[("index.html", "<body></body>")]);
    *ws.web.lock().unwrap() = Some(json!({"ok":true, "flat_colour":true}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(earendel_core::developer_intent::routed_contract("Make an HTML page.", &json!({"runtime":"node"})));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    let (shown, _) = block(job.call_tool(&h, "check_web", &json!({"path":"", "steps":[]}), 1)).unwrap();
    let observations = shown.unwrap()["observations"].clone();
    assert_eq!(observations.as_array().map(Vec::len), Some(1));
    let (again, delivered) = block(job.finish(&h, &s("Page."), 2)).unwrap();
    assert_eq!(again.unwrap()["ok"], true);
    let delivery = delivered.expect("the same observations need no extra finish turn");
    assert_eq!(delivery["ok"], true);
    let text = crate::developer_checker::facts_text(&delivery["acceptance"]);
    assert_eq!(text.matches(observations[0].as_str().unwrap().trim_end_matches('.')).count(), 1, "{text}");
}

/// Live 2026-11-30 (J7, the Node lending service): the answer said «Done. It is a service in Node.» and
/// nothing of its routes, which the host never sees. At the open level finish takes how the person uses
/// what was made beyond the command (a service's routes, a library's import and one call), and the
/// delivery carries it as a note; a second finish replaces it.
#[test]
fn finish_says_how_to_use_it() {
    let field = |table: &Value| py::list(table).iter().find(|t| t["function"]["name"] == "finish").map(|t| t["function"]["parameters"]["properties"]["how_to_use"].is_object());
    assert_eq!(field(crate::developer_tools::open_tools()), Some(true), "offered at the open level");
    assert_eq!(field(crate::developer_tools::tools()), Some(false), "the fenced tables stay as pinned");
    let ws = MemWs::with(&[("main.js", "require('./src/app').createApp().listen(process.env.PORT || 3000);\n")]);
    *ws.level.lock().unwrap() = "open".into();
    let cancel = Flag::default();
    let checks = Fixed { value: json!([{"profile": "node_check", "path": "main.js"}]) };
    let passed = Fixed { value: json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}) };
    let mut h = host(&ws, &cancel, None, None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &passed);
    for english in [false, true] {
        earendel_i18n::in_language(english, || {
            let job = tool_job(contract("node"));
            block(job.init(&h, Value::Null)).unwrap();
            job.init_tool_loop(8);
            job.with_state(|st| st.tl.start_state = Some("before".into()));
            let finish = |how: &str| {
                let arguments = job.tool_arguments("finish", &json!({"summary": "A lending service.", "how_to_use": how})).unwrap();
                block(job.call_tool(&h, "finish", &arguments, 1)).unwrap()
            };
            let _ = finish("an earlier draft");
            let (_, done) = finish("POST /games, POST /games/:id/lend, POST /games/:id/return, GET /games");
            let notes: Vec<String> = done.expect("delivered")["acceptance"]["notes"].as_array().unwrap().iter().map(py::str_of).collect();
            let head = if english { "How to use it: " } else { "Come si usa: " };
            assert!(notes.contains(&format!("{head}POST /games, POST /games/:id/lend, POST /games/:id/return, GET /games")), "{notes:?}");
            assert!(!notes.iter().any(|n| n.contains("an earlier draft")), "replaced: {notes:?}");
        });
    }
}

#[test]
fn open_level_leftovers_full_job_texts() {
    let mut defects = Vec::new();
    for (kind, runtime, request) in [
        ("script", "python", "Write a Python script that prints the current date."),
        ("service", "node", BOARD_GAMES_REQUEST),
        ("tool", "rust", RUST_CLI_REQUEST),
        ("page", "python", "Make a single HTML page to display a timetable."),
        ("window", "shell", "Make a Swift window app with a button."),
        ("data", "python", "Write a Python script that reads sales.csv and prints monthly totals."),
    ] {
        let route = json!({"runtime":runtime, "graphical":kind == "window"});
        let mut contract = earendel_core::developer_intent::routed_contract(request, &route);
        if kind == "service" { contract["role"] = s("backend"); }
        let (system, user, tools, guides) = what_the_model_reads_with_contract("open", contract);
        let brief = crate::developer_brief::brief_messages_for(&json!(request), &json!(runtime), &Value::Null, None, true).unwrap();
        if kind == "window" {
            assert!(user.contains("window app in the requested language") && !user.contains("<shell>"), "{user}");
            assert!(brief[1]["content"].as_str().unwrap().contains("Swift window app"), "{brief}");
        }
        let mut text = format!("{system}\n\n{user}\n\n{}\n\n{}", serde_json::to_string_pretty(&brief).unwrap(), serde_json::to_string_pretty(&tools).unwrap());
        for (name, body) in guides {
            text.push_str(&format!("\n\n## {name}\n{body}"));
        }
        if let Some(dir) = std::env::var_os("EARENDEL_OPEN_AUDIT_DIR") {
            std::fs::write(Path::new(&dir).join(format!("{kind}.txt")), &text).unwrap();
        }
        for wrong in ["your built program build/app", "stale build/app", "cargo build` also writes", "Tests use node:test in", "Tests are unittest files in tests/",
                      "files only under build/", "never write to `/tmp`", "in the strictest terminal", "The Mac's usual programs are there",
                      "For a window app: run the built app (after rust_build)", "with an id and its ports", "on one of its ports"] {
            if text.contains(wrong) { defects.push(format!("{kind}: {wrong}")); }
        }
    }
    assert!(defects.is_empty(), "{}", defects.join("\n"));
}

#[test]
fn open_level_leftovers_reports_actual_server_errors_and_browser_scope() {
    let ws = MemWs::with(&[("index.html","<title>Clock</title>")]);
    *ws.web.lock().unwrap() = Some(json!({"ok":false,"reason":"not_a_leased_port"}));
    ws.results.lock().unwrap().insert("node_test".into(), json!({"ok":false,"exit_code":1,"stderr":"listen EPERM","stdout":""}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut c = contract("node");
    c["role"] = json!("frontend");
    let job = tool_job(c);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(10);
    let web = guarded(&job, &h, "check_web", json!({"path":"http://127.0.0.1:3000/","steps":[]}), 1);
    // The open level's refusal names the job's own server (coordinator 2026-12-06), never a lease.
    assert!(web["detail"].as_str().unwrap_or("").contains("background command") && !web.to_string().contains("leased"), "{web}");
    let result = guarded(&job, &h, "run_check", json!({"profile":"node_test","path":""}), 2);
    assert!(result["sandbox"].is_null() && result.to_string().contains("EPERM"), "{result}");
}

#[test]
fn assistant_notes_stream_only_person_facing_text_between_tool_calls() {
    let ws = MemWs::with(&[("main.py", "pass")]);
    let cancel = Flag::default();
    let plan = crate::developer_tools::open_tools().as_array().unwrap().iter().find(|t| t["function"]["name"] == "update_plan").unwrap();
    assert_eq!(plan["function"]["parameters"]["properties"]["note"]["type"], "string");
    let mut reply = turn(vec![
        call("list_files", json!({})),
        call("update_plan", json!({"steps":"[{\"step\":\"Private plan step\",\"status\":\"doing\"}]", "note":"The tests are next."})),
    ]);
    reply["thinking"] = json!("Private reasoning.");
    let note = format!("I will read the files.\n{}", "Details. ".repeat(75));
    reply["content"] = json!(note);
    let chat = Script::new(vec![reply]);
    let sink = Replaced { value: Value::Null, seen: Mutex::default() };
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.live_sink = Some(&sink);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(1);
    let root = std::env::temp_dir().join(format!("earendel-notes-{}", crate::journal::new_job_id()));
    std::fs::create_dir(&root).unwrap();
    let journal = Arc::new(crate::journal::Journal::start(&root, "notes", json!({}), &Default::default()).unwrap());
    job.attach_journal(journal.clone());
    let _ = block(job.run_tool_loop(&h));
    let records = crate::journal::read(journal.path()).unwrap().records;
    std::fs::remove_dir_all(root).unwrap();
    let events = sink.seen.lock().unwrap();
    let observed: Vec<_> = events.iter().filter_map(|args| match args[0].as_str() {
        Some("assistant_note") => args[1].as_str(),
        Some("call") => args[1]["tool"].as_str(),
        _ => None,
    }).collect();
    let recorded: Vec<_> = records.iter().filter(|r| r["kind"] == "assistant_note").map(|r| r["text"].as_str().unwrap()).collect();
    assert_eq!(recorded, [note.as_str(), "The tests are next."]);
    assert_eq!(observed, [note.as_str(), "list_files", "The tests are next.", "update_plan"]);
}

/// A web page can include print CSS without the user requesting a printed deliverable.
#[test]
fn print_facts_only_request_another_finish_for_a_warning_or_a_requested_print() {
    earendel_i18n::in_english(|| {
        for (request, nearly_empty, console_error, expect_notice) in [
            ("Make a standalone HTML page.", false, false, false),
            ("Make a standalone printable HTML page.", false, false, true),
            ("Make a standalone HTML page.", true, false, true),
            ("Make a standalone HTML page.", false, true, true),
        ] {
            let ws = MemWs::with(&[("index.html", "<style>@media print {p { color: black }}</style><p>Guide</p>")]);
            let console = if console_error { json!([{"kind":"exception","text":"fixture error"}]) } else { json!([]) };
            *ws.web.lock().unwrap() = Some(json!({"ok":true,"console":console,"print":{"pages":9,"last_nearly_empty":nearly_empty}}));
            let cancel = Flag::default();
            let h = host(&ws, &cancel, None, None, None);
            let job = tool_job(earendel_core::developer_intent::routed_contract(request, &json!({"runtime":"node"})));
            block(job.init(&h, Value::Null)).unwrap();
            job.init_tool_loop(20);
            let (response, delivery) = block(job.finish(&h, &s("Guide."), 1)).unwrap();
            if expect_notice {
                let response = response.unwrap();
                assert_eq!(response["reason"], "page_facts", "{request}: {response}");
                assert!(delivery.is_none());
            } else {
                let delivery = delivery.expect("ordinary print measurements should deliver on the first finish");
                let facts = crate::developer_checker::facts_text(&delivery["acceptance"]);
                assert!(facts.contains("9") && facts.contains("5%"), "{facts}");
            }
        }
    });
}

#[test]
fn media_finish_probes_the_requested_streams_when_shell_created_the_files() {
    let request = "Genera semaforo.mp4 con tre secondi di colori e un tono, e tono.wav con il suono. Usa ffmpeg sul Mac e consegnami entrambi i file.";
    let ws = MemWs::with(&[("generate.sh", "ffmpeg"), ("red.mp4", "intermediate"), ("semaforo.mp4", "video"), ("tono.wav", "sound")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let routed = earendel_core::developer_intent::routed_contract(request, &json!({"runtime":"python"}));
    let job = tool_job(routed);
    let checks = job.mandatory_checks(&h).unwrap();
    assert_eq!(checks, [json!({"profile":"shell_check","path":""}), json!({"profile":"check_media","path":"semaforo.mp4"}),
                        json!({"profile":"check_media","path":"tono.wav"})]);
    for (check, kind) in [(&checks[1], "video"), (&checks[2], "audio")] {
        *ws.shell.lock().unwrap() = Some(json!({"ok":true, "exit_code":0, "stdout":json!({"streams":[{"codec_type":kind}]}).to_string()}));
        assert_eq!(block(job.check(&h, check, 60.0)).unwrap()["ok"], true);
        let sent = ws.shells.lock().unwrap().last().unwrap().clone();
        assert!(sent.contains("ffprobe") && sent.contains(check["path"].as_str().unwrap()), "{sent}");
    }
    *ws.shell.lock().unwrap() = Some(json!({"ok":true,"exit_code":0,"stdout":"{\"streams\":[{\"codec_type\":\"audio\"}]}"}));
    assert_eq!(block(job.check(&h, &checks[1], 60.0)).unwrap()["ok"], false, "an audio-only MP4 has no video stream");
    *ws.shell.lock().unwrap() = Some(json!({"ok":false,"exit_code":1,"stderr":"Invalid data found"}));
    assert_eq!(block(job.check(&h, &checks[1], 60.0)).unwrap()["ok"], false, "probe failures remain visible");
}

#[test]
fn media_finish_probes_real_rendered_files_in_the_jobs_open_workspace() {
    let dir = std::env::temp_dir().join(format!("earendel-media-finish-{}", crate::journal::new_job_id()));
    std::fs::create_dir(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/live/fixtures/acceptance-20261130");
    std::fs::copy(fixtures.join("28/circle_animation.mp4"), dir.join("scene.mp4")).unwrap();
    std::fs::copy(fixtures.join("29/beep.wav"), dir.join("tone.wav")).unwrap();
    let ws = crate::job_runner::RustWs::open(&dir, &earendel_sandbox::HostConfig { python:"/usr/bin/python3".into(), support_dir:None },
        None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let routed = earendel_core::developer_intent::routed_contract("Generate scene.mp4 and tone.wav.", &json!({"runtime":"python"}));
    let job = tool_job(routed);
    let checks = job.mandatory_checks(&h).unwrap();
    assert_eq!(checks, [json!({"profile":"check_media","path":"scene.mp4"}),json!({"profile":"check_media","path":"tone.wav"})]);
    for (check, codec) in checks.iter().zip(["h264", "pcm_s16le"]) {
        let result = block(job.check(&h, check, 60.0)).unwrap();
        if result["reason"] == "missing_ffprobe" {
            assert_ne!(result["ok"], true);
        } else {
            assert_eq!(result["ok"], true, "{result}");
            assert!(result["stdout"].as_str().unwrap().contains(codec), "{result}");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn one_named_data_delivery_finishes_on_the_file_and_keeps_a_snapshot_of_its_bytes() {
    let request = "Read events.csv in this folder. Create counts.csv, with one row per team.";
    let contract = crate::job_runner::contract_for(&json!({"language":"python"}), request).unwrap();
    let ws = MemWs::with(&[("events.csv", "team\nred\nred\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    job.note_start_files(&h).unwrap();
    let asked = "team,count\r\nred,2\r\n";
    ws.write_file(&s("counts.csv"), &s(asked)).unwrap();
    let (retry, done) = block(job.finish(&h, &s("Ready"), 1)).unwrap();
    let done = done.unwrap_or_else(|| panic!("The written target must be delivered at first finish: {retry:?}"));
    assert_eq!(done["declared_output"], "counts.csv");
    assert_eq!(done["name"], "counts.csv");
    assert_eq!(done["delivered_files"], json!(["counts.csv"]));
    assert_eq!(done["sha256"], py::sha256_hex(asked.as_bytes()));
    assert_eq!(py::bytes_of(&done["payload"]).unwrap(), asked.as_bytes());
    assert!(job.history().iter().any(|r| r["phase"] == "check" && r["origin"] == "finish" && r["profile"] == "check_static_file" && r["path"] == "counts.csv" && r["ok"] == true));
    ws.write_file(&s("counts.csv"), &s("team,count\nred,9\n")).unwrap();
    assert_eq!(py::bytes_of(&done["payload"]).unwrap(), asked.as_bytes());
    assert_eq!(ws.read_file(&s("events.csv")).unwrap(), "team\nred\nred\n");
}

#[test]
fn an_explicit_file_handover_uses_its_own_check_and_delivers_only_its_bytes() {
    for (request, name, content, profile) in [
        ("Build a star atlas. Deliver one self-contained atlas.html with keyboard navigation.", "atlas.html", "<!doctype html><title>Atlas</title>", "check_web"),
        ("In a new local project, build a tiny offline counter for a board game. Start at seven, label its only button Add a turn, and increase the displayed count by one on each click. Give me the finished page as a single file named turn-counter.html.", "turn-counter.html", "<!doctype html><button>Add a turn</button>", "check_web"),
        ("Build a small browser instrument in a new local project and deliver one offline file named tally.html. Show a starting count of 12. Give me one button labeled Count down that subtracts one from the displayed value.", "tally.html", "<!doctype html><button>Count down</button>", "check_web"),
        ("Design a map of my walk and send me the result as one file named walk.htm.", "walk.htm", "<!doctype html><title>Walk</title>", "check_web"),
        ("Design a packing list for my trip. Return the page as one standalone file called packing.html.", "packing.html", "<!doctype html><title>Packing list</title>", "check_web"),
        ("Make me a small 2D arcade game called Last Light. I pilot a tiny orange rescue tug over the dark side of a moon. Show the tug, a blinking stranded astronaut, and our lit landing pad together on one screen. Arrow keys fly the tug with a little drift. Pick up the astronaut by touching them, dodge two slow-moving rocks, and bring them home. Make the pickup unmistakable and the landing feel like a little celebration. Give it crisp pixel art, a big moonlit silhouette and a short glowing engine trail. Let me play immediately and retry with R. Deliver one self-contained file named last-light.html that I can open offline.", "last-light.html", "<!doctype html><html><body>Moon</body></html>", "check_web"),
        ("Summarise the timetable. Return one downloadable file named stops.json.", "stops.json", "{\"stop\":\"A\"}", "check_static_file"),
        ("Prepara la classifica. Consegnami un unico file autonomo chiamato punti.csv.", "punti.csv", "team,score\nA,2\n", "check_static_file"),
    ] {
        let runtime = if matches!(name, "tally.html" | "walk.htm") { "node" } else { "python" };
        let contract = crate::job_runner::contract_for(&json!({"language":runtime}), request).unwrap();
        let ws = MemWs::with(&[]);
        *ws.web.lock().unwrap() = Some(json!({"ok":true, "console":[]}));
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(contract);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(4);
        if name == "atlas.html" {
            let tools = job.offered_tool_names(&h);
            assert!(tools.as_array().unwrap().contains(&json!("check_web")), "before the first write: {tools}");
        }
        if name == "turn-counter.html" {
            job.with_state(|st| st.tl.brief = json!({"goal":"Build a tiny offline counter for a board game: a single self-contained HTML page that starts at seven and lets the user add a turn with one button.", "parts":[]}));
        }
        if name == "tally.html" {
            job.with_state(|st| st.tl.brief = json!({"goal":"Build a small offline browser instrument in a new local project that displays a count starting at 12 and lets the user decrease it with one button.", "parts":[]}));
        }
        job.note_start_files(&h).unwrap();
        assert_eq!(job.mandatory_checks(&h).unwrap(), [json!({"profile":profile,"path":name})], "{request}");
        ws.write_file(&s(name), &s(content)).unwrap();
        let (retry, done) = block(job.finish(&h, &s("Ready"), 1)).unwrap();
        let done = done.unwrap_or_else(|| panic!("First finish requested rework: {retry:?}"));
        assert_eq!(done["name"], name);
        assert_eq!(done["delivered_files"], json!([name]));
        assert_eq!(py::bytes_of(&done["payload"]).unwrap(), content.as_bytes());
        assert_eq!(*ws.exports.lock().unwrap(), 0);
    }
}

#[test]
fn a_missing_named_output_does_not_deliver_an_archive_of_the_inputs() {
    let contract = crate::job_runner::contract_for(&json!({"language":"python"}), "Read movements.csv. Create output.csv with a row per person.").unwrap();
    let ws = MemWs::with(&[("movements.csv", "person,quantity\nAlice,3\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let (retry, done) = block(job.finish(&h, &s("Ready"), 1)).unwrap();
    assert!(done.is_none());
    let retry = retry.unwrap();
    assert_eq!(retry["stage"], "mandatory_checks");
    assert!(retry["note"].as_str().unwrap().contains("Write the requested file output.csv"));
    let done = block(job.finish_at_limit(&h, 4, "turn_limit")).unwrap().unwrap();
    assert_eq!(done["reason"], "missing_static_file");
    assert_eq!(done["declared_output"], "output.csv");
    assert!(done.get("payload").is_none());
    assert_eq!(*ws.exports.lock().unwrap(), 0);
}

#[test]
fn programs_multiple_outputs_and_imported_projects_keep_their_source_archive() {
    for (request, imported) in [
        ("Write a Python program that generates a single file called counts.csv.", false),
        ("Build a Python tool that reads HTML. Give me the finished page as a single file named report.html.", false),
        ("Build a converter that generates a webpage. Return the page as one file named converted.html.", false),
        ("Create counts.csv and details.json.", false),
        ("Build a project with a single file named counts.csv. Return the project as a ZIP.", false),
        ("Create counts.csv.", true),
    ] {
        let contract = crate::job_runner::contract_for(&json!({"language":"python"}), request).unwrap();
        let mut ws = MemWs::with(&[("processor.py", "print(2)"), ("counts.csv", "count\n2\n"), ("details.json", "{}")]);
        ws.zip_exports = true;
        if imported {
            *ws.recipe.lock().unwrap() = Some(json!({"commands":{"build":["make"]}}));
        }
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(contract);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(4);
        let (_, artifact) = block(job.deliver(&h, 1)).unwrap();
        let artifact = artifact.unwrap();
        assert_eq!(artifact["name"], "progetto.zip", "{request}");
        assert_eq!(artifact["declared_output"], "", "{request}");
        assert_eq!(artifact["delivered_files"], json!(["counts.csv", "details.json", "processor.py"]), "{request}");
    }
}

/// 6a, 2026-12-04: with the app in English the delivered archive was still `progetto.zip`.
#[test]
fn the_project_archive_is_named_in_the_apps_language() {
    for (english, name) in [(true, "project.zip"), (false, "progetto.zip")] {
        let request = "Create counts.csv and details.json.";
        let contract = crate::job_runner::contract_for(&json!({"language":"python"}), request).unwrap();
        let mut ws = MemWs::with(&[("processor.py", "print(2)"), ("counts.csv", "count\n2\n"), ("details.json", "{}")]);
        ws.zip_exports = true;
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(contract);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(4);
        let artifact = earendel_i18n::in_language(english, || block(job.deliver(&h, 1))).unwrap().1.unwrap();
        assert_eq!(artifact["name"], name, "english: {english}");
    }
}

#[test]
fn browser_entry_in_project_archives_checks_the_page_without_inventing_a_node_file() {
    let cancel = Flag::default();
    let page = ("index.html", "<!doctype html><title>Dashboard</title><script>window.ok=true</script>");
    for (request,extra,web) in [
        ("Crea un progetto in ZIP da usare offline aprendo index.html sul computer.", None, true),
        ("Build a dashboard in a ZIP. I want to open index.html directly in my browser.", None, true),
        ("Build a Node CLI that reads index.html and exports a ZIP.", None, false),
        ("Build a Node server that serves index.html.", None, false),
        ("Crea un progetto in ZIP da usare offline aprendo index.html sul computer.", Some(("package.json", "{}")), false),
        ("Crea un progetto in ZIP da usare offline aprendo index.html sul computer.", Some(("app.js", "start()")), false),
        ("Build a Node CLI to analyze the report.", None, false),
    ] {
        let mut files = vec![page];
        files.extend(extra);
        let mut ws = MemWs::with(&files);
        ws.zip_exports = true;
        let h = host(&ws, &cancel, None, None, None);
        let prompt = if web { request.to_owned() } else { format!("{request} Include tests.") };
        let task = json!({"language":"node","delivery":"project_zip"});
        let c = crate::job_runner::contract_for(&task, &prompt).unwrap();
        if request.starts_with("Crea") {
            assert_eq!(c["runtime"], "node");
            assert!(c["static_format"].is_null());
        }
        let job = tool_job(c);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(4);
        let checks = job.mandatory_checks(&h).unwrap();
        if web {
            assert_eq!(checks, [json!({"profile":"check_web","path":"index.html"})], "{request}");
            let artifact = block(job.deliver(&h, 1)).unwrap().1.unwrap();
            assert!(artifact["name"].as_str().unwrap().ends_with(".zip"), "{artifact}");
        } else {
            assert!(checks.iter().any(|c| c["profile"] == "node_check"), "{request}: {checks:?}");
            assert!(checks.iter().any(|c| c["profile"] == "node_test"), "{request}: {checks:?}");
        }
    }
}

#[test]
fn html_consumed_or_emitted_by_a_program_keeps_the_program_contract() {
    for (runtime, request, source, check) in [
        ("python", "Build a Python program that reads tally.html and counts its buttons.", "main.py", "python_check"),
        ("python", "Build a script that generates a page and returns one file named tally.html when it runs.", "main.py", "python_check"),
        ("node", "Build a Node CLI that reads tally.html and prints its title.", "main.js", "node_check"),
        ("node", "Build a Node program that counts turns and must deliver one offline file named tally.html.", "main.js", "node_check"),
    ] {
        let contract = crate::job_runner::contract_for(&json!({"language":runtime}), request).unwrap();
        let mut ws = MemWs::with(&[(source, ""), ("tally.html", "<title>Generated report</title>")]);
        ws.zip_exports = true;
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(contract);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(4);
        assert!(job.mandatory_checks(&h).unwrap().iter().any(|c| c["profile"] == check), "{request}");
        let artifact = block(job.deliver(&h, 1)).unwrap().1.unwrap();
        assert_eq!(artifact["name"], "progetto.zip", "{request}");
        assert_eq!(artifact["declared_output"], "", "{request}");
    }
}

#[test]
fn html_delivery_embeds_its_named_dependency_in_the_snapshot_only() {
    let contract = crate::job_runner::contract_for(&json!({"language":"web"}), "Create a standalone HTML file named vector.html.").unwrap();
    let source = r#"<script src="vendor/three-r128/three.min.js"></script><p id="ready">Ready</p>"#;
    let ws = MemWs::with(&[("vector.html", source), ("notes.txt", "private project notes")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let (_, artifact) = block(job.deliver(&h, 1)).unwrap();
    let artifact = artifact.unwrap();
    let payload = String::from_utf8(py::bytes_of(&artifact["payload"]).unwrap()).unwrap();
    assert_eq!(artifact["delivered_files"], json!(["vector.html"]));
    assert!(payload.contains("data:text/javascript;base64,"));
    assert!(!payload.contains("private project notes"));
    assert_eq!(ws.read_file(&s("vector.html")).unwrap(), source);
}

#[test]
fn explicit_interpreted_cli_uses_its_source_language_at_finish() {
    for (request, runtime, filename, content) in [
        ("Write a Lua command-line script that reads a tab-separated file with item names and quantities and prints totals by item in alphabetical order. Include how to run it.", "lua", "totals.lua", "print(2+3)"),
        ("Scrivi uno script in Ruby che conta le righe.", "ruby", "count.rb", "puts 2+3"),
        ("In project progetto-883fbbd1171c. Write a Lua script called ticks.lua that prints a tick count.", "lua", "ticks.lua", "print(2+3)"),
    ] {
        let wire = crate::job_runner::contract_for(&json!({"language":"python"}), request).unwrap();
        assert_eq!(wire["runtime"], runtime, "{request}");
        let mut ws = MemWs::with(&[]);
        ws.zip_exports = true;
        *ws.shell.lock().unwrap() = Some(json!({"ok":true,"exit_code":0,"stdout":"","stderr":"","timed_out":false,"cancelled":false}));
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(wire);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(4);
        job.note_start_files(&h).unwrap();
        let missing = job.mandatory_checks(&h).unwrap();
        let unavailable = block(job.check(&h, &missing[0], 10.0)).unwrap();
        assert_eq!(unavailable["reason"], "missing_script_source");
        ws.write_file(&s(filename), &s(content)).unwrap();
        let checks = job.mandatory_checks(&h).unwrap();
        assert_eq!(checks, [json!({"profile":"script_syntax","path":filename})]);
        let (retry, done) = block(job.finish(&h, &s("Ready"), 1)).unwrap();
        let done = done.unwrap_or_else(|| panic!("First finish required unrelated work: {retry:?}"));
        assert_eq!(done["delivered_files"], json!([filename]));
        let syntax = ws.shells.lock().unwrap();
        let invocation = syntax.last().unwrap();
        assert!(invocation.contains(if runtime == "lua" { "luac" } else { "ruby" }), "{invocation}");
        assert!(invocation.contains(filename), "{invocation}");
    }
}

#[test]
fn a_named_utility_in_a_mixed_workspace_checks_and_delivers_the_requested_source() {
    for (request, source, expected) in [
        ("Add a Lua command-line tool named doubled.lua here. It accepts integers and prints twice each value in the same order. Give me just the Lua utility.", "doubled.lua", vec![json!({"profile":"script_syntax","path":"doubled.lua"})]),
        ("Inside this project I also need a Lua utility called shift.lua. Send me the utility.", "shift.lua", vec![json!({"profile":"script_syntax","path":"shift.lua"})]),
        ("Add a utility named table.raku that reads counts.py. Send me the utility.", "table.raku", vec![]),
    ] {
        let mut wire = crate::job_runner::contract_for(&json!({"language":"python"}), request).unwrap();
        wire["continues"] = json!(true);
        let mut ws = MemWs::with(&[("counts.py", "print(2)"), ("legacy.lua", "print(3)")]);
        ws.zip_exports = true;
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(wire);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(4);
        job.note_start_files(&h).unwrap();
        ws.write_file(&s(source), &s("print(4)")).unwrap();
        assert_eq!(job.mandatory_checks(&h).unwrap(), expected, "{request}");
        let (_, receipt) = block(job.deliver(&h, 1)).unwrap();
        let receipt = receipt.unwrap();
        assert_eq!(receipt["name"], source);
        assert_eq!(py::bytes_of(&receipt["payload"]).unwrap(), b"print(4)");
    }
}

#[test]
fn explicit_interpreted_cli_checks_real_source_in_the_jobs_terminal() {
    let dir = std::env::temp_dir().join(format!("earendel-lua-finish-{}", crate::journal::new_job_id()));
    std::fs::create_dir(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let ws = crate::job_runner::RustWs::open(&dir, &earendel_sandbox::HostConfig { python:"/usr/bin/python3".into(), support_dir:None },
        None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let request = "Write a Lua command-line script that adds the two quantities in its arguments.";
    let job = tool_job(crate::job_runner::contract_for(&json!({"language":"python"}), request).unwrap());
    ws.write_file(&s("sum.lua"), &s("print(tonumber(arg[1]) + tonumber(arg[2]))")).unwrap();
    let checks = job.mandatory_checks(&h).unwrap();
    assert_eq!(checks, [json!({"profile":"script_syntax", "path":"sum.lua"})]);
    let valid = block(job.check(&h, &checks[0], 20.0)).unwrap();
    if valid["reason"] == "missing_script_checker" {
        assert_eq!(valid["ok"], false, "{valid}");
        assert_eq!(valid["detail"], "luac");
    } else {
        assert_eq!(valid["ok"], true, "{valid}");
        ws.write_file(&s("sum.lua"), &s("print(")).unwrap();
        let invalid = block(job.check(&h, &checks[0], 20.0)).unwrap();
        assert_eq!(invalid["ok"], false, "{invalid}");
        assert_ne!(invalid["exit_code"], 0, "{invalid}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn explicit_interpreted_cli_keeps_generic_execution_and_real_python_checks_separate() {
    let neutral = "Create a command-line utility to add two numbers.";
    let python = "Write a Python script that reads a Lua input.";
    for (request, initial, added, command, profile) in [
        (neutral, None, "sum.lua", None, Some("script_syntax")),
        (neutral, None, "sum.pl", Some("perl ./sum.pl"), None),
        (neutral, None, "sum.pl", Some("cat ./sum.pl"), Some("python_check")),
        (neutral, Some("input.lua"), "summary.txt", None, Some("python_check")),
        (python, Some("input.lua"), "sum.py", None, Some("python_check")),
        (python, None, "sum.lua", None, Some("python_check")),
        ("Write a Perl script that adds two numbers.", None, "sum.pl", Some("perl ./sum.pl"), None),
    ] {
        let wire = crate::job_runner::contract_for(&json!({"language":"python"}), request).unwrap();
        let initial_files = initial.map(|p| vec![(p, "print(1)")]).unwrap_or_default();
        let ws = MemWs::with(&initial_files);
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(wire);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(4);
        job.note_start_files(&h).unwrap();
        ws.write_file(&s(added), &s(if added.ends_with(".pl") { "#!/usr/bin/env perl\nprint 1+1;" } else { "print(2)" })).unwrap();
        if let Some(command) = command {
            job.note_ran(added, command, &json!({"ok":true,"exit_code":0,"stdout":"2\n"}));
        }
        let checks = job.mandatory_checks(&h).unwrap();
        assert_eq!(checks.first().and_then(|c| c["profile"].as_str()), profile, "{request} {added} {command:?} {checks:?}");
    }
}

#[test]
fn desktop_swift_packaging_is_scoped_to_app_delivery() {
    let request = "Build a native window for my Mac.";
    let wire = crate::job_runner::contract_for(&json!({"language":"generic","graphical":true,"desktop":true}), request).unwrap();
    assert!(tool_job(wire.clone()).desktop_window());
    for (field, value) in [("runtime", s("rust")), ("export_desktop", json!(false)), ("window_app", json!(false)),
                           ("delivery", s("project_zip")), ("source_readonly", json!(true))] {
        let mut other = wire.clone();
        other[field] = value;
        assert!(!tool_job(other).desktop_window(), "{field}");
    }
}

#[test]
#[cfg(target_os = "macos")]
fn desktop_swift_delivery_builds_only_the_new_window_module_in_protected_mode() {
    let dir = std::env::temp_dir().join(format!("earendel-swift-{}", crate::journal::new_job_id()));
    let python = ["/opt/homebrew/bin/python3", "/usr/local/bin/python3", "/usr/bin/python3"]
        .into_iter().find(|p| Path::new(p).is_file()).unwrap();
    let ws = crate::job_runner::RustWs::open_at(&dir,
        &earendel_sandbox::HostConfig { python:python.into(), support_dir:None },
        None, earendel_sandbox::exec::Event::new(), "protected").unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let wire = crate::job_runner::contract_for(&json!({"language":"generic","graphical":true,"desktop":true}),
        "Make a native macOS app with a window for my Desktop.").unwrap();
    assert_eq!(wire["export_desktop"], true);
    assert_eq!(wire["window_app"], true, "{wire}");
    let job = tool_job(wire.clone());
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    job.note_start_files(&h).unwrap();
    ws.write_file(&s("Fern/Fern.swift"), &s("import SwiftUI\n@main\nstruct FernApp: App { var body: some Scene { WindowGroup { Text(label) } } }")).unwrap();
    ws.write_file(&s("Fern/Data.swift"), &s("let label = \"Hello\"")).unwrap();
    ws.write_file(&s("Fern/tests/main.swift"), &s("print(42)")).unwrap();
    let (_, done) = block(job.deliver(&h, 1)).unwrap();
    let done = done.unwrap();
    assert_eq!(done["desktop_saved"], false);
    assert_eq!(done["launch_observed"], false);
    let files = done["delivered_files"].as_array().unwrap();
    for path in ["Info.plist", "MacOS/Fern", "_CodeSignature/CodeResources"] {
        assert!(files.contains(&json!(format!("build/Fern.app/Contents/{path}"))), "{files:?} {}", done["history"]);
    }
    assert!(std::process::Command::new("/usr/bin/codesign").args(["--verify","--strict"]).arg(dir.join("build/Fern.app")).status().unwrap().success());
    let first = std::fs::read(dir.join("build/Fern.app/Contents/MacOS/Fern")).unwrap();
    let again = crate::job_runner::RustWs::open_at(&dir,
        &earendel_sandbox::HostConfig { python:python.into(), support_dir:None },
        None, earendel_sandbox::exec::Event::new(), "protected").unwrap();
    again.write_file(&s("Fern/Outside.swift"), &s("#error(\"unrelated source\")")).unwrap();
    let h = host(&again, &cancel, None, None, None);
    let edit = tool_job(wire);
    block(edit.init(&h, Value::Null)).unwrap();
    edit.init_tool_loop(4);
    edit.note_start_files(&h).unwrap();
    again.write_file(&s("Fern/Data.swift"), &s("let label = \"Updated\"")).unwrap();
    let (_, done) = block(edit.deliver(&h, 1)).unwrap();
    let done = done.unwrap();
    assert!(done["delivered_files"].as_array().unwrap().contains(&json!("build/Fern.app/Contents/MacOS/Fern")), "{}",done["history"]);
    assert_ne!(first, std::fs::read(dir.join("build/Fern.app/Contents/MacOS/Fern")).unwrap());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn explicit_interpreted_cli_delivers_a_real_generic_terminal_project() {
    // Perl is present on the Mac and has no built-in project check profile.
    if !Path::new("/usr/bin/perl").is_file() { return; }
    let dir = std::env::temp_dir().join(format!("earendel-generic-cli-{}", crate::journal::new_job_id()));
    std::fs::create_dir(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let ws = crate::job_runner::RustWs::open(&dir, &earendel_sandbox::HostConfig { python:"/usr/bin/python3".into(), support_dir:None },
        None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let request = "Write a Perl script that adds two integer arguments.";
    let wire = crate::job_runner::contract_for(&json!({"language":"generic"}), request).unwrap();
    assert_eq!(wire["runtime"], "generic");
    let job = tool_job(wire);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    job.note_start_files(&h).unwrap();
    ws.write_file(&s("sum.pl"), &s("print $ARGV[0] + $ARGV[1], qq(\\n);")).unwrap();
    let run = block(ws.run_command(json!(["/usr/bin/perl","./sum.pl","37","58"]), None, json!(20), None)).unwrap();
    assert_eq!(run["stdout"], "95\n", "{run}");
    assert_eq!(run["exit_code"], 0, "{run}");
    job.note_ran("sum.pl", "/usr/bin/perl ./sum.pl 37 58", &run);
    assert!(job.mandatory_checks(&h).unwrap().is_empty());
    let (retry, done) = block(job.finish(&h, &s("Ready"), 1)).unwrap();
    let done = done.unwrap_or_else(|| panic!("Unexpected follow-up work: {retry:?}"));
    assert_eq!(done["delivered_files"], json!(["sum.pl"]), "{done}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_generic_terminal_actor_receives_the_exact_request_and_language_choice() {
    for request in [
        "Write a C++ program that sorts numbers", "scrivi un programma in C++ che ordina dei numeri",
        "a command-line calculator, please", "fammi una calcolatrice da riga di comando",
    ] {
        let wire = crate::job_runner::contract_for(&json!({}), request).unwrap();
        let ws = MemWs::with(&[]);
        let cancel = Flag::default();
        let chat = Script::new(vec![turn(vec![])]);
        let h = host(&ws, &cancel, Some(&chat), None, None);
        let job = tool_job(wire);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(1);
        block(job.run_tool_loop(&h)).unwrap();
        let seen = chat.seen.lock().unwrap();
        let opening = seen[0].as_array().unwrap().iter().find(|m| m["role"] == "user").unwrap()["content"].as_str().unwrap();
        assert!(opening.contains(&format!("<request>\n{request}\n</request>")), "{opening}");
        assert!(opening.contains("<runtime>generic</runtime>"), "{opening}");
        assert!(opening.contains("Use the language the person requested."), "{opening}");
        assert!(opening.contains("When they left it open, choose the language that fits their task."), "{opening}");
        assert!(opening.contains("<mandatory_checks></mandatory_checks>"), "{opening}");
    }
}

#[test]
fn explicit_named_source_handoff_separates_the_requested_file_from_project_inputs() {
    for (request, source, expected) in [
        ("Build a Python window app.\n\nThe person's next request:\nAlongside this game I need a separate Lua utility named echo.lua. The only download I want is echo.lua.", "echo.lua", Some("echo.lua")),
        ("Create a Ruby program named check.rb. Return the script.", "check.rb", Some("check.rb")),
        ("In project progetto-01f8121c3bb7, make a Lua command-line tool named unique.lua that reads a text file and prints its distinct nonempty lines in alphabetical order. Deliver the Lua file.", "unique.lua", Some("unique.lua")),
        ("Write a Haskell script named Rank.hs that reads cities.txt. Return the Haskell file.", "Rank.hs", Some("Rank.hs")),
        ("Crea uno script Perl chiamato ordine.pl che legge cities.txt. Consegnami il file Perl.", "ordine.pl", Some("ordine.pl")),
        ("Write a single Node.js script named Rank.js that reads cities.txt.", "Rank.js", Some("Rank.js")),
        ("Write a small Swift program named Score.swift. Deliver Score.swift.", "Score.swift", Some("Score.swift")),
        ("Write a Python script named rank.py that reads cities.txt. Deliver the entire project with the fixtures.", "rank.py", None),
        ("Write a Python script named rank.py and a helper named clean.py. Deliver the Python file.", "rank.py", None),
        ("Write a Swift tool named rank.swift. Deliver the Swift file and its package manifest.", "rank.swift", None),
        ("Write a single Ruby script named rank.rb and its tests. Deliver the complete project.", "rank.rb", None),
        ("Document the existing script named rank.py. Deliver the Python file.", "rank.py", None),
    ] {
        let contract = crate::job_runner::contract_for(&json!({}), request).unwrap();
        let mut ws = MemWs::with(&[("cities.txt", "Bern\nLima\n")]);
        ws.zip_exports = true;
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(contract);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(4);
        job.note_start_files(&h).unwrap();
        ws.write_file(&s(source), &s("source bytes\n")).unwrap();
        if expected.is_none() {
            ws.write_file(&s("manifest.toml"), &s("name='project'")).unwrap();
        }
        let (_, receipt) = block(job.deliver(&h, 1)).unwrap();
        let receipt = receipt.unwrap();
        if let Some(name) = expected {
            assert_eq!(receipt["name"], name, "{request}");
            assert_eq!(receipt["delivered_files"], json!([name]));
            assert_eq!(py::bytes_of(&receipt["payload"]).unwrap(), b"source bytes\n");
        } else {
            assert_eq!(receipt["name"], "progetto.zip", "{request}");
            assert!(receipt["delivered_files"].as_array().unwrap().contains(&s("manifest.toml")));
        }
        assert_eq!(ws.read_file(&s("cities.txt")).unwrap(), "Bern\nLima\n");
    }
}

#[test]
fn an_archive_claim_belongs_to_the_job_that_created_it() {
    use crate::journal::{Journal, Manifest};
    let root = std::env::temp_dir().join(format!("earendel-archive-{}", crate::journal::new_job_id()));
    let baseline: Manifest = [("input.zip".to_owned(), "baseline".to_owned())].into_iter().collect();
    let journal = Journal::start(&root, "claim", json!({}), &baseline).unwrap();
    let mut changed = baseline.clone();
    changed.insert("input.zip".into(), "edited".into());
    changed.insert("Project.zip".into(), "fresh".into());
    let call = journal.intent(1, "run_command", &json!({}));
    journal.result(&call, &json!({"ok":true}), Some(&baseline), Some(&changed));
    assert_eq!(journal.declared_archive("Sources in Project.zip."), Some(("Project.zip".into(), "fresh".into())));
    for claim in ["Share input.zip", "OtherProject.zip", "data/Project.zip", "No archive was named"] {
        assert_eq!(journal.declared_archive(claim), None, "{claim}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_finished_job_delivers_its_named_project_zip_once() {
    use crate::journal::{Journal, manifest_of};
    let root = std::env::temp_dir().join(format!("earendel-delivery-{}", crate::journal::new_job_id()));
    let ws = crate::job_runner::RustWs::open(&root, &earendel_sandbox::HostConfig { python:"/usr/bin/python3".into(), support_dir:None },
        None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut contract = contract("python");
    contract["delivery"] = json!("project_zip");
    let job = tool_job(contract);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    let before = manifest_of(&ws).unwrap();
    let journal = Arc::new(Journal::start(&root, "delivery", json!({}), &before).unwrap());
    job.attach_journal(journal.clone());
    std::fs::write(root.join("main.py"), "print(2)").unwrap();
    let mut zip = earendel_sandbox::artifacts::ZipWriter::default();
    zip.add("example/main.py", b"print(2)", 0o644).unwrap();
    std::fs::write(root.join("example.zip"), zip.finish()).unwrap();
    let call = journal.intent(1, "run_command", &json!({}));
    journal.result(&call, &json!({"ok":true}), Some(&before), Some(&manifest_of(&ws).unwrap()));
    job.with_state(|st| st.tl.finish_summary = json!("Packaged the project in example.zip."));
    let done = block(job.deliver(&h, 2)).unwrap().1.unwrap();
    assert_eq!(done["name"], "example.zip");
    assert_eq!(done["project_archive"], "example.zip");
    assert_eq!(done["delivered_files"], json!(["main.py"]));
    let bytes = py::bytes_of(&done["payload"]).unwrap();
    assert_eq!(done["sha256"], pycompat::text::sha256_hex(&bytes));
    std::fs::remove_dir_all(root).unwrap();
}

/// RC7 b13 and b16 (2026-12-03, 64 GB M2, Inkling 2 Mini): a CLI asked to rewrite a person's CSV read
/// its identifiers with int() and stored them as INTEGER, so the rewritten file lost their leading
/// zeros while the model's own tests (written with unpadded identifiers) passed. The job's opening at
/// every level, and the one without a shell, says that stored values stay text as written.
#[test]
fn every_opening_keeps_stored_values_as_written() {
    const RULE: &str = "(identifiers, codes) stay text\n  as written: as numbers they lose leading zeros.";
    for level in ["open", "protected", "ask", "strict"] {
        let (system, ..) = what_the_model_reads_for(level, "python", "Write a Python CLI that keeps a list of books in SQLite.");
        assert!(system.contains(RULE), "{level}: {system}");
    }
    assert!(crate::developer_tools::NO_SHELL_INSTRUCTION.contains(RULE));
}

#[test]
fn delivery_notes_on_an_existing_project_name_only_what_the_job_changed() {
    // S5 live 2026-12-04, Django 5.1.4: the notes on CJK text and ASCII-only word patterns listed
    // hundreds of the repository's own files the job never touched. A note is about the delivery: a
    // file left as it was is not part of it; a file the job wrote is.
    let request = "Make slugify keep the digits of the text.";
    let mut wire = crate::job_runner::contract_for(&json!({"language":"generic"}), request).unwrap();
    wire["continues"] = json!(true);
    let ws = MemWs::with(&[
        ("pkg/text.py", "def slugify(s):\n    return s\n"),
        ("pkg/locale_zh.py", "NAME = '中文名称'\n"),
        ("pkg/words.py", "import re\nWORDS = re.compile(r'[a-zA-Z]+')\n"),
    ]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(wire);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    job.note_start_files(&h).unwrap();
    ws.write_file(&s("pkg/text.py"), &s("def slugify(s):\n    return s.lower()\n")).unwrap();
    ws.write_file(&s("pkg/new_zh.py"), &s("# 跳过\nX = 1\n")).unwrap();
    let noted: Vec<String> = job.changed_sources(&h).unwrap().into_iter().map(|(path, _)| path).collect();
    assert_eq!(noted, ["pkg/new_zh.py", "pkg/text.py"]);
    let sources = job.changed_sources(&h).unwrap();
    assert_eq!(crate::tool_loop::foreign_script_files(&sources, request), ["pkg/new_zh.py"]);
    assert!(crate::tool_loop::ascii_word_files(&sources).is_empty(), "pkg/words.py was not touched");
}

#[test]
fn finish_checks_on_an_existing_project_look_at_what_the_job_changed() {
    // S5 live 2026-12-04, a Django 5.1.4 copy (6,829 files): the change was right and its own test
    // command passed, but finish compiled every .py (Django keeps a file with a syntax error on
    // purpose) and discovered tests/ whole (Django runs its tests through tests/runtests.py).
    // A file's syntax is its text: one the job left unchanged reads as it did before. The project's
    // suite is held at finish only when it passed at the start (`existing_tests`).
    let request = "Make slugify keep the digits of the text.";
    let mut wire = crate::job_runner::contract_for(&json!({"language":"generic"}), request).unwrap();
    wire["continues"] = json!(true);
    let ws = MemWs::with(&[
        ("pkg/text.py", "def slugify(s):\n    return s\n"),
        ("pkg/other.py", "X = 1\n"),
        ("tests/runner_apps/tests_syntax_error.py", "def broken(:\n"),
        ("tests/test_text.py", "import unittest\n"),
        ("tools/release.lua", "print(1)\n"),
    ]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(wire);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(4);
    job.note_start_files(&h).unwrap();
    ws.write_file(&s("pkg/text.py"), &s("def slugify(s):\n    return s.lower()\n")).unwrap();
    assert_eq!(job.mandatory_checks(&h).unwrap(), [json!({"profile":"python_check","path":"pkg/text.py"})]);
    // The project's tests passed when the job started: its suite runs at finish too.
    job.with_state(|st| st.tl.existing_tests = Some((vec!["tests/test_text.py".into()], 1.0)));
    assert_eq!(job.mandatory_checks(&h).unwrap(),
        [json!({"profile":"python_check","path":"pkg/text.py"}), json!({"profile":"python_test","path":""})]);
}
