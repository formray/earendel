use super::fake::*;
use super::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

const ALL: Grants = Grants { accessibility: true, screen_recording: true };

/// Run explicitly on macOS with EARENDEL_CUA_DRIVER set to the bundled executable.
/// The controller only exposes its own throwaway AppKit window. No TCC prompts.
#[test]
#[ignore]
fn real_sequence_follows_a_delayed_appkit_transition() {
    let binary = PathBuf::from(std::env::var(DRIVER_ENV).expect("EARENDEL_CUA_DRIVER"));
    let root = scratch("fixture");
    let home = root.join("driver-home");
    std::fs::write(root.join("probe.js"), include_str!("probe.js")).unwrap();
    let make = Box::new(move || McpDriver::start(&binary, &home).map(|d| Box::new(d) as Box<dyn Driver>));
    let mut s = Session::new(root.clone(), make, Box::new(CountedAsk(Default::default())));
    assert!(s.grants().unwrap().accessibility, "Accessibility unavailable. No fixture launched.");
    let command = "exec /usr/bin/env -i HOME=\"$PWD\" CFFIXED_USER_HOME=\"$PWD\" TMPDIR=\"$PWD\" PATH=/usr/bin:/bin /usr/bin/sandbox-exec -p '(version 1)(allow default)(deny network-outbound (remote ip))(deny network-inbound (local ip))' /usr/bin/osascript -l JavaScript probe.js";
    let launch = s.act(&json!({"action":"launch","command":command}));
    eprintln!("Fixture: {}\n{launch}", root.display());
    assert_eq!(launch["ok"], true);
    let out = s.act(&json!({"action":"sequence","steps":[
        {"action":"click","target":"Advance"},
        {"action":"click","target":"Confirm"},
        {"action":"wait","target":"Complete"}
    ]}));
    eprintln!("{out}\nshots: {:?}", s.screenshots);
    assert_eq!(s.act(&json!({"action":"close"}))["closed"], 1);
    let events = std::fs::read_to_string(root.join(launch["output"].as_str().unwrap())).unwrap();
    assert_eq!(events.lines().collect::<Vec<_>>(), ["advance 1", "revealed", "Complete"]);
    assert_eq!(out["completed"], 3);
    assert_eq!(out["steps"][2]["found"], "Complete");
}

/// Real driver, local pipes only. No desktop enumeration, screenshots or permission prompts.
/// This exercises the same single-click path as a model and checks the fixture log independently.
#[cfg(target_os = "macos")]
#[test]
#[ignore]
fn appkit_replacement_needs_a_fresh_read_without_replaying_the_click() {
    check_replacement(false, None);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore]
fn appkit_final_wait_observes_the_replacement_automatically() {
    check_replacement(true, None);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore]
fn appkit_model_wait_observes_the_replacement() {
    let dir = PathBuf::from(std::env::var_os("EARENDEL_APP_PROBE_DIR").expect("empty EARENDEL_APP_PROBE_DIR"));
    assert!(dir.is_absolute() && dir.is_dir() && !dir.is_symlink());
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "use an empty exchange directory");
    let seconds = std::env::var("EARENDEL_APP_PROBE_TIMEOUT_S").expect("EARENDEL_APP_PROBE_TIMEOUT_S").parse::<u64>().unwrap();
    assert!((1..=300).contains(&seconds));
    check_replacement(true, Some((dir, seconds)));
}

// This exact comparison controls the entire action, including every step,
// target, permission to act in this window and the absence of extra keys.
#[cfg(target_os = "macos")]
fn permitted_probe_plan(plan: &Value) -> bool {
    let mut allowed = json!({"action":"sequence","steps":[
        {"action":"click","target":"Advance"}, {"action":"wait","target":"Second window ready"}
    ]});
    if plan.get("window").is_some() {
        allowed["window"] = json!("1");
    }
    plan == &allowed
}

#[cfg(target_os = "macos")]
#[test]
fn model_probe_only_accepts_the_exact_fixture_actions() {
    let mut good = json!({"action":"sequence","steps":[
        {"action":"click","target":"Advance"}, {"action":"wait","target":"Second window ready"}
    ]});
    assert!(permitted_probe_plan(&good));
    good["window"] = json!("1");
    assert!(permitted_probe_plan(&good));
    for (path, value) in [
        ("/window", json!("2")), ("/window", Value::Null), ("/action", json!("launch")),
        ("/steps/0/action", json!("type")), ("/steps/0/target", json!("Confirm")),
        ("/steps/1/target", json!("Ready")), ("/steps/1/action", json!("click"))
    ] {
        let mut bad = good.clone();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(!permitted_probe_plan(&bad));
    }
    let mut more = good.clone();
    more["steps"].as_array_mut().unwrap().push(json!({"action":"click","target":"Advance"}));
    assert!(!permitted_probe_plan(&more));
    good["command"] = json!("unused");
    assert!(!permitted_probe_plan(&good));
}

/// Local opt-in exchange. The runner receives fixture text and a tool schema
/// only. No driver handles, ambient windows, images or credentials cross it.
#[cfg(target_os = "macos")]
fn probe_choice(dir: &Path, seconds: u64, initial: &Value) -> Value {
    use std::os::unix::fs::OpenOptionsExt;
    let controls = initial["controls"].as_str().unwrap().lines()
        .take_while(|line| !line.contains("AXMenuBar")).collect::<Vec<_>>().join("\n");
    assert!(controls.contains("Advance"));
    let question = json!({
        "goal": "Show the exact text Second window ready. Use a single sequence with a click followed by a wait for the requested text.",
        "controls": controls, "window":"1", "tool":tool()
    });
    let pending = dir.join("input.tmp");
    let mut f = std::fs::File::create_new(&pending).unwrap();
    f.write_all(&serde_json::to_vec_pretty(&question).unwrap()).unwrap();
    drop(f);
    let response = dir.join("output.json");
    assert!(!response.try_exists().unwrap());
    let start = Instant::now();
    std::fs::rename(pending, dir.join("input.json")).unwrap();
    loop {
        assert!(start.elapsed() < Duration::from_secs(seconds), "no fixture response after {seconds} s");
        match std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&response) {
            Ok(file) => {
                let meta = file.metadata().unwrap();
                assert!(meta.is_file() && meta.len() <= 4096);
                let action: Value = serde_json::from_reader(std::io::Read::take(file, 4097)).expect("invalid model response");
                assert!(permitted_probe_plan(&action), "choice refused before dispatch");
                eprintln!("Fixture choice received in {} ms", start.elapsed().as_millis());
                return action;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => panic!("invalid response file: {e}"),
        }
    }
}

