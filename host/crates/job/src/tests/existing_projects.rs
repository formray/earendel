/// Coordinator, 2026-11-29: the plan engine (loop=plan, needs_migration, source_readonly) stopped with
/// source_limit on a project past its frame (128 files, 1 MiB), and refused a plan write that took the
/// project past it, its own migration.sql included. It no longer refuses for size: its frame holds the
/// files the request names first, then what fits, and names the rest; a write is bounded as the tool
/// loop's at the same level (strict keeps the workspace's limits).
#[test]
fn a_plan_job_on_a_project_past_its_frame_frames_a_selection_and_is_never_refused_for_size() {
    let run_on = |files: Vec<(String, String)>, readonly: bool| {
        let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
        for (path, text) in files {
            ws.files.lock().unwrap().insert(path, text);
        }
        *ws.level.lock().unwrap() = "protected".to_string();
        let cancel = Flag::default();
        let actor = Script::new(vec![]);
        let h = host(&ws, &cancel, None, None, Some(&actor));
        let mut terms = contract("python");
        terms["request"] = json!("Fix main.py so that it reads data/f499.txt");
        if readonly {
            terms["source_readonly"] = json!(true);
        }
        let job = plan_job(terms);
        block(job.init(&h, Value::Null)).unwrap();
        let context = crate::plan_context::context(&job, &h).unwrap().to_string();
        let omitted = job.with_state(|st| st.frame_omitted.clone());
        (block(job.run_plan(&h)).unwrap(), context, omitted)
    };
    let many: Vec<(String, String)> = (0..500).map(|i| (format!("data/f{i:03}.txt"), format!("row {i}\n"))).collect();
    let large: Vec<(String, String)> = (0..10).map(|i| (format!("data/big{i}.txt"), "x".repeat(120 * 1024))).collect();
    for (files, readonly) in [(many.clone(), false), (large, false), (many, true)] {
        let (result, context, omitted) = run_on(files, readonly);
        assert_ne!(result["reason"], json!("source_limit"), "{result}");
        assert!(!omitted.is_empty() && context.contains("sources_not_shown"), "the frame names what it leaves out: {omitted:?}");
        assert!(context.contains("main.py") && !omitted.iter().any(|p| p == "main.py"), "a file the request names is framed");
    }
    let (_, context, omitted) = run_on((0..500).map(|i| (format!("data/f{i:03}.txt"), format!("row {i}\n"))).collect(), false);
    assert!(!omitted.iter().any(|p| p == "data/f499.txt") && context.contains("data/f499.txt"), "named by the request, framed though deepest and last");

    // Exactly 128 sources plus the migration's own migration.sql, at the protected level: the write is
    // applied, and the next frame holds migration.sql.
    let ws = MemWs::with(&[]);
    for i in 0..128 {
        ws.files.lock().unwrap().insert(format!("f{i:03}.py"), format!("x = {i}\n"));
    }
    *ws.level.lock().unwrap() = "protected".to_string();
    let plan = json!({"files": [{"path": "migration.sql", "content": "ALTER TABLE t ADD COLUMN c INTEGER;\n"}], "edits": [], "checks": [], "finish": false, "summary": ""});
    let apply = dj::Apply { support: &Value::Null, require_source_change: false, migration_allowed: true, source_readonly: false, tool_loop: false };
    dj::apply_plan_changes(&ws, &plan, &apply, &cfg()).unwrap();
    let snapshot: Map<String, Value> = ws.files.lock().unwrap().iter().map(|(p, t)| (p.clone(), json!(t))).collect();
    assert_eq!(snapshot.len(), 129);
    let (framed, left) = dj::frame_selection(snapshot, &["Add a column c to t"], &cfg());
    assert!(framed.contains_key("migration.sql") && framed.len() == 128 && left.len() == 1, "{left:?}");
    // The strict level the person chose keeps the workspace's limits.
    *ws.level.lock().unwrap() = "strict".to_string();
    let plan = json!({"files": [{"path": "new.py", "content": "x = 1\n"}], "edits": [], "checks": [], "finish": false, "summary": ""});
    let apply = dj::Apply { support: &Value::Null, require_source_change: false, migration_allowed: false, source_readonly: false, tool_loop: false };
    let refused = dj::apply_plan_changes(&ws, &plan, &apply, &cfg()).unwrap_err();
    assert_eq!(refused.message(), "source_limit");
    assert!(!ws.files.lock().unwrap().contains_key("new.py"));
}

/// A tool-loop model that changes the project as a command would, before its reply number `at`.
struct ChangesFiles<'a> {
    inner: &'a Script,
    ws: &'a MemWs,
    at: usize,
    files: Vec<(&'static str, &'static str)>,
}

impl Callable for ChangesFiles<'_> {
    fn identity(&self) -> u64 {
        self.inner.identity()
    }
    fn call<'a>(&'a self, args: Vec<Value>, kwargs: Map<String, Value>, scope: Scope) -> Fut<'a, JR<Value>> {
        if self.inner.seen.lock().unwrap().len() == self.at {
            for (path, text) in &self.files {
                self.ws.files.lock().unwrap().insert(path.to_string(), text.to_string());
            }
        }
        self.inner.call(args, kwargs, scope)
    }
    fn call_sync(&self, args: Vec<Value>, kwargs: Map<String, Value>) -> JR<Value> {
        self.inner.call_sync(args, kwargs)
    }
}

