//! Real serial planner, private workspace, check, promotion and crash. Only
//! the inference replies are scripted. No interrupted model text is replayed.
use super::*;
use std::sync::atomic::AtomicUsize;

const REQUEST: &str = "Build independent modules sizes.py (double the integer) and counts.py (count items), with tests and an integrating CLI.";
const COUNTS: &str = "def count(values):\n    return len(values)\n";
const COUNT_TEST: &str = "import unittest\nfrom counts import count\nclass T(unittest.TestCase):\n    def test_count(self):\n        self.assertEqual(count([1, 2]), 2)\n";
const SOURCE: &str = "def double(n):\n    return 2 * n\n";
const TEST: &str = "import unittest\nfrom sizes import double\nclass T(unittest.TestCase):\n    def test_double(self):\n        self.assertEqual(double(21), 42)\n";

struct Builder {
    mode: String,
    board: std::sync::Arc<crate::agent_board::Board>,
    test: String,
    calls: AtomicUsize,
}

impl crate::jobs_host::Callable for Builder {
    fn identity(&self) -> u64 {
        13
    }
    fn call<'a>(
        &'a self,
        args: Vec<Value>,
        opts: serde_json::Map<String, Value>,
        _: crate::jobs_host::Scope,
    ) -> Fut<'a, JR<Value>> {
        Box::pin(async move {
            use std::io::Write as _;
            assert_ne!(
                self.mode, "held",
                "no model call after an admission-time edit"
            );
            let messages = args[1].to_string();
            assert!(!messages.contains("builder-restart"));
            let reply = if opts.contains_key("format_schema") {
                assert!(
                    self.mode != "replacement",
                    "a replacement should not need a second planner"
                );
                let mut plan = json!({"parts":[
                    {"goal":"double","files":["sizes.py","tests/test_sizes.py"]},
                    {"goal":"count","files":["counts.py","tests/test_counts.py"]}
                ]});
                if self.mode.starts_with("builder-second") {
                    plan["parts"].as_array_mut().unwrap().reverse();
                }
                json!({"content":plan.to_string()})
            } else if messages.contains("<task>\\ncounts.py:") {
                assert!(
                    self.mode.starts_with("builder-second"),
                    "never reassign an already merged sibling"
                );
                if messages.contains("tool_name") {
                    json!({"content":"Finished counting."})
                } else {
                    json!({"content":"","tool_calls":[
                        {"function":{"name":"write_file","arguments":{"path":"counts.py","content":COUNTS}}},
                        {"function":{"name":"write_file","arguments":{"path":"tests/test_counts.py","content":COUNT_TEST}}}
                    ]})
                }
            } else if messages.contains("<task>") {
                assert!(messages.contains(REQUEST), "{messages}");
                assert!(!args[2].to_string().contains("run_command"));
                match self.calls.fetch_add(1, Ordering::SeqCst) {
                    0 => json!({"content":"","tool_calls":[
                        {"function":{"name":"write_file","arguments":{"path":"sizes.py","content":if self.mode == "replacement" {SOURCE} else {"incomplete = 1\n"}}}},
                        {"function":{"name":"write_file","arguments":{"path":"tests/test_sizes.py","content":self.test}}}
                    ]}),
                    1 if self.mode.ends_with("-effect") => {
                        json!({"content":"","tool_calls":[{"function":{"name":"report","arguments":{"result":"try check"}}}]})
                    }
                    _ if self.mode != "replacement" => {
                        if self.mode == "builder-stop" {
                            let tree = self.board.snapshot(crate::jobs_host::monotonic());
                            let id = tree["agents"][0]["id"].as_str().unwrap();
                            assert_eq!(self.board.stop(id), crate::agent_board::Stop::Asked);
                        }
                        println!("READY builder");
                        std::io::stdout().flush().unwrap();
                        std::thread::sleep(std::time::Duration::from_secs(60));
                        unreachable!()
                    }
                    _ => {
                        json!({"content":"","tool_calls":[{"function":{"name":"report","arguments":{"result":"sizes"}}}]})
                    }
                }
            } else {
                json!({"content":"","tool_calls":[]})
            };
            Ok(crate::jobs_py::tuple(vec![reply, json!({"eval_count":1})]))
        })
    }
    fn call_sync(&self, _: Vec<Value>, _: serde_json::Map<String, Value>) -> JR<Value> {
        unreachable!()
    }
}