#[cfg(target_os = "macos")]
fn check_replacement(sequence: bool, model: Option<(PathBuf, u64)>) {
    struct LocalOnly(McpDriver, String);
    impl Driver for LocalOnly {
        fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
            if tool != "check_permissions" {
                assert!(args["pid"].as_i64().is_some_and(|p| p > 1), "no global calls");
                assert!(matches!(tool, "list_windows" | "get_window_state" | "click"));
                if tool == "get_window_state" || tool == "click" {
                    let owner = std::process::Command::new("/bin/ps").args(["-p", &args["pid"].to_string(), "-o", "command="]).output().unwrap();
                    assert_eq!(String::from_utf8_lossy(&owner.stdout).trim(), format!("/usr/bin/osascript -l JavaScript probe.js {}", self.1));
                }
                if tool == "get_window_state" {
                    assert_eq!(args["include_screenshot"], false);
                }
            }
            self.0.call(tool, args)
        }
    }

    let binary = PathBuf::from(std::env::var(DRIVER_ENV).expect("EARENDEL_CUA_DRIVER")).canonicalize().unwrap();
    let root = scratch("window-change");
    let home = root.join("driver-home");
    std::fs::write(root.join("probe.js"), include_str!("probe.js")).unwrap();
    let mode = match &model {
        Some((_, seconds)) => format!("model-window {}", seconds + 30),
        None if sequence => "new-window".into(),
        None => "replace-window".into(),
    };
    let expected = mode.clone();
    let make = Box::new(move || McpDriver::start(&binary, &home).map(|d| Box::new(LocalOnly(d, expected.clone())) as Box<dyn Driver>));
    let mut s = Session::new(root.clone(), make, Box::new(CountedAsk(Default::default())));
    assert!(s.grants().unwrap().accessibility, "Accessibility absent. No fixture launched.");
    s.grants.as_mut().unwrap().screen_recording = false;
    let command = "exec /usr/bin/env -i HOME=\"$PWD\" CFFIXED_USER_HOME=\"$PWD\" TMPDIR=\"$PWD\" PATH=/usr/bin:/bin /usr/bin/sandbox-exec -p '(version 1)(allow default)(deny network-outbound (remote ip))(deny network-inbound (local ip))' /usr/bin/osascript -l JavaScript probe.js";
    let command = format!("{command} {mode}");
    let launch = s.act(&json!({"action":"launch","command":command}));
    assert_eq!(launch["ok"], true, "{launch}");
    assert_eq!(s.windows.len(), 1);
    let first = s.windows[0].clone();
    assert!(first.launched && launched_by(first.pid, &s.groups()));
    let initial = s.act(&json!({"action":"read", "window":"1"}));
    assert!(initial["controls"].as_str().unwrap_or("").contains("Advance"), "{initial}");
    if sequence {
        let action = match model {
            Some((dir, seconds)) => probe_choice(&dir, seconds, &initial),
            None => json!({"action":"sequence","window":"1","steps":[
                {"action":"click","target":"Advance"}, {"action":"wait","target":"Second window ready"}
            ]}),
        };
        assert_eq!(s.windows, [first.clone()]);
        assert!(launched_by(first.pid, &s.groups()));
        let out = s.act(&action);
        assert_eq!(out["ok"], true, "{out}");
        assert_eq!(out["completed"], 2, "{out}");
        assert_eq!(out["replaced_window"], 1, "{out}");
        assert_eq!(out["app_window"], 2, "{out}");
        assert!(out["controls"].as_str().unwrap_or("").contains("Second window ready"));
        assert!(s.window("1").is_err());
    } else {
        let out = s.act(&json!({"action":"click","window":"1","target":"Advance"}));
        assert_eq!(out["sent"], true, "{out}");
        assert_eq!(out["uncertain"], true, "{out}");
        assert_eq!(out["ok"], false, "{out}");
        assert!(out.get("controls").is_none());
        s.list(false).unwrap();
    }
    assert_eq!(s.windows.len(), 1);
    let second = &s.windows[0];
    assert_eq!(second.pid, first.pid);
    assert_ne!(second.window_id, first.window_id);
    let next = if sequence { "2" } else { "1" };
    let fresh = s.act(&json!({"action":"read", "window":next}));
    assert!(fresh["controls"].as_str().unwrap_or("").contains("Second window ready"), "{fresh}");
    assert_eq!(s.act(&json!({"action":"close"}))["closed"], 1);
    let events = std::fs::read_to_string(root.join(launch["output"].as_str().unwrap())).unwrap();
    assert_eq!(events.lines().collect::<Vec<_>>(), ["advance 1", "replaced"]);
    eprintln!("Fixture {}: single click, different window and fresh label, automatic wait={sequence}", root.display());
}

#[test]
fn sequence_stop_and_accessibility_denial_prevent_further_input() {
    let root = scratch("sequence-stop");
    let plan = json!({"action":"sequence","steps":[{"action":"click","target":"Add one"},{"action":"click","target":"Add one"}]});
    for allowed in [true, false] {
        let (mut s, seen) = session(&root, Grants { accessibility: allowed, screen_recording: false }, Default::default());
        assert_eq!(s.act(&json!({"action":"launch","command":"sleep 30"}))["ok"], true);
        let out = s.act_until(&plan, &|| seen.lock().unwrap().count > 0);
        assert_eq!(out["ok"], false);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.count, if allowed { 1 } else { 0 });
        assert!(seen.calls.iter().all(|(name, args)| name != "get_window_state" || args["include_screenshot"] == false));
    }
}

