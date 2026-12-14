use super::fake::*;
use super::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

const ALL: Grants = Grants { accessibility: true, screen_recording: true };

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