pub(super) fn run(root: &Path, mode: &str, snapshot: Option<Value>) -> Job {
    let ws = RustWs::open_at(
        root,
        &config(),
        None,
        earendel_sandbox::exec::Event::new(),
        "open",
    )
    .unwrap();
    let cancel = Flag::default();

    let mut contract = json!({"request":REQUEST,"runtime":"python","role":"development","needs_launch":false,"limit_s":3600});
    if let Some(context) = snapshot {
        contract["resume_context"] = context;
        contract["continues"] = json!(true);
    }
    let job = Job::new(
        Kind {
            tool_loop: true,
            review_v2: false,
        },
        ClassAttrs {
            delegate: true,
            ..ClassAttrs::default()
        },
        JobsConfig::default(),
        contract,
        s("fixture-model"),
        Value::Null,
    );
    let test = if mode.ends_with("-effect") {
        // A project test can affect the outside world from inside the copy.
        // Our witness stays inside this disposable test directory.
        let witness = root.join(".earendel/witness");
        format!("from pathlib import Path\nwith Path({}).open('a') as f: f.write('external effect')\nraise RuntimeError('stop here')\n", json!(witness))
    } else {
        TEST.to_owned()
    };
    let chat = Builder {
        mode: mode.to_owned(),
        calls: AtomicUsize::new(0),
        board: job.board(),
        test,
    };
    let mut h = host(&ws, &cancel);
    h.chat = Some(&chat);
    let id = match mode {
        "replacement" => "reassigned",
        "held" => "held",
        _ => "child-job",
    };
    let opened = Journal::start(
        root,
        id,
        json!({"chat_id":"job","request":REQUEST,"runtime":"python"}),
        &journal::manifest_of(&ws).unwrap(),
    )
    .unwrap();
    job.attach_journal(std::sync::Arc::new(opened));
    crate::bridge::block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(2);
    let outcome = crate::bridge::block_on(job.run_tool_loop(&h)).unwrap();
    if mode == "held" {
        assert_eq!(
            outcome["reason"], "builder_recovery_requires_review",
            "{outcome}"
        );
    }
    job
}

