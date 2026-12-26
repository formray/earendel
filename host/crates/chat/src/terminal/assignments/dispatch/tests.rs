//! Exercise the durable handoff with literal scripts, never a provider.
use super::super::{
    edits,
    tests::{finished, script, Fixture, Unused},
    Plan,
};
use super::*;
use crate::{model::CreateConversation, Config};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

fn plan(copy: edits::Copy, code: &'static str) -> Plan {
    Plan {
        review: script(&copy.project(), code),
        model: None,
        discovery: None,
        grok: None,
        copy: Some(copy),
    }
}

// The only substituted boundary is the final command. Use the same manifest,
// proposal, filtered original files, stdin, process guard and result parser.
pub(super) fn review_plan(cwd: &Path, agent: &str, source: &Assignment) -> R<Plan> {
    let copy = edits::Copy::new(cwd, Some(source))?;
    let code = match agent {
        "grok" => "/bin/cat >/dev/null; /bin/sleep 120 & wait",
        "claude" if source.repair_state.is_some() || source.revision_of.is_some() => {
            r#"
            input=$(/bin/cat)
            case "$input" in *"EARENDEL_REVIEW:"*) ;; *) exit 21;; esac
            if test "$(/bin/cat notes)" = "fixed"; then
                case "$input" in *"missing field"*) ;; *) exit 22;; esac
                if test ! -f remaining; then
                    printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"result":"resolved\nEARENDEL_REVIEW: clear"}'
                    exit 0
                fi
            fi
            printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"result":"missing field\nEARENDEL_REVIEW: changes_requested"}'
        "#
        }
        "claude" => {
            r#"
            /bin/cat >/dev/null
            test ! -f offline || exit 19
            printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"result":"reviewed"}'
        "#
        }
        _ => panic!("unsupported reviewer"),
    };
    Ok(plan(copy, code))
}

pub(super) fn repair_plan(cwd: &Path, source: &Assignment) -> R<Plan> {
    let copy = edits::Copy::repair(cwd, source)?;
    let mut fix = plan(
        copy,
        r#"
        input=$(/bin/cat)
        case "$input" in *"change notes"*"missing field"*) ;; *) exit 18;; esac
        test "$(/bin/cat notes)" = "after" || exit 17
        printf '%s\n' "$MESSAGE" '{"type":"turn.completed"}'
    "#,
    );
    let response = json!({"summary":"corrected","files":[{"path":"notes","after":"fixed"}]});
    fix.review.env("MESSAGE",json!({"type":"item.completed","item":{"type":"agent_message","text":response.to_string()}}).to_string());
    Ok(fix)
}

#[test]
fn only_an_explicit_unambiguous_final_disposition_can_request_an_edit() {
    for s in [
        "Please fix this",
        "EARENDEL_REVIEW: clear",
        "no\nEARENDEL_REVIEW: changes_requested\nEARENDEL_REVIEW: clear",
        "yes\nEARENDEL_REVIEW: changes_requested\nother",
    ] {
        assert_eq!(disposition(&mut s.to_owned()), "unknown");
    }
    let mut text = "esempio\nEARENDEL_REVIEW: changes_requested".to_owned();
    assert_eq!(disposition(&mut text), "changes_requested");
    assert_eq!(text, "esempio");
}

