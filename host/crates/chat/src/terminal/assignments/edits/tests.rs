use super::super::tests::{finished, script, Fixture, Unused};
use super::*;
use crate::{model::CreateConversation, Config};
use serde_json::{json, Value};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::sync::Arc;

fn project() -> (Fixture, PathBuf) {
    let f = Fixture::new();
    let dir = f.0.join("studio");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/run"), "one\r\n").unwrap();
    fs::set_permissions(dir.join("src/run"), fs::Permissions::from_mode(0o750)).unwrap();
    (f, dir.canonicalize().unwrap())
}

fn open(f: &Fixture, dir: &Path) -> ChatService {
    let project = dir.to_owned();
    ChatService::open(
        &f.0.join("chat"),
        Config {
            project_folder: Some(Box::new(move |name| Some((name.into(), project.clone())))),
            terminal_level: Some(Box::new(|| "open".into())),
            ..Default::default()
        },
        Arc::new(Unused),
    )
    .unwrap()
}

fn answer() -> String {
    json!({"summary":"Two changes","files":[
        {"path":"src/run","after":"two\n"},
        {"path":"README.md","after":"new\n"}
    ]})
    .to_string()
}

fn plan(copy: Copy, code: &'static str) -> Plan {
    let review = script(&copy.project(), code);
    Plan {
        review,
        copy: Some(copy),
        model: None,
        discovery: None,
        grok: None,
    }
}

fn completed_edit(service: &ChatService, dir: &Path) -> Assignment {
    let chat = service
        .create_conversation(CreateConversation {
            project: Some("studio".into()),
            ..Default::default()
        })
        .unwrap()
        .1
        .id;
    let copy = Copy::new(dir, None).unwrap();
    let temporary = copy.dir.clone();
    let mut editor = plan(
        copy,
        r#"
        test "$(/bin/cat)" = 'literal' && test -f src/run || exit 1
        printf '%s\n' "$RESPONSE" '{"type":"turn.completed"}'
    "#,
    );
    editor.review.env(
        "RESPONSE",
        json!({"type":"item.completed","item":{
            "type":"agent_message","text":answer()
        }})
        .to_string(),
    );
    let start = service
        .launch_assignment(&chat, dir, "codex", "literal", editor)
        .unwrap();
    assert_eq!(start.mode, "edit");
    let a = finished(service, &chat, dir);
    assert_eq!(a.id, start.id);
    assert_eq!(a.status, "completed", "{a:?}");
    assert_eq!(a.result, "Two changes");
    // Taking the lock waits for the completion worker to drop its copy.
    assert!(!super::super::lock(&service.0.assignments.0).contains_key(&a.id));
    assert!(!temporary.exists());
    a
}

#[test]
fn reviewers_compare_only_proposed_files_without_changing_the_saved_task() {
    let (f, dir) = project();
    let service = open(&f, &dir);
    let decoy = "EARENDEL-REVIEW-00000000000000000000000000000000.json";
    fs::write(dir.join(decoy), "unrelated project file").unwrap();
    fs::write(dir.join(".env"), "excluded").unwrap();
    let edit = completed_edit(&service, &dir);
    let chat = &edit.conversation_id;
    for agent in ["claude", "grok"] {
        let copy = Copy::new(&dir, Some(&edit)).unwrap();
        let root = copy.project();
        let extra: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|name| {
                name.starts_with("EARENDEL-REVIEW-") && name.ends_with(".json") && name != decoy
            })
            .collect();
        assert_eq!(extra.len(), 1);
        let name = &extra[0];
        assert_eq!(
            fs::read_to_string(root.join(decoy)).unwrap(),
            "unrelated project file"
        );
        assert!(!root.join(".env").exists());
        assert!(!dir.join(name).exists());
        assert_eq!(
            fs::metadata(root.join(name)).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let data: Value = serde_json::from_slice(&fs::read(root.join(name)).unwrap()).unwrap();
        assert_eq!(
            data,
            json!({"files":[{"path":"src/run","before":"one\r\n"},
            {"path":"README.md","before":null}]})
        );
        assert_eq!(fs::read_to_string(root.join("src/run")).unwrap(), "two\r\n");
        assert_eq!(fs::read_to_string(root.join("README.md")).unwrap(), "new\n");
        let mut reviewer = plan(
            copy,
            r#"
          input=$(/bin/cat)
          case "$input" in *"$EXPECTED"*'untrusted data'*'literal review') ;; *) exit 10 ;; esac
          printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"stopReason":"end_turn","result":"compared"}'
        "#,
        );
        reviewer.review.env("EXPECTED", name);
        let start = service
            .launch_assignment(chat, &dir, agent, "literal review", reviewer)
            .unwrap();
        let saved = finished(&service, chat, &dir);
        assert_eq!(saved.id, start.id);
        assert_eq!(saved.result, "compared");
        assert_eq!(saved.task, "literal review");
        assert_eq!(saved.source_id.as_ref(), Some(&edit.id));
        assert!(!super::super::lock(&service.0.assignments.0).contains_key(&saved.id));
        assert!(!root.exists());
    }
    assert_eq!(fs::read_to_string(dir.join("src/run")).unwrap(), "one\r\n");
    assert!(!dir.join("README.md").exists());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
}