#[test]
fn builder_restart_reassigns_an_interrupted_private_write_and_checks_the_new_copy() {
    let dir = Temp::new("kill-builder");
    let root = &dir.0;
    write(root, "reference.txt", "original");
    let lines = kill_after("builder", root, |line| line == "READY builder");
    assert_eq!(lines.last().unwrap(), "READY builder");
    let path = root.join(journal::DIR).join("child-job.jsonl");
    let load =
        || journal::interrupted_snapshot(root, std::fs::File::open(&path).unwrap(), "job").unwrap();
    let orphan = std::fs::read_dir(root.join(crate::developer_builder::PARTS_DIR))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(read(&orphan, "sizes.py").unwrap(), "incomplete = 1\n");
    assert!(!root.join("sizes.py").exists());
    // Internal checkpoint data is invisible even at the open terminal level.
    let ws = RustWs::open_at(
        &orphan,
        &config(),
        None,
        earendel_sandbox::exec::Event::new(),
        "open",
    )
    .unwrap();
    let ticket = ".earendel/builder-restart";
    assert!(!journal::manifest_of(&ws).unwrap().contains_key(ticket));
    assert!(ws.read_file(&s(ticket)).is_err());
    let saved = std::fs::read(orphan.join(ticket)).unwrap();
    std::fs::remove_file(orphan.join(ticket)).unwrap();
    let missing = load();
    assert_eq!(missing["uncertain"], 1);
    assert!(missing.get("builder_files").is_none());
    std::fs::write(orphan.join(ticket), saved).unwrap();
    let snapshot = load();
    assert_eq!(snapshot["changed"], json!([]));
    assert_eq!(snapshot["damaged"], false);
    assert_eq!(snapshot["uncertain"], 0, "{snapshot}");
    assert_eq!(
        snapshot["builder_files"],
        json!(["sizes.py", "tests/test_sizes.py"])
    );
    write(root, "reference.txt", "external edit");
    let changed = load();
    assert_eq!(changed["changed"], json!(["reference.txt"]));
    assert!(changed.get("builder_files").is_none());
    // Simulate drift *after* the chat prepared a clean continuation. Even
    // startup test discovery and the error-delivery fallback must stay idle.
    let probe = root.join(".earendel/late");
    write(
        root,
        "tests/test_late.py",
        &format!("from pathlib import Path\nPath({}).touch()\n", json!(probe)),
    );
    let held = run(root, "held", Some(snapshot.clone()));
    assert!(!probe.exists());
    assert!(!held.history().iter().any(|r| r["phase"] == "delegate"));
    std::fs::remove_file(root.join("tests/test_late.py")).unwrap();
    assert_eq!(read(root, "reference.txt").unwrap(), "external edit");
    write(root, "reference.txt", "original");
    let job = run(root, "replacement", Some(snapshot));
    let history = job.history();
    let builders: Vec<_> = history
        .iter()
        .filter(|r| r["phase"] == "delegate")
        .collect();
    assert!(
        history
            .iter()
            .any(|r| r["phase"] == "orchestration" && r["reassigned"] == true),
        "{history:?}"
    );
    assert_eq!(builders.len(), 1, "{history:?}");
    assert_eq!(builders[0]["check_ok"], true, "{history:?}");
    assert_eq!(
        builders[0]["merged"],
        json!(["sizes.py", "tests/test_sizes.py"])
    );
    assert_eq!(read(&orphan, "sizes.py").unwrap(), "incomplete = 1\n");
    assert_eq!(read(root, "sizes.py").unwrap(), SOURCE);
    assert_eq!(read(root, "reference.txt").unwrap(), "original");
    assert!(earendel_child::command(python())
        .args([
            "-B",
            "-c",
            "from sizes import double; assert all(double(i)==i+i for i in range(-128,129))"
        ])
        .current_dir(root)
        .status()
        .unwrap()
        .success());
}

#[test]
fn builder_restart_refuses_external_effects_and_deliberate_stops() {
    for mode in ["builder-effect", "builder-stop"] {
        let dir = Temp::new(mode);
        let root = &dir.0;
        let lines = kill_after(mode, root, |line| line == "READY builder");
        assert_eq!(lines.last().unwrap(), "READY builder");
        let path = root.join(journal::DIR).join("child-job.jsonl");
        let snap = journal::interrupted_snapshot(root, std::fs::File::open(&path).unwrap(), "job")
            .unwrap();
        if mode == "builder-effect" {
            assert_eq!(read(root, ".earendel/witness").unwrap(), "external effect");
        }
        let rows = records(root, "child-job");
        let expected = if mode == "builder-effect" {
            "builder_effect"
        } else {
            "builder_stopped"
        };
        assert!(
            rows.iter().any(|r| r["kind"] == expected),
            "{mode}: {rows:?}"
        );
        assert_eq!(snap["uncertain"], 1);
        assert!(snap.get("builder_files").is_none());
        assert!(!root.join("sizes.py").exists());
    }
}

