//! A chat job's commands and their saved output (chat protocol §4.5), read from the journals in its
//! project folder: the journals whose `job_start` names the job by its chat key ([`super::gate::key`]).
//! An output id is `<journal job id>.<stream number>`.
//!
//! The review, undo and redo of a chat's job (§4.8) are the `/earendel/projects` controller's own
//! (`review_last_job`, `restore_job`, `redo_job`) on the job's project, `chat/<name>`: the same
//! check of the folder and of the person, the same previews stopped, the same journal. Only the ids
//! change: the journal names its jobs by their own ids, the chat by its job ids, and each journal's
//! `job_start.chat_id` ties the two.

use crate::developer_sessions::{chat_projects, SessError};
use earendel_chat::model::{Job, JobCommand, JobRedo, JobReview, JobUndo, RestoredFile, ReviewFile, ReviewJob, UndoStopped, UndoneJob};
use earendel_chat::UndoRefused;
use earendel_job::journal::{self, CommandRecord};
use serde_json::{json, Value};
use std::path::{Component, Path};

pub struct Journals;

fn records(job: &Job) -> Result<Vec<CommandRecord>, String> {
    let key = super::gate::key(&job.conversation_id, &job.message_id, &job.id);
    journal::chat_commands(Path::new(&job.project_dir), &key).map_err(|e| e.to_string())
}

fn output_id(record: &CommandRecord) -> Option<String> {
    record.stream.map(|n| format!("{}.{n}", record.job_id))
}

impl earendel_chat::JobJournal for Journals {
    fn commands(&self, job: &Job) -> Result<Vec<JobCommand>, String> {
        Ok(records(job)?
            .into_iter()
            .map(|r| JobCommand {
                check_passed: r.check_passed.then_some(true),
                output_id: output_id(&r),
                call_id: r.call_id,
                command: r.line,
                cwd: r.cwd,
                profile: r.profile,
                path: r.path,
                started_at: r.started_ms,
                ended_at: r.ended_ms,
                exit_code: r.exit_code,
                timed_out: r.timed_out,
                cancelled: r.cancelled,
                running: r.running,
            })
            .collect())
    }

    fn output(&self, job: &Job, wanted: &str) -> Result<Option<Vec<u8>>, String> {
        // Only an output of this job's own commands.
        let Some(record) = records(job)?.into_iter().find(|r| output_id(r).as_deref() == Some(wanted)) else {
            return Ok(None);
        };
        let stream = record.stream.expect("an output id names a stream");
        match journal::command_output(Path::new(&job.project_dir), &record.job_id, stream) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn review(&self, job: &Job) -> Result<JobReview, UndoRefused> {
        let (sessions, _) = crate::task_loop::app::native_controller();
        let project = Project::of(sessions.base.as_path(), job, crate::developer_sessions::owner_folder(&person()).as_deref())?;
        let review = sessions.review_last_job(&person(), &json!(project.id)).map_err(refusal)?;
        Ok(project.review(&review))
    }

    fn undo(&self, job: &Job, through: Option<&str>, skip_changed: bool) -> Result<JobUndo, UndoRefused> {
        let (sessions, resources) = crate::task_loop::app::native_controller();
        let project = Project::of(sessions.base.as_path(), job, crate::developer_sessions::owner_folder(&person()).as_deref())?;
        let newest = project.journal_of(job)?;
        let body = match through {
            None => json!({"job_id": newest, "skip_changed": skip_changed}),
            Some(oldest) => json!({"job_id": project.journal_named(oldest)?, "last_job_id": newest, "skip_changed": skip_changed}),
        };
        let undone = sessions.restore_job(resources, &person(), &Value::Null, &json!(project.id), &body).map_err(refusal)?;
        Ok(project.undo(&undone))
    }

    fn redo(&self, job: &Job) -> Result<JobRedo, UndoRefused> {
        let (sessions, resources) = crate::task_loop::app::native_controller();
        let project = Project::of(sessions.base.as_path(), job, crate::developer_sessions::owner_folder(&person()).as_deref())?;
        let journal_id = project.journal_of(job)?;
        let redone = sessions.redo_job(resources, &person(), &Value::Null, &json!(project.id), &json!(journal_id)).map_err(refusal)?;
        Ok(JobRedo { project_id: project.id.clone(), job_id: project.chat_id(&redone["job_id"]), redone: strings(&redone["redone"]) })
    }
}

/// The chat's person: the user the controller checks the chat's projects against.
fn person() -> Value {
    json!(crate::task_loop::identity::local_id())
}

/// A refusal of the controller as the chat words it: the journal's own reason; a folder that is not
/// (or no longer) one of the chat's projects is `workspace_refused`; anything else
/// `journal_unreadable`. Nothing was touched in either case.
fn refusal(e: SessError) -> UndoRefused {
    if e.is("RestoreRefused") {
        let body: Value = serde_json::from_str(&e.message).unwrap_or(Value::Null);
        return UndoRefused::journal(body["reason"].as_str().unwrap_or("workspace_refused"), strings(&body["paths"]));
    }
    if e.is("ProjectSessionError") {
        return UndoRefused::journal("workspace_refused", Vec::new());
    }
    UndoRefused::journal("journal_unreadable", Vec::new())
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_string)
}

