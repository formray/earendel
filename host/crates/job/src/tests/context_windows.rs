/// The plan survives compaction (Hermes study, 2026-11-01): once the exchange holding the plan is
/// folded, the compact state carries the latest plan; a newer plan still in the view is not repeated.
#[test]
fn the_plan_stays_in_the_view_after_compaction() {
    let job = tool_job(json!({}));
    job.init_tool_loop(80);
    let steps = r#"[{"step": "scrivi il lettore dei dati", "status": "done"}, {"step": "aggiungi i test del totale", "status": "doing"}, {"step": "esegui sul file vero", "status": "todo"}]"#;
    let (plan, note) = crate::tool_loop::checked_plan(&serde_json::from_str(steps).unwrap()).unwrap();
    assert_eq!(note, None);
    job.with_state(|st| {
        st.tl.cfg.actor_num_ctx = 0;
        st.tl.opening = vec![json!({"role": "system", "content": "sys"}), json!({"role": "user", "content": "req"})];
        let call = json!({"function": {"name": "update_plan", "arguments": {"steps": steps}}});
        st.tl.exchanges.push(vec![json!({"role": "assistant", "content": "", "tool_calls": [call]}), json!({"role": "tool", "content": "{\"ok\": true}"})]);
        st.tl.plan = plan;
        st.tl.plan_exchange = 0;
        for i in 0..12 {
            st.tl.exchanges.push(vec![json!({"role": "tool", "content": format!("{i} {}", "x".repeat(4000))})]);
        }
    });
    let shown = |job: &Job| serde_json::to_string(&job.view().unwrap()).unwrap();
    // Under the budget nothing changes.
    job.with_state(|st| st.tl.cfg.tool_context_bytes = 80_000);
    assert!(shown(&job).contains("aggiungi i test del totale"));
    job.with_state(|st| assert_eq!(st.tl.compacted, 0));
    // Over it the plan's exchange is folded: the compact state carries the plan.
    job.with_state(|st| st.tl.cfg.tool_context_bytes = 30_000);
    let view = shown(&job);
    job.with_state(|st| assert!(st.tl.compacted > 0, "the test needs a compaction"));
    assert!(view.contains("- [doing] aggiungi i test del totale") && view.contains("- [todo] esegui sul file vero"), "{view}");
    assert!(view.len() <= 30_000, "{}", view.len());
}

/// The compaction that replaced sticky elision (0.5.0 session 4): a long job folds its older steps
/// once, into one host message built from what the host knows (files written, the last runs, the
/// plan, the person's corrections, the model's last note), and between compactions every view is the
/// previous one plus the new turn, so the engine's cache keeps the whole prefix. No placeholder of a
/// shortened call or result ever reaches the model.
#[test]
fn a_long_job_compacts_once_and_keeps_its_prefix() {
    let job = tool_job(json!({}));
    job.init_tool_loop(80);
    let (plan, _) = crate::tool_loop::checked_plan(&json!([{"step": "importa il CSV", "status": "done"}, {"step": "report mensile", "status": "doing"}])).unwrap();
    job.with_state(|st| {
        st.tl.cfg.actor_num_ctx = 0;
        st.tl.cfg.tool_context_bytes = 80_000;
        st.tl.opening = vec![json!({"role": "system", "content": "sys"}), json!({"role": "user", "content": "req"})];
        st.tl.written_files.insert("registro.py".into());
        st.tl.ran.push(json!({"what": "run_check python", "by": "model", "ok": false, "exit_code": 1, "excerpt": "FAILED test_totale_mensile", "key": "check"}));
        st.tl.plan = plan;
        st.tl.plan_exchange = 0;
    });
    let mut previous: Option<Vec<Value>> = None;
    let mut compactions = 0;
    for turn in 0..40 {
        let call = json!({"function": {"name": "write_file", "arguments": {"path": format!("m{turn}.py"), "content": "y".repeat(400)}}});
        job.add_exchange(vec![
            json!({"role": "assistant", "content": format!("Passo {turn}: scrivo il modulo."), "tool_calls": [call]}),
            json!({"role": "tool", "tool_name": "write_file", "content": format!("{turn} {}", "x".repeat(2200))}),
        ]);
        let view = job.view().unwrap();
        let rows = view.as_array().unwrap().clone();
        let text = serde_json::to_string(&view).unwrap();
        assert!(!text.contains("elided") && !text.contains("shortened"), "turn {turn}: a placeholder reached the model");
        assert!(text.len() <= 80_000, "turn {turn}: {}", text.len());
        assert!(text.contains(&format!("{turn} {}", "x".repeat(2200))), "turn {turn}: the newest result is whole");
        if let Some(prev) = &previous {
            if rows.len() < prev.len() || rows[..prev.len()] != prev[..] {
                compactions += 1;
                assert!(text.contains("registro.py") && text.contains("FAILED test_totale_mensile"), "{text}");
                assert!(text.contains("- [doing] report mensile"), "{text}");
                assert!(text.contains("Passo"), "the model's last note before the fold: {text}");
            }
        }
        previous = Some(rows);
    }
    assert_eq!(compactions, 1, "one compaction in 40 turns");
    job.with_state(|st| assert_eq!(st.tl.compactions, 1));
}