#[test]
fn a_linked_finding_triggers_one_correction_and_one_new_review_even_after_reopen() {
    for remaining in [true, false] {
        let (f, dir, s, chat) = studio();
        if remaining {
            fs::write(dir.join("remaining"), "test").unwrap();
        }
        let root = s
            .launch_external_assignment(
                &chat,
                &dir,
                "codex",
                "change notes",
                editor(&dir),
                Route::Cycle { project: "studio" },
                None,
            )
            .unwrap();
        let limit = Instant::now() + Duration::from_secs(8);
        let items = loop {
            let items = s.list_assignments(&chat, &dir).unwrap();
            if items.len() == 4 && items.iter().all(|a| a.status == "completed") {
                break items;
            }
            assert!(Instant::now() < limit, "{items:?}");
            std::thread::sleep(Duration::from_millis(25));
        };
        let latest = items
            .iter()
            .find(|i| i.revision_of.as_ref() == Some(&root.id))
            .unwrap();
        assert_eq!(latest.task, "change notes");
        assert_eq!(items[0].source_id.as_ref(), Some(&latest.id));
        assert_eq!(
            items[0].verdict.as_deref(),
            Some(if remaining {
                "changes_requested"
            } else {
                "clear"
            })
        );
        let receipt = s
            .delegation_progress(&chat, "studio", &workspace(&dir), &root.id, Some("claude"))
            .unwrap();
        assert_eq!(receipt["revision_id"], latest.id);
        assert_eq!(
            receipt["verdict"],
            if remaining {
                "changes_requested"
            } else {
                "clear"
            }
        );
        assert!(!receipt.to_string().contains("missing field"));
        close(s);
        let s = open(&f, "open");
        s.handoff(&root.id, None).unwrap();
        s.handoff(&latest.id, None).unwrap();
        assert_eq!(s.list_assignments(&chat, &dir).unwrap().len(), 4);
        assert!(s.change_assignment(&chat, &dir, &root.id, false).is_err());
        assert_eq!(fs::read_to_string(dir.join("notes")).unwrap(), "before");
        s.change_assignment(&chat, &dir, &latest.id, false).unwrap();
        assert_eq!(fs::read_to_string(dir.join("notes")).unwrap(), "fixed");
        s.change_assignment(&chat, &dir, &latest.id, true).unwrap();
        assert_eq!(fs::read_to_string(dir.join("notes")).unwrap(), "before");
    }
}

fn open(f: &Fixture, level: &'static str) -> ChatService {
    let dir = f.0.join("studio");
    ChatService::open(
        &f.0.join("chat"),
        Config {
            project_folder: Some(Box::new(move |name| Some((name.into(), dir.clone())))),
            terminal_level: Some(Box::new(move || level.into())),
            ..Default::default()
        },
        Arc::new(Unused),
    )
    .unwrap()
}

