//! Explicit decisions and a separate index of project work. Resolve the
//! workspace from the saved chat, never from a caller-supplied path.

mod history;
mod recall;

use super::*;
use rusqlite::{params, Connection};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const MAX_NOTES: usize = 20;
const MAX_CHARS: usize = 1000;
const PROJECT_CHARS: usize = 4000;

#[derive(Debug, PartialEq, Serialize)]
pub struct ProjectNote {
    pub id: String,
    pub conversation_id: String,
    pub text: String,
    pub created_at: i64,
}

/// Recreating a project at the same path or retargeting its symlink must
/// not reveal notes belonging to a different project.
fn scope(conv: &Conversation, folder: &Path) -> R<String> {
    let mut key = folder.as_os_str().as_encoded_bytes().to_vec();
    key.push(0);
    key.extend_from_slice(conv.project.as_deref().unwrap_or_default().as_bytes());
    key.extend_from_slice(&folder.metadata()?.ino().to_le_bytes());
    Ok(store::sha256_hex(&key))
}

fn notes(c: &Connection, workspace: &str) -> R<Vec<ProjectNote>> {
    let mut stmt = c.prepare(
        "SELECT id, conversation_id, text, created_at FROM project_notes
         WHERE workspace = ?1 ORDER BY created_at DESC, rowid DESC",
    )?;
    let rows = stmt.query_map([workspace], |row| {
        Ok(ProjectNote {
            id: row.get(0)?,
            conversation_id: row.get(1)?,
            text: row.get(2)?,
            created_at: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

impl ChatService {
    fn saved_project(&self, c: &Connection, id: &str) -> R<(Conversation, PathBuf)> {
        if is_temporary(id) {
            return Err(StoreError::invalid("a saved conversation is required"));
        }
        let conv = store::get_conversation(c, id)?;
        let folder = conv
            .project
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .and_then(|name| self.0.config.project_folder.as_ref()?(name))
            .and_then(|(_, path)| path.canonicalize().ok())
            .filter(|path| path.is_dir())
            .ok_or_else(|| StoreError::not_found("project folder"))?;
        Ok((conv, folder))
    }

    /// The exact folder named by this saved chat. Never reuse an earlier job's
    /// directory when the chat moved or the project no longer exists.
    pub(crate) fn saved_project_folder(&self, conversation: &str) -> R<PathBuf> {
        self.store()
            .read(|c| self.saved_project(c, conversation).map(|(_, dir)| dir))
    }

    pub fn project_notes(&self, conversation: &str) -> R<Vec<ProjectNote>> {
        self.store().read(|c| {
            let (conv, folder) = self.saved_project(c, conversation)?;
            notes(c, &scope(&conv, &folder)?)
        })
    }

    pub fn add_project_note(&self, conversation: &str, text: &str) -> R<ProjectNote> {
        let text = text.trim();
        if text.is_empty() {
            return Err(StoreError::new("empty", "write a project note"));
        }
        if text.chars().count() > MAX_CHARS {
            return Err(StoreError::new(
                "too_long",
                "a note can contain at most 1000 characters",
            ));
        }
        if text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
        {
            return Err(StoreError::invalid("control characters in project note"));
        }
        self.store().write(|tx| {
            let c = &tx.tx;
            let (conv, folder) = self.saved_project(c, conversation)?;
            let workspace = scope(&conv, &folder)?;
            let existing = notes(c, &workspace)?;
            let total = existing
                .iter()
                .map(|n| n.text.chars().count())
                .sum::<usize>();
            let count = existing.len();
            // Retrying the same save after a lost response must not consume
            // another slot or change which conversation the note came from.
            if let Some(saved) = existing
                .into_iter()
                .find(|n| n.conversation_id == conversation && n.text == text)
            {
                return Ok(saved);
            }
            if count >= MAX_NOTES || total + text.chars().count() > PROJECT_CHARS {
                return Err(StoreError::new(
                    "full",
                    "a project can contain at most 20 notes and 4000 characters",
                ));
            }
            let note = ProjectNote {
                id: store::new_id(),
                conversation_id: conversation.into(),
                text: text.into(),
                created_at: store::now_ms(),
            };
            c.execute(
                "INSERT INTO project_notes(id, workspace, conversation_id, text, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    note.id,
                    workspace,
                    note.conversation_id,
                    note.text,
                    note.created_at
                ],
            )?;
            Ok(note)
        })
    }

    pub fn delete_project_note(&self, conversation: &str, id: &str) -> R<()> {
        self.store().write(|tx| {
            let c = &tx.tx;
            let (conv, folder) = self.saved_project(c, conversation)?;
            let removed = c.execute(
                "DELETE FROM project_notes WHERE workspace = ?1 AND id = ?2",
                params![scope(&conv, &folder)?, id],
            )?;
            if removed == 0 {
                return Err(StoreError::not_found("project note"));
            }
            Ok(())
        })
    }

    /// Read only for a local model. Compare with the original turn to avoid
    /// crossing project boundaries if the person moved the chat mid-turn.
    pub fn project_notes_for_turn(&self, turn: &Conversation, root: &Path) -> R<Vec<String>> {
        if turn.temporary || !turn.personal_memory || turn.project.is_none() {
            return Ok(Vec::new());
        }
        self.store().read(|c| {
            let (current, folder) = self.saved_project(c, &turn.id)?;
            if !current.personal_memory || current.project != turn.project || folder != root {
                return Ok(Vec::new());
            }
            Ok(notes(c, &scope(&current, &folder)?)?
                .into_iter()
                .map(|n| n.text)
                .collect())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    mod recall;

    struct NoTurns;
    impl Runner for NoTurns {
        fn run(&self, _: TurnInput, _: TurnSink) -> TurnFuture {
            panic!("managing notes never runs a model");
        }
    }

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("earendel-project-memory-{}", store::new_id()));
            for name in ["one", "two"] {
                fs::create_dir_all(path.join(name)).unwrap();
            }
            Self(path.canonicalize().unwrap())
        }
        fn open(&self) -> ChatService {
            let projects = self.0.clone();
            let config = Config {
                project_folder: Some(Box::new(move |name| match name {
                    "one" | "two" => Some((name.into(), projects.join(name))),
                    _ => None,
                })),
                ..Config::default()
            };
            ChatService::open(&self.0.join("chat"), config, Arc::new(NoTurns)).unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn chat(svc: &ChatService, name: &str) -> Conversation {
        svc.create_conversation(CreateConversation {
            project: Some(name.into()),
            ..Default::default()
        })
        .unwrap()
        .1
    }

    fn example_job(svc: &ChatService, origin: &Conversation, folder: &Path) -> Job {
        let mut job: Job = serde_json::from_value(json!({
            "id":store::new_id(), "conversation_id":origin.id, "message_id":"answer",
            "request":"PRIVATE request", "project":origin.project, "project_dir":folder,
            "status":"running", "started_at":10, "steps":[], "changes":[]
        }))
        .unwrap();
        svc.store()
            .write(|tx| store::save_job(&tx.tx, &job))
            .unwrap();
        svc.remember_project_job(&origin.id, &job.id, folder)
            .unwrap();
        assert!(svc.project_history(&origin.id).unwrap().is_empty());
        job.status = JobStatus::Delivered;
        job.finished_at = Some(20);
        job.delivery = Some(serde_json::from_value(json!({
            "summary":"PRIVATE claim", "commands":[],
            "files":[{"attachment_id":"f", "name":"report.py", "size":12, "media_type":"text/plain"},
                     {"attachment_id":"g", "name":".env", "size":42, "media_type":"text/plain"}],
            "checks":[{"name":"PRIVATE check", "ok":false, "detail":"PRIVATE error"}],
            "runs":[{"command":"python3 report.py PRIVATE", "output":"55\n", "exit_code":0},
                    {"command":"echo PRIVATE", "output":"PRIVATE\n", "exit_code":1}]
        })).unwrap());
        svc.store()
            .write(|tx| store::save_job(&tx.tx, &job))
            .unwrap();
        job
    }

    #[test]
    fn history_reads_actual_job_facts_after_reopening_and_respects_undo_and_deletion() {
        let f = Fixture::new();
        let svc = f.open();
        let folder = f.0.join("one");
        let origin = chat(&svc, "one");
        let mut job = example_job(&svc, &origin, &folder);
        drop(svc);
        let svc = f.open();
        let next = chat(&svc, "one");
        let facts = svc.project_history_for_turn(&next, &folder).unwrap();
        assert_eq!(facts.len(), 1);
        let row = &facts[0];
        assert_eq!(row.status, "delivered");
        assert_eq!(row.files, ["report.py"]);
        assert_eq!(row.runs[0].number.as_deref(), Some("55"));
        assert_eq!(row.runs[1].exit_code, Some(1));
        assert_eq!(row.checks_failed, 1);
        let rendered = json!(facts).to_string();
        assert!(!rendered.contains("PRIVATE") && !rendered.contains(".env"));
        assert!(svc
            .project_history(&chat(&svc, "two").id)
            .unwrap()
            .is_empty());
        assert!(svc
            .project_history_for_turn(&next, &f.0.join("two"))
            .unwrap()
            .is_empty());
        job.undone = Some(true);
        svc.store()
            .write(|tx| store::save_job(&tx.tx, &job))
            .unwrap();
        assert_eq!(svc.project_history(&next.id).unwrap()[0].status, "undone");
        svc.delete_conversation(&origin.id).unwrap();
        assert!(svc.project_history(&next.id).unwrap().is_empty());
    }

    #[test]
    fn history_checks_consent_when_starting_and_when_reading_and_rejects_replaced_folders() {
        let f = Fixture::new();
        let svc = f.open();
        let folder = f.0.join("one");
        let origin = chat(&svc, "one");
        let next = chat(&svc, "one");
        let memory = |id: &str, on| {
            svc.patch_conversation(
                id,
                PatchConversation {
                    personal_memory: Some(on),
                    ..Default::default()
                },
            )
            .unwrap();
        };
        memory(&origin.id, false);
        example_job(&svc, &origin, &folder);
        memory(&origin.id, true);
        assert!(svc.project_history(&next.id).unwrap().is_empty());
        example_job(&svc, &origin, &folder);
        memory(&next.id, false);
        assert!(svc
            .project_history_for_turn(&next, &folder)
            .unwrap()
            .is_empty());
        memory(&next.id, true);
        memory(&origin.id, false);
        assert!(svc.project_history(&next.id).unwrap().is_empty());
        memory(&origin.id, true);
        assert_eq!(svc.project_history(&next.id).unwrap().len(), 1);
        let mut temp = next.clone();
        temp.temporary = true;
        assert!(svc
            .project_history_for_turn(&temp, &folder)
            .unwrap()
            .is_empty());
        fs::rename(&folder, f.0.join("old")).unwrap();
        fs::create_dir(&folder).unwrap();
        assert!(svc.project_history(&next.id).unwrap().is_empty());
    }

    #[test]
    fn history_follows_an_applied_proposal_without_copying_the_task_or_file_text() {
        let f = Fixture::new();
        let svc = f.open();
        let origin = chat(&svc, "one");
        let next = chat(&svc, "one");
        let proposal = |state: &str| {
            json!({"state":state,"files":[{"path":"src/main.rs","before":null,"after":"PRIVATE content"}]}).to_string()
        };
        svc.store().write(|tx| {
            tx.tx.execute("INSERT INTO external_assignments(id,conversation_id,workspace,agent,task,status,started_at)
                VALUES ('x',?1,'local','codex','PRIVATE task','completed',5)", [&origin.id])?;
            tx.tx.execute("INSERT INTO external_changes(assignment_id,mode,proposal)
                VALUES ('x','edit',?1)", [proposal("applied")])?;
            tx.tx.execute("INSERT INTO external_review_plans VALUES ('x','claude')", [])?;
            svc.remember_project_edit(&tx.tx, &origin.id, "x", &f.0.join("one"))
        }).unwrap();
        let entries = svc.project_history(&next.id).unwrap();
        assert_eq!(entries[0].files, ["src/main.rs"]);
        assert_eq!(entries[0].source, "codex");
        assert_eq!(entries[0].status, "applied");
        assert!(entries[0].reviews.is_empty(), "a plan is not a review");
        assert_eq!(entries[0].next, Some("test_modified_files"));
        svc.store().write(|tx| {
            for (id, source, chat, workspace, agent, status, at) in [
                ("a", "x", &origin.id, "local", "claude", "failed", 6),
                ("b", "x", &origin.id, "local", "claude", "completed", 7),
                ("c", "x", &origin.id, "local", "grok", "interrupted", 8),
                ("d", "x", &origin.id, "local", "codex", "completed", 9),
                ("e", "x", &next.id, "local", "grok", "completed", 10),
                ("f", "x", &origin.id, "elsewhere", "grok", "completed", 11),
                ("g", "another", &origin.id, "local", "grok", "completed", 12),
                ("h", "x", &origin.id, "local", "grok", "PRIVATE status", 13),
            ] {
                tx.tx.execute("INSERT INTO external_assignments(id,conversation_id,workspace,agent,task,status,result,started_at)
                    VALUES (?1,?2,?3,?4,'PRIVATE prompt',?5,'PRIVATE opinion',?6)",
                    params![id, chat, workspace, agent, status, at])?;
                tx.tx.execute("INSERT INTO external_changes(assignment_id,mode,source_id) VALUES (?1,'review',?2)",
                    params![id, source])?;
            }
            Ok(())
        }).unwrap();
        let entries = svc
            .project_history_for_turn(&next, &f.0.join("one"))
            .unwrap();
        assert_eq!(
            json!(entries[0].reviews),
            json!([
                {"agent":"grok","status":"interrupted"}, {"agent":"claude","status":"completed"}
            ])
        );
        assert!(entries[0].runs.is_empty());
        assert_eq!(entries[0].next, Some("test_modified_files"));
        assert!(!json!(entries).to_string().contains("PRIVATE"));
        for (status, exit, suggested) in [
            ("passed", Some(0), None),
            ("failed", Some(1), Some("review_failures")),
            ("interrupted", None, Some("inspect_interruption")),
            ("stale", None, Some("test_modified_files")),
            ("running", None, None),
            ("unsupported", None, Some("test_modified_files")),
        ] {
            svc.store().write(|tx| {
                tx.tx.execute("INSERT OR REPLACE INTO external_checks(assignment_id,status,exit_code,checked_at,details,fingerprint)
                    VALUES ('x',?1,?2,?3,'PRIVATE transcript','')", params![status, exit, store::now_ms()])?;
                Ok(())
            }).unwrap();
            let (_, rows) = svc
                .project_memory_for_query(&next, &f.0.join("one"), "Codex")
                .unwrap();
            assert_eq!(rows[0].next, suggested);
            assert_eq!(rows[0].verification.as_ref().unwrap().status, status);
            assert!(!json!(rows).to_string().contains("PRIVATE"));
        }
        let folder = f.0.join("one");
        fs::write(folder.join("example.json"), "{}").unwrap();
        let hash = crate::service::coordination::project_fingerprint(&folder).unwrap();
        svc.store().write(|tx|{
            tx.tx.execute("UPDATE external_checks SET status='passed',exit_code=0,fingerprint=?1 WHERE assignment_id='x'",[&hash])?;
            Ok(())
        }).unwrap();
        let checked = svc.project_history(&next.id).unwrap();
        assert_eq!(checked[0].verification.as_ref().unwrap().status, "passed");
        assert!(!json!(checked).to_string().contains(&hash));
        fs::write(folder.join("example.json"), "changed").unwrap();
        let (_, changed) = svc
            .project_memory_for_query(&next, &folder, "Codex")
            .unwrap();
        let receipt = changed[0].verification.as_ref().unwrap();
        assert_eq!(receipt.status, "stale");
        assert_eq!(receipt.exit_code, None);
        assert_eq!(changed[0].next, Some("test_modified_files"));
        svc.store()
            .write(|tx| {
                tx.tx.execute(
                    "UPDATE external_changes SET proposal=?1 WHERE assignment_id='x'",
                    [proposal("undone")],
                )?;
                Ok(())
            })
            .unwrap();
        let undone = svc.project_history(&next.id).unwrap();
        assert_eq!(undone[0].status, "undone");
        assert_eq!(undone[0].reviews.len(), 2);
        assert_eq!(undone[0].next, None);
        assert!(undone[0].verification.is_none());
    }

    #[test]
    fn survives_reopen_and_only_same_project_can_read_or_remove() {
        let f = Fixture::new();
        let svc = f.open();
        let origin = chat(&svc, "one");
        let saved = svc
            .add_project_note(&origin.id, "  Median in milliseconds  ")
            .unwrap();
        assert_eq!(saved.text, "Median in milliseconds");
        assert_eq!(saved.conversation_id, origin.id);
        assert_eq!(
            saved,
            svc.add_project_note(&origin.id, &saved.text).unwrap()
        );
        assert_eq!(fs::read_dir(f.0.join("one")).unwrap().count(), 0);
        drop(svc);
        let svc = f.open();
        let next = chat(&svc, "one");
        let outside = chat(&svc, "two");
        assert_eq!(
            svc.project_notes(&next.id).unwrap().as_slice(),
            std::slice::from_ref(&saved)
        );
        assert!(svc.project_notes(&outside.id).unwrap().is_empty());
        assert_eq!(
            svc.delete_project_note(&outside.id, &saved.id)
                .unwrap_err()
                .code,
            "not_found"
        );
        assert_eq!(
            svc.project_notes_for_turn(&next, &f.0.join("one")).unwrap(),
            ["Median in milliseconds"]
        );
        assert!(svc
            .project_notes_for_turn(&next, &f.0.join("two"))
            .unwrap()
            .is_empty());
        svc.delete_project_note(&next.id, &saved.id).unwrap();
        assert!(svc.project_notes(&origin.id).unwrap().is_empty());
    }

    #[test]
    fn moving_chat_does_not_move_notes_and_deleting_origin_erases_them() {
        let f = Fixture::new();
        let svc = f.open();
        let origin = chat(&svc, "one");
        let other = chat(&svc, "one");
        svc.add_project_note(&origin.id, "Use metric units")
            .unwrap();
        svc.patch_conversation(
            &origin.id,
            PatchConversation {
                project: Some(Some("two".into())),
                ..Default::default()
            },
        )
        .unwrap();
        svc.add_project_note(&origin.id, "Use imperial units")
            .unwrap();
        assert!(svc
            .project_notes_for_turn(&origin, &f.0.join("one"))
            .unwrap()
            .is_empty());
        assert_eq!(
            svc.project_notes(&origin.id).unwrap()[0].text,
            "Use imperial units"
        );
        assert_eq!(
            svc.project_notes(&other.id).unwrap()[0].text,
            "Use metric units"
        );
        svc.delete_conversation(&origin.id).unwrap();
        assert!(svc.project_notes(&other.id).unwrap().is_empty());
        assert!(svc.project_notes(&chat(&svc, "two").id).unwrap().is_empty());
    }

    #[test]
    fn no_temporary_missing_or_replaced_project_and_no_implicit_access_when_off() {
        let f = Fixture::new();
        let svc = f.open();
        let temp = svc
            .create_conversation(CreateConversation {
                temporary: Some(true),
                project: Some("one".into()),
                ..Default::default()
            })
            .unwrap()
            .1;
        assert!(svc.add_project_note(&temp.id, "private").is_err());
        assert!(svc.project_notes(&temp.id).is_err());
        let origin = chat(&svc, "one");
        svc.add_project_note(&origin.id, "Private").unwrap();
        svc.patch_conversation(
            &origin.id,
            PatchConversation {
                personal_memory: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(svc
            .project_notes_for_turn(&origin, &f.0.join("one"))
            .unwrap()
            .is_empty());
        fs::rename(f.0.join("one"), f.0.join("old")).unwrap();
        assert!(svc.saved_project_folder(&origin.id).is_err());
        assert!(svc.project_notes(&origin.id).is_err());
        fs::create_dir(f.0.join("one")).unwrap();
        assert!(svc.project_notes(&origin.id).unwrap().is_empty());
    }

    #[test]
    fn size_and_count_budgets_are_shared_across_conversations() {
        let f = Fixture::new();
        let svc = f.open();
        let a = chat(&svc, "one").id;
        let b = chat(&svc, "one").id;
        assert_eq!(svc.add_project_note(&a, " \n ").unwrap_err().code, "empty");
        assert_eq!(
            svc.add_project_note(&a, &"è".repeat(1001))
                .unwrap_err()
                .code,
            "too_long"
        );
        for ch in ["è", "ç", "∆", "é"] {
            svc.add_project_note(&a, &ch.repeat(1000)).unwrap();
        }
        assert_eq!(svc.add_project_note(&b, "x").unwrap_err().code, "full");
        let other = chat(&svc, "two").id;
        for i in 0..MAX_NOTES {
            svc.add_project_note(&other, &i.to_string()).unwrap();
        }
        assert_eq!(svc.add_project_note(&other, "x").unwrap_err().code, "full");
    }
}