/// The high-water mark is read in tokens too: the last turn's prompt past 68 % of the model's context
/// compacts at the next view even while the bytes are under the budget.
#[test]
fn a_prompt_past_the_high_water_mark_compacts() {
    let job = tool_job(json!({}));
    job.init_tool_loop(80);
    job.with_state(|st| {
        st.tl.cfg.actor_num_ctx = 10_000;
        st.tl.cfg.model_num_ctx = vec![];
        st.tl.cfg.tool_context_bytes = 500_000;
        st.tl.opening = vec![json!({"role": "system", "content": "sys"}), json!({"role": "user", "content": "req"})];
        for i in 0..20 {
            st.tl.exchanges.push(vec![json!({"role": "tool", "content": format!("{i} {}", "x".repeat(1000))})]);
        }
        st.tl.last_context_tokens = 6_000;
    });
    let before = crate::developer_tools::size(&job.view().unwrap()).unwrap();
    job.with_state(|st| assert_eq!(st.tl.compacted, 0, "60 % is under the mark"));
    job.with_state(|st| st.tl.last_context_tokens = 7_000);
    let after = crate::developer_tools::size(&job.view().unwrap()).unwrap();
    // The fold reaches 40 % of the context in tokens (scaled by the bytes per token just read), so the
    // next turn is under the mark and does not compact again.
    assert!((after as f64) <= before as f64 * 4_000.0 / 7_000.0, "{after} of {before}");
    job.with_state(|st| {
        assert!(st.tl.compacted > 0, "70 % is over the mark");
        assert_eq!(st.tl.last_context_tokens, 0, "a compaction is not counted twice");
    });
    let compacted = job.with_state(|st| st.tl.compacted);
    job.view().unwrap();
    job.with_state(|st| assert_eq!(st.tl.compacted, compacted));
}

/// A connector can return more than the global cap. Its excerpt still has a valid frame.
#[test]
fn a_capped_model_result_names_the_excerpt_and_its_actual_byte_length() {
    use crate::developer_tools::{model_tool_result, TOOL_RESULT_MAX_BYTES};
    let large = json!({"ok":true, "content": format!("HEAD{}TAIL", "é".repeat(100_000))});
    let message = model_tool_result("connector_read", &large).unwrap();
    assert!(message.len() <= TOOL_RESULT_MAX_BYTES);
    let shown = message_result(&message);
    assert_eq!(shown["truncated"], json!(true));
    let excerpt = shown["excerpt"].as_str().unwrap();
    assert!(["HEAD", "TAIL", "bytes omitted", "smaller parts"].iter().all(|s| excerpt.contains(s)));
}

/// ds4 study, idea 5: a tool message over TOOL_RESULT_MAX_BYTES keeps its head and tail and says
/// what was cut; a smaller one is untouched.
#[test]
fn a_tool_result_over_128_kib_keeps_head_and_tail() {
    use crate::developer_tools::{capped_tool_result, TOOL_RESULT_MAX_BYTES};
    assert_eq!(TOOL_RESULT_MAX_BYTES, 128 * 1024);
    let small = "x".repeat(1000);
    assert_eq!(capped_tool_result(&small), small);
    let big = format!("HEAD{}TAIL", "é".repeat(100_000));
    let cut = capped_tool_result(&big);
    assert!(cut.len() <= TOOL_RESULT_MAX_BYTES + 200, "{}", cut.len());
    assert!(cut.starts_with("HEAD") && cut.ends_with("TAIL"));
    assert!(cut.contains("bytes omitted") && cut.contains("smaller parts"), "{}", &cut[..200]);
}