/// An ordinary repository: main.py and 160 more sources, past the plan engine's frame (128 files).
fn past_the_plan_frame(ws: &MemWs) {
    for i in 0..160 {
        ws.files.lock().unwrap().insert(format!("pkg/m{i:03}.py"), format!("X = {i}\n"));
    }
    *ws.level.lock().unwrap() = "protected".to_string();
}

/// Review 2026-11-29: a data migration or a check that must keep every source unchanged ran on the
/// plan engine, which frames every source in one message, and an imported repository of any ordinary
/// size stopped with source_limit. Such a project runs on the tool loop, which reads it in parts.
#[test]
fn a_project_past_the_plan_frame_is_sent_to_the_tool_loop() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    assert!(dj::plan_frame_fits(&ws, &cfg()).unwrap());
    past_the_plan_frame(&ws);
    assert!(!dj::plan_frame_fits(&ws, &cfg()).unwrap(), "past 128 files");
    let ws = MemWs::with(&[("main.py", "print('ok')\n"), ("data/table.py", &"x".repeat(300 * 1024))]);
    assert!(!dj::plan_frame_fits(&ws, &cfg()).unwrap(), "past what one message holds");
    // What is not a source the job reads does not count.
    let ws = MemWs::with(&[("main.py", "print('ok')\n"), ("build/out.txt", &"x".repeat(2 * 1024 * 1024))]);
    assert!(dj::plan_frame_fits(&ws, &cfg()).unwrap());
}

/// A project within the plan engine's file count and text, with one source longer than the frame
/// holds for one file, stayed on the plan engine: its frame left that file out and showed the model
/// only its name, with no way to read it. Whatever the frame would leave out sends the project to
/// the tool loop, which reads any file: the router and the frame use one rule.
#[test]
fn a_project_whose_frame_would_leave_a_file_out_is_sent_to_the_tool_loop() {
    let cfg = cfg();
    let long = "x".repeat(cfg.ws.max_file_bytes + 1);
    let many: Vec<(String, String)> = (0..cfg.ws.max_files + 1).map(|i| (format!("m{i:03}.py"), format!("X = {i}\n"))).collect();
    let cases: Vec<Vec<(String, String)>> = vec![
        vec![("main.py".into(), "print('ok')\n".into())],
        vec![("main.py".into(), "print('ok')\n".into()), ("data/rows.py".into(), long.clone())],
        many,
        vec![("main.py".into(), "print('ok')\n".into()), ("build/out.txt".into(), long)],
    ];
    for files in cases {
        let refs: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
        let ws = MemWs::with(&refs);
        let sources: Map<String, Value> = files.iter().filter(|(p, _)| !p.starts_with("build/")).map(|(p, t)| (p.clone(), json!(t))).collect();
        let (_, omitted) = dj::frame_selection(sources, &["Check that main.py runs"], &cfg);
        assert_eq!(dj::plan_frame_fits(&ws, &cfg).unwrap(), omitted.is_empty(), "the plan engine only where its frame leaves nothing out: {omitted:?}");
    }
}

/// The other side of the frame: a project just inside it builds the plan engine's message, with a
/// migration's selected data and a failed check's output beside its sources, without
/// project_context_too_large (the reserve beside the sources is enough).
#[test]
fn a_project_just_inside_the_plan_frame_fits_the_plan_engines_message() {
    let ws = MemWs::with(&[("migration.sql", "ALTER TABLE contacts ADD COLUMN note TEXT;\n")]);
    *ws.level.lock().unwrap() = "protected".to_string();
    let limit = cfg().ws.max_source_bytes.min(cfg().context_bytes - dj::PLAN_FRAME_RESERVE_BYTES);
    // 127 more files, each a line of Python repeated, up to the frame's bytes.
    let each = (limit - 64) / 127;
    let line = "value = compute(items, limit=10)  # keep\n";
    for i in 0..127 {
        let body: String = line.repeat(each / line.len());
        ws.files.lock().unwrap().insert(format!("pkg/m{i:03}.py"), body);
    }
    assert!(dj::plan_frame_fits(&ws, &cfg()).unwrap());
    let v1 = json!({"file": "v1.sqlite", "sha256": "1".repeat(64), "user_version": 1, "tables": [{"name": "contacts", "sql": "CREATE TABLE contacts (id INTEGER PRIMARY KEY, name TEXT NOT NULL)"}]});
    let binding = json!({"data_id": "d".repeat(32), "generation": 1, "original_sha256": "0".repeat(64), "current": v1});
    let mut receipt = binding.clone();
    receipt["previous"] = Value::Null;
    *ws.data.lock().unwrap() = Some(receipt);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut terms = contract("python");
    terms["needs_migration"] = json!(true);
    let job = plan_job(terms);
    block(job.init(&h, binding)).unwrap();
    job.with_state(|st| st.feedback = vec![json!({"profile": "python_test", "path": "", "ok": false, "exit_code": 1, "stdout": "", "stderr": "Traceback\n".repeat(2000)})]);
    let messages = job.context(&h);
    assert!(messages.is_ok(), "{:?}", messages.err());
}