fn time(v: &Value) -> Option<i64> {
    v.as_str().and_then(journal::parse_timestamp)
}

/// The chat's job a journal's `chat_id` names (its last part, after conversation and message).
fn chat_job(chat_id: &str) -> Option<&str> {
    chat_id.strip_prefix(super::gate::PREFIX)?.splitn(3, ':').nth(2)
}

/// A job's project, `chat/<name>`, and its journals with the chat key each one names.
struct Project {
    id: String,
    /// (journal job id, `job_start.chat_id`), oldest first.
    journals: Vec<(String, String)>,
}

impl Project {
    /// The job's folder must be a folder directly in `<projects>/chat`, a project the chat's person
    /// added (`<projects>/<their folder>/progetto-<hex>`, copied or worked in place), or a worktree
    /// lane of either (`…/.worktrees/<slug>`, §4.9): the controller then checks that the chat's job
    /// table names it, or that the added project is the caller's, and that the caller is the chat's
    /// person. Before 2026-12-10 a job in an added project could not be reviewed or undone here.
    fn of(base: &Path, job: &Job, owner: Option<&str>) -> Result<Project, UndoRefused> {
        let refused = || UndoRefused::journal("workspace_refused", Vec::new());
        // A fresh account may have only imported projects, with no chat/ yet.
        // Allow a canonical alias of the base itself, never a redirected project or lane.
        let root = base.canonicalize().map_err(|_| refused())?;
        let path = Path::new(&job.project_dir);
        let relative = path.strip_prefix(&root).or_else(|_| path.strip_prefix(base)).map_err(|_| refused())?;
        let dir = path.canonicalize().map_err(|_| refused())?;
        if dir != root.join(relative) {
            return Err(refused());
        }
        let parts: Vec<Component> = relative.components().collect();
        let [Component::Normal(folder), Component::Normal(name), tail @ ..] = parts.as_slice() else {
            return Err(refused());
        };
        let name = name.to_str().ok_or_else(refused)?;
        let mut id = if folder.to_str() == Some(chat_projects::FOLDER) {
            format!("{}{name}", chat_projects::PREFIX)
        } else if owner.is_some() && folder.to_str() == owner && crate::developer_sessions::is_added_project(name) {
            name.to_string()
        } else {
            return Err(refused());
        };
        match tail {
            [] => {}
            [Component::Normal(lanes), Component::Normal(slug)] if lanes.to_str() == Some(crate::git::LANES) => {
                let slug = slug.to_str().ok_or_else(refused)?;
                let git = crate::git::Git::new(&root).map_err(|_| refused())?;
                let home = git.home(&dir);
                // Check the owning checkout first. A stale entry can outlive the lane,
                // so the checkout there must still list itself and this same home.
                for checkout in [&home, &dir] {
                    let list = git.worktrees(checkout).map_err(|_| refused())?;
                    if !list.worktrees.iter().any(|w| !w.is_main && !w.project.is_empty() && Path::new(&w.path) == dir)
                        || !list.worktrees.iter().any(|w| Path::new(&w.path) == home)
                    {
                        return Err(refused());
                    }
                }
                id.push_str(&format!("/{}/{slug}", crate::git::LANES));
            }
            _ => return Err(refused()),
        }
        let journals = journal::chat_ids(&dir).map_err(|_| UndoRefused::journal("journal_unreadable", Vec::new()))?;
        Ok(Project { id, journals })
    }

    /// The newest journal of `job` itself (its conversation, message and id).
    fn journal_of(&self, job: &Job) -> Result<String, UndoRefused> {
        let key = super::gate::key(&job.conversation_id, &job.message_id, &job.id);
        self.journals.iter().rev().find(|(_, chat)| *chat == key).map(|(id, _)| id.clone()).ok_or_else(|| UndoRefused::journal("not_last_job", Vec::new()))
    }

    /// The newest journal of the chat's job `id` in this folder.
    fn journal_named(&self, id: &str) -> Result<String, UndoRefused> {
        self.journals.iter().rev().find(|(_, chat)| chat_job(chat) == Some(id)).map(|(j, _)| j.clone()).ok_or_else(|| UndoRefused::journal("not_last_job", Vec::new()))
    }