#[test]
fn sequence_observes_each_step_reacquires_a_label_and_never_lists_the_desktop() {
    let root = scratch("sequence");
    let (mut s, seen) = session(&root, ALL, Default::default());
    assert_eq!(s.act(&json!({"action":"launch","command":"sleep 30"}))["ok"], true);
    {
        let mut f = seen.lock().unwrap();
        f.typed = "Name".into();
        f.unreadable_once = true;
        f.delayed_reads = 1;
        f.stale_once = true;
    }
    let out = s.act(&json!({"action":"sequence","steps":[
        {"action":"click","target":"Add one"},
        {"action":"wait","target":"Count: 1"},
        {"action":"type","target":"Name","text":"Arc"}
    ]}));
    assert_eq!(out["ok"], true, "{out}");
    assert_eq!(out["completed"], 3);
    assert!(out["steps"][0]["observed"].as_str().unwrap().contains("Count: 1"));
    assert!(out["controls"].as_str().unwrap().contains("Arc"));
    let log = seen.lock().unwrap();
    assert_eq!(log.count, 1);
    assert_eq!(log.calls.iter().filter(|(tool, _)| tool == "click").count(), 2);
    assert!(log.calls.iter().all(|(tool, args)| tool != "list_windows" || args["pid"].is_number()));
    assert!(log.calls.iter().all(|(tool, args)| tool != "get_window_state" || args["window_id"] == 7));
}

#[test]
fn sequence_rejects_bad_plans_before_acting_and_never_replays_uncertain_input() {
    let root = scratch("uncertain");
    let (mut s, seen) = session(&root, ALL, Default::default());
    assert_eq!(s.act(&json!({"action":"launch","command":"sleep 30"}))["ok"], true);
    let click = json!({"action":"click","target":"Add one"});
    let plan = json!({"action":"sequence","steps":[click,click]});
    for bad in [
        json!({"action":"sequence","steps":[click,{"action":"screen"}]}),
        json!({"action":"sequence","steps":[click,{"action":"click","target":"[1]"}]}),
        json!({"action":"sequence","steps":[click,{"action":"type","target":"Field"}]}),
        json!({"action":"sequence","steps":vec![click.clone();7]}),
        json!({"action":"sequence","window":"Inbox","steps":[click]}),
    ] {
        assert_eq!(s.act(&bad)["ok"], false, "{bad}");
    }
    seen.lock().unwrap().duplicate = true;
    assert_eq!(s.act(&plan)["ok"], false);
    seen.lock().unwrap().duplicate = false;
    seen.lock().unwrap().wrong_window = true;
    assert_eq!(s.act(&plan)["ok"], false);
    assert_eq!(seen.lock().unwrap().count, 0);
    seen.lock().unwrap().wrong_window = false;
    seen.lock().unwrap().lost_ack = true;
    let out = s.act(&plan);
    assert_eq!(out["ok"], false);
    assert_eq!(out["uncertain"], true, "{out}");
    assert_eq!(out["completed"], 0);
    assert!(out["controls"].as_str().unwrap().contains("Count: 1"));
    assert_eq!(seen.lock().unwrap().count, 1);
}

#[test]
fn the_switch_is_on_unless_its_variable_says_off() {
    assert!(switch_on(None), "unset: on");
    assert!(switch_on(Some("maybe")), "unclear: on");
    assert!(switch_on(Some("1")));
    assert!(!switch_on(Some("0")) && !switch_on(Some("off")) && !switch_on(Some("false")));
}

/// close ends only what the job launched: its process group, never another app (the host itself).
#[test]
fn only_the_launched_process_group_is_the_jobs_to_end() {
    let mut child = std::process::Command::new("/bin/sleep").arg("30").process_group(0).spawn().unwrap();
    let group = child.id() as i32;
    assert!(launched_by(group, &[group]), "the launched app");
    assert!(!launched_by(std::process::id() as i32, &[group]), "the host itself is another app");
    assert!(!launched_by(1, &[group]), "launchd");
    assert!(!launched_by(group, &[]), "nothing launched");
    assert_eq!(members(&[group]), vec![group]);
    child.kill().ok();
    child.wait().ok();
}

/// cua-driver 0.73's tree: the header lines go, the window and the app's menu bar stay (closed menus
/// are not read by the driver), and each numbered row is a control whose token is `snapshot:N`.
#[test]
fn the_tree_keeps_the_window_and_the_menu_bar_and_numbers_its_controls() {
    let tree = "window_id=1 pid=2 size=640x384 elements=6 snapshot_id=s00000004 ui_tree_revision=9\nelement_token for row [N] = s00000004:N (row [1] is \"s00000004:1\")\n\n- [0] AXWindow \"Counter\" [actions=[raise]]\n  - AXStaticText = \"Count: 1\"\n  - [1] AXButton \"Add one\" [actions=[press]]\n  - [2] AXTextField = \"Say \\\"hi\\\"\" [actions=[confirm]]\n  - [3] AXButton [enabled=false actions=[press]]\n- [4] AXMenuBar [actions=[cancel]] (menus collapsed)\n  - [5] AXMenuBarItem \"File\" [actions=[cancel,press,pick]]\n";
    let kept = window_tree(tree);
    assert!(kept.contains("Count: 1") && kept.contains("Add one") && kept.contains("AXMenuBarItem \"File\""), "{kept}");
    assert!(!kept.contains("window_id") && !kept.contains("element_token"), "{kept}");
    assert_eq!(visible_text(&kept), "Count: 1 | Say \"hi\"");
    let rows = controls(&kept, "s00000004");
    let named: Vec<(i64, &str, &str, &str, &str)> = rows.iter().map(|c| (c.index, c.token.as_str(), c.role.as_str(), c.label.as_str(), c.value.as_str())).collect();
    assert_eq!(named, vec![
        (0, "s00000004:0", "AXWindow", "Counter", ""),
        (1, "s00000004:1", "AXButton", "Add one", ""),
        (2, "s00000004:2", "AXTextField", "", "Say \"hi\""),
        (3, "s00000004:3", "AXButton", "", ""),
        (4, "s00000004:4", "AXMenuBar", "", ""),
        (5, "s00000004:5", "AXMenuBarItem", "File", ""),
    ]);
    assert!(controls(&kept, "").is_empty(), "no snapshot, no token to act with");
}