/// ds4 study, idea 5 (hard compaction): when the newest exchanges alone exceed the budget they are
/// folded too, oldest first, before the job ends; the newest stays whole.
#[test]
fn the_newer_exchanges_give_way_before_the_context_is_too_large() {
    let job = tool_job(json!({}));
    job.init_tool_loop(80);
    job.with_state(|st| {
        st.tl.cfg.actor_num_ctx = 0;
        st.tl.opening = vec![json!({"role": "system", "content": "sys"}), json!({"role": "user", "content": "req"})];
        for i in 0..8 {
            st.tl.exchanges.push(vec![json!({"role": "tool", "content": format!("result {i} {}", "x".repeat(20_000))})]);
        }
        st.tl.cfg.tool_context_bytes = 60_000;
    });
    let view = serde_json::to_string(&job.view().unwrap()).unwrap();
    assert!(view.len() <= 60_000, "{}", view.len());
    assert!(view.contains(&format!("result 7 {}", "x".repeat(20_000))), "the newest exchange is whole");
    assert!(view.contains("earlier steps were compacted"));
    // The newest exchange alone does not fit: the job still ends.
    job.with_state(|st| st.tl.cfg.tool_context_bytes = 15_000);
    assert_eq!(job.view().unwrap_err().message(), "project_context_too_large");
}

#[test]
fn a_plan_has_three_states_and_one_step_doing() {
    use crate::tool_loop::checked_plan;
    let (plan, note) = checked_plan(&json!([{"step": "a", "status": "doing"}, {"step": "b", "status": "doing"}, {"step": "c"}])).unwrap();
    assert_eq!(plan, json!([{"step": "a", "status": "doing"}, {"step": "b", "status": "todo"}, {"step": "c", "status": "todo"}]));
    assert!(note.is_some());
    assert_eq!(checked_plan(&json!([{"step": "a", "status": "in_progress"}])), Err("status must be todo, doing or done"));
    assert!(checked_plan(&json!([])).is_err() && checked_plan(&json!([{"status": "todo"}])).is_err());
    assert!(checked_plan(&json!(vec![json!({"step": "a"}); 31])).is_err());
}

/// final22 gym: parts that waited for one another give the job back the time they waited, never past
/// the room the chat turn has (the first limit stretched once), and the slow-model stretch keeps the
/// same ceiling after an extension.
#[test]
fn waiting_parts_extend_the_deadline_up_to_the_turns_room() {
    let job = tool_job(contract("python"));
    let started = job.with_state(|st| st.started);
    job.with_state(|st| st.deadline = started + 3600.0);
    job.extend_deadline(720.0);
    job.with_state(|st| assert_eq!(st.deadline, started + 4320.0));
    let row = job.with_state(|st| st.history.last().cloned().unwrap());
    assert_eq!(row, json!({"phase": "deadline_extended", "waited_s": 720, "limit_s": 4320}));
    job.extend_deadline(5000.0);
    job.with_state(|st| assert_eq!(st.deadline, started + 5400.0, "capped at 3600 x 1.5"));
    let rows = job.with_state(|st| st.history.len());
    job.extend_deadline(10.0);
    job.with_state(|st| assert_eq!(st.history.len(), rows, "nothing gained, nothing recorded"));
    job.with_state(|st| st.tl.speeds = vec![8.0, 9.0]);
    job.stretch_deadline();
    job.with_state(|st| assert_eq!(st.deadline, started + 5400.0, "the stretch reaches the same ceiling, not 5400 x 1.5"));
}