    /// A journal's job id as the chat names it: its chat job's id, else the journal's own.
    fn chat_id(&self, journal_id: &Value) -> String {
        let journal_id = journal_id.as_str().unwrap_or_default();
        self.journals.iter().find(|(id, _)| id == journal_id).and_then(|(_, chat)| chat_job(chat)).unwrap_or(journal_id).to_string()
    }

    fn job(&self, v: &Value) -> ReviewJob {
        ReviewJob { job_id: self.chat_id(&v["job_id"]), request: text(&v["request"]), started: time(&v["started"]), ended: time(&v["ended"]), files: strings(&v["files"]) }
    }

    fn review(&self, v: &Value) -> JobReview {
        let file = |f: &Value| ReviewFile {
            path: text(&f["path"]).unwrap_or_default(),
            op: text(&f["op"]).unwrap_or_default(),
            before_sha256: text(&f["before_sha256"]),
            after_sha256: text(&f["after_sha256"]),
            current_sha256: text(&f["current_sha256"]),
            changed_outside: f["changed_outside"] == true,
            plus: f["plus"].as_i64(),
            minus: f["minus"].as_i64(),
            diff: text(&f["diff"]),
            diff_truncated: f["diff_truncated"] == true,
        };
        let list = |key: &str| v[key].as_array().cloned().unwrap_or_default();
        JobReview {
            project_id: self.id.clone(),
            job_id: v["job_id"].is_string().then(|| self.chat_id(&v["job_id"])),
            started: time(&v["started"]),
            ended: time(&v["ended"]),
            outcome: text(&v["outcome"]),
            request: text(&v["request"]),
            files: list("files").iter().map(file).collect(),
            changed_outside: strings(&v["changed_outside"]),
            open_intents: strings(&v["open_intents"]),
            restorable: v["restorable"] == true,
            restorable_skipping: v["restorable_skipping"] == true,
            history: list("history").iter().map(|j| self.job(j)).collect(),
            redo: v["redo"].is_object().then(|| self.job(&v["redo"])),
        }
    }