#[test]
fn a_control_is_named_by_its_number_or_its_label_and_never_one_not_shown() {
    let c = |index, label: &str| Control { index, token: format!("t{index}"), role: "AXButton".into(), label: label.into(), value: String::new() };
    let controls = vec![c(1, "Start"), c(2, "Pause"), c(3, "Start over")];
    assert_eq!(pick_control(&controls, "[2]").unwrap().index, 2);
    assert_eq!(pick_control(&controls, "2").unwrap().index, 2);
    assert_eq!(pick_control(&controls, "start").unwrap().index, 1, "an exact label wins over one that contains it");
    assert_eq!(pick_control(&controls, "over").unwrap().index, 3);
    assert!(pick_control(&controls, "[9]").is_err(), "a number the read did not show");
    assert!(pick_control(&controls, "Stop").is_err());
    let twins = vec![c(1, "OK"), c(2, "OK")];
    assert!(pick_control(&twins, "OK").unwrap_err().contains("[1], [2]"));
}

#[test]
fn open_is_refused_and_a_project_app_bundle_runs_its_executable() {
    let root = scratch("bundle");
    assert!(Session::program(&root, "open Counter.app").unwrap_err().contains("without open"));
    assert!(Session::program(&root, "  ").is_err());
    let macos = root.join("build/Counter.app/Contents/MacOS");
    std::fs::create_dir_all(&macos).unwrap();
    std::fs::write(root.join("build/Counter.app/Contents/Info.plist"), "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>Counter</string></dict></plist>").unwrap();
    assert!(Session::program(&root, "build/Counter.app").unwrap_err().contains("build the app first"));
    std::fs::write(macos.join("Counter"), "#!/bin/sh\n").unwrap();
    assert_eq!(Session::program(&root, "build/Counter.app/").unwrap(), (macos.join("Counter"), vec![]));
    assert_eq!(Session::program(&root, "python3 app.py").unwrap(), (PathBuf::from("/bin/sh"), vec!["-c".to_string(), "python3 app.py".to_string()]));
    std::fs::remove_dir_all(&root).ok();
}

/// The whole path with a fake driver and a real launched process: launch lists the app's window,
/// read saves the screenshot and keeps the menu bar, click presses the control named and reads the
/// window again, type writes, menu runs an item; windows also lists the other apps' windows, which
/// can be read and land on the card as facts; screen photographs the whole screen. close ends only
/// the launched app.
#[test]
fn launch_read_click_type_menu_and_other_windows() {
    let root = scratch("flow");
    let (mut s, seen) = session(&root, ALL, Arc::new(AtomicUsize::new(0)));
    let launched = s.act(&json!({"action": "launch", "command": "sleep 30"}));
    assert_eq!(launched["ok"], true, "{launched}");
    assert_eq!(launched["windows"], json!([{"window": 1, "title": "Counter", "size": "320x192"}]), "launch lists the app's own window");
    let group = s.apps[0].group;
    assert!(seen.lock().unwrap().calls.iter().any(|(t, a)| t == "check_permissions" && a["prompt"] == false), "the driver never raises macOS's dialogs itself");

    let read = s.act(&json!({"action": "read"}));
    assert_eq!(read["ok"], true, "{read}");
    let tree = read["controls"].as_str().unwrap();
    assert!(tree.contains("Count: 0") && tree.contains("AXMenuBarItem \"Edit\""), "{tree}");
    assert!(root.join(read["screenshot"].as_str().unwrap()).is_file(), "{read}");

    let clicked = s.act(&json!({"action": "click", "target": "Add one"}));
    assert_eq!(clicked["ok"], true, "{clicked}");
    assert!(clicked["controls"].as_str().unwrap().contains("Count: 1"), "read again after the click: {clicked}");
    assert!(seen.lock().unwrap().calls.iter().any(|(t, a)| t == "click" && a["element_token"] == "s00000001:1" && a["pid"] == json!(group)));
    let line = Session::step_text(&json!({"action": "click", "target": "Add one"}), &clicked);
    assert!(line.contains("Add one") && line.contains("Count: 1"), "{line}");

    let typed = s.act(&json!({"action": "type", "target": "[2]", "text": "Arc"}));
    assert_eq!(typed["ok"], true, "{typed}");
    assert!(typed["controls"].as_str().unwrap().contains("= \"Arc\""), "{typed}");

    let menu = s.act(&json!({"action": "menu", "path": "Edit > Select All"}));
    assert_eq!(menu["ok"], true, "{menu}");
    assert!(seen.lock().unwrap().calls.iter().any(|(t, a)| t == "invoke_menu" && a["path"] == json!(["Edit", "Select All"]) && a["pid"] == json!(group)));

    let windows = s.act(&json!({"action": "windows"}));
    assert_eq!(windows["windows"], json!([{"window": 1, "title": "Counter", "size": "320x192"}, {"window": 2, "title": "Inbox", "size": "900x700", "app": "Mail"}]),
               "the launched app first, then every other app's normal window on screen (not the Dock)");
    let other = s.act(&json!({"action": "read", "window": "Inbox"}));
    assert_eq!(other["ok"], true, "{other}");
    assert_eq!(other["app"], "Mail");
    assert!(other["controls"].as_str().unwrap().contains("3 unread"), "{other}");
    assert!(Session::step_text(&json!({"action": "read", "window": "Inbox"}), &other).contains("Mail"));
    let still_counter = s.act(&json!({"action": "read"}));
    assert_eq!(still_counter["window"], "Counter", "a call naming no window stays on the launched app");

    let screen = s.act(&json!({"action": "screen"}));
    assert_eq!(screen["ok"], true, "{screen}");
    assert!(root.join(screen["screenshot"].as_str().unwrap()).is_file());

    let facts = s.facts.join("\n");
    for expected in ["sleep 30", "Add one", "Count: 1", "Arc", "Edit", "Inbox", "Mail"] {
        assert!(facts.contains(expected), "{expected} missing from the facts: {facts}");
    }
    assert!(s.facts.iter().any(|f| f.contains(screen["screenshot"].as_str().unwrap())), "the screen picture is a fact: {facts}");
    assert!(s.screenshots.len() >= 6, "{:?}", s.screenshots);

    let child = s.apps[0].child.id() as i32;
    assert_eq!(s.act(&json!({"action": "close"}))["closed"], 1);
    // SAFETY: probing pids with signal 0.
    assert_ne!(unsafe { libc::kill(child, 0) }, 0, "the app's process is gone");
    assert_eq!(unsafe { libc::kill(std::process::id() as i32, 0) }, 0, "another app (the host) is never ended");
    assert_eq!(s.act(&json!({"action": "read"}))["ok"], false, "no launched app left to read by default");
    std::fs::remove_dir_all(&root).ok();
}

