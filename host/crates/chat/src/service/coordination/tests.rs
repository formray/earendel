use super::*;
use crate::{Config, Runner, TurnFuture, TurnInput};
use std::sync::Arc;
struct Idle;
impl Runner for Idle {
    fn run(&self, _: TurnInput, _: TurnSink) -> TurnFuture {
        panic!("no model or external agent on check recovery")
    }
}
fn open(dir: &Path) -> ChatService {
    let path = dir.join("project");
    ChatService::open(
        &dir.join("db"),
        Config {
            project_folder: Some(Box::new(move |name| Some((name.into(), path.clone())))),
            terminal_level: Some(Box::new(|| "open".into())),
            ..Default::default()
        },
        Arc::new(Idle),
    )
    .unwrap()
}
#[test]
fn proposing_an_edit_requires_editor_and_open_terminal_but_not_a_reviewer() {
    let base = std::env::temp_dir().join(store::new_id());
    fs::create_dir_all(&base).unwrap();
    for (level, editor) in [("protected", true), ("open", false), ("open", true)] {
        let service = ChatService::open(
            &base.join(store::new_id()),
            Config {
                project_folder: Some(Box::new(|_| None)),
                terminal_level: Some(Box::new(move || level.into())),
                delegation_reviewers: Box::new(move || {
                    assert_eq!(level, "open", "must not probe when fenced");
                    editor.then_some(DelegationReviewers { claude: false, grok: false })
                }),
                ..Default::default()
            },
            Arc::new(Idle),
        ).unwrap();
        assert_eq!(service.delegation_reviewers().is_some(), editor && level == "open");
        // Existing local proposal checks remain usable if Codex is removed.
        assert_eq!(service.delegation_available(), level == "open");
    }
    fs::remove_dir_all(&base).unwrap();
}

fn applied(s: &ChatService, cwd: &Path, content: &str) -> String {
    let chat = s
        .create_conversation(CreateConversation {
            project: Some("sample".into()),
            ..Default::default()
        })
        .unwrap()
        .1
        .id;
    let mut db = s.store().conn();
    let tx = db.transaction().unwrap();
    tx.execute("INSERT INTO external_assignments(id,conversation_id,workspace,agent,task,status,started_at) VALUES ('one',?1,?2,'codex','work','completed',1)",params![chat, workspace(cwd)]).unwrap();
    let p = json!({"state":"applied","files":[{"path":"data.json","before":null,"after":content}]});
    tx.execute(
        "INSERT INTO external_changes(assignment_id,mode,proposal) VALUES ('one','edit',?1)",
        [p.to_string()],
    )
    .unwrap();
    s.queue_project_check(&tx, "one", false).unwrap();
    tx.commit().unwrap();
    chat
}
fn result(s: &ChatService, chat: &str, project: &Path) -> Value {
    for _ in 0..200 {
        let v = s.project_checks(chat, project);
        if v["one"]["status"] != "running" {
            return v["one"].clone();
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("check did not end")
}
#[test]
fn rejected_launch_releases_only_its_own_still_empty_project() {
    let base = std::env::temp_dir().join(store::new_id());
    let project = base.join("project");
    fs::create_dir_all(&project).unwrap();
    let service = open(&base);
    let mut chat = service
        .create_conversation(CreateConversation::default())
        .unwrap()
        .1;
    let m: Message = serde_json::from_value(json!({
        "id":store::new_id(), "conversation_id":chat.id, "role":"assistant", "status":"running",
        "created_at":1, "updated_at":1, "parts":[], "attachments":[]
    }))
    .unwrap();
    chat.current_message_id = Some(m.id.clone());
    service
        .store()
        .write(|tx| {
            store::insert_message(&tx.tx, &m)?;
            store::save_conversation(&tx.tx, &chat)
        })
        .unwrap();
    let (_tx, stop) = watch::channel(false);
    let sink = TurnSink {
        svc: service.clone(),
        conversation_id: chat.id.clone(),
        message_id: m.id,
        stop,
    };
    let key = workspace(&project.canonicalize().unwrap());
    sink.bind_new_delegation("sample").unwrap();
    sink.release_new_delegation("sample", "other").unwrap();
    fs::write(project.join("notes"), "local").unwrap();
    sink.release_new_delegation("sample", &key).unwrap();
    assert!(service.saved_project_folder(&chat.id).is_ok());
    fs::remove_file(project.join("notes")).unwrap();
    sink.release_new_delegation("sample", &key).unwrap();
    assert!(!project.exists());
    assert!(service
        .store()
        .read(|c| store::get_conversation(c, &chat.id))
        .unwrap()
        .project
        .is_none());
    fs::remove_dir_all(&base).unwrap();
}
#[test]
fn signed_off_edit_resumes_only_its_local_check_and_undo_invalidates_it() {
    let base = std::env::temp_dir().join(store::new_id());
    std::fs::create_dir_all(base.join("project")).unwrap();
    let cwd = base.join("project").canonicalize().unwrap();
    let file = cwd.join("data.json");
    std::fs::write(&file, "[42]").unwrap();
    let first = open(&base);
    let chat = applied(&first, &cwd, "[42]");
    assert_eq!(
        first.project_checks(&chat, &cwd)["one"]["status"],
        "running"
    );
    drop(first);
    let next = open(&base);
    let got = result(&next, &chat, &cwd);
    assert_eq!(got["status"], "passed", "{got}");
    assert_eq!(got["details"], "JSON");
    assert_eq!(next.project_checks("another", &cwd), json!({}));
    let later = open(&base);
    assert_eq!(result(&later, &chat, &cwd), got);
    std::fs::write(&file, "[0]").unwrap();
    assert_eq!(result(&later, &chat, &cwd)["status"], "stale");
    later
        .store()
        .write(|tx| later.queue_project_check(&tx.tx, "one", true))
        .unwrap();
    assert_eq!(later.project_checks(&chat, &cwd), json!({}));
    std::fs::remove_dir_all(&base).unwrap();
}
#[test]
fn never_claim_success_on_invalid_json_or_an_unrelated_file() {
    let files = Snapshot::from([("data.json".into(), "{".into())]);
    assert_eq!(run_checks(&files, &["data.json".into()]).status, "failed");
    assert_eq!(run_checks(&files, &["other.py".into()]).status, "stale");
    let plain = Snapshot::from([("README.md".into(), "abc".into())]);
    assert_eq!(
        run_checks(&plain, &["README.md".into()]).status,
        "unsupported"
    );
}
#[test]
fn closed_review_and_failed_editor_are_never_reported_as_reviewed() {
    let state = summary(
        &json!({"id":"x","status":"completed","proposal":{"files":[{"path":"data.json","after":"private"}]},"review_dispatch":{"state":"interrupted","recovered":true}}),
        Some("claude"),
        None,
    );
    assert_eq!(state["status"], "interrupted");
    assert!(!state.to_string().contains("private"));
    assert_eq!(
        summary(&json!({"id":"y","status":"failed"}), Some("grok"), None)["status"],
        "failed"
    );
}

#[test]
fn followup_distinguishes_proposed_applied_and_undone_without_file_contents() {
    for state in ["pending", "applied", "undone"] {
        let edit = json!({
            "id": "test", "status": "completed",
            "proposal":{"state":state, "files":[{"path":"ui.html","after":"private"}]},
        });
        let receipt = summary(&edit, None, None);
        assert_eq!(receipt["proposal_state"], state);
        assert_eq!(receipt["reviewer"], "none");
        assert!(!receipt.to_string().contains("private"));
    }
}
