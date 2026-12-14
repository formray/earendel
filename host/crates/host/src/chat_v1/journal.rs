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
        let dir = Path::new(&job.project_dir).canonicalize().map_err(|_| refused())?;
        let lane = |lanes: &std::ffi::OsStr, slug: &std::ffi::OsStr| -> Result<String, UndoRefused> {
            match (lanes.to_str(), slug.to_str()) {
                (Some(crate::git::LANES), Some(slug)) => Ok(format!("/{}/{slug}", crate::git::LANES)),
                _ => Err(refused()),
            }
        };
        let chats = base.join(chat_projects::FOLDER).canonicalize().map_err(|_| refused())?;
        let id = if let Ok(rest) = dir.strip_prefix(&chats) {
            let parts: Vec<Component> = rest.components().collect();
            let name = match parts.as_slice() {
                [Component::Normal(name)] => name.to_str().ok_or_else(refused)?.to_string(),
                [Component::Normal(name), Component::Normal(lanes), Component::Normal(slug)] => format!("{}{}", name.to_str().ok_or_else(refused)?, lane(lanes, slug)?),
                _ => return Err(refused()),
            };
            format!("{}{name}", chat_projects::PREFIX)
        } else {
            let base = base.canonicalize().map_err(|_| refused())?;
            let parts: Vec<Component> = dir.strip_prefix(&base).map_err(|_| refused())?.components().collect();
            let (folder, name, tail) = match parts.as_slice() {
                [Component::Normal(folder), Component::Normal(name)] => (folder, name, String::new()),
                [Component::Normal(folder), Component::Normal(name), Component::Normal(lanes), Component::Normal(slug)] => (folder, name, lane(lanes, slug)?),
                _ => return Err(refused()),
            };
            if owner.is_none() || folder.to_str() != owner || !crate::developer_sessions::is_added_project(name.to_str().unwrap_or_default()) {
                return Err(refused());
            }
            format!("{}{tail}", name.to_str().ok_or_else(refused)?)
        };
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