/// Without Screen Recording macOS lists another app's window with no title (live 2026-12-10, a tkinter
/// window): the launch fact says a window opened, not «window “”».
#[test]
fn a_window_listed_without_a_title_is_not_named_with_an_empty_one() {
    let root = scratch("untitled");
    let (mut s, seen) = session(&root, ALL, Arc::new(AtomicUsize::new(0)));
    seen.lock().unwrap().untitled = true;
    assert_eq!(s.act(&json!({"action": "launch", "command": "sleep 30"}))["ok"], true);
    let fact = s.facts.iter().find(|f| f.contains("sleep 30")).cloned().unwrap_or_default();
    assert!(!fact.contains("«»") && !fact.contains("“”") && !fact.is_empty(), "{:?}", s.facts);
    s.act(&json!({"action": "close"}));
    std::fs::remove_dir_all(&root).ok();
}

/// Every read makes older element tokens stale (cua-driver 0.73): a control named by its label is
/// found again in a new read once; one named by number gets the fresh tree back instead, because the
/// new read may number it differently.
#[test]
fn a_stale_control_is_found_again_by_label_and_never_guessed_by_number() {
    let root = scratch("stale");
    let (mut s, seen) = session(&root, ALL, Arc::new(AtomicUsize::new(0)));
    assert_eq!(s.act(&json!({"action": "launch", "command": "sleep 30"}))["ok"], true);
    s.act(&json!({"action": "read"}));
    seen.lock().unwrap().stale_once = true;
    let by_label = s.act(&json!({"action": "click", "target": "Add one"}));
    assert_eq!(by_label["ok"], true, "{by_label}");
    assert_eq!(seen.lock().unwrap().count, 1, "pressed once, after the new read");
    seen.lock().unwrap().stale_once = true;
    let by_number = s.act(&json!({"action": "click", "target": "[1]"}));
    assert_eq!(by_number["ok"], false, "{by_number}");
    assert!(by_number["detail"].as_str().unwrap().contains("Add one"), "the fresh tree comes back: {by_number}");
    assert_eq!(seen.lock().unwrap().count, 1, "nothing pressed on a guess");
    std::fs::remove_dir_all(&root).ok();
}

/// Without Accessibility: the app is asked for macOS's dialogs on every job that needs the tool while
/// a permission is missing (founder 2026-12-10: «deve essere aggiunta in automatico»; asked once per
/// Mac, a dialog missed was never shown again), the tool says what is missing in the person's words, and
/// read falls back to a screenshot alone.
#[test]
fn a_missing_permission_is_asked_on_every_job_said_plainly_and_read_falls_back() {
    let root = scratch("grants");
    let asks = Arc::new(AtomicUsize::new(0));
    let no_ax = Grants { accessibility: false, screen_recording: true };
    let (mut s, seen) = session(&root, no_ax, asks.clone());
    assert_eq!(s.act(&json!({"action": "launch", "command": "sleep 30"}))["ok"], true);
    let read = s.act(&json!({"action": "read"}));
    assert!(read["permissions"].as_str().unwrap().contains("Accessibility"), "{read}");
    assert!(read["controls"].is_null() && read["screenshot"].as_str().unwrap().ends_with(".jpg"), "{read}");
    assert!(seen.lock().unwrap().calls.iter().all(|(t, _)| t != "get_window_state"));
    assert_eq!(s.act(&json!({"action": "click", "target": "Add one"}))["ok"], false);
    assert!(s.facts.iter().any(|f| f.contains("Accessibilità") || f.contains("Accessibility")), "{:?}", s.facts);
    drop(s);
    let (mut again, _) = session(&root, no_ax, asks.clone());
    again.act(&json!({"action": "launch", "command": "sleep 30"}));
    again.act(&json!({"action": "read"}));
    assert_eq!(asks.load(Ordering::SeqCst), 2, "asked again by the next job while it is still missing");

    // Once per job: a second read in the same job asks nothing more.
    again.act(&json!({"action": "read"}));
    assert_eq!(asks.load(Ordering::SeqCst), 2, "once per job");

    // Without Screen Recording: the controls, no screenshot (Hermes's case).
    let no_sr = Grants { accessibility: true, screen_recording: false };
    let (mut s, seen) = session(&root, no_sr, Arc::new(AtomicUsize::new(0)));
    s.act(&json!({"action": "launch", "command": "sleep 30"}));
    let read = s.act(&json!({"action": "read"}));
    assert!(read["controls"].as_str().unwrap().contains("Add one") && read["screenshot"].is_null(), "{read}");
    assert!(seen.lock().unwrap().calls.iter().any(|(t, a)| t == "get_window_state" && a["include_screenshot"] == false));
    std::fs::remove_dir_all(&root).ok();
}

/// An app that ends at once says so with its output, and is not left running.
#[test]
fn an_app_that_ends_before_a_window_shows_its_output() {
    let root = scratch("crash");
    let (mut s, _) = session(&root, ALL, Arc::new(AtomicUsize::new(0)));
    let out = s.act(&json!({"action": "launch", "command": "echo ImportError: no tkinter; exit 3"}));
    assert_eq!(out["ok"], false, "{out}");
    assert!(out["detail"].as_str().unwrap().contains("ImportError: no tkinter"), "{out}");
    std::fs::remove_dir_all(&root).ok();
}

/// The driver's environment: its own home, telemetry and the update check off; the sandbox profile
/// denies the network both ways.
#[test]
fn the_driver_runs_without_network_telemetry_or_update_check() {
    let env: BTreeMap<String, String> = driver_env(Path::new("/x/home")).into_iter().collect();
    assert_eq!(env["HOME"], "/x/home");
    for key in ["CUA_DRIVER_RS_TELEMETRY_ENABLED", "CUA_TELEMETRY_ENABLED", "CUA_DRIVER_RS_UPDATE_CHECK"] {
        assert_eq!(env[key], "0", "{key}");
    }
    assert_eq!(env["CUA_DRIVER_EMBEDDED"], "1");
    assert!(!env.keys().any(|k| k.contains("KEY") || k.contains("TOKEN")), "nothing of the host's environment");
    assert!(NO_NETWORK.contains("(deny network-outbound") && NO_NETWORK.contains("(deny network-inbound"));
}

