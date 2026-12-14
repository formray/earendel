//! `GET /jobs/{id}/review`, `POST /jobs/{id}/undo` and `POST /jobs/{id}/redo` (contract §4.8): the
//! Changes panel's review of a job's project folder and the undo and redo of its jobs, done by the
//! host's [`crate::JobJournal`] on the folder's journal. Nothing is undone or redone while a job of
//! the chat runs in that folder (`423 project_busy`, as a save is refused); a refusal touches nothing
//! and names its reason and the files that blocked it.

use crate::api::{from_store, Reply};
use crate::model::Job;
use crate::service::{error_body, ChatService, UndoRefused};
use crate::store;
use serde_json::Value;

/// What a job route asks the journal.
pub(crate) enum Ask {
    Review,
    Undo,
    Redo,
}

fn refused(r: UndoRefused) -> Reply {
    let mut body = error_body(&r.code, &r.message);
    body["paths"] = serde_json::json!(r.paths);
    Reply::json(r.status, &body)
}

fn invalid(message: &str) -> Reply {
    Reply::error(400, "invalid", message)
}

/// The body as an object: an empty body is `{}`.
fn object(body: &[u8]) -> Result<serde_json::Map<String, Value>, Reply> {
    if body.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(Default::default());
    }
    match serde_json::from_slice(body) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(invalid("the body is a JSON object")),
        Err(e) => Err(invalid(&format!("the body is not valid: {e}"))),
    }
}

/// `{skip_changed?, through_job_id?}`, nothing else.
fn undo_options(body: &[u8]) -> Result<(bool, Option<String>), Reply> {
    let map = object(body)?;
    if let Some(key) = map.keys().find(|k| !matches!(k.as_str(), "skip_changed" | "through_job_id")) {
        return Err(invalid(&format!("unknown field {key}: an undo takes skip_changed and through_job_id")));
    }
    let skip = match map.get("skip_changed") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(invalid("skip_changed is true or false")),
    };
    let through = match map.get("through_job_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(_) => return Err(invalid("through_job_id names a job of the review's history")),
    };
    Ok((skip, through))
}

impl ChatService {
    /// The job and whether a job of the chat runs in its project folder now.
    fn job_and_folder(&self, job_id: &str) -> Result<(Job, bool), Reply> {
        self.store()
            .read(|c| {
                let job = store::get_job(c, job_id)?;
                let busy = store::jobs_where(c, None, true)?.iter().any(|j| j.project_dir == job.project_dir);
                Ok((job, busy))
            })
            .map_err(|e| match e.code {
                // Not the route's 404 (`not_found`), which tells a client the host has no such route.
                "not_found" => Reply::error(404, "job_not_found", "no such job"),
                _ => from_store(e),
            })
    }

    pub(crate) fn job_undo_route(&self, ask: Ask, job_id: &str, body: &[u8]) -> Reply {
        let (job, busy) = match self.job_and_folder(job_id) {
            Ok(found) => found,
            Err(reply) => return reply,
        };
        let options = match ask {
            Ask::Undo => match undo_options(body) {
                Ok(options) => Some(options),
                Err(reply) => return reply,
            },
            Ask::Redo => match object(body) {
                Ok(map) if map.is_empty() => None,
                Ok(_) => return invalid("a redo takes no fields"),
                Err(reply) => return reply,
            },
            Ask::Review => None,
        };
        let Some(journal) = &self.0.config.job_journal else {
            return Reply::error(503, "unavailable", "this host does not read job journals");
        };
        if busy && !matches!(ask, Ask::Review) {
            return Reply::error(423, "project_busy", "Arc is working in this project: try again when it has finished");
        }
        // Outside the store's read: the host's reader opens the chat's job table itself.
        let answer = match (ask, options) {
            (Ask::Review, _) => journal.review(&job).map(|r| Reply::json(200, &r)),
            (Ask::Undo, Some((skip, through))) => journal.undo(&job, through.as_deref(), skip).map(|r| Reply::json(200, &r)),
            (Ask::Undo, None) => unreachable!("an undo has its options"),
            (Ask::Redo, _) => journal.redo(&job).map(|r| Reply::json(200, &r)),
        };
        answer.unwrap_or_else(refused)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_undo_takes_only_its_two_options() {
        assert_eq!(super::undo_options(b"").ok(), Some((false, None)));
        assert_eq!(super::undo_options(br#"{"skip_changed":true,"through_job_id":"j1"}"#).ok(), Some((true, Some("j1".into()))));
        for bad in [&br#"{"skip_changed":1}"#[..], br#"{"through_job_id":""}"#, br#"{"x":1}"#, b"[]", b"nope"] {
            assert!(super::undo_options(bad).is_err(), "{}", String::from_utf8_lossy(bad));
        }
    }
}