#[test]
fn edit_then_review_the_same_files_after_restart_and_apply_once() {
    let (f, dir) = project();
    let service = open(&f, &dir);
    let chat = completed_edit(&service, &dir).conversation_id;
    drop(service);

    let service = open(&f, &dir);
    let a = service.list_assignments(&chat, &dir).unwrap().remove(0);
    let proposal = a.proposal.as_ref().unwrap();
    assert_eq!(proposal.state, "pending");
    assert_eq!(proposal.files[0].before.as_deref(), Some("one\r\n"));
    assert_eq!(proposal.files[0].after, "two\r\n");
    assert!(proposal.files[1].before.is_none());
    let run = dir.join("src/run");
    let readme = dir.join("README.md");
    assert_eq!(fs::read_to_string(&run).unwrap(), "one\r\n");
    assert!(!readme.exists());
    let check = dir.join("other");
    fs::write(&check, "unreviewed").unwrap();
    assert!(Copy::new(&dir, Some(&a)).is_err());
    fs::remove_file(check).unwrap();
    let copy = Copy::new(&dir, Some(&a)).unwrap();
    assert_eq!(
        fs::read_to_string(copy.project().join("src/run")).unwrap(),
        "two\r\n"
    );
    assert_eq!(
        fs::read_to_string(copy.project().join("README.md")).unwrap(),
        "new\n"
    );
    let reviewer = plan(copy, "/bin/sleep 120 & wait");
    let child = service
        .launch_assignment(&chat, &dir, "claude", "review", reviewer)
        .unwrap();
    assert_eq!(child.source_id.as_ref(), Some(&a.id));
    let duplicate = plan(Copy::new(&dir, Some(&a)).unwrap(), "exit 1");
    assert_eq!(
        service
            .launch_assignment(&chat, &dir, "grok", "review", duplicate)
            .unwrap_err()
            .code,
        "busy"
    );
    assert_eq!(service.list_assignments(&chat, &dir).unwrap().len(), 2);
    let apply = |undo| service.change_assignment(&chat, &dir, &a.id, undo);
    assert_eq!(apply(false).unwrap_err().code, "busy");
    service.stop_assignment(&chat, &dir, &child.id).unwrap();
    assert_eq!(
        service
            .change_assignment("other", &dir, &a.id, false)
            .unwrap_err()
            .code,
        "not_found"
    );
    assert!(service
        .change_assignment(&chat, &dir.join("src"), &a.id, false)
        .is_err());
    assert_eq!(apply(true).unwrap_err().code, "conflict");
    fs::write(&readme, "mine").unwrap();
    assert_eq!(apply(false).unwrap_err().code, "conflict");
    assert_eq!(fs::read_to_string(&run).unwrap(), "one\r\n");
    assert_eq!(fs::read_to_string(&readme).unwrap(), "mine");
    fs::remove_file(&readme).unwrap();
    let applied = apply(false).unwrap();
    assert_eq!(applied.proposal.as_ref().unwrap().state, "applied");
    assert!(Copy::new(&dir, Some(&applied)).is_err());
    assert_eq!(apply(false).unwrap_err().code, "conflict");
    assert_eq!(fs::read_to_string(&run).unwrap(), "two\r\n");
    assert_eq!(
        fs::metadata(&run).unwrap().permissions().mode() & 0o777,
        0o750
    );
    assert_eq!(fs::read_to_string(&readme).unwrap(), "new\n");
    fs::write(&run, "changed later").unwrap();
    assert_eq!(apply(true).unwrap_err().code, "conflict");
    assert_eq!(fs::read_to_string(&run).unwrap(), "changed later");
    assert_eq!(fs::read_to_string(&readme).unwrap(), "new\n");
    fs::write(&run, "two\r\n").unwrap();
    drop(service);
    let service = open(&f, &dir);
    let undone = service.change_assignment(&chat, &dir, &a.id, true).unwrap();
    assert_eq!(undone.proposal.unwrap().state, "undone");
    assert_eq!(fs::read_to_string(&run).unwrap(), "one\r\n");
    assert!(!readme.exists());
    assert!(service.change_assignment(&chat, &dir, &a.id, true).is_err());
    assert!(service
        .change_assignment(&chat, &dir, &a.id, false)
        .is_err());
}