/// The tool loop keeps a read-only request's promise: no file tool changes a source, and a command
/// that changed one is named at finish; the checks run and their facts are delivered.
#[test]
fn a_read_only_request_on_the_tool_loop_keeps_every_source() {
    let mut terms = contract("python");
    terms["source_readonly"] = json!(true);
    // Runs to the end on a project past the plan frame, and no write reaches a source.
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    past_the_plan_frame(&ws);
    let cancel = Flag::default();
    let script = Script::new(vec![
        turn(vec![call("write_file", json!({"path": "main.py", "content": "print('changed')\n"}))]),
        turn(vec![call("finish", json!({"summary": "All sources compile."}))]),
    ]);
    let h = host(&ws, &cancel, Some(&script), None, None);
    let job = tool_job(terms.clone());
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "{result}");
    assert_eq!(ws.files.lock().unwrap()["main.py"], "print('ok')\n");
    let seen = script.seen.lock().unwrap();
    assert!(seen[0].to_string().contains("<source_readonly>"), "the model is told");
    let refused = tool_results(&seen[1]).last().unwrap().clone();
    assert_eq!(refused.to_string(),
        r#"{"ok":false,"reason":"source_preservation_required","detail":"The request keeps every source of the project unchanged, byte for byte: write_file, apply_edit, notebook_edit, delete_file and delegate are not used, and a command that changes a source is named at finish. Read the files, run checks and commands, and report what you found in finish's summary."}"#);
    assert!(ws.runs.lock().unwrap().iter().any(|(profile, _)| profile == "python_check"), "the checks ran");
    assert_eq!(result["acceptance"]["state"], json!("facts"), "what ran, not «no change»: {}", result["acceptance"]);
    drop(seen);
    // A command changes a source: finish names it once, and the job ends without a delivery if it stays.
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    past_the_plan_frame(&ws);
    let script = Script::new(vec![
        turn(vec![call("finish", json!({"summary": "Checked."}))]),
        turn(vec![call("finish", json!({"summary": "Checked again."}))]),
    ]);
    let model = ChangesFiles { inner: &script, ws: &ws, at: 0, files: vec![("pkg/m007.py", "X = 'edited'\n"), ("notes.py", "# new\n")] };
    let h = host(&ws, &cancel, Some(&model), None, None);
    let job = tool_job(terms);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    // The change happens after the job's start state is taken: before the first reply.
    let result = block(job.run_tool_loop(&h)).unwrap();
    let seen = script.seen.lock().unwrap();
    let named = tool_results(&seen[1]).last().unwrap().clone();
    assert_eq!(named.to_string(),
        r#"{"ok":false,"reason":"source_preservation_required","files":["notes.py","pkg/m007.py"],"detail":"The request keeps every source unchanged, byte for byte, and a command changed: notes.py, pkg/m007.py. Put each back as it was (for example run_command git checkout -- <file> in a git project, or undo what the command did; remove a file it added), then call finish again."}"#);
    assert_eq!(result["ok"], json!(false), "{result}");
    assert_eq!(result["reason"], json!("source_preservation_required"), "{result}");
}

/// The app's class has helpers (delegate) on: on a read-only request the host starts no builder from
/// the brief's parts and does not offer teamwork, since a builder's part is merged into the sources.
#[test]
fn a_read_only_request_starts_no_builders() {
    let ws = builder_ws(&[("main.py", "print('ok')\n")]);
    past_the_plan_frame(&ws);
    let cancel = Flag::default();
    let script = Script::new(vec![turn(vec![call("finish", json!({"summary": "Checked."}))])]);
    let h = host(&ws, &cancel, Some(&script), None, None);
    let mut terms = contract("python");
    terms["source_readonly"] = json!(true);
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs { delegate: true, ..ClassAttrs::default() }, cfg(), terms, s("fixture-model"), Value::Null);
    job.with_state(|st| st.tl.parallel = 3);
    block(job.init(&h, Value::Null)).unwrap();
    job.with_state(|st| st.tl.brief = three_part_brief());
    job.init_tool_loop(4);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "{result}");
    assert!(delegate_rows(&job).is_empty());
    assert!(!job.history().iter().any(|r| r["phase"] == "source_readonly"), "no host part was even tried");
    let opening = script.seen.lock().unwrap()[0].to_string();
    assert!(!opening.contains("<teamwork>") && !opening.contains("<parts"), "{opening}");
    assert!((0..3).all(|i| !ws.files.lock().unwrap().contains_key(&format!("p{i}.py"))));
}

