#[test]
fn r1_boundaries_argument_diagnostics_name_the_next_valid_call() {
    let ws = MemWs::with(&[("a", "ok")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    let args = |input| {
        let error = job.tool_arguments("read_file", &input).unwrap_err();
        job.argument_refusal("read_file", &error).to_string()
    };
    for bad in [json!("["), json!([])] {
        assert_eq!(args(bad), r#"{"ok":false,"reason":"invalid_arguments","expected":{"required":["path"],"optional":["page","from_line","lines"]}}"#);
    }
    assert_eq!(args(json!({"typo":1})), r#"{"ok":false,"reason":"arguments_mismatch","detail":"read_file has no argument `typo`; it needs `path`. Send the call again with only these arguments: `path`, `page`, `from_line`, `lines`.","unknown":["typo"],"missing":["path"],"expected":{"required":["path"],"optional":["page","from_line","lines"]}}"#);
    assert_eq!(args(json!({"path":null})), r#"{"ok":false,"reason":"arguments_must_be_strings","detail":"The argument `path` must be one text value (not an object, a list or null). Send the same call with `path` as a string, or leave it out when it is optional.","expected":{"required":["path"],"optional":["page","from_line","lines"]}}"#);
    let corrected = job.tool_arguments("read_file", &json!({"path":"./a","from_line":1})).unwrap();
    assert_eq!(read(&job, &h, corrected)["ok"], true);
}

#[test]
fn r1_boundaries_placeholder_and_host_support_keep_the_real_files() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let mut contract = contract("rust");
    contract["needs_launch"] = json!(true);
    let job = tool_job(contract);
    block(job.init(&h, Value::Null)).unwrap();
    job.prepare_support(&h, false).unwrap();
    job.init_tool_loop(8);
    for _ in 0..2 {
        let refused = job.delete_file(&h, &s("earendel_macos.rs"), 1).unwrap();
        assert_eq!(refused.to_string(), r#"{"ok":false,"reason":"read_only_host_support","path":"earendel_macos.rs","detail":"This file is the host's and stays: leave it, it is not delivered as yours."}"#);
    }
    let write = |content| block(job.call_tool(&h, "write_file", &json!({"path":"notes.txt","content":content}), 1)).unwrap().0.unwrap();
    assert_eq!(write("[3072 bytes elided]").to_string(), r#"{"ok":false,"reason":"placeholder_content","path":"notes.txt","detail":"The text \"[N bytes elided]\" only marks an earlier call that was shortened in your history; it is not file content. Read the file with read_file and write the real, complete content."}"#);
    assert!(!ws.files.lock().unwrap().contains_key("notes.txt"));
    assert_eq!(write("real content")["ok"], true);
    assert_eq!(read(&job, &h, json!({"path":"notes.txt"}))["content"], "real content");
    assert!(ws.files.lock().unwrap().contains_key("earendel_macos.rs"));
}

#[test]
fn r1_boundaries_a_helper_without_a_project_root_leaves_the_job_available() {
    let ws = MemWs { root_unavailable: true, ..MemWs::with(&[("a", "readable")]) };
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    job.attrs.lock().unwrap().delegate = true;
    let args = json!({"kind":"build","task":"Write","files":["a"],"check":{"profile":"python_check"}});
    assert_eq!(block(crate::developer_subagent::delegate(&job, &h, &args, 1)).unwrap().to_string(), r#"{"ok":false,"reason":"builder_unavailable"}"#);
    let helper = crate::developer_subagent::Subagent::new(&job, &h, "Inspect".into(), "diagnose", 2, job.board().open("diagnose", "Inspect", "m"));
    // Every spelling of the flag (take x050rc1: Qwen4 sent "True").
    for flag in [json!("true"), json!("True"), json!("TRUE"), json!("1"), json!(true)] {
        let background = call("run_command", json!({"command":"printf ready","background":flag}));
        assert_eq!(block(helper.execute(&background, true)).unwrap().to_string(), r#"{"ok":false,"reason":"background_not_for_subagent"}"#, "{flag}");
    }
    // A value that is no flag is refused with the accepted ones, never read as false.
    let unclear = block(helper.execute(&call("run_command", json!({"command":"printf ready","background":"yes"})), true)).unwrap();
    assert_eq!(unclear["reason"], "invalid_argument_value", "{unclear}");
    assert!(py::str_of(&unclear["detail"]).contains("true or false"), "{unclear}");
    let corrected = call("read_file", json!({"path":"a"}));
    assert_eq!(block(helper.execute(&corrected, true)).unwrap()["content"], "readable");
}

#[test]
fn r1_boundaries_image_document_and_media_readers_propagate_different_errors() {
    // Configure the native helper only in a child test process: parallel jobs keep theirs.
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};
    const CHILD: &str = "EARENDEL_TEST_REFUSAL_READERS";
    if std::env::var_os(CHILD).is_none() {
        let dir = std::env::temp_dir().join(format!("earendel-reader-refusals-{}", crate::journal::new_job_id()));
        fs::create_dir(&dir).unwrap();
        let helper = dir.join("earendel-media");
        fs::write(&helper, r#"#!/bin/sh
case "$1" in
  ocr) case "$(cat "$2")" in
         blank) echo '{"pages":[{"page":1,"text":""}]}' ;;
         good) echo '{"pages":[{"page":1,"text":"Label 7"}]}' ;;
         *) echo '{"error":"unreadable"}' ;;
       esac ;;
  probe) echo '{"error":"invalid_recording"}' ;;
  *) exit 1 ;;
esac
"#).unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        let name = "job_tests::r1_boundaries_image_document_and_media_readers_propagate_different_errors";
        let result = Command::new(std::env::current_exe().unwrap()).args(["--exact", name])
            .env(CHILD, "1").env("EARENDEL_MEDIA_BIN", helper).env("EARENDEL_MEDIA_CACHE", dir.join("cache")).output();
        fs::remove_dir_all(&dir).unwrap();
        let result = result.unwrap();
        let log = String::from_utf8_lossy(&result.stdout);
        assert!(result.status.success() && log.contains("1 passed"), "{log}\n{}", String::from_utf8_lossy(&result.stderr));
        return;
    }
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    attach(&job, &h, vec![("blank.png", b"blank".to_vec()), ("bad.png", b"bad".to_vec()), ("audio.mp3", vec![0, 1]), ("good.png", b"good".to_vec())]);
    let read_at = |path| read(&job, &h, json!({"path":path}));
    for (path, expected) in [
        ("build/in/blank.png", r#"{"ok":false,"path":"build/in/blank.png","reason":"no_image_text","detail":"OCR found no readable text in this image."}"#),
        ("build/in/bad.png", r#"{"ok":false,"path":"build/in/bad.png","reason":"image_unreadable","detail":"The image could not be read by OCR."}"#),
        ("build/in/audio.mp3", r#"{"ok":false,"reason":"media_unreadable","path":"build/in/audio.mp3","detail":"invalid_recording"}"#),
    ] {
        assert_eq!(read_at(path).to_string(), expected);
    }
    assert_eq!(read_at("build/in/good.png")["content"], "Label 7");

    attach(&job, &h, vec![("bad.pdf", b"%PDF-incomplete".to_vec()), ("good.pdf", document("datasheet.pdf"))]);
    assert_eq!(read_at("build/in/bad.pdf").to_string(), r#"{"ok":false,"path":"build/in/bad.pdf","reason":"document_unreadable","detail":"This document could not be read. It may be damaged or incomplete."}"#);
    assert_eq!(read_at("build/in/good.pdf")["ok"], true);
}

#[test]
fn r1_boundaries_the_image_size_limit_runs_before_the_vision_gate() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    job.attrs.lock().unwrap().vision = false;
    let path = "build/figure.png";
    let view = || block(job.call_tool(&h, "view_image", &json!({"path":path}), 1)).unwrap().0.unwrap();
    ws.outputs.lock().unwrap().insert(path.into(), vec![0; 10 * 1024 * 1024 + 1]);
    assert_eq!(view().to_string(), r#"{"ok":false,"reason":"image_too_large","path":"build/figure.png","detail":"The image is over 10 MB: save a smaller copy and view that."}"#);
    ws.outputs.lock().unwrap().get_mut(path).unwrap().pop();
    assert_eq!(view().to_string(),
        r#"{"ok":false,"reason":"vision_unavailable","path":"build/figure.png","detail":"No vision model can look at images in this job: do not call view_image again. For a page, check_web returns the text it shows, its controls and `drawing` (what each canvas really shows). For an image the program wrote (a chart), check the data that made it by running the program or reading its output; the text in the image, when there is some, is in `text`."}"#);
}

#[test]
fn r1_boundaries_clarification_and_empty_turn_limit_are_job_results() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let brief = json!({"goal":"Read a file","requirements":["Read the file"],"interfaces":[],"constraints":[],
        "acceptance":[],"open_questions":[{"question":"Which file?","changes_result":true,"default":""}]});
    let briefer = Fixed { value: py::tuple(vec![brief.clone(), json!([])]) };
    let actor = Script::new(vec![turn(vec![call("list_files", json!({}))])]);
    let mut h = host(&ws, &cancel, Some(&actor), None, None);
    h.briefer = Some(&briefer);
    for clarified in [false, true] {
        let mut terms = contract("python");
        terms["clarified"] = json!(clarified);
        let job = tool_job(terms);
        block(job.init(&h, Value::Null)).unwrap();
        job.init_tool_loop(1);
        let early = block(job.make_brief(&h)).unwrap();
        if clarified {
            assert!(early.is_none());
            let stopped = block(job.run_tool_loop(&h)).unwrap();
            assert_eq!(stopped["reason"], "turn_limit");
            assert_eq!(stopped["ok"], false);
            assert!(stopped.get("payload").is_none());
        } else {
            let stopped = early.unwrap();
            assert_eq!(stopped["reason"], "needs_clarification");
            assert_eq!(stopped["ok"], false);
            assert_eq!(stopped["brief"], brief);
            assert!(actor.seen.lock().unwrap().is_empty());
        }
    }
}

#[test]
fn r1_boundaries_a_helper_asked_for_a_report_stops_without_one() {
    let ws = MemWs::with(&[]);
    let cancel = Flag::default();
    let job = tool_job(contract("python"));
    let plain = host(&ws, &cancel, None, None, None);
    block(job.init(&plain, Value::Null)).unwrap();
    job.init_tool_loop(8);
    for (final_turn, expected) in [
        (turn(vec![]), r#"{"ok":false,"reason":"subagent_no_report","detail":"The helper stopped without a report or a word."}"#),
        (turn(vec![call("list_files", json!({}))]), r#"{"ok":false,"reason":"subagent_no_report"}"#),
    ] {
        let handle = job.board().open("explore", "Inspect", "m");
        let probe = crate::developer_subagent::Subagent::new(&job, &plain, "Inspect".into(), "explore", 1, handle.clone());
        let turns = job.tcfg_no_tool_streak().min(probe.budget().0) as usize;
        let mut replies = vec![turn(vec![]); turns];
        replies.push(final_turn);
        let chat = Script::new(replies);
        let h = host(&ws, &cancel, Some(&chat), None, None);
        let mut helper = crate::developer_subagent::Subagent::new(&job, &h, "Inspect".into(), "explore", 1, handle);
        assert_eq!(block(helper.work()).unwrap().to_string(), expected);
        assert_eq!(chat.seen.lock().unwrap().len(), turns + 1);
    }
}
