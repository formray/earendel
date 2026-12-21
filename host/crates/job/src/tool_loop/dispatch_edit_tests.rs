use super::*;
use crate::bridge::block_on;
use crate::developer_job::{ClassAttrs, Kind};
use crate::job_runner::{PortTransport, RunnerCancel, RustWs};

#[test]
fn copied_neighbour_is_refused_before_writing_and_can_be_confirmed() {
    let root = std::env::temp_dir().join(format!("earendel-boundary-{}", crate::journal::new_job_id()));
    std::fs::create_dir(&root).unwrap();
    let config = earendel_sandbox::HostConfig { python: "python3".into(), support_dir: None };
    let ws = RustWs::open(&root, &config, None, earendel_sandbox::exec::Event::new()).unwrap();
    let host = Host {
        workspace: &ws, cancel: &RunnerCancel(earendel_sandbox::exec::Event::new()), transport: &PortTransport::new(0),
        generator: None, reviewer: None, chat: None, notify: None, briefer: None, progress_observer: None,
        live_sink: None, vision: None, review_v2_generate: None, overrides: HashMap::new(), connectors: None,
        engine_probe: None, thinking_supported: None, chat_turn_module: None, chat_turn_default: None, web: None, today: None,
    };
    let contract = json!({"request":"Update the display.", "runtime":"python", "role":"development", "needs_launch":false, "limit_s":3600});
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), dj::JobsConfig::default(), contract, s("fixture"), Value::Null);
    block_on(job.init(&host, Value::Null)).unwrap();
    job.init_tool_loop(12);
    let call = |tool, args, turn| block_on(job.call_tool(&host, tool, &args, turn)).unwrap().0.unwrap();
    let initial = "screen.clear()\nscreen.refresh()\n";
    let written = call("write_file", json!({"path":"view.py", "content":initial}), 1);
    assert_eq!(written["ok"], true, "{written}");
    let edit = |old, new, turn| call("apply_edit", json!({"path":"view.py", "old":old, "new":new}), turn);
    let refused = edit("screen.clear()", "screen.reset()\nscreen.refresh()", 2);
    let after_refusal = std::fs::read_to_string(root.join("view.py")).unwrap();
    let intentional = "screen.reset()\nscreen.refresh()\nscreen.refresh()\n";
    let confirmed = edit(initial, intentional, 3);
    let actual = std::fs::read_to_string(root.join("view.py")).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(refused["reason"], "edit_duplicate_context", "{refused}");
    assert_eq!(refused["ok"], false);
    assert_eq!(after_refusal, initial);
    assert_eq!(confirmed["ok"], true, "{confirmed}");
    assert_eq!(actual, intentional);
}

#[test]
fn exact_neighbours_on_either_edge_include_indentation_and_crlf() {
    let source = "    setup()\r\n    transform()\r\n    bits |= mask";
    assert_eq!(duplicated_neighbour("codec.py", source, "transform()", "decode()\r\n    bits |= mask"), Some("    bits |= mask"));
    assert_eq!(duplicated_neighbour("codec.py", source, "    transform()\r\n", "    decode()\r\n    bits |= mask\r\n"), Some("    bits |= mask"));
    assert_eq!(duplicated_neighbour("codec.py", source, "    transform()", "    setup()\r\n    decode()"), Some("    setup()"));
    let hit = crate::tolerant_edit::locate(source, "transform()  ", "decode()\nbits |= mask").unwrap();
    assert_eq!(duplicated_neighbour("codec.py", source, &hit.old, &hit.new), Some("    bits |= mask"));
}

#[test]
fn no_confirmation_for_fragments_data_or_existing_context() {
    let check = |path: &str, text: &str, old: &str, new: &str| assert_eq!(duplicated_neighbour(path, text, old, new), None, "{text:?} {new:?}");
    check("notes.md", "go\nsync()", "go", "go\nsync()");
    check("ui.py", "go\n  sync()", "go", "go\nsync()");
    check("ui.py", "go\nsync() ", "go", "go\nsync()");
    check("ui.py", "go\nsync()", "go", "go\nsync()\n");
    check("ui.py", "go\nsync()", "go", "go\nsync");
    check("ui.py", "go\nsync()\nsync()", "go\nsync()", "go\nlog()\nsync()");
    check("ui.py", "go\nsync()\ngo", "go", "stop\nsync()");
    check("ui.py", "go\nsync()", "", "stop\nsync()");
    check("ui.py", "go\nsync()", "go", "stop\nsync()\nlog()");
    for line in ["", "}", "];", "});", "# f()", "    // x = y", "    run(),", "    /* log() */"] {
        check("app.ts", &format!("old\n{line}\n"), "old", &format!("new\n{line}"));
    }
    for open in ["content = \"\"\"", "/*", "const value = `"] {
        check("app.ts", &format!("{open}\nold\nrefresh()\n"), "old", "new\nrefresh()");
    }
}