#[test]
fn the_permission_texts_name_what_is_missing_in_both_languages() {
    assert_eq!(missing_text(ALL), None);
    for english in [false, true] {
        earendel_i18n::in_language(english, || {
            let ax = missing_text(Grants { accessibility: false, screen_recording: true }).unwrap();
            let sr = missing_text(Grants { accessibility: true, screen_recording: false }).unwrap();
            if english {
                assert!(ax.contains("Accessibility") && ax.contains("System Settings"), "{ax}");
                assert!(sr.contains("Screen Recording"), "{sr}");
            } else {
                assert!(ax.contains("Accessibilità") && ax.contains("Impostazioni di Sistema"), "{ax}");
                assert!(sr.contains("Registrazione schermo"), "{sr}");
            }
        });
    }
}

/// The real driver on a real window app, run by hand (it shows a small window on the Mac and needs
/// Accessibility for the process that runs the test):
/// `EARENDEL_CUA_DRIVER=<cua-driver> EARENDEL_PROBE_APP=<window app executable> cargo test -p
/// earendel-job --lib -- --ignored real_driver`. The app must show a window with a «Count: 0» label, an
/// «Add one» button and a field whose placeholder is «Name» (scripts' probe, Counter.swift).
#[test]
#[ignore]
fn real_driver_launches_reads_clicks_and_types_in_a_real_window() {
    let binary = PathBuf::from(std::env::var(DRIVER_ENV).expect("EARENDEL_CUA_DRIVER"));
    let app = std::env::var("EARENDEL_PROBE_APP").expect("EARENDEL_PROBE_APP");
    let root = scratch("real");
    let home = root.join("driver-home");
    let make = Box::new(move || McpDriver::start(&binary, &home).map(|d| Box::new(d) as Box<dyn Driver>));
    let mut s = Session::new(root.clone(), make, Box::new(CountedAsk(Arc::new(AtomicUsize::new(0)))));
    let launched = s.act(&json!({"action": "launch", "command": app}));
    assert_eq!(launched["ok"], true, "{launched}");
    let read = s.act(&json!({"action": "read"}));
    assert!(read["controls"].as_str().unwrap_or("").contains("Count: 0"), "{read}");
    let clicked = s.act(&json!({"action": "click", "target": "Add one"}));
    assert!(clicked["controls"].as_str().unwrap_or("").contains("Count: 1"), "{clicked}");
    let typed = s.act(&json!({"action": "type", "target": "Name", "text": "Arc"}));
    assert!(typed["controls"].as_str().unwrap_or("").contains("Arc"), "{typed}");
    eprintln!("facts: {:#?}\nscreenshots: {:?}", s.facts, s.screenshots);
    let child = s.apps[0].child.id() as i32;
    assert_eq!(s.act(&json!({"action": "close"}))["closed"], 1);
    assert_ne!(unsafe { libc::kill(child, 0) }, 0);
}

/// The host leaves the app its request (the app raises macOS's dialogs, permissions.rs in the shell):
/// what is missing, in the driver's folder.
#[test]
fn the_app_is_asked_through_a_request_in_the_drivers_folder() {
    let root = scratch("request");
    let file = root.join("cua-driver").join(REQUEST_FILE);
    AppRequest(file.clone()).ask(Grants { accessibility: false, screen_recording: false });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "accessibility screen_recording\n");
    AppRequest(file.clone()).ask(Grants { accessibility: true, screen_recording: false });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "screen_recording\n");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn sequence_wait_uses_the_confirmed_post_input_tree_once() {
    let root = scratch("post-input-wait");
    let (mut s, seen) = session(&root, ALL, Default::default());
    assert_eq!(s.act(&json!({"action":"launch","command":"sleep 30"}))["ok"], true);
    seen.lock().unwrap().calls.clear();
    let out = s.act(&json!({"action":"sequence","steps":[
        {"action":"click","target":"Add one"},
        {"action":"wait","target":"Count: 1"},
        {"action":"wait","target":"Count: 1"},
        {"action":"click","target":"Add one"},
        {"action":"wait","target":"Count: 2"}
    ]}));
    assert_eq!(out["completed"], 5, "{out}");
    let log = seen.lock().unwrap();
    assert_eq!(log.count, 2);
    // Each input still needs fresh before/after reads. Standalone waits read again.
    assert_eq!(log.calls.iter().filter(|(tool, _)| tool == "get_window_state").count(), 5);
    assert_eq!(out["observations"], 5);
}

#[test]
fn driver_offer_tracks_execute_permission() {
    use std::os::unix::fs::PermissionsExt;
    let root = scratch("offer-driver");
    let path = root.join("driver");
    std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
    assert!(!usable_driver(&path));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(usable_driver(&path));
    assert!(!usable_driver(&root));
}

// A launch result already shown to the model. No real window, driver or child:
// only the fixture's own PID needs to pass the liveness probe.
fn listed_counter(root: &Path) -> (Session, Arc<Mutex<Seen>>) {
    let (mut session, seen) = session(root, ALL, Arc::new(AtomicUsize::new(0)));
    session.windows.push(Window {
        number: 1, pid: std::process::id() as i32, window_id: 7, title: "Counter".into(),
        app: "counter".into(), width: 320, height: 192, launched: true,
    });
    (session, seen)
}

#[test]
fn listed_window_number_does_not_follow_a_reordered_desktop() {
    let root = scratch("listed-number");
    let (mut s, seen) = listed_counter(&root);
    // A new list would show only the other app (Inbox), also at position 1.
    let read = s.act(&json!({"action":"read","window":"1"}));
    let clicked = s.act(&json!({"action":"click","window":"Counter","target":"Add one"}));
    let unlisted = s.act(&json!({"action":"read","window":"2"}));
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(read["window"], "Counter", "{read}");
    assert_eq!(clicked["ok"], true, "{clicked}");
    assert!(clicked["controls"].as_str().unwrap().contains("Count: 1"));
    assert_eq!(unlisted["ok"], false, "{unlisted}");
    assert!(read["controls"].as_str().unwrap().contains("Count: 0"));
    let seen = seen.lock().unwrap();
    assert!(seen.calls.iter().all(|(name, _)| name != "list_windows"));
    assert!(seen.calls.iter().any(|(name, args)| name == "get_window_state" && args["window_id"] == 7));
}

