//! Answer a short status check from the assignment in this visible branch.
//! A follow-up can have been waiting in the queue longer than the work itself.
use super::{reference_root, ChatService, Path, TurnInput, Value, NAME};
use earendel_chat::model::{Part, Role};

/// Match only a complete status question. Mixed requests, code, new tasks
/// and questions about other subjects must keep their usual route.
fn status_only(text: &str, immediate: bool) -> Option<bool> {
    if text.len() > 160 || text.contains(['\n', '"', '\'', '`', '/']) {
        return None;
    }
    let lower = text.to_lowercase();
    let words = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let named = words
        .split_whitespace()
        .any(|w| matches!(w, "codex" | "delega" | "delegation"));
    if !named && !immediate {
        return None;
    }
    let it = pycompat::pyre!(
        r"^(?:(?:arc|ci sei|ci sei o|mi dici se|per favore) )?(?:(?:codex|la delega) )?(?:(?:è|si è|sei|è ancora|ancora) (?:in corso|attivo|attiva|fermo|ferma|bloccat[oa]|finit[oa]|conclus[oa])|(?:sta|stai) ancora lavorando|(?:hai|ha) finito|a che punto (?:è|sei|siamo)|come (?:va|procede)|stato (?:della delega|di codex)|novità|aggiornamenti)(?: (?:codex|la delega|sulla delega|con la delega|con codex|da codex))?$"
    );
    let en = pycompat::pyre!(
        r"^(?:(?:is|has|are) )?(?:(?:codex|the delegation|you) )?(?:still working|still running|stuck|blocked|finished|done|running|any updates|status|how is (?:codex|the delegation) doing)(?: (?:on|from|of) (?:codex|the delegation))?$"
    );
    if it.is_match(&words) {
        Some(true)
    } else if en.is_match(&words) {
        Some(false)
    } else {
        None
    }
}

fn describe(snapshot: &Value, italian: bool) -> String {
    let pick = |it: &'static str, en: &'static str| if italian { it } else { en };
    let review = snapshot["reviewer"].as_str();
    let stage = snapshot["status"].as_str();
    let main = match stage {
        Some("running") => pick("Codex sta preparando una proposta.", "Codex is preparing a proposal."),
        Some("waiting") => pick("Codex ha consegnato la proposta. La revisione è in coda.", "Codex delivered the proposal. The review is queued."),
        Some("reviewing") if review == Some("grok") => pick("Grok sta esaminando la proposta di Codex.", "Grok is reviewing the Codex proposal."),
        Some("reviewing") => pick("Claude Code sta esaminando la proposta di Codex.", "Claude Code is reviewing the Codex proposal."),
        Some("repairing") => pick("La proposta è tornata a Codex per la correzione.", "The proposal went back to Codex for a correction."),
        Some("rechecking") => pick("La proposta corretta è in fase di ricontrollo.", "The revised proposal is up for another review."),
        Some("proposed") => pick("Codex ha consegnato la proposta.", "Codex delivered the proposal."),
        Some("reviewed") if snapshot["verdict"] == "changes_requested" => pick("La revisione ha segnalato problemi. Leggi i rilievi nella scheda della delega.", "The review flagged issues. Read the findings in the delegation card."),
        Some("reviewed") if snapshot["verdict"] == "unknown" => pick("La revisione è terminata con esito incerto.", "The review ended without a clear verdict."),
        Some("reviewed") if review == Some("grok") => pick("Codex ha consegnato e Grok ha dato il suo parere.", "Codex delivered and Grok gave its second opinion."),
        Some("reviewed") => pick("Codex ha consegnato e Claude Code ha concluso la revisione.", "Codex delivered and Claude Code finished reviewing."),
        Some("cancelled" | "stopped") => pick("La delega è stata interrotta.", "The delegation was stopped."),
        Some("unavailable") | None => pick("Non riesco a verificare lo stato di questa delega. Apri la scheda nella chat originale.", "I can’t verify this delegation. Open the card in the original chat."),
        _ => pick("La delega non si è conclusa. Apri la scheda per i dettagli.", "The delegation did not finish. Open the card for details."),
    };
    let application = match snapshot["proposal_state"].as_str() {
        Some("applied") => pick(
            " Le modifiche sono state applicate al progetto.",
            " The changes have been applied to the project.",
        ),
        Some("undone") => pick(
            " Le modifiche sono state annullate.",
            " The changes were undone.",
        ),
        Some("pending") if matches!(stage, Some("reviewed" | "proposed")) => pick(
            " Le modifiche sono ancora nella copia. Puoi esaminarle nella scheda della delega.",
            " The changes are still in the copy. You can inspect them in the delegation card.",
        ),
        _ => "",
    };
    format!("{main}{application}")
}