/// A migration on the tool loop: finish stages migration.sql on the copy, the delivery is promoted
/// only when that stage ran on the final sources, and a failed stage is never delivered as done.
#[test]
fn a_migration_on_the_tool_loop_is_staged_at_finish_and_promoted_on_the_same_sources() {
    let migration = |stage: Value| {
        let ws = MemWs::with(&[("main.py", "print('ok')\n"), ("migration.sql", "ALTER TABLE contacts ADD COLUMN note TEXT;\n")]);
        past_the_plan_frame(&ws);
        let v1 = json!({"file": "v1.sqlite", "sha256": "1".repeat(64), "user_version": 1, "tables": []});
        let binding = json!({"data_id": "d".repeat(32), "generation": 1, "original_sha256": "0".repeat(64), "current": v1});
        let mut receipt = binding.clone();
        receipt["previous"] = Value::Null;
        *ws.data.lock().unwrap() = Some(receipt);
        *ws.stage.lock().unwrap() = Some(stage);
        let tests = json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": "..\n----------------------------------------------------------------------\nRan 2 tests in 0.001s\n\nOK\n"});
        ws.results.lock().unwrap().insert("python_test".into(), tests);
        (ws, binding)
    };
    let staged = json!({"ok": true, "execution": {"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}, "proof": {"candidate": {"file": "v2.sqlite", "sha256": "2".repeat(64), "user_version": 2}}});
    let (ws, binding) = migration(staged.clone());
    let cancel = Flag::default();
    let script = Script::new(vec![turn(vec![call("finish", json!({"summary": "Added the note column."}))])]);
    let h = host(&ws, &cancel, Some(&script), None, None);
    let mut terms = contract("python");
    terms["needs_migration"] = json!(true);
    let job = tool_job(terms.clone());
    block(job.init(&h, binding.clone())).unwrap();
    job.init_tool_loop(8);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(true), "{result}");
    assert!(script.seen.lock().unwrap()[0].to_string().contains("<sqlite_migration>"), "the model is told");
    job.with_state(|st| assert!(st.migration_ready, "staged at finish"));
    assert_eq!(result["acceptance"]["state"], json!("facts"), "{}", result["acceptance"]);
    assert!(ws.discarded.lock().unwrap().is_empty(), "the stage is kept for the promotion");
    // A source changed after the stage: not promoted.
    ws.files.lock().unwrap().insert("migration.sql".into(), "DROP TABLE contacts;\n".into());
    let error = block(job.commit_migration(&h)).unwrap_err();
    assert_eq!(error.message(), "review_source_changed", "{error:?}");
    ws.files.lock().unwrap().insert("migration.sql".into(), "ALTER TABLE contacts ADD COLUMN note TEXT;\n".into());
    // On the same sources the promotion is attempted (this fake's store then fails to publish).
    let error = block(job.commit_migration(&h)).unwrap_err();
    assert!(error.is("DataError") && error.message() == "receipt_publication_failed", "{error:?}");
    // A stage left from an earlier run of migration.sql (here: the file changed after it) is never
    // delivered as this delivery's migration, even with an ok check row.
    let (ws, binding) = migration(staged.clone());
    let h = host(&ws, &cancel, Some(&script), None, None);
    let job = tool_job(terms.clone());
    block(job.init(&h, binding)).unwrap();
    job.init_tool_loop(8);
    job.with_state(|st| {
        st.migration_stage = staged.clone();
        st.migration_sql = Some(py::sha_text(&s("ALTER TABLE contacts ADD COLUMN note TEXT;\n")).unwrap());
        st.feedback = vec![json!({"profile": "sqlite_migrate", "path": "migration.sql", "ok": true})];
    });
    ws.files.lock().unwrap().insert("migration.sql".into(), "ALTER TABLE contacts ADD COLUMN other TEXT;\n".into());
    let (_, stopped) = block(job.deliver(&h, 1)).unwrap();
    assert_eq!(stopped.unwrap()["reason"], json!("migration_not_verified"));
    job.with_state(|st| assert!(!st.migration_ready));
    // A stage that failed every time ends without a delivery, and nothing is left staged.
    let failed = json!({"ok": false, "reason": "sqlite_error", "stderr": "near \"ALTR\": syntax error"});
    let (ws, binding) = migration(failed);
    let script = Script::new(vec![
        turn(vec![call("finish", json!({"summary": "Done."}))]),
        turn(vec![call("finish", json!({"summary": "Done."}))]),
        turn(vec![call("finish", json!({"summary": "Done."}))]),
    ]);
    let h = host(&ws, &cancel, Some(&script), None, None);
    let job = tool_job(terms);
    block(job.init(&h, binding)).unwrap();
    job.init_tool_loop(8);
    let result = block(job.run_tool_loop(&h)).unwrap();
    assert_eq!(result["ok"], json!(false), "{result}");
    assert_eq!(result["reason"], json!("migration_not_verified"), "{result}");
    job.with_state(|st| assert!(!st.migration_ready));
}

/// With up to 1024 sources in the protected terminal, list_files and a file_missing answer name at
/// most 256 paths and say how many more there are and how to find them.
#[test]
fn a_long_listing_is_cut_with_a_note() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    for i in 0..300 {
        ws.files.lock().unwrap().insert(format!("data/f{i:03}.txt"), format!("row {i}\n"));
    }
    *ws.level.lock().unwrap() = "protected".to_string();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let call = |name: &str, arguments: Value| {
        let arguments = job.tool_arguments(name, &arguments).unwrap();
        block(job.call_tool(&h, name, &arguments, 1)).unwrap().0.unwrap()
    };
    let listed = call("list_files", json!({}));
    assert_eq!((listed["files"].as_array().map(Vec::len), listed["more"].clone()), (Some(256), json!(45)), "{listed}");
    assert!(listed["detail"].as_str().is_some_and(|d| d.contains("45 more files") && d.contains("search_files")), "{listed}");
    let missing = call("read_file", json!({"path": "nope.py"}));
    let files = missing["files"].as_array().unwrap();
    assert_eq!(files.len(), 257, "{missing}");
    assert!(files[256].as_str().is_some_and(|n| n.contains("45 more files")), "{missing}");
}

/// Review 2026-11-29: the opening message and a try_input_variants file_missing still named every
/// source (up to 1024). They name at most 256 too, the shallowest first, so a top-level main.py
/// is not hidden behind a generated data/ folder, and say how to find the rest.
#[test]
fn the_opening_and_try_input_variants_cut_a_long_listing_keeping_top_level_files() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    for i in 0..300 {
        ws.files.lock().unwrap().insert(format!("data/f{i:03}.txt"), format!("row {i}\n"));
    }
    *ws.level.lock().unwrap() = "protected".to_string();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let opening = job.opening(&h).unwrap();
    let text = opening[1]["content"].as_str().unwrap();
    let start = text.find("<files").unwrap();
    let block_text = &text[start..text[start..].find("</files>").unwrap() + start];
    assert_eq!(block_text.matches("\"path\"").count(), 256, "{block_text}");
    assert!(block_text.contains("\"main.py\""), "{block_text}");
    let paths: Vec<Value> = serde_json::from_str(&block_text[block_text.find('>').unwrap() + 1..]).unwrap();
    let expected: Vec<String> = (0..255).map(|i| format!("data/f{i:03}.txt")).chain(std::iter::once("main.py".to_owned())).collect();
    assert_eq!(paths.iter().map(|row| row["path"].as_str().unwrap()).collect::<Vec<_>>(), expected);
    assert!(block_text.contains("45 more files") && block_text.contains("search_files"), "{block_text}");
    let arguments = job.tool_arguments("try_input_variants", &json!({"command": "python3 main.py nope.txt", "input": "nope.txt"})).unwrap();
    let missing = block(job.call_tool(&h, "try_input_variants", &arguments, 1)).unwrap().0.unwrap();
    assert_eq!(missing["reason"], json!("file_missing"), "{missing}");
    let files = missing["files"].as_array().unwrap();
    assert_eq!(files.len(), 257, "{missing}");
    assert!(files.contains(&json!("main.py")), "{missing}");
    assert!(files[256].as_str().is_some_and(|n| n.contains("45 more files")), "{missing}");
}