#[test]
fn listed_window_loss_after_dispatch_is_not_a_confirmed_action() {
    for (action, tool) in [
        (json!({"action":"click","target":"Add one"}), "click"),
        (json!({"action":"type","target":"[2]","text":"Arc"}), "type_text"),
        (json!({"action":"menu","path":"Edit > Select All"}), "invoke_menu"),
    ] {
        let root = scratch("lost-after");
        let (mut s, seen) = listed_counter(&root);
        assert_eq!(s.act(&json!({"action":"read"}))["ok"], true);
        seen.lock().unwrap().wrong_window = true;
        let result = s.act(&action);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(result["ok"], false, "{result}");
        assert_eq!(result["sent"], true, "{result}");
        assert_eq!(result["uncertain"], true, "{result}");
        assert!(result["read_after"].as_str().unwrap().contains("different window"));
        assert!(result["controls"].is_null() && result["screenshot"].is_null());
        assert!(s.last.is_none());
        assert_eq!(s.screenshots.len(), 1);
        assert_eq!(seen.lock().unwrap().calls.iter().filter(|(name, _)| name == tool).count(), 1);
    }
}

#[test]
fn empty_state_after_a_click_is_not_confirmation_even_if_the_driver_echoed_the_ids() {
    let root = scratch("missing-state");
    let click = json!({"action":"click","target":"Add one"});
    for action in [click.clone(), json!({"action":"sequence","steps":[click,click]})] {
        let (mut s, seen) = session(&root, Grants { accessibility: true, screen_recording: false }, Default::default());
        assert_eq!(s.act(&json!({"action":"launch","command":"sleep 30"}))["ok"], true);
        seen.lock().unwrap().empty_after_click = true;
        let result = s.act(&action);
        assert_eq!(result["ok"], false, "{result}");
        assert_eq!(result["uncertain"], true, "{result}");
        assert_eq!(seen.lock().unwrap().count, 1);
    }
}

// An independent state machine attached to the real process group of a harmless child.
// Both windows have the same title. A pre-existing third window has the target text too.
#[derive(Default)]
struct Swap {
    sent: usize,
    reads: Vec<i64>,
    lists: usize,
    scenario: &'static str,
}

struct SwapDriver(Arc<Mutex<Swap>>);

impl Driver for SwapDriver {
    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let mut s = self.0.lock().unwrap();
        if tool == "check_permissions" {
            return Ok(json!({"structuredContent":{"accessibility":true,"screen_recording":false}}));
        }
        let pid = args["pid"].as_i64().filter(|n| *n > 1).expect("no desktop enumeration");
        let row = |id| json!({"pid":pid,"window_id":id,"layer":0,"is_on_screen":true,"title":"Report"});
        let data = match tool {
            "list_windows" => {
                s.lists += 1;
                let rows = if s.sent == 0 {
                    vec![row(10), row(11)]
                } else {
                    match s.scenario {
                        "sibling" => vec![row(11)],
                        "two" => vec![row(11),row(12),row(13)],
                        "old" => vec![row(10),row(11),row(12)],
                        "foreign" => vec![row(11),json!({"pid":1,"window_id":12,"layer":0,"is_on_screen":true})],
                        _ => vec![row(11),row(12)],
                    }
                };
                json!({"windows":rows})
            }
            "get_window_state" => {
                let id = args["window_id"].as_i64().unwrap();
                s.reads.push(id);
                assert_eq!(args["include_screenshot"],false);
                let tree = if id == 10 {
                    if s.sent == 0 { "- [1] AXButton \"Continue\" [actions=[press]]" }
                    else if s.scenario == "late" && s.reads.len() == 2 { "- AXStaticText = \"Preparing\"" }
                    else { "" } // The AppKit driver echoes a closed window's ID.
                } else if s.scenario == "different_text" {
                    "- AXStaticText = \"Almost ready\""
                } else {
                    "- AXStaticText = \"Ready\""
                };
                let actual = if id == 12 && s.scenario == "wrong_id" { 11 } else { id };
                json!({"pid":pid,"window_id":actual,"snapshot_id":"snap","tree_markdown":format!("header\n\n{tree}")})
            }
            "click" => {
                assert_eq!(args["element_token"],"snap:1");
                s.sent += 1;
                if s.scenario == "disconnect" { return Err("transport lost".into()); }
                json!({})
            }
            _ => panic!("unexpected {tool}"),
        };
        Ok(json!({"structuredContent":data}))
    }
}

fn swap_session(scenario: &'static str) -> (Session, Arc<Mutex<Swap>>) {
    let events = Arc::new(Mutex::new(Swap { scenario, ..Default::default() }));
    let shared = events.clone();
    let mut s = Session::new(scratch("transition"), Box::new(move || Ok(Box::new(SwapDriver(shared.clone())))),
        Box::new(CountedAsk(Default::default())));
    assert_eq!(s.act(&json!({"action":"launch","command":"exec sleep 30"}))["ok"], true);
    (s, events)
}

fn swap_plan() -> Value {
    json!({"action":"sequence","window":"1","steps":[{"action":"click","target":"Continue"},{"action":"wait","target":"Ready"}]})
}

#[test]
fn replacement_can_satisfy_an_explicit_final_wait_once() {
    let (mut s, events) = swap_session("single");
    let out = s.act(&swap_plan());
    assert_eq!(out["ok"], true, "{out}");
    assert_eq!(out["steps"][1]["found"], "Ready");
    assert_eq!(out["replaced_window"], 1);
    assert_eq!(out["app_window"], 3);
    assert_eq!(out["completed"], 2);
    assert_eq!(out["observations"], 3);
    assert!(s.last.is_none(), "never reuse a replacement control token");
    assert_eq!(s.window("2").unwrap().window_id, 11);
    assert_eq!(s.window("3").unwrap().window_id, 12);
    assert!(s.window("1").is_err(), "never reassign a number to the replacement");
    let log = events.lock().unwrap();
    assert_eq!(log.sent, 1);
    assert_eq!(log.lists, 3);
    assert_eq!(log.reads, [10,10,12]);
}

