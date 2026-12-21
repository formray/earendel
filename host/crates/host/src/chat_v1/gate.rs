//! Approvals and questions of jobs started from Earendel's own chat: the card goes into the
//! conversation (`approval.requested`, chat protocol §5.3) instead of the app's list. The job names
//! its chat as [`key`]; any other chat goes to [`crate::command_approval::shared`] as before.

use earendel_chat::model::{ApprovalKind, ApprovalStatus};
use earendel_chat::ChatService;
use earendel_job::command_approval::{Ask, CommandApprovals};
use earendel_job::person_questions::{Answer, Questions};
use std::sync::OnceLock;

/// How a job started by the chat names its chat (`st.tl.chat_id`).
pub const PREFIX: &str = "earendel-chat:";

static SERVICE: OnceLock<ChatService> = OnceLock::new();

/// The chat service the cards go to (once, when the host mounts the chat).
pub fn attach(svc: ChatService) {
    let _ = SERVICE.set(svc);
}

/// The chat id a job gets: conversation, assistant message and job.
pub fn key(conversation: &str, message: &str, job: &str) -> String {
    format!("{PREFIX}{conversation}:{message}:{job}")
}

fn target(chat: &str) -> Option<(&'static ChatService, String, String, String)> {
    let (c, m, j) = ids(chat)?;
    Some((SERVICE.get()?, c, m, j))
}

/// The conversation, message and job of a [`key`]. Message and job ids have no `:`; a temporary
/// chat's id has one (`temporary:…`, 1.39.0), so the conversation is what is left.
fn ids(chat: &str) -> Option<(String, String, String)> {
    let rest = chat.strip_prefix(PREFIX)?;
    let mut ids = rest.rsplitn(3, ':');
    let (j, m, c) = (ids.next()?, ids.next()?, ids.next()?);
    Some((c.to_string(), m.to_string(), j.to_string()))
}

/// After the project controller undid or redid jobs in `root` (`answer`: what it answered), whoever
/// asked: the chat's §4.8 route or the app's `/earendel/projects/review/restore` and `/redo`. Each job
/// among them that the chat started gets `job.undone` or `job.redone` on its conversation's stream and
/// the app stream (chat protocol 1.47.0), so every view of it reads it again. Other jobs say nothing.
pub fn jobs_changed(root: &std::path::Path, project_id: &serde_json::Value, answer: &serde_json::Value, redo: bool) {
    let Some(svc) = SERVICE.get() else { return };
    // One undo answers `job_id`; an undo through several, `undone` newest first; a redo, `job_id`.
    let journals: Vec<&str> = match answer["undone"].as_array() {
        Some(undone) if !redo => undone.iter().filter_map(|j| j["job_id"].as_str()).collect(),
        _ => answer["job_id"].as_str().into_iter().collect(),
    };
    if journals.is_empty() {
        return;
    }
    let Ok(chats) = earendel_job::journal::chat_ids(root) else { return };
    let project_id = project_id.as_str().unwrap_or_default();
    // Per conversation, in the answer's order.
    let mut changed: Vec<(String, Vec<String>)> = Vec::new();
    for journal in journals {
        let Some((conversation, _, job)) = chats.iter().find(|(id, _)| id == journal).and_then(|(_, chat)| ids(chat)) else { continue };
        match changed.iter_mut().find(|(c, _)| *c == conversation) {
            Some((_, jobs)) => jobs.push(job),
            None => changed.push((conversation, vec![job])),
        }
    }
    for (conversation, jobs) in changed {
        let sent = if redo { svc.job_redone(&conversation, project_id, &jobs[0]) } else { svc.jobs_undone(&conversation, project_id, jobs) };
        if let Err(e) = sent {
            eprintln!("[earendel-host] chat: the undo's event was not written: {}", e.message);
        }
    }
}

/// The gate the host installs (`command_approval::install`).
pub struct Gate;
pub static GATE: Gate = Gate;

/// An id that is never a card: its answer is a no.
const REFUSED: &str = "chat-refused";

fn card(svc: &ChatService, ids: (String, String, String), command: String, reason: String, outside: bool) -> Ask {
    let (c, m, j) = ids;
    let ask = earendel_chat::Ask {
        kind: Some(ApprovalKind::Command),
        command: Some(command),
        reason: Some(reason),
        outside_sandbox: Some(outside),
        ..Default::default()
    };
    match svc.request_approval(Some(&c), Some(&m), Some(&j), ask, crate::command_approval::shared().wait()) {
        Ok(a) => Ask::Pending(a.id),
        Err(_) => Ask::Pending(REFUSED.into()),
    }
}

