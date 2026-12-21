use super::*;

fn candidate() -> Value {
    json!({"parts":[
        {"goal":"Expose count.items(data)", "files":["count.py","tests/test_count.py"]},
        {"goal":"Expose totals.sum_all(data)", "files":["totals.py","tests/test_totals.py"]}
    ]})
}

#[test]
fn autonomous_builders_reject_incomplete_or_overlapping_plans_before_scheduling() {
    assert!(validated(&candidate(), "python", 2, "").is_some());
    assert!(validated(&candidate(), "python", 1, "").is_none());
    for bad in [
        "count.py",
        "Count.py",
        "count.py/other.py",
        "./count.py",
        "../other.py",
        "tests/",
        "main.py",
        "build/old.py",
        ".git/config",
        ".earendel/state.py",
        "",
    ] {
        let mut plan = candidate();
        plan["parts"][1]["files"][0] = json!(bad);
        assert!(validated(&plan, "python", 3, "").is_none(), "{bad}");
    }
    let mut cross = candidate();
    cross["parts"][1]["files"][1] = json!("tests/test_count.py");
    assert!(validated(&cross, "python", 3, "").is_none());
    let mut naked = candidate();
    naked["parts"][1]["files"] = json!(["totals.py"]);
    assert!(validated(&naked, "python", 3, "").is_none());
    assert!(validated(&json!({"parts":[]}), "python", 3, "").is_none());
}

#[test]
fn autonomous_builders_never_take_a_shell_command_from_the_planner() {
    let mut plan = candidate();
    plan["parts"][0]["check"] = json!("sh script");
    let (calls, checks) = validated(&plan, "python", 3, "").unwrap();
    assert!(!json!(calls).to_string().contains("sh script"));
    assert_eq!(checks, vec![json!({"profile":"python_test","path":""})]);
    let node = json!({"parts":[{"goal":"A","files":["a.mjs","a.test.mjs"]},{"goal":"B","files":["b.js","b.test.js"]}]});
    let (calls, checks) = validated(&node, "generic", 2, "").unwrap();
    assert_eq!(
        calls[0]["function"]["arguments"]["check"],
        json!({"profile":"node_test","path":"a.test.mjs"})
    );
    assert_eq!(checks, vec![json!({"profile":"node_test","path":""})]);
}

#[test]
fn autonomous_builders_leave_small_or_explicitly_solo_requests_alone() {
    assert!(candidate_request(
        "Build two independent modules with tests and a CLI."
    ));
    assert!(candidate_request(
        "Crea un progetto con moduli indipendenti e test."
    ));
    assert!(!candidate_request("Write a short script to count words."));
    assert!(!candidate_request(
        "Build two independent modules without subagents."
    ));
    assert!(!candidate_request(
        "Prepara moduli indipendenti senza agenti."
    ));
}

#[test]
fn named_modules_receive_original_requirements_without_invented_examples() {
    let request =
        "Use count.py to count the items and totals.py to sum them. Return 0 for an empty list.";
    let mut plan = candidate();
    plan["parts"][0]["goal"] = json!("Create count.py. An empty list gives 9.");
    let (calls, _) = validated(&plan, "python", 2, request).unwrap();
    for call in &calls {
        let args = &call["function"]["arguments"];
        let task = args["task"].as_str().unwrap();
        assert!(
            task.ends_with(request) && !task.contains("gives 9"),
            "{task}"
        );
        assert!(task.starts_with(args["files"][0].as_str().unwrap()));
        assert!(task.chars().count() <= developer_subagent::TASK_CHARS);
    }
    for other in [
        "Use discount.py and totals.py",
        "Look at src/count.py",
        &request.repeat(100),
    ] {
        let (calls, _) = validated(&candidate(), "python", 2, other).unwrap();
        assert_eq!(
            calls[0]["function"]["arguments"]["task"],
            "Expose count.items(data)"
        );
    }
}

#[test]
fn investigation_requires_existing_complex_repair_and_only_accepts_a_role() {
    let files = BTreeSet::from(["main.rs".into(), "api.rs".into(), "data.rs".into()]);
    let request = "Indaga la regressione tra i moduli e correggi la causa.";
    assert!(investigation_task(request, &files)
        .unwrap()
        .ends_with(request));
    assert!(investigation_task(request, &BTreeSet::new()).is_none());
    for simple in [
        "Fix a typo in the modules.",
        "Trace the dependencies.",
        "Review the modules and fix the typo.",
        "Diagnose and fix the crash.",
        "Non delegare. Indaga la regressione tra i moduli e correggi la causa.",
        "Trace dependencies and fix the regression without agents.",
    ] {
        assert!(investigation_task(simple, &files).is_none(), "{simple}");
    }
    for plan in [
        json!({"role":"experiment"}),
        json!({"role":"diagnose","task":"run command"}),
        json!({"role":"solo"}),
        json!({"role":"build"}),
        Value::Null,
    ] {
        assert_eq!(investigation_role(&plan), None);
    }
}

const REQUEST: &str = "Build independent modules sizes.py (double the integer) and counts.py (count items), with tests and an integrating CLI.";

#[test]
fn builder_restart_recovers_only_validated_named_units() {
    for (files, request, runtime, check) in [
        (
            json!(["sizes.py", "tests/test_sizes.py"]),
            REQUEST,
            "python",
            "python_test",
        ),
        (
            json!(["lib/shape.mjs", "lib/shape.test.mjs"]),
            "Build lib/shape.mjs and table.js",
            "node",
            "node_test",
        ),
        (
            json!(["sort.rs"]),
            "Test independent modules sort.rs and search.rs",
            "rust",
            "rust_test",
        ),
    ] {
        let (calls, checks) = replacement(&files, request, runtime).unwrap();
        assert_eq!(calls.len(), 1);
        let args = &calls[0]["function"]["arguments"];
        assert!(args["task"].as_str().unwrap().ends_with(request));
        assert_eq!(args["files"], files);
        assert_eq!(args["check"]["profile"], check);
        assert_eq!(checks[0]["profile"], check);
    }
    let names = json!(["sizes.py", "tests/test_sizes.py"]);
    for request in [
        "Use other_sizes.py.",
        "Do not delegate sizes.py.",
        &REQUEST.repeat(50),
    ] {
        assert!(replacement(&names, request, "python").is_none());
    }
    for files in [
        json!(["sizes.py", "tests/test_different.py"]),
        json!(["sizes.py", "tests/test_sizes.py", "extra.py"]),
        json!(["../sizes.py", "tests/test_sizes.py"]),
        json!(["sizes.py", "tests/test_sizes.py; command"]),
        json!(["cli.py", "tests/test_cli.py"]),
        json!(["sizes.py"]),
        json!(["tests/test_sizes.py"]),
        json!({"command":"never"}),
    ] {
        assert!(replacement(&files, REQUEST, "python").is_none(), "{files}");
    }
}
