//! Run the actual shell checks against private projects. The local HTTP actor is
//! scripted, so this measures guide selection and handoff, not model quality.
use super::*;
use earendel_job::job_runner as jr;

fn replay(ctx: &Ctx, dir: &Path, broken: &str, fixed: &str, expected: &str) -> (Value, Vec<Value>) {
    fs::create_dir_all(dir.join("tests")).unwrap();
    let path = "report.sh";
    fs::write(dir.join(path), format!("#!/bin/bash\n{broken}\n")).unwrap();
    fs::write(
        dir.join("tests/report.sh"),
        format!("#!/bin/bash\nset -eu\nresult=$(bash report.sh)\n[ \"$result\" = '{expected}' ]\n"),
    )
    .unwrap();
    let check = json!({"name":"run_check","arguments":{"profile":"shell_check","path":path}});
    let (addr, server) = scripted_actor(vec![
        json!([check,{"name":"read_file","arguments":{"path":path}}]),
        json!({"name":"apply_edit","arguments":{"path":path,"old":broken,"new":fixed}}),
        check,
    ]);
    let mut spec = jr::Spec::from_json(&json!({
        "request":"Repair the shell script that prints the report. Keep its behavior.",
        "task":{"language":"shell"}, "project":dir, "model":"repair-replay",
        "python":"/usr/bin/python3", "scripts_dir":ctx.module_dir,
        "ollama_url":format!("http://{addr}"), "brief":false, "shell":true, "max_turns":6
    }))
    .unwrap();
    spec.chat = Some("v1:repair:shell".into());
    spec.extras.experience = Some(ctx.clone());
    let outcome =
        earendel_job::bridge::block_on(jr::run(&spec, &jr::Out::to(Box::new(io::sink()))));
    let _ = std::net::TcpStream::connect(addr);
    let requests = server.join().unwrap();
    let jr::Outcome::Result { result, .. } = outcome else {
        panic!("{}", outcome.to_line())
    };
    let history = result["history"].as_array().unwrap();
    assert_eq!(result["ok"], true, "{history:?}");
    assert_eq!(
        fs::read_to_string(dir.join(path)).unwrap(),
        format!("#!/bin/bash\n{fixed}\n")
    );
    for (profile, path, ok) in [
        ("shell_check", path, false),
        ("shell_check", path, true),
        ("shell_test", "", true),
    ] {
        assert!(
            history.iter().any(|r| r["phase"] == "check"
                && r["profile"] == profile
                && r["path"] == path
                && r["ok"] == ok),
            "{history:?}"
        );
    }
    (result, requests)
}

#[test]
fn shell_experience_transfers_after_review_and_stays_out_of_unrelated_failures() {
    let temp = Temp(std::env::temp_dir().join(earendel_chat::store::new_id()));
    let mut ctx = Ctx {
        learned_dir: Some(temp.0.join("skills").display().to_string()),
        home: temp.0.join("home"),
        module_dir: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts"),
        today: "2026-12-15".into(),
        ..Ctx::default()
    };
    ctx.skills_dir = ctx.module_dir.join("developer-skills");
    let page = format!("{ROUTE}/experience/drafts");
    let drafts = || answer(&ctx, "GET", &page).1["drafts"].clone();
    for (project, broken, closing, expected) in [
        (
            "condition",
            "if true; then\n    echo private-first",
            "fi",
            "private-first",
        ),
        (
            "loop",
            "for name in private-second; do\n    echo \"$name\"",
            "done",
            "private-second",
        ),
    ] {
        let dir = temp.0.join(project);
        let (result, _) = replay(
            &ctx,
            &dir,
            broken,
            &format!("{broken}\n{closing}"),
            expected,
        );
        assert_eq!(drafts(), json!([]));
        observe(&ctx, &dir, project, &result, true);
    }
    let pending = drafts();
    assert_eq!(pending.as_array().unwrap().len(), 1);
    let draft = &pending[0];
    assert_eq!(draft["name"], "repair-shell-blocks");
    assert_eq!(draft["projects"], 2);
    let body = draft["body"].as_str().unwrap();
    assert!(body.contains("read_file") && body.contains("apply_edit"));
    let evidence = fs::read_to_string(dsl::base(&ctx).unwrap().join("experience.json")).unwrap();
    for secret in ["private-first", "private-second", "report.sh", "/Users"] {
        assert!(!format!("{pending}{evidence}").contains(secret));
    }
    let trial = |name: &str, quotes: bool, supply: bool| {
        let (broken, fixed) = if quotes {
            ("echo 'green", "echo 'green'")
        } else {
            (
                "case ok in\n    ok) echo green ;;",
                "case ok in\n    ok) echo green ;;\nesac",
            )
        };
        let (result, requests) = replay(&ctx, &temp.0.join(name), broken, fixed, "green");
        let supplied: Vec<_> = requests
            .iter()
            .enumerate()
            .flat_map(|(i, messages)| {
                messages.as_array().unwrap().iter().filter_map(move |m| {
                    m["content"]
                        .as_str()
                        .filter(|s| s.contains(body))
                        .map(|_| (i, m["role"].clone()))
                })
            })
            .collect();
        let wanted = if supply {
            vec![(1, json!("tool"))]
        } else {
            vec![]
        };
        assert_eq!(supplied, wanted, "{name}");
        let events = result["history"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["phase"] == "experience_guide" && r["name"] == draft["name"])
            .count();
        assert_eq!(events, usize::from(supply), "{name}");
    };
    trial("pending", false, false);
    let approve = format!("{page}/{}/approve", draft["token"].as_str().unwrap());
    assert_eq!(answer(&ctx, "POST", &approve).0, 200);
    trial("approved", false, true);
    trial("different-diagnostic", true, false);
    let name = draft["name"].as_str().unwrap();
    assert!(dsl::archive(&ctx, name).unwrap());
    trial("archived", false, false);
    assert!(dsl::restore(&ctx, name).unwrap());
    trial("restored", false, true);
}