/// Impostazioni › Chat › Fuso orario: the zone's offset from its TZif file, summer and winter, and
/// today's line in that zone; a name that is not a zone is the Mac's.
#[test]
fn a_chosen_zone_gives_its_own_local_time() {
    use crate::developer_tools::{today_line_in, zone_offset};
    let winter = 1_767_225_600; // 2026-01-01 00:00 UTC
    let summer = 1_782_864_000; // 2026-07-01 00:00 UTC
    assert_eq!(zone_offset("Europe/Rome", winter), Some(3600));
    assert_eq!(zone_offset("Europe/Rome", summer), Some(7200));
    assert_eq!(zone_offset("America/New_York", summer), Some(-4 * 3600));
    assert_eq!(zone_offset("Asia/Tokyo", winter), Some(9 * 3600));
    for bad in ["", "../../etc/passwd", "/etc/localtime", "Marte/Base", "Europe/Rome;rm"] {
        assert_eq!(zone_offset(bad, winter), None, "{bad}");
    }
    assert!(today_line_in("Asia/Tokyo").ends_with("time zone Asia/Tokyo.</today>"));
    assert_eq!(today_line_in("Marte/Base"), crate::developer_tools::today_line());
}

/// Impostazioni › Modelli › Sotto-agenti: a subagent's steps come from the job's settings, today's by
/// default. Revisione 2026-11-29: a helper's conversation was a fixed 64 KiB (two file reads) and a
/// builder's 160 KiB whatever the served context; a builder kept 24 turns that Settings could not
/// raise. Now both conversations grow with the model's view as Arc's does, a builder never exceeds
/// Arc's own view and takes at least the helpers' steps. No helper has a wall clock (founder,
/// 2026-11-29: no time cap cuts a slow model; review of 9dbc0738: explorers and researchers still
/// had the Settings minutes): its budget is turns and conversation, with the person's Stop.
#[test]
fn a_helper_takes_the_steps_the_person_chose_and_has_no_wall_clock() {
    let ws = builder_ws(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = builder_job(1);
    let view = job.with_state(|st| st.tl.cfg.view_bytes_for("fixture-model"));
    let scaled = |base: usize| base * view / crate::developer_tools::TOOL_CONTEXT_BYTES;
    let helper = |job: &Job| crate::developer_subagent::Subagent::new(job, &h, "Leggi".into(), "research", 1, job.board().open("research", "Leggi", "m")).budget();
    assert_eq!(helper(&job), (crate::developer_subagent::MAX_TURNS, scaled(crate::developer_subagent::CONTEXT_BYTES)));
    assert!(helper(&job).1 > crate::developer_subagent::CONTEXT_BYTES, "the served context is larger than the 64K the base was set for");
    let part = crate::developer_builder::Part { files: vec!["a.py".into()], check: json!({"profile": "python_check", "path": "a.py"}) };
    let builder = |job: &Job| crate::developer_subagent::Subagent::new(job, &h, "Scrivi".into(), "build", 1, job.board().open("build", "Scrivi", "m")).with_part(part.clone()).budget();
    let (turns, context) = builder(&job);
    assert_eq!(turns, crate::developer_builder::BUILD_TURNS, "a builder starts from its own budget");
    assert_eq!(context, scaled(crate::developer_builder::BUILD_CONTEXT_BYTES).min(view), "never more than Arc's own view");
    job.with_state(|st| st.tl.cfg.subagent_turns = 30);
    assert_eq!(helper(&job), (30, scaled(crate::developer_subagent::CONTEXT_BYTES)));
    assert_eq!(builder(&job).0, 30, "Settings raise a builder's steps too");
    // A model served with a 64K context: the bases as they were set.
    job.with_state(|st| st.tl.cfg.tool_context_bytes = crate::developer_tools::TOOL_CONTEXT_BYTES);
    assert_eq!(helper(&job).1, crate::developer_subagent::CONTEXT_BYTES);
    assert_eq!(builder(&job).1, crate::developer_tools::TOOL_CONTEXT_BYTES, "a builder's 160 KiB is cut to Arc's 144 KiB view");
}

/// Revisione 2026-11-29: a helper learned that its turns were over only when the host forced its
/// report; the main loop warns at 10 and 3 turns left. Two turns before the cut it is told.
#[test]
fn a_helper_is_told_two_turns_before_its_last() {
    let ws = builder_ws(&[("a.py", "x = 1\n")]);
    let cancel = Flag::default();
    let chat = Script::new((0..6).map(|_| turn(vec![call("list_files", json!({}))])).collect());
    let h = host(&ws, &cancel, Some(&chat), None, None);
    let job = builder_job(1);
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(3);
    job.with_state(|st| st.tl.cfg.subagent_turns = 4);
    let mut helper = crate::developer_subagent::Subagent::new(&job, &h, "Leggi".into(), "explore", 1, job.board().open("explore", "Leggi", "m"));
    let _ = block(helper.work());
    let seen = chat.seen.lock().unwrap().clone();
    let warned = |n: usize| seen[n].to_string().contains("2 turns are left");
    assert!(!warned(1), "{}", seen[1]);
    assert!(warned(2), "the third turn of four knows: {}", seen[2]);
}

/// An engine that serves the job's model at `0` tokens (`/api/show`'s `<arch>.context_length`).
struct ServedAt(i64);

impl Transport for ServedAt {
    fn thinking_supported<'a>(&'a self, _model: &'a Value) -> Fut<'a, JR<bool>> {
        Box::pin(async { Ok(true) })
    }
    fn engine_answers<'a>(&'a self, _limit: f64) -> Fut<'a, JR<bool>> {
        Box::pin(async { Ok(true) })
    }
    fn served_context<'a>(&'a self, _model: &'a Value) -> Fut<'a, Option<i64>> {
        Box::pin(async move { Some(self.0) })
    }
}