pub(in super::super) struct Update {
    pub direct: Option<String>,
    pub context: String,
}

// The note contains only fixed phrases. Never copy a path, task, agent output
// or other untrusted text into the system message.
fn current(snapshot: &Value, language: Option<bool>) -> Update {
    Update {
        direct: language.map(|it| describe(snapshot, it)),
        context: describe(snapshot, false),
    }
}

pub(in super::super) fn update(
    projects: &Path,
    input: &TurnInput,
    service: &ChatService,
) -> Option<Update> {
    let (question, history) = input.history.split_last()?;
    if question.role != Role::User
        || !question.attachments.is_empty()
        || !question.skills.is_empty()
        || !question.references.is_empty()
        || !input.options.references.is_empty()
        || !input.answer_so_far.is_empty()
        || input.options.project_job
        || input.conversation.archived
        || input.conversation.temporary
    {
        return None;
    }
    let project = input.conversation.project.as_deref()?;
    let (distance, id, reviewer) = history.iter().rev().enumerate().find_map(|(i, m)| {
        if m.role != Role::Assistant {
            return None;
        }
        m.parts.iter().rev().find_map(|part| match part {
            Part::ToolCall {
                name,
                call_id,
                arguments,
                ..
            } if name == NAME => {
                let id = call_id.strip_prefix("delegate-")?;
                if arguments["assignment_id"].as_str()? != id {
                    return None;
                }
                let reviewer = match arguments["reviewer"].as_str()? {
                    "none" => None,
                    name @ ("claude" | "grok") => Some(name),
                    _ => return None,
                };
                Some((i, id, reviewer))
            }
            _ => None,
        })
    })?;
    let italian = status_only(&super::super::text_of(question), distance == 0);
    let snapshot = reference_root(projects, Some(project))
        .and_then(|root| root.canonicalize().ok())
        .and_then(|root| {
            service.delegation_progress(
                &input.conversation.id,
                project,
                &ChatService::delegation_key(&root),
                id,
                reviewer,
            )
        });
    // The branch still carries the original handoff text even many turns
    // after application or undo. Keep its verified state alongside that text.
    // Avoid resurfacing old, unverifiable cards on unrelated follow-ups.
    if distance > 6 && italian.is_none() && snapshot.is_none() {
        return None;
    }
    Some(current(snapshot.as_ref().unwrap_or(&Value::Null), italian))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_followup_gets_current_facts_without_consuming_the_request() {
        let q = "Dove sono i file? Apri il risultato.";
        let snapshot = json!({"status":"reviewed","reviewer":"claude","proposal_state":"applied","files":["secret"]});
        let update = current(&snapshot, status_only(q, true));
        assert!(update.direct.is_none());
        assert!(update.context.contains("applied to the project"));
        assert!(!update.context.contains("secret"));
        assert!(current(&snapshot, Some(true)).direct.unwrap().contains("applicate"));
    }

    #[test]
    fn a_long_branch_keeps_the_current_disposition_of_its_visible_proposal() {
        use earendel_chat::{model::CreateConversation, store, Config, Runner, TurnFuture, TurnSink};
        use std::{fs, sync::Arc};

        struct Idle;
        impl Runner for Idle {
            fn run(&self, _: TurnInput, _: TurnSink) -> TurnFuture {
                panic!("receipt lookup must never launch a turn")
            }
        }
        let base = std::env::temp_dir().canonicalize().unwrap().join(store::new_id());
        let project = "owner/sample";
        let folder = base.join(project);
        fs::create_dir_all(&folder).unwrap();
        let open = || {
            let path = folder.clone();
            ChatService::open(
                &base.join("db"),
                Config {
                    project_folder: Some(Box::new(move |name| Some((name.into(), path.clone())))),
                    ..Config::default()
                },
                Arc::new(Idle),
            ).unwrap()
        };
        let service = open();
        let conversation = service.create_conversation(CreateConversation {
            project: Some(project.into()), ..Default::default()
        }).unwrap().1;
        service.store().conn().execute(
            "INSERT INTO external_assignments(id,conversation_id,workspace,agent,task,status,started_at)
             VALUES ('one',?1,?2,'codex','private brief','completed',1)",
            rusqlite::params![conversation.id, ChatService::delegation_key(&folder)],
        ).unwrap();
        let proposal = json!({"state":"applied","files":[{"path":"private.txt","before":null,"after":"content"}]});
        service.store().conn().execute(
            "INSERT INTO external_changes(assignment_id,mode,proposal) VALUES ('one','edit',?1)",
            [proposal.to_string()],
        ).unwrap();
        drop(service);
        let service = open();
        let mut history = Vec::new();
        let mut add = |role: &str, parts: Value| {
            history.push(serde_json::from_value(json!({
                "id":store::new_id(), "conversation_id":conversation.id, "role":role,
                "status":"complete", "created_at":1, "updated_at":1, "attachments":[], "parts":parts,
            })).unwrap());
        };
        add("user", json!([{"type":"text","text":"Create an edit."}]));
        add("assistant", json!([
            {"type":"tool_call","name":NAME,"call_id":"delegate-one","status":"ok","started_at":1,
             "arguments":{"assignment_id":"one","reviewer":"none"}},
            {"type":"text","text":"You decide whether to apply the files to your project."}
        ]));
        for _ in 0..4 {
            add("user", json!([{"type":"text","text":"Explain the layout."}]));
            add("assistant", json!([{"type":"text","text":"The layout has two columns."}]));
        }
        add("user", json!([{"type":"text","text":"Which version is in the project? Explain the changes."}]));
        let mut input = TurnInput {
            conversation, history, message_id: store::new_id(), answer_so_far: vec![],
            options: Default::default(), settings: store::default_settings(),
        };
        assert!(super::super::super::text_of(&input.history[1]).contains("whether to apply"));
        let read = |input: &TurnInput| update(&base, input, &service);
        let recent = read(&input).expect("a visible proposal still needs its live status");
        assert!(recent.direct.is_none() && recent.context.contains("applied to the project"));
        assert!(!recent.context.contains("private"));
        service.store().conn().execute(
            "UPDATE external_changes SET proposal=json_set(proposal,'$.state','undone') WHERE assignment_id='one'", [],
        ).unwrap();
        assert!(read(&input).unwrap().context.contains("undone"));
        // A reference copied into a different chat cannot borrow the receipt.
        let mut other = input.clone();
        other.conversation = service.create_conversation(CreateConversation {
            project: Some(project.into()), ..Default::default()
        }).unwrap().1;
        assert!(read(&other).is_none());
        // Removing the proposal from the visible branch also removes its note.
        input.history.drain(..2);
        assert!(read(&input).is_none());
        drop(service);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn short_checks_do_not_intercept_a_new_instruction() {
        for text in [
            "Ci sei o è bloccato Codex?",
            "Codex ha finito?",
            "Come procede la delega?",
            "A che punto è Codex?",
        ] {
            assert_eq!(status_only(text, false), Some(true), "{text}");
        }
        assert_eq!(status_only("Is Codex still running?", false), Some(false));
        assert_eq!(status_only("A che punto siamo?", true), Some(true));
        for text in [
            "Come procede?",
            "Codex ha finito? Correggi il filtro.",
            "Codex è bloccato sul login, risolvi",
            "Explain how Codex is running",
            "Crea un report sullo stato della delega",
            "Usa Codex",
            "È bloccato il gioco?",
            "status of the deployment",
        ] {
            assert_eq!(status_only(text, false), None, "{text}");
        }
    }

    #[test]
    fn after_queue_reports_current_disposition_and_only_real_reviewers() {
        for (state, expected) in [
            ("applied", "applicate"),
            ("undone", "annullate"),
            ("pending", "nella copia"),
        ] {
            let text = describe(
                &json!({"status":"proposed","reviewer":"none","proposal_state":state,"files":["private"]}),
                true,
            );
            assert!(text.contains(expected));
            assert!(!text.contains("private") && !text.contains("revisione"));
        }
        assert!(describe(&Value::Null, false).contains("can’t verify"));
        assert!(describe(&json!({"status":"reviewing","reviewer":"grok"}), false).contains("Grok"));
    }
}