fn close(service: ChatService) {
    let weak = Arc::downgrade(&service.0);
    drop(service);
    let deadline = Instant::now() + Duration::from_secs(5);
    while weak.strong_count() > 0 {
        assert!(Instant::now() < deadline, "a worker retained the host");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn studio() -> (Fixture, PathBuf, ChatService, String) {
    let f = Fixture::new();
    let dir = f.0.join("studio");
    fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    fs::write(dir.join("notes"), "before").unwrap();
    let s = open(&f, "open");
    let chat = s
        .create_conversation(CreateConversation {
            project: Some("studio".into()),
            ..Default::default()
        })
        .unwrap()
        .1
        .id;
    (f, dir, s, chat)
}

fn editor(dir: &Path) -> Plan {
    let mut editor = plan(
        edits::Copy::new(dir, None).unwrap(),
        r#"
        /bin/cat >/dev/null
        printf '%s\n' "$MESSAGE" '{"type":"turn.completed"}'
    "#,
    );
    let proposal = json!({"summary":"proposed","files":[{"path":"notes","after":"after"}]});
    editor.review.env("MESSAGE",json!({"type":"item.completed","item":{"type":"agent_message","text":proposal.to_string()}}).to_string());
    editor
}

// Reproduce the exact durable boundary after a successful edit transaction
// and before its worker acquires the project lock. No sleep-based crash race.
fn queued(s: &ChatService, chat: &str, dir: &Path, reviewer: &str) -> String {
    s.launch_assignment(chat, dir, "codex", "change notes", editor(dir))
        .unwrap();
    let edit = finished(s, chat, dir);
    assert_eq!(edit.status, "completed");
    s.store()
        .write(|tx| {
            register(
                &tx.tx,
                &edit,
                Route::Authorize {
                    project: "studio",
                    reviewer,
                },
            )
        })
        .unwrap();
    edit.id
}

fn wait(s: &ChatService, chat: &str, dir: &Path, expected: &str) -> Vec<Assignment> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let items = s.list_assignments(chat, dir).unwrap();
        let ready = if expected == "blocked" {
            items.iter().any(|a| {
                a.review_dispatch
                    .as_ref()
                    .is_some_and(|d| d.state == "blocked")
            })
        } else {
            items
                .iter()
                .any(|a| a.source_id.is_some() && a.status == expected)
        };
        if ready {
            return items;
        }
        assert!(
            Instant::now() < deadline,
            "expected {expected}, got {items:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn edit_consent_is_atomic_and_regular_completion_dispatches_once() {
    let (_f, dir, s, chat) = studio();
    let start = s
        .launch_external_assignment(
            &chat,
            &dir,
            "codex",
            "change notes",
            editor(&dir),
            Route::Authorize {
                project: "studio",
                reviewer: "claude",
            },
            None,
        )
        .unwrap();
    assert_eq!(start.review_dispatch.unwrap().state, "queued");
    let items = wait(&s, &chat, &dir, "completed");
    assert_eq!(items.len(), 2);
    let state = items
        .iter()
        .find(|a| a.id == start.id)
        .unwrap()
        .review_dispatch
        .as_ref()
        .unwrap();
    assert_eq!(state.state, "launched");
    assert!(!state.recovered);
    assert_eq!(fs::read_to_string(dir.join("notes")).unwrap(), "before");
}

#[test]
fn restart_sends_only_a_pending_authorized_copy_once_even_with_competing_workers() {
    let (f, dir, s, chat) = studio();
    let id = queued(&s, &chat, &dir, "claude");
    close(s);
    let s = open(&f, "open");
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                s.handoff(&id, None).unwrap();
            });
        }
    });
    let items = wait(&s, &chat, &dir, "completed");
    assert_eq!(items.len(), 2);
    let state = items
        .iter()
        .find(|a| a.id == id)
        .unwrap()
        .review_dispatch
        .as_ref()
        .unwrap();
    assert!(state.recovered);
    assert_eq!(state.state, "launched");
    let child = items
        .iter()
        .find(|a| Some(&a.id) == state.review_id.as_ref())
        .unwrap();
    assert_eq!(child.result, "reviewed");
    assert_eq!(child.source_id.as_ref(), Some(&id));
    close(s);
    let s = open(&f, "open");
    s.handoff(&id, None).unwrap();
    assert_eq!(s.list_assignments(&chat, &dir).unwrap().len(), 2);
}

#[test]
fn interrupted_and_failed_reviews_are_never_sent_again() {
    for reviewer in ["grok", "claude"] {
        let (f, dir, s, chat) = studio();
        if reviewer == "claude" {
            fs::write(dir.join("offline"), "fixture").unwrap();
        }
        let id = queued(&s, &chat, &dir, reviewer);
        close(s);
        let s = open(&f, "open");
        let items = wait(
            &s,
            &chat,
            &dir,
            if reviewer == "grok" {
                "running"
            } else {
                "failed"
            },
        );
        let child = items
            .iter()
            .find(|a| a.source_id.is_some())
            .unwrap()
            .id
            .clone();
        close(s);
        let s = open(&f, "open");
        s.handoff(&id, None).unwrap();
        let items = s.list_assignments(&chat, &dir).unwrap();
        assert_eq!(items.len(), 2);
        let status = &items.iter().find(|a| a.id == child).unwrap().status;
        if reviewer == "grok" {
            assert_eq!(status, "interrupted");
            assert_eq!(
                items
                    .iter()
                    .find(|a| a.id == id)
                    .unwrap()
                    .review_dispatch
                    .as_ref()
                    .unwrap()
                    .state,
                "interrupted"
            );
        } else {
            assert_eq!(status, "failed");
        }
    }
}