/// Review of 9dbc0738: the view and the helpers' conversations were sized from MODEL_NUM_CTX (262144
/// for every caller name), and a helper's turn sent `actor_num_ctx`, while the engine may serve the
/// working model at a smaller window (from JOB_MIN_CTX, 64K, by the Mac's memory). On a model served
/// at 64K a helper's budget (about 256 KiB) was more than the model holds. The job now reads the
/// window the engine serves and sizes Arc's view, every helper and every num_ctx from it.
#[test]
fn the_view_and_the_helpers_follow_the_window_the_engine_serves() {
    let ws = builder_ws(&[("a.py", "x = 1\n")]);
    let cancel = Flag::default();
    let chat = Script::new(vec![turn(vec![])]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    let served = ServedAt(65536);
    h.transport = &served;
    let job = builder_job(1);
    job.with_state(|st| assert_eq!(st.tl.cfg.num_ctx_for("fixture-model"), 262144, "the fixture starts at the measured 256K"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(1);
    let _ = block(job.run_tool_loop(&h));
    let cfg = job.with_state(|st| st.tl.cfg.clone());
    assert_eq!(cfg.num_ctx_for("fixture-model"), 65536);
    assert_eq!(cfg.view_bytes_for("fixture-model"), crate::developer_tools::TOOL_CONTEXT_BYTES, "Arc's view at 64K is 144 KiB");
    assert_eq!(chat.options.lock().unwrap()[0]["num_ctx"], json!(65536), "Arc's turn asks for the served window");
    let helper_chat = Script::new(vec![turn(vec![call("list_files", json!({}))]), turn(vec![call("report", json!({"result": "done"}))])]);
    let mut h = host(&ws, &cancel, Some(&helper_chat), None, None);
    h.transport = &served;
    let helper = crate::developer_subagent::Subagent::new(&job, &h, "Leggi".into(), "explore", 1, job.board().open("explore", "Leggi", "m"));
    assert_eq!(helper.budget().1, crate::developer_subagent::CONTEXT_BYTES, "a helper on a 64K model: 64 KiB");
    let part = crate::developer_builder::Part { files: vec!["a.py".into()], check: json!({"profile": "python_check", "path": "a.py"}) };
    let builder = crate::developer_subagent::Subagent::new(&job, &h, "Scrivi".into(), "build", 1, job.board().open("build", "Scrivi", "m")).with_part(part);
    assert_eq!(builder.budget().1, crate::developer_tools::TOOL_CONTEXT_BYTES, "a builder: never more than Arc's 144 KiB view");
    let mut helper = helper;
    let _ = block(helper.work());
    let options = helper_chat.options.lock().unwrap().clone();
    assert!(!options.is_empty());
    assert!(options.iter().all(|o| o["num_ctx"] == json!(65536)), "a helper's turn asks for the served window, not actor_num_ctx: {options:?}");

    // A window larger than the measured one changes nothing; no answer changes nothing.
    let job = builder_job(1);
    let wide = ServedAt(1_048_576);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    h.transport = &wide;
    block(job.learn_served_context(&h));
    job.with_state(|st| assert_eq!(st.tl.cfg.num_ctx_for("fixture-model"), 262144));
    let h = host(&ws, &cancel, Some(&chat), None, None);
    block(job.learn_served_context(&h));
    job.with_state(|st| assert_eq!(st.tl.cfg.num_ctx_for("fixture-model"), 262144));
}

/// An engine that does not answer `/api/show` at the job's start and serves the model at 64K once
/// it is back.
#[derive(Default)]
struct ServedLater(std::sync::atomic::AtomicUsize);

impl Transport for ServedLater {
    fn thinking_supported<'a>(&'a self, _model: &'a Value) -> Fut<'a, JR<bool>> {
        Box::pin(async { Ok(true) })
    }
    fn engine_answers<'a>(&'a self, _limit: f64) -> Fut<'a, JR<bool>> {
        Box::pin(async { Ok(true) })
    }
    fn served_context<'a>(&'a self, _model: &'a Value) -> Fut<'a, Option<i64>> {
        Box::pin(async move { (self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) > 0).then_some(65536) })
    }
}