impl CommandApprovals for Gate {
    fn ask(&self, argv: &[String], origin: &str, chat: &str) -> Ask {
        let Some((svc, c, m, j)) = target(chat) else { return CommandApprovals::ask(crate::command_approval::shared(), argv, origin, chat) };
        match crate::command_approval::shared().must_ask_for(argv) {
            None => Ask::Run,
            Some((command, reason)) => card(svc, (c, m, j), command, reason, false),
        }
    }

    fn ask_outside(&self, argv: &[String], why: &str, origin: &str, chat: &str) -> Ask {
        let Some((svc, c, m, j)) = target(chat) else { return crate::command_approval::shared().ask_outside(argv, why, origin, chat) };
        card(svc, (c, m, j), crate::command_approval::shown(argv), why.to_string(), true)
    }

    fn answer(&self, id: &str) -> Option<bool> {
        if !id.starts_with("chat-") {
            return CommandApprovals::answer(crate::command_approval::shared(), id);
        }
        let Some(a) = SERVICE.get().and_then(|svc| svc.poll_approval(id).ok()) else { return Some(false) };
        match a.status {
            ApprovalStatus::Pending => None,
            ApprovalStatus::Answered => {
                let answer = a.answer.unwrap_or_default();
                let allow = answer.allow == Some(true);
                // «Consenti sempre» never for a command that would leave the sandbox (as the app's cards).
                if allow && answer.always == Some(true) && a.outside_sandbox != Some(true) {
                    if let Some(command) = &a.command {
                        crate::command_approval::shared().keep_always(command);
                    }
                }
                Some(allow)
            }
            _ => Some(false),
        }
    }

    fn withdraw(&self, id: &str) {
        if !id.starts_with("chat-") {
            return crate::command_approval::shared().withdraw(id);
        }
        if let Some(svc) = SERVICE.get() {
            svc.withdraw_approval(id);
        }
    }
}

// A worker can ask while the native message is still open. Sending its
// question to the older app's queue would leave the chat silently waiting.
impl Questions for Gate {
    fn ask(&self, question: &str, options: &[String], chat: &str) -> String {
        if !chat.starts_with(PREFIX) {
            return crate::person_questions::shared().ask(question, options, chat);
        }
        let Some((svc, c, m, j)) = target(chat) else { return REFUSED.into() };
        let ask = earendel_chat::Ask {
            kind: Some(ApprovalKind::Question),
            question: Some(question.into()),
            options: Some(options.to_vec()),
            ..Default::default()
        };
        svc.request_approval(Some(&c), Some(&m), Some(&j), ask, crate::command_approval::shared().wait())
            .map(|card| card.id)
            .unwrap_or_else(|_| REFUSED.into())
    }

    fn answer(&self, id: &str) -> Option<Answer> {
        if !id.starts_with("chat-") {
            return crate::person_questions::shared().answer(id);
        }
        let Some(card) = SERVICE.get().and_then(|svc| svc.poll_approval(id).ok())
            .filter(|card| card.kind == ApprovalKind::Question) else { return Some(Answer::Arc) };
        match card.status {
            ApprovalStatus::Pending => None,
            ApprovalStatus::Answered => {
                let answer = card.answer.unwrap_or_default();
                Some(if let Some(text) = answer.text.filter(|t| !t.trim().is_empty()) {
                    Answer::Text(text)
                } else if let Some(index) = answer.choice.flatten().and_then(|i| usize::try_from(i).ok()) {
                    Answer::Choice(index)
                } else {
                    Answer::Arc
                })
            }
            _ => Some(Answer::Arc),
        }
    }

    fn withdraw(&self, id: &str) {
        if !id.starts_with("chat-") {
            return crate::person_questions::shared().withdraw(id);
        }
        if let Some(svc) = SERVICE.get() {
            svc.withdraw_approval(id);
        }
    }
}

#[cfg(test)]
mod ids_tests {
    use super::*;

    #[test]
    fn a_keys_ids_come_back_for_a_saved_and_a_temporary_chat() {
        for conversation in ["c1", "temporary:t1"] {
            assert_eq!(ids(&key(conversation, "m1", "j1")), Some((conversation.into(), "m1".into(), "j1".into())));
        }
        assert_eq!(ids("other:c:m:j"), None);
    }
}
