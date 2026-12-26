//! Commands initiated by a person in a saved chat. The request names the
//! project the person saw, never a path, executable, provider or shell command.
mod pipeline;
use super::{from_store, Reply};
use crate::{
    model::{is_temporary, Conversation},
    service::ChatService,
    store::{self, StoreError, R},
    terminal::assignments::{Assignment, TurnStop},
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Assign {
    conversation_id: String,
    project: String,
    agent: String,
    local_model: Option<String>,
    task: String,
    mode: Option<String>,
    source_id: Option<String>,
    reviewer: Option<String>,
    #[serde(default)]
    auto_repair: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Change {
    conversation_id: String,
    project: String,
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stop {
    conversation_id: String,
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Add {
    conversation_id: String,
    project: String,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Remove {
    conversation_id: String,
    project: String,
    id: String,
}

pub(super) enum Action {
    Assignments(String, String),
    Assign(Assign),
    Stop(Stop),
    Apply(Change),
    Undo(Change),
    Notes(String, String),
    Add(Add),
    Remove(Remove),
}

impl ChatService {
    pub(super) async fn project_action(&self, action: Action) -> Reply {
        let service = self.clone();
        match tokio::task::spawn_blocking(move || service.apply_project_action(action)).await {
            Ok(Ok(reply)) | Ok(Err(reply)) => reply,
            Err(_) => Reply::error(503, "unavailable", "Project service unavailable."),
        }
    }

    fn apply_project_action(&self, action: Action) -> Result<Reply, Reply> {
        let (chat, expected) = match &action {
            Action::Assignments(id, project) | Action::Notes(id, project) => (id, Some(project)),
            Action::Stop(a) => (&a.conversation_id, None),
            Action::Assign(a) => {
                return self
                    .assign(a, None)
                    .map(|item| Reply::json(202, &item))
                    .map_err(|e| {
                        if e.code == "model_unavailable" || e.code == "level" {
                            Reply::error(409, e.code, &e.message)
                        } else {
                            from_store(e)
                        }
                    })
            }
            Action::Apply(a) | Action::Undo(a) => (&a.conversation_id, Some(&a.project)),
            Action::Add(a) => (&a.conversation_id, Some(&a.project)),
            Action::Remove(a) => (&a.conversation_id, Some(&a.project)),
        };
        if chat.is_empty() || is_temporary(chat) {
            return Err(Reply::error(400, "invalid", "Select a saved conversation."));
        }
        // Keep the project selection stable from the comparison to process
        // launch or storage. Never hold this lock while the agent is working.
        let _scope = self
            .0
            .project_actions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(expected) = expected {
            self.checked_project(chat, expected).map_err(from_store)?;
        }
        match &action {
            Action::Notes(..) => {
                let notes = self.project_notes(chat).map_err(from_store)?;
                let history = self.project_history(chat).map_err(from_store)?;
                let decisions = self.project_decisions(chat).map_err(from_store)?;
                return Ok(Reply::json(
                    200,
                    &json!({"notes": notes, "history": history,"decisions":decisions}),
                ));
            }
            Action::Add(a) => {
                let note = self.add_project_note(chat, &a.text).map_err(from_store)?;
                return Ok(Reply::json(201, &note));
            }
            Action::Remove(a) => {
                self.delete_project_note(chat, &a.id).map_err(from_store)?;
                return Ok(Reply::json(200, &json!({"ok": true})));
            }
            Action::Apply(_) | Action::Undo(_) => self
                .require_open()
                .map_err(|e| Reply::error(409, e.code, &e.message))?,
            Action::Assign(_) => unreachable!("assignment returned above"),
            // Reading history and stopping a running task must remain
            // available even if the user has since restricted the terminal.
            Action::Assignments(..) | Action::Stop(_) => {}
        }
        let dir = self.saved_project_folder(chat).map_err(from_store)?;
        match &action {
            Action::Assignments(..) => {
                let items = self.list_assignments(chat, &dir).map_err(from_store)?;
                let plans = self.review_plans(chat, &items)?;
                Ok(Reply::json(
                    200,
                    &json!({"assignments": items, "plans":plans, "checks": self.project_checks(chat,&dir)}),
                ))
            }
            Action::Apply(a) | Action::Undo(a) => {
                let item = self
                    .change_assignment(chat, &dir, &a.id, matches!(action, Action::Undo(_)))
                    .map_err(from_store)?;
                self.after_project_change(chat, &dir, &a.id, matches!(action, Action::Undo(_)));
                Ok(Reply::json(200, &item))
            }
            Action::Stop(a) => {
                let item = self
                    .stop_assignment(chat, &dir, &a.id)
                    .map_err(from_store)?;
                Ok(Reply::json(200, &item))
            }
            _ => unreachable!("note actions returned above"),
        }
    }

    fn checked_project(&self, chat: &str, project: &str) -> R<Conversation> {
        let current = self.0.disk.read(|c| store::get_conversation(c, chat))?;
        if current.project.as_deref() != Some(project) || project.trim().is_empty() {
            return Err(StoreError::new(
                "project_changed",
                "Reopen the panel in the selected project.",
            ));
        }
        Ok(current)
    }

    pub(crate) fn require_open(&self) -> R<()> {
        // A missing callback or unknown setting cannot authorize cloud work.
        // The host's legacy empty setting means its default Open terminal.
        if !self
            .0
            .config
            .terminal_level
            .as_ref()
            .is_some_and(|read| matches!(read().as_str(), "open" | ""))
        {
            return Err(StoreError::new(
                "level",
                "External agents require the Open terminal.",
            ));
        }
        Ok(())
    }

    /// The caller must obtain explicit confirmation for this edit and its selected reviewer.
    pub fn delegate_project_edit(
        &self,
        chat: &str,
        project: &str,
        task: &str,
        reviewer: Option<&str>,
        expected_workspace: &str,
        sink: &crate::TurnSink,
    ) -> Result<String, String> {
        if sink.conversation_id != chat || !std::sync::Arc::ptr_eq(&self.0, &sink.service().0) {
            return Err("project_changed".into());
        }
        self.delegate_confirmed(
            chat,
            project,
            task,
            reviewer,
            expected_workspace,
            sink.stop_receiver(),
        )
    }

    pub(crate) fn delegate_confirmed(
        &self,
        chat: &str,
        project: &str,
        task: &str,
        reviewer: Option<&str>,
        expected_workspace: &str,
        stop: TurnStop,
    ) -> Result<String, String> {
        self.assign(
            &Assign {
                conversation_id: chat.into(),
                project: project.into(),
                agent: "codex".into(),
                task: task.into(),
                mode: Some("edit".into()),
                source_id: None,
                local_model: None,
                reviewer: reviewer.map(str::to_owned),
                auto_repair: reviewer == Some("claude"),
            },
            Some((expected_workspace, stop)),
        )
        .map(|item| item.id)
        .map_err(|e| e.code.to_owned())
    }

    fn assign(&self, a: &Assign, confirmation: Option<(&str, TurnStop)>) -> R<Assignment> {
        let chat = &a.conversation_id;
        if chat.is_empty() || is_temporary(chat) {
            return Err(StoreError::invalid("Select a saved conversation."));
        }
        // Resolve against the live engine outside the selection lock. The
        // client cannot choose a URL, a workspace preset or a cloud provider.
        let local = match a.agent.as_str() {
            "codex-local" => {
                let models = (self.0.config.models)();
                let model = models
                    .models
                    .into_iter()
                    .find(|m| {
                        Some(&m.id) == a.local_model.as_ref()
                            && m.available
                            && !m.cloud
                            && m.slot.is_some()
                            && m.base.is_none()
                    })
                    .ok_or_else(|| {
                        StoreError::new("model_unavailable", "Select an installed local model.")
                    })?;
                Some((model, models.default))
            }
            _ if a.local_model.is_some() => {
                return Err(StoreError::invalid("Local models require Codex local."));
            }
            _ => None,
        };

        let _scope = self
            .0
            .project_actions
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let current = self.checked_project(chat, &a.project)?;
        if current.archived {
            return Err(StoreError::new(
                "project_changed",
                "Reopen an active conversation.",
            ));
        }
        if let Some((model, default)) = &local {
            if current.model.as_ref().or(default.as_ref()) != Some(&model.id) {
                return Err(StoreError::new(
                    "model_unavailable",
                    "The model changed. Reopen this panel.",
                ));
            }
        }
        if let Some((_, stop)) = &confirmation {
            self.check_turn(Some(stop))?;
        } else {
            self.require_open()?;
        }
        let dir = self.saved_project_folder(chat)?;
        pipeline::validate(a)?;
        self.start_assignment(
            chat,
            &dir,
            &a.agent,
            &a.task,
            a.mode.as_deref().unwrap_or("review"),
            a.source_id.as_deref(),
            local
                .as_ref()
                .map(|(m, _)| (m.id.as_str(), m.name.as_str())),
            a.reviewer
                .as_deref()
                .map(|reviewer| (a.project.as_str(), reviewer, a.auto_repair)),
            confirmation,
        )
    }
}
