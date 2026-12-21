//! The preferences the shell and the host read without the page that set them (contract 1.21.0,
//! 6b's B.4 list): today's UserDefaults names and defaults, a bad value refused whole, the change on
//! the app stream, and the terminal taking its variables and its folder from here. Since 1.24.0 the
//! look and the window's layout too (6b's table of the keys the page kept only in the browser).

#![recursion_limit = "256"]

mod common;

use common::*;
use earendel_chat::Config;
use serde_json::{json, Value};
use std::time::Duration;

fn defaults() -> Value {
    json!({
        "notifyWhenArcFinishes": true,
        "EarendelNotify.approval": false,
        "EarendelNotify.needsAnswer": false,
        "EarendelNotify.replyReady": true,
        "EarendelNotify.failed": true,
        "EarendelNotify.background": true,
        "keepMacAwakeWhileArcWorks": true,
        "EarendelShortcuts": {},
        "EarendelAutoArchiveDays": 0,
        "EarendelWorkFolder": "",
        "EarendelRepoRoots": [],
        "EarendelRepoExcludes": ["node_modules", ".build", "build", "target", "Library", ".Trash"],
        "EarendelVoiceDictation": true,
        "EarendelVoiceLanguage": "auto",
        "EarendelVoiceMaxSeconds": 0,
        "EarendelTerminalEnv": "",
        // The look and the window (1.24.0, 6b's table): what the page kept only in the browser.
        "EarendelLanguage": "system",
        "EarendelPersonAvatar": "initials",
        "EarendelPersonInitials": "",
        "EarendelArcAvatar": "circle",
        "EarendelSetupSky": "nebulosa",
        "EarendelTheme": "earendel",
        "EarendelAccent": "earendel",
        "EarendelCustomAccent": "#7C5CFC",
        "EarendelHighContrast": false,
        "EarendelInterfaceFont": "system",
        // 110% unless the person chose a scale (founder, 2026-12-04).
        "EarendelInterfaceScale": 110,
        "EarendelChatTextSize": 100,
        "EarendelLineSpacing": "normal",
        "EarendelCodeFont": "sfMono",
        "EarendelCodeSize": 14,
        "EarendelDensity": "comfortable",
        "EarendelComposerStyle": "claude",
        "EarendelChatWidth": "medium",
        "EarendelTranscriptView": "reasoning",
        "EarendelReasoningOpen": false,
        "EarendelDiffView": "open",
        "EarendelReduceMotion": false,
        "EarendelViewMode": "simple",
        "EarendelTerminalFont": "JetBrainsMono Nerd Font Mono",
        "EarendelRightColumn": false,
        "EarendelWebSidebar": false,
        "EarendelSessionsHidden": false,
        "EarendelSidebarWidth": 260.0,
        "EarendelPanelWidth": 320.0,
        "EarendelTerminalHeight": 220.0,
        // By project unless the person chose dates (1.60.0, the sidebar's projects).
        "EarendelSessionGrouping": "project",
        "EarendelSessionOrder": "recent",
        "EarendelSessionState": "all",
        "EarendelSessionArchived": false,
        "EarendelTerminalBottom": false,
        "EarendelTerminalShown": true,
        "EarendelSessionTabs": [],
        "EarendelSessionSelected": 0,
        "EarendelPanelTabs": [],
        "EarendelPanelSelected": "",
        "EarendelQuickEntryEnabled": true,
        "EarendelQuickEntryShortcut": "",
        "EarendelAddedModels": [],
        "EarendelChatGPTPlanWelcomed": false,
        // The sidebar's projects (1.60.0).
        "EarendelProjectOrder": [],
        "EarendelProjectNames": {},
        "EarendelProjectsFolded": [],
        "EarendelProjectsShowAll": false
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_mac_reads_todays_defaults() {
    let (svc, _) = service("prefs-defaults");
    let (status, prefs) = call(&svc, "GET", "/preferences", Value::Null).await;
    assert_eq!(status, 200, "{prefs}");
    assert_eq!(prefs, defaults());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_keeps_the_rest_is_kept_and_reaches_every_window() {
    let (svc, _) = service("prefs-change");
    let mut app = Stream::open(&svc, "/stream").await;
    app.next().await.unwrap();

    let change = json!({
        "EarendelNotify.approval": true,
        "EarendelShortcuts": {"newSession": "command+shift+45", "quit": ""},
        "EarendelAutoArchiveDays": 30,
        "EarendelWorkFolder": "/Users/ada/Work",
        "EarendelRepoRoots": ["/Volumes/Code", "/Users/ada/Code"],
        "EarendelRepoExcludes": ["vendor", "node_modules"],
        "EarendelVoiceLanguage": "it",
        "EarendelVoiceMaxSeconds": 120,
        "EarendelTerminalEnv": "JAVA_HOME=/opt/java\n# a note\n\nLANGUAGE=it"
    });
    let (status, prefs) = call(&svc, "PATCH", "/preferences", change.clone()).await;
    assert_eq!(status, 200, "{prefs}");
    let mut expected = defaults();
    for (k, v) in change.as_object().unwrap() {
        expected[k] = v.clone();
    }
    assert_eq!(prefs, expected, "lists keep their order, the rest stays");

    let event = app.until(|f| f.1 == "preferences.updated").await;
    assert_eq!(event.last().unwrap().2["data"], expected, "the whole preferences on the app stream");

    // The shortcuts are replaced whole: a missing id is the default again.
    let (_, prefs) = call(&svc, "PATCH", "/preferences", json!({"EarendelShortcuts": {"settings": "control+option+43"}})).await;
    assert_eq!(prefs["EarendelShortcuts"], json!({"settings": "control+option+43"}));
    let (_, again) = call(&svc, "GET", "/preferences", Value::Null).await;
    assert_eq!(again, prefs, "saved");
    assert_eq!(again["EarendelAutoArchiveDays"], 30);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_look_and_the_window_are_kept_with_the_rest() {
    let (svc, _) = service("prefs-look");
    let mut app = Stream::open(&svc, "/stream").await;
    app.next().await.unwrap();

    let change = json!({
        "EarendelLanguage": "it",
        "EarendelPersonAvatar": "image",
        "EarendelPersonInitials": "GA",
        "EarendelArcAvatar": "particles",
        "EarendelSetupSky": "polvere",
        "EarendelTheme": "tokyonight",
        "EarendelAccent": "plum",
        "EarendelInterfaceFont": "charter",
        "EarendelInterfaceScale": 125,
        "EarendelChatTextSize": 115,
        "EarendelLineSpacing": "airy",
        "EarendelCodeFont": "menlo",
        "EarendelCodeSize": 16,
        "EarendelDensity": "compact",
        "EarendelComposerStyle": "codex",
        "EarendelChatWidth": "full",
        "EarendelTranscriptView": "detailed",
        "EarendelReasoningOpen": true,
        "EarendelDiffView": "hidden",
        "EarendelReduceMotion": true,
        "EarendelViewMode": "advanced",
        "EarendelTerminalFont": "Menlo",
        "EarendelRightColumn": true,
        "EarendelWebSidebar": true,
        "EarendelSessionsHidden": true,
        "EarendelSidebarWidth": 300.5,
        "EarendelPanelWidth": 500.0,
        "EarendelTerminalHeight": 400.0,
        "EarendelSessionGrouping": "date",
        "EarendelSessionOrder": "title",
        "EarendelSessionState": "attention",
        "EarendelSessionArchived": true,
        "EarendelTerminalBottom": true,
        "EarendelTerminalShown": false,
        "EarendelSessionTabs": ["conv-b", "", "conv-a"],
        "EarendelSessionSelected": 2,
        "EarendelPanelTabs": ["terminal", "files", "changes"],
        "EarendelPanelSelected": "files",
        "EarendelQuickEntryEnabled": false,
        "EarendelQuickEntryShortcut": "control+option+49",
        "EarendelAddedModels": ["/Volumes/Models/a.gguf", "/Users/ada/b.gguf"],
        "EarendelChatGPTPlanWelcomed": true
    });
    let (status, prefs) = call(&svc, "PATCH", "/preferences", change.clone()).await;
    assert_eq!(status, 200, "{prefs}");
    let mut expected = defaults();
    for (k, v) in change.as_object().unwrap() {
        expected[k] = v.clone();
    }
    assert_eq!(prefs, expected, "every key kept as given, lists in their order");
    let event = app.until(|f| f.1 == "preferences.updated").await;
    assert_eq!(event.last().unwrap().2["data"], expected, "the whole preferences on the app stream");
    let (_, again) = call(&svc, "GET", "/preferences", Value::Null).await;
    assert_eq!(again, expected, "saved");

    // A size outside its range is brought inside, as today's app does (PaneWidths in Workspace.swift).
    let (status, prefs) =
        call(&svc, "PATCH", "/preferences", json!({"EarendelSidebarWidth": 100, "EarendelPanelWidth": 9000, "EarendelTerminalHeight": 10})).await;
    assert_eq!(status, 200, "{prefs}");
    assert_eq!(
        (&prefs["EarendelSidebarWidth"], &prefs["EarendelPanelWidth"], &prefs["EarendelTerminalHeight"]),
        (&json!(200.0), &json!(760.0), &json!(120.0))
    );
    // An empty Quick Entry shortcut is the default again (⌃⌥Space).
    let (status, prefs) = call(&svc, "PATCH", "/preferences", json!({"EarendelQuickEntryShortcut": ""})).await;
    assert_eq!((status, &prefs["EarendelQuickEntryShortcut"]), (200, &json!("")));
}

/// What today's app does with a value before saving it: the initials as `Avatars.swift` keeps them
/// (letters and digits, upper case, at most two), the panel tabs without repeats (`ChatPanelHost`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn initials_and_panel_tabs_are_kept_as_the_app_keeps_them() {
    let (svc, _) = service("prefs-as-swift");
    for (given, kept) in [("g. a.", "GA"), ("ada lovelace", "AD"), ("é", "É"), ("", "")] {
        let (status, prefs) = call(&svc, "PATCH", "/preferences", json!({"EarendelPersonInitials": given})).await;
        assert_eq!((status, &prefs["EarendelPersonInitials"]), (200, &json!(kept)), "{given:?}");
    }
    let (status, prefs) = call(&svc, "PATCH", "/preferences", json!({"EarendelPanelTabs": ["files", "terminal", "files", "changes", "terminal"]})).await;
    assert_eq!((status, &prefs["EarendelPanelTabs"]), (200, &json!(["files", "terminal", "changes"])), "the first of each, in order");
}

#[test]
fn preferences_saved_before_the_look_keys_read_with_their_defaults() {
    let saved: earendel_chat::model::Preferences = serde_json::from_str(r#"{"EarendelVoiceLanguage": "it", "EarendelAutoArchiveDays": 30}"#).unwrap();
    let mut expected = defaults();
    expected["EarendelVoiceLanguage"] = json!("it");
    expected["EarendelAutoArchiveDays"] = json!(30);
    assert_eq!(serde_json::to_value(saved).unwrap(), expected);
}

/// The sidebar's projects (1.60.0): their order, the names the person gave them, the folded
/// sections and «show all chats», kept as given; the names are replaced whole, bounded in UTF-16 units as the page checks.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_sidebars_projects_are_kept_with_the_rest() {
    let (svc, _) = service("prefs-projects");
    let long_name = "è".repeat(64);
    let change = json!({
        "EarendelProjectOrder": ["chat/gioco-di-carte-ab12cd", "progetto-0123456789ab", "owner/routine-1"],
        "EarendelProjectNames": {"chat/gioco-di-carte-ab12cd": "Gioco di carte", "progetto-0123456789ab": long_name},
        "EarendelProjectsFolded": ["progetto-0123456789ab"],
        "EarendelProjectsShowAll": true
    });
    let (status, prefs) = call(&svc, "PATCH", "/preferences", change.clone()).await;
    assert_eq!(status, 200, "{prefs}");
    let mut expected = defaults();
    for (k, v) in change.as_object().unwrap() {
        expected[k] = v.clone();
    }
    assert_eq!(prefs, expected, "kept as given, lists in their order");
    let (_, prefs) = call(&svc, "PATCH", "/preferences", json!({"EarendelProjectNames": {"owner/routine-1": "Ogni mattina"}})).await;
    assert_eq!(prefs["EarendelProjectNames"], json!({"owner/routine-1": "Ogni mattina"}), "replaced whole");
    assert_eq!(prefs["EarendelProjectOrder"], expected["EarendelProjectOrder"], "the rest stays");
    let (_, again) = call(&svc, "GET", "/preferences", Value::Null).await;
    assert_eq!(again, prefs, "saved");
}

/// The default grouping became «project» (1.60.0). Preferences are read with serde's defaults for
/// the keys a saved row lacks (`store::preferences`), so a row saved without the key reads the new
/// default; a row that holds «date» (any row saved by a PATCH before 1.60.0: the whole struct is
/// written) keeps it, as a choice.
#[test]
fn a_saved_row_without_the_grouping_reads_by_project_and_a_saved_date_stays() {
    let without: earendel_chat::model::Preferences = serde_json::from_str(r#"{"EarendelTheme": "nord"}"#).unwrap();
    assert_eq!(without.session_grouping, "project");
    let dated: earendel_chat::model::Preferences = serde_json::from_str(r#"{"EarendelSessionGrouping": "date"}"#).unwrap();
    assert_eq!(dated.session_grouping, "date");
}

/// Option B (Giuseppe, 2026-12-10): a store saved before 1.60.0 holds «date» only because a
/// PATCH wrote the defaults; the upgrade turns it into «project» once, the rest of the row kept.
/// A later choice of «date» is the person's: reopening never changes it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_saved_date_becomes_project_once_and_a_later_date_stays() {
    let state = temp_dir("prefs-grouping-once");
    let open = || earendel_chat::ChatService::open(&state, Config::default(), std::sync::Arc::new(Scripted { release: Default::default() })).unwrap();
    let svc = open();
    // The row as a 1.59 host saved it, schema version 10.
    svc.store()
        .conn()
        .execute_batch(r#"INSERT OR REPLACE INTO settings (key, value) VALUES ('preferences', '{"EarendelSessionGrouping": "date", "EarendelTheme": "nord"}'); PRAGMA user_version = 10;"#)
        .unwrap();
    drop(svc);
    let svc = open();
    let (_, prefs) = call(&svc, "GET", "/preferences", Value::Null).await;
    assert_eq!((&prefs["EarendelSessionGrouping"], &prefs["EarendelTheme"]), (&json!("project"), &json!("nord")), "{prefs}");
    let (status, after) = call(&svc, "PATCH", "/preferences", json!({"EarendelSessionGrouping": "date"})).await;
    assert_eq!(status, 200, "{after}");
    drop(svc);
    let svc = open();
    let (_, prefs) = call(&svc, "GET", "/preferences", Value::Null).await;
    assert_eq!(prefs["EarendelSessionGrouping"], json!("date"), "the person's later choice stays: {prefs}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_list_orders_by_creation_too() {
    // Hermes' Ordering › Created (the sidebar, 2026-12-10).
    let (svc, _) = service("prefs-created");
    let (status, prefs) = call(&svc, "PATCH", "/preferences", json!({"EarendelSessionOrder": "created"})).await;
    assert_eq!(status, 200, "{prefs}");
    assert_eq!(prefs["EarendelSessionOrder"], "created");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bad_value_is_refused_and_nothing_of_the_change_is_saved() {
    let (svc, _) = service("prefs-bad");
    let bad = [
        json!({"EarendelAutoArchiveDays": 5}),
        json!({"EarendelAutoArchiveDays": "30"}),
        json!({"EarendelVoiceLanguage": "fr"}),
        json!({"EarendelVoiceMaxSeconds": 45}),
        json!({"EarendelWorkFolder": "Work"}),
        json!({"EarendelRepoRoots": ["/ok", "relative"]}),
        json!({"EarendelRepoExcludes": ["a/b"]}),
        json!({"EarendelRepoExcludes": [""]}),
        json!({"EarendelShortcuts": {"quit": "cmd+12"}}),
        json!({"EarendelShortcuts": {"quit": "command+200"}}),
        json!({"EarendelShortcuts": {"": "command+12"}}),
        json!({"notifyWhenArcFinishes": "yes"}),
        json!({"EarendelNoSuchKey": "system"}),
        json!({"settingsLastSection": "general"}),
        json!({"EarendelLanguage": "fr"}),
        json!({"EarendelTheme": "neon"}),
        json!({"EarendelAccent": ""}),
        json!({"EarendelInterfaceScale": 105}),
        json!({"EarendelInterfaceScale": "100"}),
        json!({"EarendelChatTextSize": 200}),
        json!({"EarendelCodeSize": 11}),
        json!({"EarendelLineSpacing": "double"}),
        json!({"EarendelDensity": "cozy"}),
        json!({"EarendelComposerStyle": "other"}),
        json!({"EarendelChatWidth": "wide"}),
        json!({"EarendelTranscriptView": "all"}),
        json!({"EarendelDiffView": "shown"}),
        json!({"EarendelViewMode": "expert"}),
        json!({"EarendelPersonAvatar": "photo"}),
        json!({"EarendelArcAvatar": "square"}),
        json!({"EarendelSetupSky": "aurora"}),
        json!({"EarendelTerminalFont": "Menlo\n"}),
        json!({"EarendelTerminalFont": "Me\tnlo"}),
        json!({"EarendelReduceMotion": 1}),
        json!({"EarendelSidebarWidth": "260"}),
        json!({"EarendelSessionGrouping": "size"}),
        json!({"EarendelSessionOrder": "oldest"}),
        json!({"EarendelSessionState": "busy"}),
        json!({"EarendelSessionSelected": -1}),
        json!({"EarendelSessionSelected": 1.5}),
        json!({"EarendelPanelSelected": "notes"}),
        json!({"EarendelPanelTabs": ["files", "notes"]}),
        json!({"EarendelQuickEntryShortcut": "control+option+space"}),
        json!({"EarendelAddedModels": ["model.gguf"]}),
        json!({"EarendelPersonInitials": "x".repeat(1001)}),
        json!({"EarendelTerminalFont": "x".repeat(1001)}),
        json!({"EarendelSessionTabs": vec![""; 201]}),
        json!({"EarendelTerminalEnv": "PATH=/tmp"}),
        json!({"EarendelTerminalEnv": "EARENDEL_X=1"}),
        json!({"EarendelTerminalEnv": "API_KEY=x"}),
        json!({"EarendelTerminalEnv": "DYLD_INSERT_LIBRARIES=/tmp/x.dylib"}),
        json!({"EarendelTerminalEnv": "NODE_OPTIONS=--require x"}),
        json!({"EarendelTerminalEnv": "EDITOR=/tmp/x"}),
        json!({"EarendelTerminalEnv": "1BAD=y"}),
        json!({"EarendelTerminalEnv": "no equals sign"}),
        json!({"EarendelProjectOrder": vec!["p"; 201]}),
        json!({"EarendelProjectOrder": "chat/a"}),
        json!({"EarendelProjectOrder": ["x".repeat(4097)]}),
        json!({"EarendelProjectsFolded": vec!["p"; 201]}),
        json!({"EarendelProjectsFolded": [1]}),
        json!({"EarendelProjectNames": {"chat/a": "x".repeat(65)}}),
        json!({"EarendelProjectNames": {"x".repeat(65): "A"}}),
        json!({"EarendelProjectNames": {"": "A"}}),
        json!({"EarendelProjectNames": {"chat/a": 3}}),
        json!({"EarendelProjectNames": ["chat/a"]}),
        json!({"EarendelProjectsShowAll": 1}),
    ];
    for body in bad {
        let mut with_good = body.clone();
        with_good["EarendelVoiceDictation"] = json!(false);
        let (status, reply) = call(&svc, "PATCH", "/preferences", with_good).await;
        assert_eq!(status, 400, "{body} -> {reply}");
        assert_eq!(reply["error"]["code"], "invalid", "{reply}");
    }
    let (_, prefs) = call(&svc, "GET", "/preferences", Value::Null).await;
    assert_eq!(prefs, defaults(), "a refused change saves none of its keys");
}

fn decode(b64: &str) -> Vec<u8> {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in b64.bytes().filter(|c| *c != b'=') {
        acc = (acc << 6) | T.iter().position(|t| *t == c).unwrap() as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

async fn shell_says(svc: &earendel_chat::ChatService, id: &str, line: &str, needle: &str) -> String {
    let mut out = Stream::open(svc, &format!("/terminals/{id}/stream")).await;
    call(svc, "POST", &format!("/terminals/{id}/input"), json!({"data": line})).await;
    let mut text = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < deadline && !text.contains(needle) {
        let Ok(Some(frame)) = tokio::time::timeout(Duration::from_secs(10), out.next()).await else { break };
        if frame.1 == "output" {
            text.push_str(&String::from_utf8_lossy(&decode(frame.2["data"].as_str().unwrap())));
        }
    }
    text
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_terminal_takes_its_variables_and_its_folder_from_the_preferences() {
    let (svc, _) = service_with("prefs-terminal", Config { shell: Some("/bin/sh".into()), ..Config::default() });
    let work = temp_dir("prefs-terminal-work");
    let change = json!({"EarendelWorkFolder": work.to_str().unwrap(), "EarendelTerminalEnv": "JAVA_HOME=/opt/java\n# note\nWHO=prefs"});
    assert_eq!(call(&svc, "PATCH", "/preferences", change).await.0, 200);

    // No project and no folder asked: the work folder; the variables from the preferences.
    let (status, t) = call(&svc, "POST", "/terminals", json!({})).await;
    assert_eq!(status, 201, "{t}");
    assert_eq!(t["cwd"].as_str(), Some(work.to_str().unwrap()));
    let id = t["id"].as_str().unwrap().to_string();
    let text = shell_says(&svc, &id, "echo got-$JAVA_HOME-$WHO\n", "got-/opt/java-prefs\r\n").await;
    assert!(text.contains("got-/opt/java-prefs"), "{text}");

    // A folder asked for wins over the work folder; a variable the client sends wins over the preference.
    let asked = temp_dir("prefs-terminal-asked");
    let (_, t) = call(&svc, "POST", "/terminals", json!({"cwd": asked.to_str().unwrap(), "env": {"WHO": "client"}})).await;
    assert_eq!(t["cwd"].as_str(), Some(asked.to_str().unwrap()));
    let id = t["id"].as_str().unwrap().to_string();
    let text = shell_says(&svc, &id, "echo got-$JAVA_HOME-$WHO\n", "got-/opt/java-client\r\n").await;
    assert!(text.contains("got-/opt/java-client"), "{text}");

    // A work folder that is gone: the home folder, as today.
    std::fs::remove_dir(&work).unwrap();
    let (status, t) = call(&svc, "POST", "/terminals", json!({})).await;
    assert_eq!(status, 201, "{t}");
    assert_ne!(t["cwd"].as_str(), Some(work.to_str().unwrap()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_list_groups_by_status_too() {
    // Hermes' Grouping › Status (the sidebar, 2026-12-10).
    let (svc, _) = service("prefs-status");
    let (status, prefs) = call(&svc, "PATCH", "/preferences", json!({"EarendelSessionGrouping": "status"})).await;
    assert_eq!(status, 200, "{prefs}");
    assert_eq!(prefs["EarendelSessionGrouping"], "status");
}

#[tokio::test]
async fn palettes_contrast_and_custom_accent_are_independent() {
    let (svc, _) = service("custom-appearance");
    for theme in ["helix", "caldera"] {
        let (status, prefs) = call(&svc, "PATCH", "/preferences", json!({
            "EarendelTheme": theme, "EarendelHighContrast": true,
            "EarendelAccent": "custom", "EarendelCustomAccent": "#eA30b1"
        })).await;
        assert_eq!(status, 200, "{prefs}");
        assert_eq!(prefs["EarendelTheme"], theme);
        assert_eq!(prefs["EarendelAccent"], "custom");
        assert_eq!(prefs["EarendelCustomAccent"], "#eA30b1");
        assert_eq!(prefs["EarendelHighContrast"], true);
    }
    let (_, saved) = call(&svc, "PATCH", "/preferences", json!({
        "EarendelAccent":"plum", "EarendelHighContrast":false
    })).await;
    assert_eq!(saved["EarendelCustomAccent"], "#eA30b1");
    assert_eq!(saved["EarendelHighContrast"], false);
    for invalid in ["#fff", "aabbcc", "#FF000000", "#12345g", " #abc123", "#000;{}","＃12345"] {
        let (status, _) = call(&svc, "PATCH", "/preferences", json!({
            "EarendelTheme":"carta", "EarendelCustomAccent":invalid
        })).await;
        assert!((400..500).contains(&status), "{invalid}");
    }
    assert_eq!(call(&svc, "GET", "/preferences", Value::Null).await.1, saved);
}