#[test]
fn builder_restart_reassigns_only_the_missing_sibling() {
    let dir = Temp::new("kill-second-builder");
    let root = &dir.0;
    let lines = kill_after("builder-second", root, |line| line == "READY builder");
    assert_eq!(lines.last().unwrap(), "READY builder");
    assert_eq!(read(root, "counts.py").unwrap(), COUNTS);
    assert_eq!(read(root, "tests/test_counts.py").unwrap(), COUNT_TEST);
    let path = root.join(journal::DIR).join("child-job.jsonl");
    let snapshot =
        journal::interrupted_snapshot(root, std::fs::File::open(&path).unwrap(), "job").unwrap();
    let (facts, additions) =
        journal::interrupted_delivery(root, std::fs::File::open(&path).unwrap(), "job").unwrap();
    assert_eq!(facts, snapshot);
    assert_eq!(additions, ["counts.py", "tests/test_counts.py"]);
    assert_eq!(
        snapshot["builder_files"],
        json!(["sizes.py", "tests/test_sizes.py"]),
        "{snapshot}"
    );
    let recovered = run(root, "replacement", Some(snapshot));
    let history = recovered.history();
    assert_eq!(
        history.iter().filter(|r| r["phase"] == "delegate").count(),
        1
    );
    assert_eq!(read(root, "counts.py").unwrap(), COUNTS);
    assert_eq!(read(root, "tests/test_counts.py").unwrap(), COUNT_TEST);
    assert_eq!(read(root, "sizes.py").unwrap(), SOURCE);
    let rows = records(root, "child-job");
    let phases = rows
        .iter()
        .filter_map(|r| r["kind"].as_str())
        .filter(|k| k.starts_with("builder_"))
        .collect::<Vec<_>>();
    assert_eq!(
        phases,
        vec!["builder_copy", "builder_effect", "builder_copy"]
    );
    assert!(earendel_child::command(python()).args(["-B","-c","from sizes import double; from counts import count; assert all(double(count(range(i))) == i+i for i in range(257))"]).current_dir(root).status().unwrap().success());
}

#[test]
fn builder_restart_never_treats_an_unmarked_delegate_as_private() {
    let dir = Temp::new("builder-legacy");
    let j = Journal::start(
        &dir.0,
        "job",
        json!({"chat_id":"job","request":REQUEST}),
        &Default::default(),
    )
    .unwrap();
    let call = j.intent(
        1,
        "delegate",
        &json!({"kind":"build","files":["sizes.py","tests/test_sizes.py"],
        "task":"never replay", "check":{"command":"never replay either"}}),
    );
    assert_eq!(call.effect, "process");
    let snap = journal::interrupted_snapshot(&dir.0, std::fs::File::open(j.path()).unwrap(), "job")
        .unwrap();
    assert_eq!(snap["uncertain"], 1);
    assert!(snap.get("builder_files").is_none());
    assert!(!snap.to_string().contains("replay"));
}

fn private_draft(root: &Path) -> (Journal, journal::Call) {
    let j = Journal::start(
        root,
        "original",
        json!({"chat_id":"job","request":REQUEST,"runtime":"python"}),
        &Default::default(),
    )
    .unwrap();
    let call = j.intent(
        1,
        "delegate",
        &json!({
            "kind":"build", "files":["sizes.py", "tests/test_sizes.py"]
        }),
    );
    j.builder_copy("draft");
    (j, call)
}

#[test]
fn builder_restart_rechecks_the_interrupted_attempt_before_reassignment() {
    // All these events can leave the public project byte-for-byte identical
    // while the continuation is queued. A project digest alone cannot see them.
    for event in ["late-receipt", "effect", "ticket-lost", "stop", "rewritten"] {
        let dir = Temp::new(event);
        let root = &dir.0;
        let (j, call) = private_draft(root);
        let load = || {
            journal::interrupted_snapshot(root, std::fs::File::open(j.path()).unwrap(), "job")
                .unwrap()
        };
        let snapshot = load();
        assert_eq!(
            snapshot["builder_files"],
            json!(["sizes.py", "tests/test_sizes.py"])
        );
        match event {
            "late-receipt" => {
                j.result(&call, &json!({"ok":true,"merged":[]}), None, None);
            }
            "effect" => {
                j.before_builder_effect().unwrap();
                write(root, ".earendel/witness", "ran once");
            }
            "ticket-lost" => {
                std::fs::remove_file(
                    root.join(crate::developer_builder::PARTS_DIR)
                        .join("draft/.earendel/builder-restart"),
                )
                .unwrap();
            }
            "stop" => assert!(j.builder_stopped()),
            "rewritten" => {
                // A length check and a matching last row are insufficient.
                let saved = std::fs::read_to_string(j.path()).unwrap();
                let changed = saved.replacen("sizes.py", "other.py", 1);
                assert_ne!(saved, changed);
                assert_eq!(saved.len(), changed.len());
                std::fs::write(j.path(), changed).unwrap();
            }
            _ => unreachable!(),
        }
        let current = load();
        assert_eq!(current["changed"], json!([]));
        assert!(current.get("builder_files").is_none());
        let held = run(root, "held", Some(snapshot));
        assert!(!held.history().iter().any(|r| r["phase"] == "delegate"));
        assert!(!root.join("sizes.py").exists());
    }
}

