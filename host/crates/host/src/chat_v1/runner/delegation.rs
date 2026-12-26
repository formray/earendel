//! A local Arc can propose a bounded edit. Provider access is gated by a
//! one-use card, not by what the model inferred from a user's message.
mod access;
pub(super) use access::Access;
pub(super) mod status;
use super::{project_folder, reference_root, TurnEnd, TurnInput, TurnSink};
use earendel_chat::{model::ApprovalKind, service::DelegationReviewers, Ask, ChatService};
use earendel_i18n::pick;
use serde_json::{json, Value};
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

pub(super) const NAME: &str = "delegate_edit";
pub(super) fn guide(available: DelegationReviewers) -> &'static str {
    if available.claude || available.grok {
        "propose delegate_edit alone for a bounded change that benefits from independent review or a requested cloud handoff. Choose the smallest suitable team even without names. Respect named choices and ask before any substitution. By default and always for local-only work call start_project first."
    } else {
        "use delegate_edit alone only for a requested cloud edit by Codex. No independent reviewer is available. Explain missing capabilities before proposing alternatives. By default and for all local-only work call start_project first."
    }
}

fn supports(available: DelegationReviewers, reviewer: Option<&str>) -> bool {
    match reviewer {
        None => true,
        Some("claude") => available.claude,
        Some("grok") => available.grok,
        _ => false,
    }
}

pub(super) fn tool(available: DelegationReviewers) -> Value {
    let mut choices = vec!["none"];
    let mut guidance = "Use none for Codex alone.".to_string();
    if available.claude {
        choices.push("claude");
        guidance.push_str(" Choose claude for independent review with one correction by Codex and a recheck if needed.");
    }
    if available.grok {
        choices.push("grok");
        guidance.push_str(" Choose grok for one independent comparison without automatic fixes.");
    }
    json!({"type":"function","function":{"name":NAME,
        "description":"Propose implementation by Codex in the cloud on a filtered copy. Use GPT-6.3 Astra only when requested. Limits on the file proposal only: up to eight text files, 96 KiB before and after combined, no deletions. Approved Arc connectors operate separately, including local app actions and exports. Separate consent before sending and applying. Never include private context or credentials.",
        "parameters":{"type":"object","additionalProperties":false,"required":["task","reviewer"],"properties":{
            "task":{"type":"string","maxLength":7400,"description":"Self-contained implementation brief in the user's language. Preserve the requested tools, deliverables and constraints. Only include the work for the editor."},
            "reviewer":{"type":"string","enum":choices,"description":guidance}
        }}
    }})
}