/// Audit 2026-11-29: while a background command (a server, a long build) ran, every edit was
/// refused (first a bare `workspace_busy`, then `background_running` with how to stop it), so the
/// model had to stop its server to change a file. The job lets write_file, apply_edit and
/// delete_file through while it runs; the sandbox's own test shows the program sees the files.
#[test]
fn files_are_written_while_a_background_command_runs() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n"), ("old.py", "x = 0\n")]);
    *ws.background.lock().unwrap() = Some(Arc::new(FakeRun::default()));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let call = |name: &str, arguments: Value| {
        let arguments = job.tool_arguments(name, &arguments).unwrap();
        block(job.call_tool(&h, name, &arguments, 1)).unwrap().0.unwrap()
    };
    assert_eq!(call("run_command", json!({"command": "python3 server.py", "background": "true"}))["id"], json!(1));
    assert_eq!(job.background_running(), Some(1));
    for (name, arguments) in [
        ("write_file", json!({"path": "main.py", "content": "print('fixed')\n"})),
        ("write_file", json!({"path": "new.py", "content": "x = 1\n"})),
        ("apply_edit", json!({"path": "main.py", "old": "fixed", "new": "edited"})),
        ("delete_file", json!({"path": "old.py"})),
    ] {
        let done = call(name, arguments);
        assert_eq!(done["ok"], json!(true), "{name}: {done}");
    }
    let files = ws.files.lock().unwrap().clone();
    assert_eq!(files.get("main.py").map(String::as_str), Some("print('edited')\n"));
    assert_eq!(files.get("new.py").map(String::as_str), Some("x = 1\n"));
    assert!(!files.contains_key("old.py"));
}

/// Review 2026-11-29: every call but run_command was refused while a background command ran, check_web
/// included, so the page of a server the job started could not be opened. check_web of a loopback address
/// (its port) goes through beside it, to the workspace; a check_web of a project page still waits, and
/// its refusal says how to open the served page. Leased ports exist only at a fenced level; at the open
/// level the refusal names the address on the port the server listens on (coordinator 2026-12-06: it
/// said curl, the model could not see its page and ran `open` on the person's Mac).
#[test]
fn check_web_opens_the_page_a_background_command_serves() {
    let ws = MemWs::with(&[("index.html", "<!DOCTYPE html><html><body>Hi</body></html>"), ("app.py", "print('ok')\n")]);
    *ws.level.lock().unwrap() = "protected".into();
    *ws.web.lock().unwrap() = Some(json!({"ok": true, "text": "Clic: 1", "status": 200}));
    *ws.background.lock().unwrap() = Some(Arc::new(FakeRun { ports: vec![40001, 40002, 40003], ..FakeRun::default() }));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    job.with_state(|st| st.tl.start_files.insert("index.html".into()));
    let call = |name: &str, arguments: Value| {
        let arguments = job.tool_arguments(name, &arguments).unwrap();
        block(job.call_tool(&h, name, &arguments, 1)).unwrap().0.unwrap()
    };
    assert_eq!(call("run_command", json!({"command": "python3 app.py", "background": "true"}))["id"], json!(1));
    let served = call("check_web", json!({"path": "http://127.0.0.1:40001/", "steps": []}));
    assert_eq!((served["ok"].clone(), served["text"].clone()), (json!(true), json!("Clic: 1")), "{served}");
    assert!(ws.log.lock().unwrap().iter().any(|l| l == "web:http://127.0.0.1:40001/"), "the address reached the workspace");
    let page = call("check_web", json!({"path": "index.html", "steps": []}));
    assert_eq!(page["reason"], json!("background_running"), "{page}");
    assert!(page["detail"].as_str().unwrap().contains("http://127.0.0.1:PORT/"), "{page}");
    *ws.level.lock().unwrap() = "open".into();
    let page = call("check_web", json!({"path": "index.html", "steps": []}));
    assert_eq!(page["reason"], json!("background_running"), "{page}");
    let detail = page["detail"].as_str().unwrap();
    assert!(detail.contains("http://127.0.0.1:PORT/ on the port it listens on") && !detail.contains("curl"), "{page}");
    // The tool says so too at the open level, offered and looked up (rc.5 live: the job read
    // «use curl» in check_web's own description and never looked at its page).
    let offered = crate::tool_loop::offered_tools(&job, &h);
    let web = offered.as_array().unwrap().iter().find(|t| t["function"]["name"] == "check_web").expect("check_web offered").clone();
    let path = web["function"]["parameters"]["properties"]["path"]["description"].as_str().unwrap().to_string();
    assert!(path.contains("http://127.0.0.1:PORT/") && !path.contains("curl"), "{path}");
    job.with_state(|st| st.tl.start_files.clear());
    let found = call("find_tools", json!({"query": "check_web"}));
    let item = found["matches"].as_array().unwrap().iter().find(|m| m["name"] == "check_web").expect("check_web found").clone();
    assert!(item["usage"].as_str().unwrap().contains("http://127.0.0.1:PORT/"), "{item}");
    // A job not known as a page job looks check_web up and opens its own server's page with it
    // (rc.5 live: refused as not_a_web_page before it reached the workspace).
    let served = call("check_web", json!({"path": "http://127.0.0.1:40001/", "steps": []}));
    assert_eq!(served["ok"], json!(true), "{served}");
}