#[test]
fn stop_scopes_the_queue_editor_and_running_reviewer_by_chat_and_project() {
    let (f, dir, s, chat) = studio();
    let first = queued(&s, &chat, &dir, "claude");
    s.cancel_project_delegation(&chat, "other", &first);
    assert_eq!(
        s.list_assignments(&chat, &dir).unwrap()[0]
            .review_dispatch
            .as_ref()
            .unwrap()
            .state,
        "queued"
    );
    s.cancel_project_delegation(&chat, "studio", &first);
    let second = queued(&s, &chat, &dir, "grok");
    s.handoff(&second, None).unwrap();
    let busy = wait(&s, &chat, &dir, "running");
    assert_eq!(busy.len(), 3);
    s.cancel_project_delegation(&chat, "studio", &first);
    assert_eq!(
        s.list_assignments(&chat, &dir).unwrap()[0].status,
        "running"
    );
    s.cancel_project_delegation(&chat, "studio", &second);
    let pending = plan(
        edits::Copy::new(&dir, None).unwrap(),
        "/bin/sleep 120 & wait",
    );
    let third = s
        .launch_external_assignment(
            &chat,
            &dir,
            "codex",
            "edit",
            pending,
            Route::Authorize {
                project: "studio",
                reviewer: "claude",
            },
            None,
        )
        .unwrap();
    s.cancel_project_delegation(&chat, "studio", &third.id);
    close(s);
    let s = open(&f, "open");
    for id in [&first, &second, &third.id] {
        s.handoff(id, None).unwrap();
    }
    let items = s.list_assignments(&chat, &dir).unwrap();
    assert_eq!(items.len(), 4);
    assert_eq!(items.iter().filter(|a| a.status == "cancelled").count(), 2);
    assert!(items.iter().all(|a| a.status != "running"));
}