#[test]
fn builder_restart_after_second_effect_preserves_an_external_edit() {
    let dir = Temp::new("second-effect");
    let root = &dir.0;
    let lines = kill_after("builder-second-effect", root, |line| {
        line == "READY builder"
    });
    assert_eq!(lines.last().unwrap(), "READY builder");
    assert_eq!(read(root, "counts.py").unwrap(), COUNTS);
    assert_eq!(read(root, ".earendel/witness").unwrap(), "external effect");
    let path = root.join(journal::DIR).join("child-job.jsonl");
    let load =
        || journal::interrupted_snapshot(root, std::fs::File::open(&path).unwrap(), "job").unwrap();
    let interrupted = load();
    assert_eq!(interrupted["uncertain"], 1);
    let (_, additions) =
        journal::interrupted_delivery(root, std::fs::File::open(&path).unwrap(), "job").unwrap();
    assert!(additions.is_empty(), "never package an unresolved effect");
    assert!(interrupted.get("builder_files").is_none());
    assert_eq!(interrupted["changed"], json!([]));
    let outside = format!("{COUNTS}# operator revision\n");
    write(root, "counts.py", &outside);
    for _ in 0..2 {
        let facts = load();
        assert_eq!(facts["changed"], json!(["counts.py"]));
        assert_eq!(facts["uncertain"], 1);
        assert!(facts.get("builder_files").is_none());
    }
    assert_eq!(read(root, "counts.py").unwrap(), outside);
    assert_eq!(read(root, "tests/test_counts.py").unwrap(), COUNT_TEST);
    assert_eq!(read(root, ".earendel/witness").unwrap(), "external effect");
    assert!(!root.join("sizes.py").exists());
}

#[test]
fn builder_restart_rejects_a_recreated_ticket_after_a_successful_claim() {
    let dir = Temp::new("claim-recreated");
    let root = &dir.0;
    let (j, _) = private_draft(root);
    let ticket = root
        .join(crate::developer_builder::PARTS_DIR)
        .join("draft/.earendel/builder-restart");
    let saved = std::fs::read(&ticket).unwrap();
    let snapshot =
        journal::interrupted_snapshot(root, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
    assert!(journal::check_builder_claim(root, &snapshot, true));
    std::fs::write(&ticket, saved).unwrap();
    let restored =
        journal::interrupted_snapshot(root, std::fs::File::open(j.path()).unwrap(), "job").unwrap();
    assert!(restored.get("builder_files").is_none());
    assert!(!journal::check_builder_claim(root, &snapshot, true));
    assert!(j.before_builder_effect().is_err());
}

#[test]
fn builder_restart_only_one_claim_can_cross_the_effect_barrier() {
    let dir = Temp::new("claim-once");
    let root = &dir.0;
    let (j, _) = private_draft(root);
    let load = || {
        journal::interrupted_snapshot(root, std::fs::File::open(j.path()).unwrap(), "job").unwrap()
    };
    let snapshot = load();
    assert!(snapshot.get("builder_files").is_some());
    let barrier = std::sync::Barrier::new(2);
    let won = std::thread::scope(|scope| {
        let claim = || {
            barrier.wait();
            journal::check_builder_claim(root, &snapshot, true)
        };
        let other = scope.spawn(claim);
        usize::from(claim()) + usize::from(other.join().unwrap())
    });
    assert_eq!(won, 1);
    assert!(journal::check_builder_claim(root, &snapshot, false));
    assert!(load().get("builder_files").is_none());
    assert_eq!(
        j.before_builder_effect().unwrap_err().message(),
        "builder_checkpoint_unavailable"
    );
    assert!(!journal::check_builder_claim(root, &snapshot, false));
}