#[test]
fn stage_without_following_links_and_restore_both_files_if_commit_fails() {
    let (f, dir) = project();
    let (_, proposal) = Copy::new(&dir, None).unwrap().proposal(&answer()).unwrap();
    let run = dir.join("src/run");
    let new = dir.join("README.md");
    assert!(publish::write(&dir, &proposal, false, || {
        assert_eq!(fs::read_to_string(&run).unwrap(), "two\r\n");
        assert_eq!(fs::read_to_string(&new).unwrap(), "new\n");
        Err(conflict())
    })
    .is_err());
    assert_eq!(fs::read_to_string(&run).unwrap(), "one\r\n");
    assert!(!new.exists());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    assert_eq!(fs::read_dir(dir.join("src")).unwrap().count(), 1);
    let outside = f.0.join("outside");
    fs::hard_link(&run, &outside).unwrap();
    assert!(publish::write(&dir, &proposal, false, || panic!()).is_err());
    fs::remove_file(&run).unwrap();
    symlink(&outside, &run).unwrap();
    assert!(publish::write(&dir, &proposal, false, || panic!()).is_err());
    fs::remove_file(&run).unwrap();
    fs::remove_dir(dir.join("src")).unwrap();
    symlink(&f.0, dir.join("src")).unwrap();
    fs::write(f.0.join("run"), "one\r\n").unwrap();
    assert!(publish::write(&dir, &proposal, false, || panic!()).is_err());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "one\r\n");
    assert_eq!(fs::read_to_string(f.0.join("run")).unwrap(), "one\r\n");
    assert!(!new.exists());
}