#[test]
fn replacement_never_licenses_more_input_or_silently_accepts_other_windows() {
    for case in ["two", "sibling", "old", "foreign", "wrong_id", "disconnect", "different_text", "more_steps"] {
        let (mut s, events) = swap_session(case);
        let mut plan = swap_plan();
        if case == "more_steps" {
            plan["steps"].as_array_mut().unwrap().push(json!({"action":"click","target":"Continue"}));
        }
        let out = s.act(&plan);
        assert_eq!(out["ok"], false, "{case}: {out}");
        assert_eq!(out["uncertain"], true, "{case}: {out}");
        assert!(out["replaced_window"].is_null());
        assert_eq!(s.windows.len(), 2);
        let log = events.lock().unwrap();
        assert_eq!(log.sent, 1);
        assert!(!log.reads.contains(&11));
        if !matches!(case, "wrong_id" | "different_text") {
            assert_eq!(log.reads,[10,10], "{case}");
        }
    }
}

#[test]
fn replacement_can_arrive_after_the_first_post_click_read() {
    let (mut s, events) = swap_session("late");
    let out = s.act(&swap_plan());
    assert_eq!(out["ok"], true, "{out}");
    assert_eq!(out["steps"][0]["observed"], "Preparing");
    assert_eq!(out["steps"][1]["found"], "Ready");
    let log = events.lock().unwrap();
    assert_eq!(log.sent, 1);
    assert_eq!(log.reads, [10,10,10,12]);
}

#[test]
fn duplicate_window_titles_require_a_number_even_for_single_inputs() {
    let (mut s, seen) = listed_counter(&scratch("duplicate-title"));
    let other = Window { number: 2, window_id: 8, ..s.windows[0].clone() };
    s.windows.push(other);
    let out = s.act(&json!({"action":"click","window":"Counter","target":"Add one"}));
    assert_eq!(out["ok"], false, "{out}");
    assert_eq!(s.window("2").unwrap().window_id, 8);
    s.windows[1].title = "Counter Settings".into();
    s.windows[1].launched = false;
    assert_eq!(s.window("Counter").unwrap().window_id, 7, "exact name wins over a partial match");
    assert!(s.window("Count").is_err(), "ambiguous substring");
    assert!(seen.lock().unwrap().calls.is_empty());
}

#[test]
fn feedback_distinguishes_a_populated_field_and_a_rejected_step_number() {
    let root = scratch("input-feedback");
    let (mut s, seen) = session(&root, ALL, Default::default());
    assert_eq!(s.act(&json!({"action":"launch","command":"sleep 30"}))["ok"], true);
    seen.lock().unwrap().typed = "4".into();
    seen.lock().unwrap().append_input = true;
    let out = s.act(&json!({"action":"type","target":"[2]","text":"7"}));
    assert_eq!(seen.lock().unwrap().typed, "47");
    assert_eq!(out["field_matches_text"], false, "{out}");
    assert!(out["detail"].as_str().unwrap().contains("inserts"));
    let bad = s.act(&json!({"action":"sequence","steps":[{"action":"click","target":"[1]"}]}));
    assert_eq!(bad["ok"], false);
    assert!(bad["detail"].as_str().unwrap().contains("single action"));
    assert_eq!(seen.lock().unwrap().count, 0);
    seen.lock().unwrap().append_input = false;
    let clean = s.act(&json!({"action":"type","target":"[2]","text":"8"}));
    assert_eq!(clean["field_matches_text"], true);
    assert!(clean["detail"].is_null());
    seen.lock().unwrap().drop_input = true;
    let missing = s.act(&json!({"action":"type","target":"[2]","text":"9"}));
    assert!(missing["detail"].as_str().unwrap_or("").contains("no visible value"));
    assert!(missing["field_matches_text"].is_null());
    drop(s);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn nested_radio_uses_only_the_sole_unnamed_pressable_leaf() {
    let parent = r#"- [7] AXRadioButton "Choice \"B\"""#;
    let child = "  - [9] AXButton [actions=[press]]";
    let tree = format!("{parent}\n{child}\n- [12] AXButton \"Other\"");
    let shown = window_tree(&tree);
    let rows = controls(&shown, "snap");
    assert_eq!(pick_control(&rows, "Choice \"B\"").unwrap().token, "snap:9");
    assert!(pick_control(&rows, "[7]").is_err());
    assert_eq!(pick_control(&rows, "[9]").unwrap().role, "AXButton");
    assert_eq!(pick_control(&rows, "[12]").unwrap().label, "Other");
    for original in [
        format!("{parent} [actions=[press]]\n{child}"),
        format!("{parent} [enabled=false]\n{child}"),
        format!("{parent}\n{child}\n  - [10] AXButton [actions=[press]]"),
        format!("{parent}\n{child}\n    - AXStaticText = \"internal\""),
        format!("{parent}\n  - [9] AXButton \"Remove\" [actions=[press]]"),
        format!("{parent}\n  - [9] AXButton [enabled=false actions=[press]]"),
        format!("{parent}\n- [9] AXButton [actions=[press]]"),
        format!("- [7] AXGroup \"Choice\"\n{child}"),
    ] {
        assert_eq!(window_tree(&original), original);
    }
}

#[test]
fn repeated_reads_report_only_identical_controls_in_one_window() {
    let root = scratch("same-controls");
    let (mut s, seen) = session(&root, ALL, Default::default());
    assert_eq!(s.act(&json!({"action":"launch","command":"sleep 30"}))["ok"], true);
    let read = json!({"action":"read","window":"1"});
    let first = s.act(&read);
    assert!(first["unchanged_controls"].is_null());
    let again = s.act(&read);
    assert_eq!(again["unchanged_controls"], true);
    assert_eq!(again["controls"], first["controls"]);
    seen.lock().unwrap().typed = "new".into();
    assert!(s.act(&read)["unchanged_controls"].is_null());
    seen.lock().unwrap().unreadable_once = true;
    assert_eq!(s.act(&read)["ok"], false);
    assert!(s.act(&read)["unchanged_controls"].is_null());
    assert_eq!(s.act(&json!({"action":"click","target":"Add one"}))["ok"], true);
    assert!(s.act(&read)["unchanged_controls"].is_null());
    assert_eq!(seen.lock().unwrap().count, 1);
    drop(s);
    std::fs::remove_dir_all(&root).ok();
}