    fn undo(&self, v: &Value) -> JobUndo {
        let restored = |v: &Value| v.as_array().map(|a| a.iter().map(|f| RestoredFile { path: text(&f["path"]).unwrap_or_default(), op: text(&f["op"]).unwrap_or_default() }).collect::<Vec<_>>());
        JobUndo {
            project_id: self.id.clone(),
            job_id: self.chat_id(&v["job_id"]),
            restored: restored(&v["restored"]),
            skipped: v["skipped"].is_array().then(|| strings(&v["skipped"])),
            undone: v["undone"].as_array().map(|jobs| {
                jobs.iter().map(|j| UndoneJob { job_id: self.chat_id(&j["job_id"]), restored: restored(&j["restored"]).unwrap_or_default(), skipped: strings(&j["skipped"]) }).collect()
            }),
            stopped: v["stopped"].is_object().then(|| UndoStopped { job_id: self.chat_id(&v["stopped"]["job_id"]), reason: text(&v["stopped"]["reason"]).unwrap_or_default(), paths: strings(&v["stopped"]["paths"]) }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use earendel_chat::JobJournal;
    use earendel_job::journal::{Journal, Manifest};
    use serde_json::json;

    fn job(dir: &Path, id: &str) -> Job {
        serde_json::from_value(json!({
            "id": id, "conversation_id": "c1", "message_id": "m1", "project": "demo",
            "project_dir": dir.to_string_lossy(), "status": "delivered", "started_at": 1,
            "steps": [], "changes": []
        }))
        .unwrap()
    }

    #[test]
    fn review_of_an_added_project_lane_needs_no_chat_folder() {
        let base = std::env::temp_dir().canonicalize().unwrap().join(earendel_chat::store::new_id());
        let home = base.join("owner/progetto-ccde987131fa");
        std::fs::create_dir_all(&home).unwrap();
        let git = crate::git::Git::new(&base).unwrap();
        let lane = git.add_worktree(&home, Some("earendel/agent-a-2a2ed7c8af97"), None, None).unwrap();
        let dir = Path::new(&lane.path);
        let mut mine = job(dir, "j1");
        mine.project = dir.file_name().unwrap().to_string_lossy().into_owned();
        let key = super::super::gate::key("c1", "m1", "j1");
        let id = "20261204T100001000Z-bbbb";
        Journal::start(dir, id, json!({"chat_id": key}), &Manifest::new()).unwrap();
        let lane_project = Project::of(&base, &mine, Some("owner"));
        let parent = Project::of(&base, &job(&home, "j1"), Some("owner"));
        let other = Project::of(&base, &mine, Some("other"));
        assert!(!base.join("chat").exists());
        std::fs::remove_dir_all(&base).unwrap();
        let project = lane_project.unwrap();
        let review = project.review(&json!({"job_id":id}));
        assert_eq!(review.project_id, "progetto-ccde987131fa/.worktrees/earendel-agent-a-2a2ed7c8af97");
        assert_eq!(review.job_id.as_deref(), Some("j1"));
        assert_eq!(project.journal_of(&mine).unwrap(), id);
        assert_eq!(project.journal_of(&job(dir, "j2")).unwrap_err().code, "not_last_job");
        assert_eq!(parent.unwrap().id, "progetto-ccde987131fa");
        assert_eq!(other.err().unwrap().code, "workspace_refused");
    }

    #[test]
    fn review_of_an_added_project_lane_rejects_unregistered_folders_and_links() {
        let base = std::env::temp_dir().canonicalize().unwrap().join(earendel_chat::store::new_id());
        let home = base.join("owner/progetto-ccde987131fa");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(base.join("chat")).unwrap();
        let git = crate::git::Git::new(&base).unwrap();
        let lane = git.add_worktree(&home, Some("real"), None, None).unwrap();
        let fake = home.join(".worktrees/fake");
        let link = home.join(".worktrees/link");
        std::fs::create_dir_all(&fake).unwrap();
        std::os::unix::fs::symlink(&lane.path, &link).unwrap();
        let results = [fake, link].map(|dir| Project::of(&base, &job(&dir, "j1"), Some("owner")));
        std::fs::remove_dir_all(&base).unwrap();
        for result in results {
            assert_eq!(result.err().unwrap().code, "workspace_refused");
        }
    }

    #[test]
    fn review_of_a_chat_lane_refuses_an_unrelated_repo_at_a_stale_registration() {
        let base = std::env::temp_dir().canonicalize().unwrap().join(earendel_chat::store::new_id());
        let home = base.join("chat/project");
        std::fs::create_dir_all(&home).unwrap();
        let git = crate::git::Git::new(&base).unwrap();
        let lane = git.add_worktree(&home, Some("real"), None, None).unwrap();
        let dir = Path::new(&lane.path);
        let mine = job(dir, "j1");
        let original = Project::of(&base, &mine, None);
        let parent = Project::of(&base, &job(&home, "j1"), None);
        // The parent repository still lists the path even though its checkout was replaced.
        std::fs::rename(dir.join(".git"), dir.join("old-git")).unwrap();
        assert_eq!(git.run(dir, &["init"]).unwrap().code, 0);
        let replacement = Project::of(&base, &mine, None);
        std::fs::remove_dir_all(&base).unwrap();
        assert_eq!(original.unwrap().id, "chat/project/.worktrees/real");
        assert_eq!(parent.unwrap().id, "chat/project");
        assert_eq!(replacement.err().unwrap().code, "workspace_refused");
    }

    #[test]
    fn a_chat_jobs_commands_and_only_its_own_outputs_are_read() {
        let dir = std::env::temp_dir().join(format!("earendel-chat-journal-{}-{}", std::process::id(), journal::new_job_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let mine = Journal::start(&dir, "20261204T100001000Z-bbbb", json!({"chat_id": super::super::gate::key("c1", "m1", "j1")}), &Manifest::new()).unwrap();
        mine.command(json!({"line": "npm test"}).as_object().unwrap().clone(), "", &json!({"exit_code": 0, "ok": true, "stdout": "ok\n"}), "2026-12-04T10:00:01.000Z");
        let other = Journal::start(&dir, "20261204T100002000Z-cccc", json!({"chat_id": super::super::gate::key("c1", "m2", "j2")}), &Manifest::new()).unwrap();
        other.command(json!({"line": "cat secret"}).as_object().unwrap().clone(), "", &json!({"exit_code": 0, "ok": true, "stdout": "theirs\n"}), "2026-12-04T10:00:02.000Z");

        let commands = Journals.commands(&job(&dir, "j1")).unwrap();
        assert_eq!(commands.len(), 1);
        assert_eq!((commands[0].command.as_str(), commands[0].exit_code, commands[0].output_id.as_deref()), ("npm test", Some(0), Some("20261204T100001000Z-bbbb.1")));
        let out = Journals.output(&job(&dir, "j1"), "20261204T100001000Z-bbbb.1").unwrap().unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "$ npm test\nok\n[exit 0]\n");
        assert_eq!(Journals.output(&job(&dir, "j1"), "20261204T100002000Z-cccc.1").unwrap(), None, "another job's output");
        assert_eq!(Journals.output(&job(&dir, "j1"), "../../x.1").unwrap(), None);
        // A folder with no journal yet, or gone.
        assert!(Journals.commands(&job(&dir.join("missing"), "j1")).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