#[test]
fn copies_only_safe_text_and_accepts_only_host_derived_diffs() {
    let (f, dir) = project();
    for file in [
        ".env",
        "AGENTS.md",
        "AGENTS.override.md",
        "CLAUDE.md",
        "credentials.json",
        "auth.json",
    ] {
        fs::write(dir.join(file), "excluded").unwrap();
    }
    fs::write(dir.join("secret.txt"), "password=secret").unwrap();
    fs::write(dir.join("config.json"), r#"{"api_key": "testvalue"}"#).unwrap();
    fs::write(dir.join("binary.bin"), [1, 2, 0]).unwrap();
    fs::write(f.0.join("outside"), "outside").unwrap();
    symlink(f.0.join("outside"), dir.join("linked")).unwrap();
    fs::hard_link(f.0.join("outside"), dir.join("hard")).unwrap();
    let copy = Copy::new(&dir, None).unwrap();
    assert_eq!(copy.files.keys().collect::<Vec<_>>(), ["src/run"]);
    for files in [
        json!([]),
        json!([{"path":"src/run","after":"one\n"}]),
        json!([{"path":"../outside","after":"unsafe"}]),
        json!([{"path":"missing/new","after":"unsafe"}]),
        json!([{"path":"src","after":"directory"}]),
        json!([{"path":".git/config","after":"unsafe"}]),
        json!([{"path":"src/run","before":"forged","after":"other"}]),
        json!([{"path":"src/run","after":"password=secret"}]),
        json!([{"path":"src/run","after":"a"},{"path":"src/RUN","after":"b"}]),
        json!([{"path":"src/run","after":"a".repeat(DIFF_LIMIT)}]),
    ] {
        let reply = json!({"summary":"changes","files":files});
        assert_eq!(
            copy.proposal(&reply.to_string()).unwrap_err(),
            "invalid_reply"
        );
    }
}

#[test]
fn rollback_an_undo_restores_the_new_file_and_keeps_intervening_changes() {
    let (_f, dir) = project();
    let (_, proposal) = Copy::new(&dir, None).unwrap().proposal(&answer()).unwrap();
    let run = dir.join("src/run");
    let readme = dir.join("README.md");
    publish::write(&dir, &proposal, false, || Ok(())).unwrap();
    assert!(publish::write(&dir, &proposal, true, || {
        assert_eq!(fs::read_to_string(&run).unwrap(), "one\r\n");
        assert!(!readme.exists());
        Err(conflict())
    })
    .is_err());
    assert_eq!(fs::read_to_string(&run).unwrap(), "two\r\n");
    assert_eq!(fs::read_to_string(&readme).unwrap(), "new\n");
    fs::write(&readme, "mine").unwrap();
    assert!(publish::write(&dir, &proposal, true, || panic!()).is_err());
    assert_eq!(fs::read_to_string(&run).unwrap(), "two\r\n");
    assert_eq!(fs::read_to_string(&readme).unwrap(), "mine");
}

#[test]
fn codex_edit_uses_chatgpt_only_and_no_project_writes() {
    let mut cmd = Command::new("unused");
    edit_command(&mut cmd, Path::new("/schema.json"));
    let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
    for flag in [
        "exec",
        "--json",
        "--strict-config",
        "allow_login_shell=false",
        "features.shell_snapshot=false",
        "project_doc_max_bytes=0",
        "--ignore-user-config",
        "--ignore-rules",
        "--ephemeral",
        r#"forced_login_method="chatgpt""#,
        r#"model_provider="openai""#,
        r#"web_search="disabled""#,
        r#"default_permissions="earendel""#,
    ] {
        assert!(args.contains(&flag));
    }
    let profile = args
        .iter()
        .find(|f| f.starts_with("permissions.earendel="))
        .unwrap();
    assert!(profile.contains(r#"":workspace_roots"="read""#));
    assert!(profile.contains(r#""/private/tmp"="deny""#));
    assert!(profile.contains("network={enabled=false}"));
    assert!(!profile.contains("write"));
    assert!(!args.contains(&"--sandbox"));
    assert!(args.ends_with(&["--output-schema", "/schema.json", "-"]));
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    assert_eq!(
        schema["properties"]["files"]["items"]["required"],
        json!(["path", "after"])
    );
}

#[test]
fn live_codex_events_are_scoped_redacted_and_disappear_after_exit() {
    let (f, dir) = project();
    let service = open(&f, &dir);
    let chat = service
        .create_conversation(CreateConversation {
            project: Some("studio".into()),
            ..Default::default()
        })
        .unwrap()
        .1
        .id;
    let copy = Copy::new(&dir, None).unwrap();
    let resume = f.0.join("resume");
    let mut editor = plan(
        copy,
        r#"
        test "$(/bin/cat)" = 'literal' || exit 1
        /bin/dd if=/dev/zero bs=65536 count=20 1>&2 2>/dev/null || exit 2
        /bin/dd if=/dev/zero bs=65536 count=20 2>/dev/null || exit 3
        printf '\n%s\n' '{"type":"turn.started"}'
        printf '%s\n' '{"type":"item.completed","item":{"type":"reasoning","text":"private thoughts"}}'
        printf '%s\n' '{"type":"item.completed","item":{"type":"command_execution","command":"private command","aggregated_output":"private output"}}'
        while ! test -f "$RESUME"; do /bin/sleep 0.05; done
        printf '%s\n%s' "$RESPONSE" '{"type":"turn.completed"}'
        "#,
    );
    editor.review.env("RESUME", &resume).env(
        "RESPONSE",
        json!({"type":"item.completed","item":{"type":"agent_message","text":answer()}})
            .to_string(),
    );
    let start = service
        .launch_assignment(&chat, &dir, "codex", "literal", editor)
        .unwrap();
    let list = || serde_json::to_value(service.list_assignments(&chat, &dir).unwrap()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    let activity = loop {
        let rows = list();
        let row = &rows[0];
        assert_eq!(row["status"], "running");
        assert!(!rows.to_string().contains("private"));
        if row["activity"]["last_event"] == "command_completed" {
            break row["activity"].clone();
        }
        assert!(std::time::Instant::now() < deadline, "missing Codex event");
        std::thread::sleep(std::time::Duration::from_millis(25));
    };
    assert_eq!(activity["event_count"], 2);
    assert!(activity["last_event_at"].as_i64().unwrap() >= start.started_at);
    assert!(service.list_assignments(&chat, &f.0).unwrap().is_empty());
    std::thread::sleep(std::time::Duration::from_millis(120));
    assert_eq!(list()[0]["activity"], activity);
    fs::write(&resume, "").unwrap();
    let done = finished(&service, &chat, &dir);
    assert_eq!(done.status, "completed");
    assert_eq!(done.result, "Two changes");
    assert!(list()[0].get("activity").is_none());
}

#[test]
fn repair_keeps_the_first_proposal_and_rebases_one_file_on_the_real_project() {
    let (f, dir) = project();
    fs::write(dir.join(".env"), "excluded").unwrap();
    let service = open(&f, &dir);
    let edit = completed_edit(&service, &dir);
    let original = serde_json::to_string(&edit.proposal).unwrap();
    let copy = Copy::repair(&dir, &edit).unwrap();
    let correction = json!({"summary":"Repaired","files":[{"path":"src/run","after":"fixed\n"}]});
    let (_, proposal) = copy.proposal(&correction.to_string()).unwrap();
    assert_eq!(
        serde_json::to_value(&proposal).unwrap(),
        json!({"state":"pending","files":[
            {"path":"src/run","before":"one\r\n","after":"fixed\r\n"},
            {"path":"README.md","before":null,"after":"new\n"}
        ]})
    );
    assert!(copy.source_id.is_none());
    assert_eq!(edit.manifest.as_ref(), Some(&copy.manifest));
    assert!(copy.review_input("repair").is_none());
    assert_eq!(fs::read_dir(copy.project()).unwrap().count(), 2);
    assert_eq!(
        fs::read_to_string(copy.project().join("src/run")).unwrap(),
        "two\r\n"
    );
    assert_eq!(
        fs::read_to_string(copy.project().join("README.md")).unwrap(),
        "new\n"
    );
    assert_eq!(serde_json::to_string(&edit.proposal).unwrap(), original);
    assert_eq!(fs::read_to_string(dir.join("src/run")).unwrap(), "one\r\n");
    assert!(!dir.join("README.md").exists());
    let corrected = Assignment {
        proposal: Some(proposal.clone()),
        ..edit.clone()
    };
    let review = Copy::new(&dir, Some(&corrected)).unwrap();
    assert_eq!(
        fs::read_to_string(review.project().join("src/run")).unwrap(),
        "fixed\r\n"
    );
    assert_eq!(
        fs::read_to_string(review.project().join("README.md")).unwrap(),
        "new\n"
    );
    publish::write(&dir, &proposal, false, || Ok(())).unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("src/run")).unwrap(),
        "fixed\r\n"
    );
    assert_eq!(fs::read_to_string(dir.join("README.md")).unwrap(), "new\n");
    publish::write(&dir, &proposal, true, || Ok(())).unwrap();
    assert_eq!(fs::read_to_string(dir.join("src/run")).unwrap(), "one\r\n");
    assert!(!dir.join("README.md").exists());
}

#[test]
fn repair_rejects_stale_or_unsafe_edits_and_limits_the_combined_proposal() {
    let (f, dir) = project();
    let service = open(&f, &dir);
    let edit = completed_edit(&service, &dir);
    let copy = Copy::repair(&dir, &edit).unwrap();
    let reply =
        |files: Value| copy.proposal(&json!({"summary":"Changed","files":files}).to_string());
    for files in [
        json!([]),
        json!([{"path":"src/run","after":"two\n"}]),
        json!([{"path":"README.md","after":null}]),
        json!([{"path":"README.md","after":"password=secret"}]),
        json!([{"path":"README.md","after":"ok"},{"path":"README.md","after":"again"}]),
        json!([{"path":"third","after":"a".repeat(DIFF_LIMIT - 1)}]),
        json!((0..7)
            .map(|i| json!({"path":format!("extra{i}"),"after":"x"}))
            .collect::<Vec<_>>()),
    ] {
        assert_eq!(reply(files).err(), Some("invalid_reply"));
    }
    let (_, reverted) = reply(json!([
        {"path":"src/run","after":"one\n"},
        {"path":"README.md","after":"revised"},
        {"path":"extra","after":"extra"}
    ]))
    .unwrap();
    assert_eq!(
        serde_json::to_value(reverted).unwrap(),
        json!({"state":"pending","files":[
            {"path":"README.md","before":null,"after":"revised"},
            {"path":"extra","before":null,"after":"extra"}
        ]})
    );
    // Even an addition filtered out of the text snapshot must not be clobbered.
    fs::write(dir.join("README.md"), "password=mine").unwrap();
    assert!(Copy::repair(&dir, &edit).is_err());
    fs::remove_file(dir.join("README.md")).unwrap();
    fs::write(dir.join("new"), "changed after review").unwrap();
    assert!(Copy::repair(&dir, &edit).is_err());
}

#[test]
fn connector_export_is_in_the_same_proposal_and_never_used_as_a_path() {
    let (_f, dir) = project();
    let mut copy = Copy::new(&dir, None).unwrap();
    let export = copy.enable_exports().unwrap();
    assert_eq!(
        copy.proposal(r#"{"files":[],"summary":"nothing"}"#)
            .unwrap_err(),
        "no_proposal"
    );
    let response = json!({"summary":"Ready","files":[
        {"path":"index.html","after":"<script src='asset.js'></script>"},
        {"path":"asset.js","after":"@arc-export"}
    ]})
    .to_string();
    assert!(copy.proposal(&response).is_err());
    fs::write(export.join("asset.js"), "const generated=[1,2,3]").unwrap();
    let (_, proposal) = copy.proposal(&response).unwrap();
    assert_eq!(proposal.files[1].after, "const generated=[1,2,3]");
    assert!(!dir.join("asset.js").exists());
    fs::remove_file(export.join("asset.js")).unwrap();
    symlink(dir.join("src/run"), export.join("asset.js")).unwrap();
    assert!(copy.proposal(&response).is_err());
    fs::remove_file(export.join("asset.js")).unwrap();
    fs::write(export.join("asset.js"), "password=secret").unwrap();
    assert!(copy.proposal(&response).is_err());
    fs::write(export.join("asset.js"), "a".repeat(DIFF_LIMIT)).unwrap();
    assert!(copy.proposal(&response).is_err());
    assert!(copy
        .proposal(&response.replace("asset.js", "../x.js"))
        .is_err());
}