#[test]
fn changed_permission_folder_or_manifest_blocks_recovery_without_future_retry() {
    for reason in ["protected", "workspace", "manifest", "reviewer"] {
        let (f, dir, s, chat) = studio();
        let id = queued(&s, &chat, &dir, "claude");
        match reason {
            "workspace" => {
                fs::rename(&dir, f.0.join("old")).unwrap();
                fs::create_dir(&dir).unwrap();
                fs::write(dir.join("notes"), "before").unwrap();
            }
            "manifest" => fs::write(dir.join("notes"), "changed").unwrap(),
            "reviewer" => {
                s.store().conn().execute("UPDATE external_review_plans SET reviewer='invalid' WHERE assignment_id=?1",[&id]).unwrap();
            }
            _ => {}
        }
        close(s);
        let s = open(
            &f,
            if reason == "protected" {
                "protected"
            } else {
                "open"
            },
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let state: String = s
                .store()
                .conn()
                .query_row(
                    "SELECT state FROM external_review_dispatch WHERE assignment_id=?1",
                    [&id],
                    |r| r.get(0),
                )
                .unwrap();
            if state == "blocked" {
                break;
            }
            assert!(Instant::now() < deadline, "{reason}: {state}");
            std::thread::sleep(Duration::from_millis(20));
        }
        close(s);
        let s = open(&f, "open");
        s.handoff(&id, None).unwrap();
        let sent: i64 = s
            .store()
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM external_changes WHERE source_id=?1",
                [&id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(sent, 0);
    }
}

#[test]
fn legacy_plan_without_identity_never_grants_new_automatic_permission() {
    let (f, dir, s, chat) = studio();
    let id = queued(&s, &chat, &dir, "claude");
    s.store()
        .conn()
        .execute(
            "DELETE FROM external_review_dispatch WHERE assignment_id=?1",
            [&id],
        )
        .unwrap();
    close(s);
    let s = open(&f, "open");
    s.handoff(&id, None).unwrap();
    let items = s.list_assignments(&chat, &dir).unwrap();
    assert_eq!(items.len(), 1);
    assert!(items[0].review_dispatch.is_none());
}

#[test]
fn confirmation_is_bound_to_the_exact_folder_and_reviewer_before_cli_discovery() {
    let (f, dir, s, chat) = studio();
    let approved = workspace(&dir);
    let (_stop, rx) = tokio::sync::watch::channel(false);
    fs::rename(&dir, f.0.join("old")).unwrap();
    fs::create_dir(&dir).unwrap();
    assert_eq!(
        s.delegate_confirmed(
            &chat,
            "studio",
            "edit",
            Some("claude"),
            &approved,
            rx.clone()
        )
        .unwrap_err(),
        "project_changed"
    );
    assert_eq!(
        s.delegate_confirmed(&chat, "studio", "edit", Some("other"), &workspace(&dir), rx)
            .unwrap_err(),
        "invalid"
    );
    assert!(s.list_assignments(&chat, &dir).unwrap().is_empty());
}

#[test]
fn revoked_confirmation_or_level_after_copy_starts_no_cli() {
    let (f, dir, s, chat) = studio();
    let (stop, rx) = tokio::sync::watch::channel(false);
    let prepared = editor(&dir);
    stop.send(true).unwrap();
    assert_eq!(
        s.launch_external_assignment(
            &chat,
            &dir,
            "codex",
            "edit",
            prepared,
            Route::Manual,
            Some(rx)
        )
        .unwrap_err()
        .code,
        "cancelled"
    );
    assert!(s.list_assignments(&chat, &dir).unwrap().is_empty());
    close(s);
    let s = open(&f, "protected");
    let (_stop, rx) = tokio::sync::watch::channel(false);
    assert_eq!(
        s.launch_external_assignment(
            &chat,
            &dir,
            "codex",
            "edit",
            editor(&dir),
            Route::Manual,
            Some(rx)
        )
        .unwrap_err()
        .code,
        "level"
    );
    assert!(s.list_assignments(&chat, &dir).unwrap().is_empty());
}

#[test]
fn stop_in_the_gap_after_edit_blocks_the_waiting_handoff_and_restart() {
    let (f, dir, s, chat) = studio();
    let (stop, rx) = tokio::sync::watch::channel(false);
    let scope = lock(&s.0.project_actions);
    s.launch_external_assignment(
        &chat,
        &dir,
        "codex",
        "edit",
        editor(&dir),
        Route::Authorize {
            project: "studio",
            reviewer: "claude",
        },
        Some(rx),
    )
    .unwrap();
    let edit = finished(&s, &chat, &dir);
    assert_eq!(edit.status, "completed");
    stop.send(true).unwrap();
    drop(scope);
    assert_eq!(wait(&s, &chat, &dir, "blocked").len(), 1);
    close(s);
    let s = open(&f, "open");
    s.handoff(&edit.id, None).unwrap();
    assert_eq!(s.list_assignments(&chat, &dir).unwrap().len(), 1);
}

#[test]
fn stop_from_the_turn_follows_the_live_reviewer() {
    let (f, dir, s, chat) = studio();
    let (stop, rx) = tokio::sync::watch::channel(false);
    let edit = s
        .launch_external_assignment(
            &chat,
            &dir,
            "codex",
            "edit",
            editor(&dir),
            Route::Authorize {
                project: "studio",
                reviewer: "grok",
            },
            Some(rx),
        )
        .unwrap();
    assert_eq!(wait(&s, &chat, &dir, "running").len(), 2);
    stop.send(true).unwrap();
    assert_eq!(wait(&s, &chat, &dir, "cancelled").len(), 2);
    close(s);
    let s = open(&f, "open");
    s.handoff(&edit.id, None).unwrap();
    assert_eq!(s.list_assignments(&chat, &dir).unwrap().len(), 2);
}
