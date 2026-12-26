//! A one-shot permission is bound to the exact local turn. It contains no command.
//! Consume it in the transaction that creates the continuation. A model never
//! gets an opportunity to replay an ambiguous tool or grant itself another restart.
use super::*;
use rusqlite::Connection;

fn key(id: &str) -> String {
    format!("restart:{id}")
}
fn blocked() -> StoreError {
    StoreError::new(
        "busy",
        "This job is no longer eligible for automatic recovery.",
    )
}
fn ticket(c: &Connection, id: &str) -> R<Option<String>> {
    Ok(c.query_row(
        "SELECT value FROM settings WHERE key=?1",
        [key(id)],
        |row| row.get(0),
    )
    .optional()?)
}
pub(super) fn remove(c: &Connection, id: &str) -> R<()> {
    c.execute("DELETE FROM settings WHERE key=?1", [key(id)])?;
    Ok(())
}

impl ChatService {
    fn restart_scope(&self, c: &Connection, job: &Job) -> R<(String, String)> {
        let conv = store::get_conversation(c, &job.conversation_id)?;
        let answer = store::get_message(c, &job.message_id)?;
        let model = answer
            .model
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(blocked)?;
        let project = conv.project.as_deref().ok_or_else(blocked)?;
        if conv.temporary
            || conv.archived
            || job.undone == Some(true)
            || job.delivery.is_some()
            || conv.current_message_id.as_ref() != Some(&answer.id)
            || answer.role != Role::Assistant
            || answer.conversation_id != conv.id
            || answer.parts.iter().rev().find_map(|p| match p {
                Part::Job { job_id } => Some(job_id),
                _ => None,
            }) != Some(&job.id)
            || !store::approvals_where(c, Some(&conv.id), true)?.is_empty()
            || c.query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE parent_id=?1)",
                [&answer.id],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Err(blocked());
        }
        let terminal = self.0.config.terminal_level.as_ref().map(|read| read());
        let scope = serde_json::to_string(&(
            &conv.id,
            &answer.id,
            project,
            &job.project_dir,
            model,
            terminal,
        ))?;
        Ok((model.to_string(), store::sha256_hex(scope.as_bytes())))
    }

    pub(crate) fn restart_permission(&self, id: &str, enabled: Option<bool>) -> R<Value> {
        self.store().write(|tx| {
            let c = &tx.tx;
            let job = store::get_job(c, id)?;
            if enabled == Some(false) {
                remove(c, id)?;
            } else if enabled == Some(true) {
                if job.status != JobStatus::Running {
                    return Err(blocked());
                }
                let (_, scope) = self.restart_scope(c, &job)?;
                c.execute(
                    "INSERT OR REPLACE INTO settings(key,value) VALUES (?1,?2)",
                    [key(id), scope],
                )?;
            }
            Ok(json!({"enabled":ticket(c,id)?.is_some()}))
        })
    }

    fn eligible_restart(&self, c: &Connection, id: &str) -> R<(Job, String)> {
        let job = store::get_job(c, id)?;
        let answer = store::get_message(c, &job.message_id)?;
        if job.status != JobStatus::Failed
            || job.error.as_deref() != Some(RESTARTED)
            || answer.status != MessageStatus::Failed
            || answer.error.as_deref() != Some(RESTARTED)
        {
            return Err(blocked());
        }
        let (model, scope) = self.restart_scope(c, &job)?;
        if ticket(c, id)? != Some(scope) {
            return Err(blocked());
        }
        Ok((job, model))
    }

    /// Called once at startup, after normal crash recovery and before inference.
    pub fn restart_candidates(&self) -> R<Vec<(String, String)>> {
        self.store().write(|tx| {
            let c = &tx.tx;
            let mut query = c.prepare(
                "SELECT substr(key,9) FROM settings WHERE key GLOB 'restart:*' ORDER BY rowid",
            )?;
            let ids = query
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut pending = Vec::new();
            for id in ids {
                if let Ok((_, model)) = self.eligible_restart(c, &id) {
                    pending.push((id, model));
                } else if !store::get_job(c, &id).is_ok_and(|j| j.status == JobStatus::Running) {
                    remove(c, &id)?;
                }
            }
            Ok(pending)
        })
    }

    pub fn restart_once(&self, id: &str, expected_model: &str, language: &str) -> R<Value> {
        let (job, model) = self.store().read(|c| self.eligible_restart(c, id))?;
        if expected_model != model {
            return Err(blocked());
        }
        let cmd = SendMessage {
            client_message_id: format!("restart_{id}"),
            text: if language == "it" { RESUME_JOB } else { RESUME_JOB_EN }.into(),
            parent_id: Some(job.message_id),
            model: Some(model),
            tools: Some(ToolChoice {
                web_search: Some(false),
                ids: Some(vec![]),
                project_job: None,
            }),
            ..Default::default()
        };
        let raw = serde_json::to_vec(&cmd)?;
        self.send_inner(&job.conversation_id, cmd, &raw, Some(id))
            .map(|(_, sent)| sent)
    }

    pub(super) fn consume_restart(
        &self,
        c: &Connection,
        id: &str,
        conv: &Conversation,
        parent: Option<&String>,
        model: Option<&str>,
    ) -> R<()> {
        let (job, expected) = self.eligible_restart(c, id)?;
        if job.conversation_id != conv.id
            || parent != Some(&job.message_id)
            || model != Some(expected.as_str())
        {
            return Err(blocked());
        }
        remove(c, id)
    }
}