/// The window is read again when the engine comes back after a failed turn: a job whose engine did
/// not answer at its start would otherwise keep the 256K sizes on a model served at 64K.
#[test]
fn the_served_window_is_read_again_when_the_engine_comes_back() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    let cancel = Flag::default();
    let chat = Script::new(vec![json!({"raise": "local_model_failed"}), turn(vec![])]);
    let mut h = host(&ws, &cancel, Some(&chat), None, None);
    let later = ServedLater::default();
    h.transport = &later;
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(1);
    let _ = block(job.run_tool_loop(&h));
    assert!(job.history().iter().any(|r| r["phase"] == "engine_retry" && r["engine_back"] == json!(true)), "{:?}", job.history());
    job.with_state(|st| assert_eq!(st.tl.cfg.num_ctx_for("fixture-model"), 65536));
    let options = chat.options.lock().unwrap().clone();
    assert_eq!(options[1]["num_ctx"], json!(65536), "the turn after the engine came back asks for the served window");
}

/// S1's quick bench 2026-12-04 (sys-wordfreq-threads-rust): llama-server refused the request itself
/// (HTTP 500, «Failed to parse tool call arguments as JSON»), and the job sent the very same request
/// again after checking the engine answered: six refusals, three of them exact repeats. A refusal
/// about the request is not cured by sending it again; the turn fails at once and the loop goes on.
/// An engine that was cut or restarted (no status, or 502/504) is still retried.
#[test]
fn a_request_the_engine_refused_for_itself_is_not_sent_again_unchanged() {
    let refused = |status: i64, error: &str| json!({"raise": "local_model_failed", "metrics": {"upstream_status": status, "upstream_error": error}});
    let parse = r#"{"error":"Failed to parse tool call arguments as JSON: [json.exception.parse_error.101] parse error at line 2, column 0"}"#;
    for (reply, resent) in [
        (refused(500, parse), false),
        (refused(400, r#"{"error":"invalid request"}"#), false),
        (refused(502, "Bad Gateway"), true),
        (json!({"raise": "local_model_failed"}), true),
    ] {
        let ws = MemWs::with(&[("main.py", "print(1)\n")]);
        let cancel = Flag::default();
        let chat = Script::new(vec![reply.clone(), turn(vec![]), turn(vec![])]);
        let mut h = host(&ws, &cancel, Some(&chat), None, None);
        let served = ServedLater::default();
        h.transport = &served;
        let job = tool_job(contract("python"));
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(2);
        let _ = block(job.run_tool_loop(&h));
        let seen = chat.seen.lock().unwrap().clone();
        assert!(seen.len() >= 2, "{reply}: {seen:?}");
        assert_eq!(seen[0] == seen[1], resent, "{reply}: the second request {} the first", if resent { "repeats" } else { "differs from" });
        assert_eq!(job.history().iter().any(|r| r["phase"] == "engine_retry"), resent, "{reply}: {:?}", job.history());
    }
}

/// Live 2026-11-29: during an npm install the person saw 14 minutes of nothing: the model was not
/// writing and the status did not say what ran. The job now keeps the tool call in flight, readable
/// from another thread while the call blocks, with its subject and a clock that moves; it is gone once
/// the call ends.
#[test]
fn the_tool_in_flight_is_readable_while_it_runs() {
    let ws = MemWs::with(&[("main.py", "print(1)\n")]);
    *ws.level.lock().unwrap() = "strict".into(); // about the fenced workspace
    let (release, wait) = std::sync::mpsc::channel();
    *ws.install_wait.lock().unwrap() = Some(wait);
    let cancel = Flag::default();
    let chat = Script::new(vec![turn(vec![call("install_package", json!({"name": "express", "ecosystem": "npm"}))]), turn(vec![])]);
    let job = tool_job(contract("python"));
    std::thread::scope(|scope| {
        let runner = scope.spawn(|| {
            let h = host(&ws, &cancel, Some(&chat), None, None);
            block(job.init(&h, Value::Null)).unwrap();
            job.init_tool_loop(2);
            let _ = block(job.run_tool_loop(&h));
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let first = loop {
            let seen = job.tool_in_flight(monotonic());
            if !seen.is_null() || std::time::Instant::now() > deadline {
                break seen;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!((first["name"].clone(), first["subject"].clone(), first["waiting"].clone()), (json!("install_package"), json!("express"), json!(false)), "{first}");
        std::thread::sleep(std::time::Duration::from_millis(300));
        let later = job.tool_in_flight(monotonic());
        assert!(later["elapsed_ms"].as_i64().unwrap() >= first["elapsed_ms"].as_i64().unwrap() + 250, "the clock moves: {first} then {later}");
        release.send(()).unwrap();
        runner.join().unwrap();
    });
    assert!(job.tool_in_flight(monotonic()).is_null(), "nothing in flight once the call ended");
    assert_eq!(crate::tool_loop::in_flight_subject("run_command", &json!({"command": "# set up\n  npm   install\nnpm test"})), "npm install");
    let long = crate::tool_loop::in_flight_subject("run_command", &json!({"command": "x".repeat(200)}));
    assert_eq!(long.chars().count(), 60, "{long}");
    assert_eq!(crate::tool_loop::in_flight_subject("run_check", &json!({"profile": "python_test", "path": "tests"})), "python_test tests");
}

/// An engine that predicts `0` for the job's model before it is loaded (the first `/api/show`) and
/// serves it at `1` once a request has loaded it.
struct LoadedAt(i64, i64, std::sync::atomic::AtomicUsize);

impl Transport for LoadedAt {
    fn thinking_supported<'a>(&'a self, _model: &'a Value) -> Fut<'a, JR<bool>> {
        Box::pin(async { Ok(true) })
    }
    fn engine_answers<'a>(&'a self, _limit: f64) -> Fut<'a, JR<bool>> {
        Box::pin(async { Ok(true) })
    }
    fn served_context<'a>(&'a self, _model: &'a Value) -> Fut<'a, Option<i64>> {
        Box::pin(async move { Some(if self.2.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 { self.0 } else { self.1 }) })
    }
}

/// A job read the window before its model was loaded; when free memory changed in between, the model
/// loaded at another window and the job stayed sized for the predicted one until a turn failed. The
/// job now reads the window again once its first request has loaded the model, with no failed turn,
/// and follows it smaller or back up, never past the measured window.
#[test]
fn the_window_is_read_again_once_the_first_request_has_loaded_the_model() {
    for (predicted, loaded) in [(131072, 65536), (65536, 131072), (65536, 1_048_576)] {
        let ws = MemWs::with(&[("main.py", "print(1)\n")]);
        let cancel = Flag::default();
        let chat = Script::new(vec![turn(vec![call("list_files", json!({}))]), turn(vec![call("list_files", json!({"path": "."}))]), turn(vec![])]);
        let mut h = host(&ws, &cancel, Some(&chat), None, None);
        let engine = LoadedAt(predicted, loaded, Default::default());
        h.transport = &engine;
        let job = tool_job(contract("python"));
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(3);
        let _ = block(job.run_tool_loop(&h));
        assert!(!job.history().iter().any(|r| r["phase"] == "engine_retry"), "no failed turn: {:?}", job.history());
        let expected = loaded.min(262144);
        job.with_state(|st| assert_eq!(st.tl.cfg.num_ctx_for("fixture-model"), expected, "{predicted} -> {loaded}"));
        let options = chat.options.lock().unwrap().clone();
        assert!(options.len() >= 2, "{options:?}");
        assert!(options[1..].iter().all(|o| o["num_ctx"] == json!(expected)), "every step after the load: {options:?}");
        assert!(engine.2.load(std::sync::atomic::Ordering::SeqCst) == 2, "read once at the start, once after the load");
    }
}

/// Revisione 2026-11-29: a helper's not_allowed refusal listed view_image to a job without vision,
/// a tool it was never offered. It lists the tools the helper has.
#[test]
fn a_helpers_refusal_lists_the_tools_it_is_offered() {
    let ws = builder_ws(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs { delegate: true, vision: false, ..ClassAttrs::default() }, cfg(),
                       contract("python"), s("fixture-model"), Value::Null);
    let helper = crate::developer_subagent::Subagent::new(&job, &h, "Leggi".into(), "explore", 1, job.board().open("explore", "Leggi", "m"));
    let refused = block(helper.execute(&call("write_file", json!({"path": "a.py", "content": "x"})), true)).unwrap();
    assert_eq!(refused.to_string(),
        r#"{"ok":false,"reason":"not_allowed_for_subagent","tools":["list_files","read_file","search_files","query_table","read_skill","report"]}"#);
    let listed: Vec<String> = py::list(&refused["tools"]).iter().map(py::str_of).collect();
    assert!(!listed.contains(&"view_image".to_string()), "{listed:?}");
    assert!(listed.contains(&"read_file".to_string()) && listed.last().map(String::as_str) == Some("report"), "{listed:?}");
}

/// Every turn of every model rereads the tool table (AGENTS.md §6: keep prompts short). Before the
/// parity tools it was 7,724 bytes; this budget stops it from growing unnoticed.
#[test]
fn the_tool_table_stays_within_its_prompt_budget() {
    let size = serde_json::to_string(crate::developer_tools::tools()).unwrap().len();
    println!("tool table: {size} bytes");
    assert!(size <= 12 * 1024, "the job's tool table is {size} bytes");
}

#[test]
fn a_write_the_sandbox_refused_says_where_commands_write_and_how_to_copy_a_binary_file() {
    // final28r H-046: `mkdir -p targhette` and `cp picture.png targhette/7099.png` were refused
    // («Operation not permitted»); the note said only «use write_file», which cannot hold an image's
    // bytes, and the job spent 29 minutes base64-encoding the picture. Plain commands get the note
    // too, and it says that a binary file is copied inside build/, where commands may write.
    let ws = MemWs::with(&[("main.py", "print('ok')\n")]);
    *ws.level.lock().unwrap() = "strict".into(); // about the fenced workspace
    *ws.shell.lock().unwrap() = Some(json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": "mkdir: targhette: Operation not permitted\n"}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    let call = |name: &str, arguments: Value| {
        let arguments = job.tool_arguments(name, &arguments).unwrap();
        block(job.call_tool(&h, name, &arguments, 1)).unwrap().0.unwrap()
    };
    for command in ["mkdir -p targhette", "mkdir -p targhette && cp build/in/a.png targhette/1.png"] {
        let refused = call("run_command", json!({"command": command}));
        let note = refused["host_note"].as_str().unwrap_or_else(|| panic!("no note for «{command}»: {refused}"));
        assert!(note.contains("write only in build/"), "{note}");
        assert!(note.contains("cp ") && note.contains("build/") && note.to_lowercase().contains("binary"), "{note}");
        // collaudo-app, build 20: refused «tasks.json.tmp» in the project folder, the model moved the
        // to-do list's default into build/, and in a fresh folder the program crashed. The note says
        // where a program's own data stays and how to try it here.
        assert!(note.contains("never under build/") && note.contains("cd build/try"), "{note}");
    }
}

/// The live check of compaction (a 30+ turn job on Inkling at 256K) lowers only the view's byte budget:
/// a valid setting replaces it, anything else leaves the one the window gives.
#[test]
fn the_view_budget_setting_replaces_the_budget_only_when_valid() {
    use crate::developer_tools::{tool_context_bytes_with, TOOL_CONTEXT_BYTES};
    let shipped = TOOL_CONTEXT_BYTES * 4;
    assert_eq!(tool_context_bytes_with(None, 262144), shipped);
    assert_eq!(tool_context_bytes_with(Some("122880"), 262144), 122880);
    assert_eq!(tool_context_bytes_with(Some(" 122880 "), 262144), 122880);
    for bad in ["", "abc", "-5", "1024"] {
        assert_eq!(tool_context_bytes_with(Some(bad), 262144), shipped, "{bad:?}");
    }
}
