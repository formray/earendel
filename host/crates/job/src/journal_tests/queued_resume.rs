//! Recover a real interrupted read-only delegate after a queueing delay.
use super::*;
use std::sync::atomic::AtomicUsize;

struct Resumed(AtomicUsize);

impl crate::jobs_host::Callable for Resumed {
    fn identity(&self) -> u64 {
        37
    }
    fn call<'a>(
        &'a self,
        _: Vec<Value>,
        _: serde_json::Map<String, Value>,
        _: crate::jobs_host::Scope,
    ) -> Fut<'a, JR<Value>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {
            Ok(crate::jobs_py::tuple(vec![
                json!({"content":"I inspected the code."}),
                json!({"eval_count": 1}),
            ]))
        })
    }
    fn call_sync(&self, _: Vec<Value>, _: serde_json::Map<String, Value>) -> JR<Value> {
        unreachable!()
    }
}

fn interrupted(root: &Path) -> Value {
    write(root, "main.py", "constant = 15");
    let lines = kill_after("explore", root, |s| s == "READY explore");
    assert_eq!(lines.last().unwrap(), "READY explore");
    let path = root.join(journal::DIR).join("child-job.jsonl");
    let (_, additions) =
        journal::interrupted_delivery(root, std::fs::File::open(&path).unwrap(), "job").unwrap();
    assert!(additions.is_empty(), "the original main.py belongs to the project");
    let facts =
        journal::interrupted_snapshot(root, std::fs::File::open(path).unwrap(), "job").unwrap();
    assert_eq!(facts["changed"], json!([]));
    assert_eq!(facts["uncertain"], 0);
    assert_eq!(facts["interrupted_explorations"], 1);
    facts
}

fn resume(root: &Path, facts: Value) -> (Value, usize) {
    let ws = RustWs::open(root, &config(), None, earendel_sandbox::exec::Event::new()).unwrap();
    let cancel = Flag::default();
    let model = Resumed(AtomicUsize::new(0));
    let mut h = host(&ws, &cancel);
    h.chat = Some(&model);
    let job = Job::new(
        Kind {
            tool_loop: true,
            review_v2: false,
        },
        ClassAttrs::default(),
        JobsConfig::default(),
        json!({"request":"Inspect the code","runtime":"python","role":"development","needs_launch":false,"limit_s":3600,
               "resume_context":facts, "continues":true}),
        s("fixture-model"),
        Value::Null,
    );
    assert!(job.inputs.as_value()["resume_context"]
        .get("resume_guard")
        .is_none());
    assert_eq!(
        job.inputs.as_value()["resume_context"]["interrupted_explorations"],
        1
    );
    let opened = Journal::start(
        root,
        "resumed",
        json!({"chat_id":"new","request":"Inspect the code"}),
        &journal::manifest_of(&ws).unwrap(),
    )
    .unwrap();
    job.attach_journal(std::sync::Arc::new(opened));
    let result = match crate::bridge::block_on(job.init(&h, Value::Null)) {
        Err(err) => json!({"reason":err.message()}),
        Ok(()) => {
            job.init_tool_loop(2);
            crate::bridge::block_on(job.run_tool_loop(&h)).unwrap()
        }
    };
    (result, model.0.load(Ordering::SeqCst))
}

#[test]
fn queued_resume_never_runs_a_new_test_after_sigkill_and_a_late_edit() {
    let dir = Temp::new("queued-resume");
    let root = &dir.0;
    let snapshot = interrupted(root);
    let witness = root.join(".earendel/late-discovery");
    let test = format!(
        "from pathlib import Path\nPath({}).touch()\n",
        json!(witness)
    );
    write(root, "tests/test_late.py", &test);
    let (result, calls) = resume(root, snapshot);
    assert!(
        !witness.exists(),
        "new test ran before the model. model requests = {calls}"
    );
    assert_eq!(calls, 0);
    assert_eq!(result["reason"], "recovery_requires_review");
    assert_eq!(
        read(root, "tests/test_late.py").as_deref(),
        Some(test.as_str())
    );
}

#[test]
fn queued_resume_accepts_clean_restarts_and_finder_metadata() {
    let dir = Temp::new("queued-clean");
    let snapshot = interrupted(&dir.0);
    write(&dir.0, ".DS_Store", "finder metadata");
    let (result, calls) = resume(&dir.0, snapshot);
    assert!(calls > 0, "{result}");
}

#[test]
fn queued_resume_rechecks_existing_sources_and_the_exact_pending_journal() {
    for case in ["edit", "remove", "append", "rewrite", "pruned"] {
        let dir = Temp::new(case);
        let root = &dir.0;
        let snapshot = interrupted(root);
        let journal = root.join(journal::DIR).join("child-job.jsonl");
        match case {
            "edit" => write(root, "main.py", "constant = 39"),
            "remove" => std::fs::remove_file(root.join("main.py")).unwrap(),
            "append" => {
                use std::io::Write;
                let mut file = std::fs::OpenOptions::new()
                    .append(true)
                    .open(journal)
                    .unwrap();
                file.write_all(b"{").unwrap();
            }
            "rewrite" => {
                let previous = std::fs::read_to_string(&journal).unwrap();
                let changed = previous.replacen("Inspect the code", "Inspect the data", 1);
                assert_ne!(previous, changed);
                assert_eq!(previous.len(), changed.len());
                std::fs::write(journal, changed).unwrap();
            }
            "pruned" => std::fs::remove_file(journal).unwrap(),
            _ => unreachable!(),
        }
        let (result, calls) = resume(root, snapshot);
        assert_eq!(calls, 0, "{case}");
        assert_eq!(result["reason"], "recovery_requires_review", "{case}");
        assert_eq!(
            read(root, "main.py").as_deref(),
            match case {
                "edit" => Some("constant = 39"),
                "remove" => None,
                _ => Some("constant = 15"),
            }
        );
    }
}