#[test]
fn a_background_command_runs_while_the_job_works_and_is_read_in_parts() {
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    *ws.level.lock().unwrap() = "strict".into(); // about the fenced workspace
    let run = Arc::new(FakeRun { ports: vec![40001, 40002, 40003], ..FakeRun::default() });
    *ws.background.lock().unwrap() = Some(run.clone());
    *ws.shell.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "stdout": "pong\n", "stderr": ""}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let call = |name: &str, arguments: Value| {
        let arguments = job.tool_arguments(name, &arguments).unwrap();
        block(job.call_tool(&h, name, &arguments, 1)).unwrap().0.unwrap()
    };
    let started = call("run_command", json!({"command": "python3 -m unittest -v", "background": "true"}));
    assert_eq!((started["ok"].clone(), started["id"].clone(), started["running"].clone()), (json!(true), json!(1), json!(true)), "{started}");
    assert_eq!(*ws.started.lock().unwrap(), vec!["python3 -m unittest -v".to_string()]);
    // The model learns the ports a server it starts must listen on.
    assert_eq!(started["ports"], json!([40001, 40002, 40003]), "{started}");
    assert!(started["detail"].as_str().unwrap().contains("EARENDEL_TEST_PORTS"), "{started}");

    // Reading and one command beside it go on (it may talk to a server the background command
    // started); a check or a second background command waits for it, and so does a write.
    assert_eq!(call("read_file", json!({"path": "main.py"}))["content"], json!("print('ok')\n"));
    let beside = call("run_command", json!({"command": "python3 client.py 40001"}));
    assert_eq!((beside["ok"].clone(), beside["stdout"].clone()), (json!(true), json!("pong\n")), "{beside}");
    assert_eq!(ws.shells.lock().unwrap().len(), 1);
    let busy = call("run_check", json!({"profile": "python_test", "path": ""}));
    assert_eq!((busy["reason"].clone(), busy["id"].clone()), (json!("background_running"), json!(1)), "{busy}");
    assert_eq!(call("run_command", json!({"command": "ls", "background": "true"}))["reason"], json!("background_running"));

    *run.printed.lock().unwrap() = "test_a ... ok\n".into();
    let first = call("command_status", json!({"id": "1"}));
    assert_eq!((first["output"].clone(), first["running"].clone()), (json!("test_a ... ok\n"), json!(true)), "{first}");
    run.printed.lock().unwrap().push_str("test_b ... ok\nOK\n");
    *run.result.lock().unwrap() = Some(json!({"ok": true, "exit_code": 0, "timed_out": false, "cancelled": false}));
    let done = call("command_status", json!({"id": "1"}));
    assert_eq!((done["output"].clone(), done["running"].clone(), done["exit_code"].clone()), (json!("test_b ... ok\nOK\n"), json!(false), json!(0)), "{done}");
    assert_eq!(call("command_status", json!({"id": "1"}))["reason"], json!("unknown_command_id"), "an ended command is reported once");

    // stop="true" ends it; the job's end stops whatever is still running.
    let second = Arc::new(FakeRun::default());
    *ws.background.lock().unwrap() = Some(second.clone());
    assert_eq!(call("run_command", json!({"command": "python3 server.py", "background": "true"}))["id"], json!(2));
    let stopped = call("command_status", json!({"id": "2", "stop": "true"}));
    assert_eq!((stopped["running"].clone(), stopped["cancelled"].clone()), (json!(false), json!(true)), "{stopped}");
    let third = Arc::new(FakeRun::default());
    *ws.background.lock().unwrap() = Some(third.clone());
    call("run_command", json!({"command": "sleep 100", "background": "true"}));
    job.stop_background(&h);
    assert!(third.stopped.load(Ordering::SeqCst) && job.background_running().is_none());

    // Offered with the shell only; a workspace that cannot run in the background says so.
    let names = |t: &Value| t.as_array().unwrap().iter().map(|x| x["function"]["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert!(names(crate::developer_tools::tools()).contains(&"command_status".to_string()));
    assert!(!names(crate::developer_tools::no_shell_tools()).contains(&"command_status".to_string()));
    *ws.background.lock().unwrap() = None;
    assert_eq!(call("run_command", json!({"command": "ls", "background": "true"}))["reason"], json!("background_unavailable"));
}

#[test]
fn notebook_edit_changes_one_cell_through_the_guarded_writer() {
    let notebook = r#"{"cells": [{"cell_type": "code", "execution_count": 1, "metadata": {}, "outputs": [{"output_type": "stream", "name": "stdout", "text": ["2\n"]}], "source": ["print(1 + 1)"]}], "metadata": {}, "nbformat": 4, "nbformat_minor": 4}"#;
    let ws = MemWs::with(&[("analisi.ipynb", notebook), ("main.py", "print('ok')\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let call = |arguments: Value| {
        let arguments = job.tool_arguments("notebook_edit", &arguments).unwrap();
        block(job.call_tool(&h, "notebook_edit", &arguments, 1)).unwrap().0.unwrap()
    };
    let added = call(json!({"path": "analisi.ipynb", "cell": "0", "mode": "insert", "source": "# Somma", "cell_type": "markdown"}));
    assert_eq!((added["ok"].clone(), added["cells"].clone()), (json!(true), json!(["1 markdown: # Somma", "2 code: print(1 + 1)"])), "{added}");
    let replaced = call(json!({"path": "analisi.ipynb", "cell": "2", "mode": "replace", "source": "print(sum([1, 2]))"}));
    assert_eq!(replaced["cell_count"], json!(2), "{replaced}");
    let written: Value = serde_json::from_str(&ws.files.lock().unwrap()["analisi.ipynb"]).unwrap();
    assert_eq!((written["cells"][1]["source"].clone(), written["cells"][1]["outputs"].clone()), (json!(["print(sum([1, 2]))"]), json!([])));
    assert!(ws.log.lock().unwrap().iter().any(|l| l.ends_with(":write:analisi.ipynb")), "through the workspace writer");
    assert_eq!(call(json!({"path": "main.py", "cell": "1", "mode": "delete"}))["reason"], json!("not_a_notebook"));
    assert_eq!(call(json!({"path": "altro.ipynb", "cell": "1", "mode": "delete"}))["reason"], json!("edit_file_missing"));
    assert_eq!(call(json!({"path": "analisi.ipynb", "cell": "9", "mode": "delete"}))["reason"], json!("cell_out_of_range"));
    assert_eq!(crate::journal::effect("notebook_edit"), "files");
}

/// Review 2026-11-29: notebook_edit sent the whole notebook as one write, and the plan's 128 KiB cap
/// on one message refused any notebook past it, though notebooks are sources up to 8 MiB past the
/// strict level; the hint then sent the model to apply_edit on raw notebook JSON. The host builds this
/// content itself: a notebook of several MiB is edited, and only the per-file size is a bound.
#[test]
fn notebook_edit_changes_a_notebook_past_one_messages_size() {
    let notebook_of = |bytes: usize| {
        let output = "x".repeat(bytes);
        json!({"cells": [{"cell_type": "code", "execution_count": 1, "metadata": {}, "outputs": [{"output_type": "stream", "name": "stdout", "text": [output]}], "source": ["print(1)"]},
                         {"cell_type": "markdown", "metadata": {}, "source": ["# Note"]}], "metadata": {}, "nbformat": 4, "nbformat_minor": 4}).to_string()
    };
    let edit_on = |level: &str, bytes: usize| {
        let ws = MemWs::with(&[("big.ipynb", notebook_of(bytes).as_str()), ("main.py", "print('ok')\n")]);
        *ws.level.lock().unwrap() = level.to_string();
        let cancel = Flag::default();
        let h = host(&ws, &cancel, None, None, None);
        let job = tool_job(contract("python"));
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(80);
        let arguments = job.tool_arguments("notebook_edit", &json!({"path": "big.ipynb", "cell": "2", "mode": "replace", "source": "# Notes"})).unwrap();
        let answer = block(job.call_tool(&h, "notebook_edit", &arguments, 1)).unwrap().0.unwrap();
        let written: Value = serde_json::from_str(&ws.files.lock().unwrap()["big.ipynb"]).unwrap();
        (answer, written["cells"][1]["source"].clone())
    };
    // Just past one message (128 KiB), and near the most a source may hold (8 MiB).
    for bytes in [130 * 1024, 7 * 1024 * 1024] {
        let (answer, source) = edit_on("protected", bytes);
        assert_eq!(answer["ok"], json!(true), "{bytes}: {answer}");
        assert_eq!(source, json!(["# Notes"]), "{bytes}");
    }
    // At the strict level one file holds 128 KiB: refused with words about a notebook, not apply_edit.
    let (answer, source) = edit_on("strict", 126 * 1024);
    assert_eq!(answer["ok"], json!(true), "{answer}");
    assert_eq!(source, json!(["# Notes"]));
    let ws = MemWs::with(&[("big.ipynb", notebook_of(126 * 1024).as_str())]);
    *ws.level.lock().unwrap() = "strict".into(); // about the fenced workspace
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let arguments = job.tool_arguments("notebook_edit", &json!({"path": "big.ipynb", "cell": "2", "mode": "replace", "source": "y".repeat(8 * 1024)})).unwrap();
    let answer = block(job.call_tool(&h, "notebook_edit", &arguments, 1)).unwrap().0.unwrap();
    assert_eq!(answer["reason"], json!("file_too_large"), "{answer}");
    let words = answer.to_string();
    assert!(words.contains("notebook") && words.contains("128 KiB") && !words.contains("apply_edit"), "{answer}");
}

/// rc.18 walk 2026-12-10 (project «programma-da-riga», job 20261210T142231448Z-2d88355c): the project held
/// natale.py and the clock page index.html of the job before, and ARC.md named the page as the file the
/// person opens. The next request asked for a window app and the job added pomodoro_timer.py alone. The
/// delivery said «the project also has pomodoro_timer.py, another version: the one to open is index.html»,
/// and ARC.md kept the page for the next change. What this job made or changed decides: the job lists
/// those files (`changed_files`), says nothing of another version, and ARC.md no longer names the page.
/// A job that changes the page keeps it named.
#[test]
fn an_earlier_jobs_page_is_not_this_jobs_delivery() {
    use earendel_core::developer_intent::makes_new_program;
    assert!(makes_new_program("Adesso fammi un'app per Mac con una finestra: un timer pomodoro da 25 minuti con i pulsanti Avvia e Pausa."));
    assert!(makes_new_program("Ok, now make a game where a ball bounces."));
    assert!(!makes_new_program("dopo il primo gol la palla resta nella porta: correggi"), "a change of the delivered program");
    assert!(!makes_new_program("Metti l'orologio di Roma più grande."));
    let temp = std::env::temp_dir().join(format!("earendel-earlier-page-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).unwrap();
    std::fs::write(temp.join("index.html"), "<!DOCTYPE html>\n<title>Orologi Roma e Tokyo</title>\n").unwrap();
    std::fs::write(temp.join("natale.py"), "print('Mancano 15 giorni a Natale.')\n").unwrap();
    let memory = earendel_core::developer_memory::render(&json!({"open": "index.html", "summary": "Ho creato index.html: un orologio."}), &[]).unwrap();
    std::fs::write(temp.join("ARC.md"), memory).unwrap();
    let config = earendel_sandbox::workspace::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let ws = crate::job_runner::RustWs::open_at(&temp, &config, None, Default::default(), "open").unwrap();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut terms = contract("python");
    terms["request"] = json!("Adesso fammi un'app per Mac con una finestra: un timer pomodoro da 25 minuti con i pulsanti Avvia e Pausa.");
    terms["continues"] = json!(true);
    let job = tool_job(terms);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    job.note_start_files(&h).unwrap();
    let app = "import tkinter as tk\nradice = tk.Tk()\nradice.title('Timer Pomodoro')\nradice.mainloop()\n";
    let written = guarded(&job, &h, "write_file", json!({"path": "pomodoro_timer.py", "content": app}), 1);
    assert_eq!(written["ok"], json!(true), "{written}");
    let notes = job.with_state(|st| st.tl.delivery_notes.clone());
    assert!(!notes.iter().any(|n| n.contains("index.html")), "the clock page is not this job's: {notes:?}");
    assert_eq!(job.changed_files(&h).unwrap(), vec!["pomodoro_timer.py".to_string()]);
    assert_eq!(job.added_files(&h).unwrap(), vec!["pomodoro_timer.py".to_string()], "a file the project did not have");
    job.save_memory(&h, 2).unwrap();
    let kept = earendel_core::developer_memory::parse(&ws.read_memory().unwrap()).unwrap();
    assert!(kept.get("open").is_none_or(|o| o.is_null() || o == ""), "ARC.md no longer steers a change to the page: {kept:?}");

    // A later job that changes the page: it is still the file the person opens.
    std::fs::write(temp.join("ARC.md"), earendel_core::developer_memory::render(&json!({"open": "index.html"}), &[]).unwrap()).unwrap();
    let mut terms = contract("python");
    terms["request"] = json!("Metti l'orologio di Roma più grande.");
    terms["continues"] = json!(true);
    let job = tool_job(terms);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(20);
    job.note_start_files(&h).unwrap();
    let page = guarded(&job, &h, "apply_edit", json!({"path": "index.html", "old": "<title>Orologi Roma e Tokyo</title>", "new": "<title>Orologi Roma e Tokyo</title>\n<h1 style=\"font-size:9em\">Roma</h1>"}), 1);
    assert_eq!(page["ok"], json!(true), "{page}");
    assert_eq!(job.changed_files(&h).unwrap(), vec!["index.html".to_string()]);
    assert!(job.added_files(&h).unwrap().is_empty(), "the page was there: changed, not added");
    job.save_memory(&h, 2).unwrap();
    let kept = earendel_core::developer_memory::parse(&ws.read_memory().unwrap()).unwrap();
    assert_eq!(kept.get("open"), Some(&json!("index.html")), "{kept:?}");
    let _ = std::fs::remove_dir_all(&temp);
}