fn parse(raw: &Value) -> Option<(String, Option<&'static str>)> {
    let parsed;
    let v = if let Some(s) = raw.as_str() {
        parsed = serde_json::from_str::<Value>(s).ok()?;
        &parsed
    } else {
        raw
    };
    if v.as_object()?
        .keys()
        .any(|key| !matches!(key.as_str(), "task" | "reviewer"))
    {
        return None;
    }
    let task = v.get("task")?.as_str()?.trim();
    if task.is_empty()
        || task.chars().count() > 7400
        || task.chars().any(|c| {
            (c.is_control() && !matches!(c, '\n' | '\t'))
                || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
    {
        return None;
    }
    let reviewer = match v.get("reviewer")?.as_str()? {
        "none" => None,
        "claude" => Some("claude"),
        "grok" => Some("grok"),
        _ => return None,
    };
    Some((task.to_owned(), reviewer))
}

fn consent(task: &str, project: &str, reviewer: Option<&str>) -> Ask {
    let recipients = match reviewer {
        Some("claude") => "Codex → Claude Code",
        Some("grok") => "Codex → Grok",
        _ => "Codex",
    };
    let plan = match reviewer {
        Some("claude") => pick(
            "Arc propone Codex per le modifiche in copia e Claude Code per una revisione indipendente con ricontrollo.\nClaude Code confronta la proposta con gli originali. Se trova difetti, Arc invia i rilievi a Codex per una correzione. Claude Code ricontrolla una volta.\nIl ciclo può riprendere alla riapertura di Earendel.",
            "Arc suggests Codex to edit a copy and Claude Code for independent review and a follow-up check.\nClaude Code compares the proposal with the originals. If it finds defects, Arc sends the findings to Codex for one correction. Claude Code checks again once.\nThe work may resume when Earendel reopens.",
        ),
        Some("grok") => pick(
            "Arc propone Codex per le modifiche in copia e Grok per un secondo parere, senza correzioni automatiche.\nGrok riceve la copia proposta e le versioni originali dei file modificati. La revisione può partire anche dopo la riapertura di Earendel.",
            "Arc suggests Codex to edit a copy and Grok for a second opinion without automatic corrections.\nGrok receives the proposed copy and original versions of changed files. The review may start after Earendel reopens.",
        ),
        _ => pick(
            "Arc propone solo Codex per preparare le modifiche in copia, senza un secondo agente.",
            "Arc suggests Codex alone to prepare changes on a copy, without a second agent.",
        ),
    };
    let message=pick("Questa delega usa i tuoi account e la loro quota. L’incarico e una copia filtrata dei file del progetto possono arrivare al cloud. Controlla che il progetto sia condivisibile.","This task uses your accounts and their quotas. The brief and a filtered copy of project files may reach the cloud. Check that you can share the project.");
    let apply = pick(
        "Esamina la proposta e decidi tu se applicarla al progetto.",
        "Inspect the proposal and decide whether to apply it to your project.",
    );
    let title = pick("Incarico proposto da Arc", "Arc's proposed task");
    Ask {
        kind: Some(ApprovalKind::CloudConsent),
        reason: Some(NAME.into()),
        delegation: Some(earendel_chat::model::DelegationConsentInfo {
            project: project.to_owned(),
            reviewer: reviewer.map(str::to_owned),
            ..Default::default()
        }),
        text: Some(format!(
            "{recipients} · {project}\n\n{message}\n{plan}\n{apply}\n\n{title}\n{task}"
        )),
        ..Default::default()
    }
}

fn create_fresh(projects: &Path, dir: &Path) -> Option<String> {
    let chat_root = projects.join("chat");
    if dir.parent()? != chat_root {
        return None;
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&chat_root)
        .ok()?;
    if !chat_root.symlink_metadata().is_ok_and(|m| m.is_dir())
        || std::fs::DirBuilder::new().mode(0o700).create(dir).is_err()
    {
        return None;
    }
    Some(ChatService::delegation_key(&dir.canonicalize().ok()?))
}

fn failure(sink: &TurnSink, why: &str) -> TurnEnd {
    let _ = sink.replace_text("");
    TurnEnd::failed(why.to_string())
}

pub(super) fn run(
    projects: &Path,
    input: &TurnInput,
    sink: &TurnSink,
    asked: &str,
    raw: &Value,
    offered: DelegationReviewers,
    access: Access,
) -> TurnEnd {
    let Some((task, reviewer)) = parse(raw) else {
        return failure(
            sink,
            pick(
                "La delega proposta non è valida. Nessun invio.",
                "Invalid delegation request. Nothing sent.",
            ),
        );
    };
    let service = sink.service();
    let chat = &input.conversation.id;
    let existing = input
        .conversation
        .project
        .as_deref()
        .filter(|s| !s.trim().is_empty());
    let refused = pick(
        "Il progetto o i permessi sono cambiati. Nessun invio.",
        "The project or permissions changed. Nothing sent.",
    );
    // Never silently substitute a different reviewer or drop review. Check
    // the exact offer and recheck local availability around the consent wait.
    let still_available = || {
        service
            .delegation_reviewers()
            .is_some_and(|now| supports(now, reviewer))
    };
    let unavailable = pick(
        "Delega non disponibile. Nessun invio. Controlla che gli agenti siano installati e il terminale sia aperto in Impostazioni → Sicurezza.",
        "Delegation unavailable. Nothing sent. Check that the agents are installed and the terminal level is Open in Settings → Security.",
    );
    if input.conversation.archived
        || input.conversation.temporary
        || sink.stopped()
    {
        return failure(sink, refused);
    }
    if !supports(offered, reviewer) || !still_available() {
        return failure(sink, unavailable);
    }
    let dir = if existing.is_some() {
        let Some(root) = reference_root(projects, existing) else {
            return failure(sink, refused);
        };
        if !root.is_dir()
            || !super::super::recovery::lane_matches(projects, &root, chat, &input.history)
        {
            return failure(sink, refused);
        }
        root
    } else {
        if sink.last_job().ok().flatten().is_some() {
            return failure(sink, refused);
        }
        project_folder(projects, asked, None).1
    };
    let label = dir.file_name().unwrap_or_default().to_string_lossy();
    let key = existing.map(|_| ChatService::delegation_key(&dir));
    // The consent already presents the task and its recipients.
    let _ = sink.replace_text("");
    let card = access.card(consent(&task, &label, reviewer), reviewer);
    let answer = earendel_job::bridge::block_on(sink.ask(card));
    if sink.stopped() || !matches!(answer,Ok(Some(answer)) if answer.allow==Some(true)) {
        let _ = sink.replace_text(pick(
            "Nessuna delega inviata. Il progetto è invariato.",
            "Nothing was sent. The project is unchanged.",
        ));
        return TurnEnd::complete();
    }
    if !still_available() {
        return failure(sink, unavailable);
    }
    let (project, key) = if let Some((project, key)) = existing.zip(key) {
        (project.to_string(), key)
    } else {
        let Some(id) = earendel_chat::store::project_id_of_dir(&dir.to_string_lossy()) else {
            return failure(sink, refused);
        };
        let Some(key) = create_fresh(projects, &dir) else {
            return failure(sink, refused);
        };
        if sink.bind_new_delegation(&id).is_err() {
            if dir
                .canonicalize()
                .is_ok_and(|d| ChatService::delegation_key(&d) == key)
            {
                let _ = std::fs::remove_dir(&dir);
            }
            return failure(sink, refused);
        }
        (id, key)
    };
    let mut details = json!({"task":task,"reviewer":reviewer.unwrap_or("none")});
    if access.astra {
        details["model"] = json!(earendel_chat::ASTRA);
    }
    if !access.titles.is_empty() {
        details["connectors"] = json!(access.titles);
    }
    let _scope = access.lend(sink);
    let id = match service.delegate_project_edit(chat, &project, &task, reviewer, &key, sink) {
        Ok(id) => id,
        Err(code) => {
            if existing.is_none() {
                let _ = sink.release_new_delegation(&project, &key);
            }
            if code == "cancelled" || sink.stopped() {
                return TurnEnd::complete();
            }
            let reason = match code.as_str() {
                "busy" => pick(
                    "C’è un altro incarico in corso.",
                    "Another task is running.",
                ),
                "too_large" => pick(
                    "La copia filtrata supera i limiti di 4 MiB o 512 file.",
                    "The filtered copy exceeds 4 MiB or 512 files.",
                ),
                "level" | "project_changed" => refused,
                "invalid" => pick(
                    "Controlla il testo dell’incarico ed escludi le credenziali.",
                    "Check the task and remove credentials.",
                ),
                _ => pick(
                    "Impossibile avviare Codex. Controlla accesso e disponibilità in Delega.",
                    "Could not start Codex. Check sign-in and availability in Delegate.",
                ),
            };
            return failure(sink, reason);
        }
    };
    details["assignment_id"] = json!(id);
    let receipt = sink.tool_start(&format!("delegate-{id}"), NAME, details);
    let mut last = String::new();
    let data = loop {
        if sink.stopped() || receipt.is_err() {
            service.cancel_project_delegation(chat, &project, &id);
            break json!({"assignment_id":id,"status":"cancelled"});
        }
        let Some(data) = service.delegation_progress(chat, &project, &key, &id, reviewer) else {
            service.cancel_project_delegation(chat, &project, &id);
            break json!({"assignment_id":id,"status":"unavailable"});
        };
        let progress = match data["status"].as_str() {
            Some("running") => pick(
                "Codex sta preparando le modifiche in una copia del progetto.",
                "Codex is preparing changes in a copy of the project.",
            ),
            Some("waiting") => pick(
                "Codex ha consegnato la proposta. Avvio la revisione.",
                "Codex returned a proposal. Starting the review.",
            ),
            Some("repairing") => pick(
                "Claude Code ha trovato problemi. Codex sta correggendo la proposta in copia.",
                "Claude Code found issues. Codex is revising the proposal in a copy.",
            ),
            Some("rechecking") => pick(
                "Claude Code sta ricontrollando la versione corretta da Codex.",
                "Claude Code is rechecking the version revised by Codex.",
            ),
            Some("reviewing") if reviewer == Some("claude") => pick(
                "Claude Code sta confrontando la proposta con gli originali.",
                "Claude Code is comparing the proposal with the originals.",
            ),
            Some("reviewing") => pick(
                "Grok sta confrontando la proposta con gli originali.",
                "Grok is comparing the proposal with the originals.",
            ),
            _ => break data,
        };
        if last != progress {
            let _ = sink.replace_text(progress);
            last = progress.into();
        }
        std::thread::sleep(std::time::Duration::from_millis(450));
    };
    let ready = matches!(data["status"].as_str(), Some("reviewed" | "proposed"));
    if let Ok(index) = receipt {
        let _ = sink.tool_finish(index, ready, Some(data.to_string()));
    }
    let said=match data["status"].as_str(){
        Some("reviewed") if data["verdict"]=="changes_requested"=>pick("Claude Code segnala ancora problemi dopo la correzione. Esamina i rilievi prima di decidere.","Claude Code still reports issues after the correction. Read the findings before deciding."),
        Some("reviewed") if data["verdict"]=="unknown"=>pick("L’esito di Claude Code non è chiaro. Leggi la revisione prima di decidere.","Claude Code’s conclusion is unclear. Read the review before deciding."),
        Some("reviewed") if data["revision_id"].is_string()=>pick("Codex ha corretto la proposta. Claude Code l’ha ricontrollata e non segnala altri difetti.","Codex revised the proposal. Claude Code rechecked it and reports no further defects."),
        Some("reviewed") if reviewer==Some("claude")=>pick("Codex ha preparato le modifiche e Claude Code ha completato la revisione.","Codex prepared the changes and Claude Code finished reviewing them."),
        Some("reviewed")=>pick("Codex ha preparato le modifiche e Grok ha completato la revisione.","Codex prepared the changes and Grok finished reviewing them."),
        Some("proposed")=>pick("Codex ha preparato le modifiche in copia.","Codex prepared the changes on a copy."),
        Some("blocked") if data["verdict"]=="changes_requested"=>pick("La correzione non è partita. Controlla la revisione e lo stato del progetto.","The correction could not start. Check the review and project status."),
        _ if data["edit_status"]=="completed"=>pick("La proposta di Codex è disponibile. La revisione non è stata completata. Controlla i dettagli in Delega.","Codex returned a proposal. The review did not finish. Check Delegate for details."),
        _=>pick("Delega non completata. Controlla l’incarico in Delega prima di riprovare.","Delegation incomplete. Check the task in Delegate before retrying."),
    };
    let action = if ready
        && !matches!(
            data["verdict"].as_str(),
            Some("changes_requested" | "unknown")
        ) {
        pick(
            " Decidi tu se applicare i file al progetto.",
            " You decide whether to apply the files to your project.",
        )
    } else {
        ""
    };
    let _ = sink.replace_text(&format!("{said}{action}"));
    TurnEnd::complete()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn connector_access_is_distinct_from_the_file_proposal() {
        let schema = tool(DelegationReviewers { claude: true, grok: false });
        assert!(schema["function"]["description"].as_str().unwrap().contains("file proposal only"));
        let card = consent("Try the editor", "demo", Some("claude"));
        let info = card.delegation.unwrap();
        assert_eq!(info.reviewer.as_deref(), Some("claude"));
        assert_eq!(info.project, "demo");
    }

    #[test]
    fn offer_only_supports_present_reviewers_and_distinguishes_their_jobs() {
        for (claude, grok, expected) in [
            (false, false, json!(["none"])),
            (true, false, json!(["none", "claude"])),
            (false, true, json!(["none", "grok"])),
            (true, true, json!(["none", "claude", "grok"])),
        ] {
            let available = DelegationReviewers { claude, grok };
            let schema = tool(available);
            let reviewer = &schema["function"]["parameters"]["properties"]["reviewer"];
            assert_eq!(reviewer["enum"], expected);
            let instructions = reviewer["description"].as_str().unwrap();
            assert_eq!(instructions.contains("recheck"), claude);
            assert_eq!(instructions.contains("comparison"), grok);
            assert_eq!(schema.to_string().to_lowercase().contains("claude"), claude);
            assert_eq!(schema.to_string().to_lowercase().contains("grok"), grok);
            assert!(supports(available, None));
            assert_eq!(supports(available, Some("claude")), claude);
            assert_eq!(supports(available, Some("grok")), grok);
            assert!(!supports(available, Some("other")));
        }
    }

    #[test]
    fn approval_explains_the_selected_workflow_before_the_brief() {
        for (reviewer, it, en) in [
            (None, "senza un secondo", "without a second"),
            (Some("claude"), "ricontrolla", "checks again"),
            (Some("grok"), "senza correzioni automatiche", "without automatic corrections"),
        ] {
            let text = consent("One\n\ntwo", "project", reviewer).text.unwrap();
            let fields: Vec<_> = text.splitn(3, "\n\n").collect();
            assert_eq!(fields.len(), 3);
            assert!(fields[1].contains(pick(it, en)), "{text}");
            assert!(fields[1].contains("cloud"), "{text}");
            assert!(fields[2].ends_with("\nOne\n\ntwo"));
        }
    }

    #[test]
    fn first_delegation_creates_missing_projects_and_uses_the_canonical_identity() {
        let root = std::env::temp_dir().join(earendel_chat::store::new_id());
        std::fs::create_dir(&root).unwrap();
        let projects = root.join("new/Projects");
        let dir = projects.join("chat/new-task");
        let first = create_fresh(&projects, &dir);
        let alias = root.join("alias");
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        let second = create_fresh(&alias, &alias.join("chat/another"));
        let canonical = root.join("chat/another").canonicalize().unwrap();
        let same = second == Some(ChatService::delegation_key(&canonical));
        let reused = create_fresh(&root, &canonical);
        std::fs::remove_dir_all(&root).unwrap();
        assert!(first.is_some(), "missing projects root");
        assert!(same, "non-canonical workspace");
        assert!(reused.is_none(), "must not adopt an existing project");
    }
    #[test]
    fn only_a_bounded_edit_can_reach_the_card() {
        let task = json!({"task":"Build a calendar","reviewer":"claude"});
        assert_eq!(parse(&task.to_string().into()).unwrap().1, Some("claude"));
        for v in [
            json!({"task":"x","reviewer":"elsewhere"}),
            json!({"task":"x","reviewer":"grok","command":"echo 2"}),
            json!({"task":"x","reviewer":"grok","allow":true}),
            json!({"task":"x".repeat(7401),"reviewer":"none"}),
            json!({"task":"x"}),
            json!({"task":"\u{202e}no","reviewer":"none"}),
        ] {
            assert!(parse(&v).is_none());
        }
    }
    #[test]
    fn one_use_consent_identifies_recipients_project_and_complete_task() {
        let a = consent("Create empty page", "warehouse", Some("grok"));
        assert_eq!(a.kind, Some(ApprovalKind::CloudConsent));
        let text = a.text.unwrap();
        for word in ["Codex → Grok", "warehouse", "Create empty page"] {
            assert!(text.contains(word));
        }
        assert!(!text.contains("Claude"));
    }
}
