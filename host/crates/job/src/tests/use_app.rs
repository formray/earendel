// 2026-12-10 (founder): use_app, the job seeing and using the window app it built. On by default,
// offered only at the open terminal and when the app carries the driver; what it clicked and read is
// listed in the delivery with its screenshots, and the apps it launched end with the job.

fn use_app_offered(job: &Job, h: &Host<'_>) -> bool {
    py::list(&crate::tool_loop::offered_tools(job, h)).iter().any(|t| t["function"]["name"] == crate::app_use::NAME)
}

#[test]
fn use_app_is_offered_only_when_on_at_the_open_terminal_with_the_driver() {
    let ws = MemWs::with(&[("app.py", "print(1)\n")]);
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("python"));
    assert!(job.a().use_app || std::env::var(crate::app_use::SWITCH).is_ok(), "on by default");
    job.attrs.lock().unwrap().use_app = true;
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(10);
    assert!(!use_app_offered(&job, &h), "no driver in this build: not offered");
    crate::app_use::TEST_DRIVER.with(|c| c.set(true));
    assert!(use_app_offered(&job, &h), "the open terminal (the default) and the driver");
    *ws.level.lock().unwrap() = "protected".into();
    assert!(!use_app_offered(&job, &h), "a fenced terminal opens no window on the Mac");
    *ws.level.lock().unwrap() = "open".into();
    job.attrs.lock().unwrap().use_app = false;
    assert!(!use_app_offered(&job, &h), "switched off");
    assert_eq!(job.tool_arguments(crate::app_use::NAME, &json!({"action": "windows"})).unwrap_err().message(), "unknown_tool");
    crate::app_use::TEST_DRIVER.with(|c| c.set(false));
}

#[test]
fn what_use_app_clicked_and_read_is_in_the_delivery_and_its_apps_end_with_the_job() {
    use crate::app_use::{fake, Grants, Session};
    let ws = MemWs::with(&[("main.sh", "echo app\n")]);
    *ws.level.lock().unwrap() = "open".into();
    let cancel = Flag::default();
    let checks = Fixed { value: json!([{"profile": "shell_check", "path": ""}]) };
    let passed = Fixed { value: json!({"ok": true, "exit_code": 0, "stdout": "", "stderr": ""}) };
    let mut h = host(&ws, &cancel, None, None, None);
    h.overrides.insert("mandatory_checks".into(), &checks);
    h.overrides.insert("check".into(), &passed);
    crate::app_use::TEST_DRIVER.with(|c| c.set(true));
    let root = fake::scratch("job");
    let job = tool_job(contract("shell"));
    job.attrs.lock().unwrap().use_app = true;
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    job.with_state(|st| st.tl.start_state = Some("before".into()));
    let (session, _seen): (Session, _) = fake::session(&root, Grants { accessibility: true, screen_recording: true }, Default::default());
    job.with_state(|st| st.tl.apps = Some(std::sync::Arc::new(std::sync::Mutex::new(session))));
    let use_app = |arguments: Value, turn: i64| {
        let arguments = job.tool_arguments(crate::app_use::NAME, &arguments).unwrap();
        let (result, done) = block(job.call_tool(&h, crate::app_use::NAME, &arguments, turn)).unwrap();
        assert!(done.is_none(), "the job goes on");
        result.unwrap()
    };
    let launched = use_app(json!({"action": "launch", "command": "sleep 30"}), 1);
    assert_eq!(launched["ok"], true, "{launched}");
    let clicked = use_app(json!({"action": "click", "target": "Add one"}), 2);
    assert!(clicked["controls"].as_str().unwrap().contains("Count: 1"), "{clicked}");
    let step = crate::developer_tools::step_text(crate::app_use::NAME, &json!({"action": "click", "target": "Add one"}), &clicked);
    assert!(step.starts_with('✓') && step.contains("Add one") && step.contains("Count: 1"), "{step}");
    let pid = job.with_state(|st| st.tl.apps.clone()).unwrap().lock().unwrap().apps[0].child.id() as i32;
    let arguments = job.tool_arguments("finish", &json!({"summary": "A counter window."})).unwrap();
    let (_, done) = block(job.call_tool(&h, "finish", &arguments, 3)).unwrap();
    let done = done.expect("delivered");
    let notes: Vec<String> = done["acceptance"]["notes"].as_array().unwrap().iter().map(py::str_of).collect();
    assert!(notes.iter().any(|n| n.contains("Add one") && n.contains("Count: 1")), "the click and what the window showed after it: {notes:?}");
    let shots: Vec<String> = done["app_screenshots"].as_array().unwrap().iter().map(py::str_of).collect();
    assert!(!shots.is_empty() && shots.iter().all(|s| s.starts_with("build/app-use/") && root.join(s).is_file()), "{shots:?}");
    // SAFETY: probing a pid with signal 0.
    assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "the app ended with the job's other processes at finish");
    let rows = job.with_state(|st| st.history.iter().filter(|r| r["phase"] == "use_app").count());
    assert_eq!(rows, 2, "each call is a row of the job");
    crate::app_use::TEST_DRIVER.with(|c| c.set(false));
    std::fs::remove_dir_all(&root).ok();
}

/// A refused `open` of the app it built points the model to use_app when it is offered; without it the
/// refusal is as before.
#[test]
fn a_refused_open_names_use_app_only_when_it_is_offered() {
    let ws = MemWs::with(&[("main.swift", "print(1)\n")]);
    *ws.level.lock().unwrap() = "open".into();
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("swift"));
    job.attrs.lock().unwrap().use_app = true;
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(10);
    let refused = |job: &Job| block(job.run_command(&h, "open build/Counter.app", 1, &Value::Null, true)).unwrap();
    let without = refused(&job);
    assert_eq!(without["reason"], json!("opens_on_screen"));
    assert!(!py::str_of(&without["detail"]).contains("use_app"), "{without}");
    crate::app_use::TEST_DRIVER.with(|c| c.set(true));
    let with = refused(&job);
    crate::app_use::TEST_DRIVER.with(|c| c.set(false));
    assert_eq!(with["reason"], json!("opens_on_screen"));
    assert!(py::str_of(&with["detail"]).contains("use_app"), "{with}");
}

/// The page check_web last opened is handed to the card (`web_screenshot`), as Hermes put the page's
/// screenshot in the chat; a check that made no picture hands none.
#[test]
fn the_last_page_check_web_saw_is_kept_for_the_card() {
    let ws = MemWs::with(&[("index.html", "<button>Dark</button>")]);
    *ws.web.lock().unwrap() = Some(json!({"ok": true, "reason": null, "text": "Theme: light", "console": [], "steps": [],
        "screenshot": "build/web-check/screenshot.png"}));
    let cancel = Flag::default();
    let h = host(&ws, &cancel, None, None, None);
    let job = tool_job(contract("node"));
    block(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(8);
    assert_eq!(job.web_screenshot(), None, "no check yet");
    block(job.check_web(&h, &json!([]), &json!("index.html"))).unwrap();
    assert_eq!(job.web_screenshot().as_deref(), Some("build/web-check/screenshot.png"));
    *ws.web.lock().unwrap() = Some(json!({"ok": false, "reason": "load_failed", "text": "", "console": [], "steps": []}));
    block(job.check_web(&h, &json!([]), &json!("index.html"))).unwrap();
    assert_eq!(job.web_screenshot(), None, "the last check made no picture: the old one no longer shows the page");
}
