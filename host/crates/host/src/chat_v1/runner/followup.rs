//! A delivered project's source is in its folder. A search of old uploads or
//! of the download card can only read a snapshot. Scope the model's choices,
//! never synthesize a call or turn a complaint into permission to edit.
use super::{command, read_only_files, reference_root, JobStatus, MessageStatus, Part, Role, TurnInput, TurnSink};
use crate::chat_v1::{context, tools::ChatFile};
use earendel_core::developer_intent;
use std::path::Path;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(super) enum Focus {
    Feedback,
    Discuss,
}

impl Focus {
    pub(super) fn system(self) -> &'static str {
        match self {
            Self::Feedback => "You are Arc. Respond in the user's language about the project delivered in this chat. For a requested correction or test call start_project, which reads the current source in place and runs checks. A problem report alone does not authorize edits. Answer questions directly and ask if intent is unclear.",
            Self::Discuss => "You are Arc. Discuss the delivered project in the user's language without taking action. Use only the available evidence. State what is unknown.",
        }
    }
}

/// Inspect only the current person's prose. In particular a command, a quoted
/// exception, a document question and a request for a new program stay on their
/// own paths. These signals select context, never a project or a tool call.
pub(super) fn intent(request: &str) -> Option<Focus> {
    let prose = earendel_core::rea_intent::rea_unquoted(request).to_lowercase().replace('’', "'");
    let normalized = prose.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = normalized.as_str();
    let other_source = pycompat::pyre!(concat!(
        r"\b(?:document\w*|allegat\w*|attach\w*|pdf|docx|xlsx|excel|csv|tsv|pptx|spreadsheet|workbook|",
        r"sheets?|fogli\w*|tabell\w*|tables?|rows?|columns?|righe|colonn\w*|cells?|celle|reports?|download|scaric\w*|",
        r"search (?:online|the web)|cerca (?:online|sul web)|https?)\b"
    ));
    if other_source.is_search(text)
        || request.contains(['@', '#'])
        || command::offer(request).is_some()
        || developer_intent::makes_new_program(text)
    {
        return None;
    }
    let problem = pycompat::pyre!(concat!(
        r"\b(?:non (?:(?:mi|si|lo|la|è|hai|ancora) ){0,2}",
        r"(?:funzion\w*|avvia|apre|parte|va|risponde|compila|carica|mostra|salva|completato|finito|fatto|c'è|ci sono)|",
        r"si (?:blocca|chiude|ferma)|continua a bloccarsi|resta vuot[ao]|manca(?:no)?|rott[ao]|incomplet\w*|",
        r"(?:doesn'?t|don'?t|won'?t|can'?t|cannot|didn'?t|not|never) (?:even )?(?:work\w*|start\w*|launch\w*|open\w*|run\w*|build\w*|load\w*|respond\w*|sav\w*|finish\w*)|",
        r"(?:is|are|still|something) missing|crash\w*|freezes?|broken|unfinished|fails? to|",
        r"no (?:funciona|arranca|se abre)|ne (?:fonctionne|démarre|marche) pas|funktioniert nicht|stürzt ab)\b"
    ));
    let repair = pycompat::pyre!(concat!(
        r"(?:^|[.!?,;]\s*|\b(?:please|can you|could you|would you|how (?:to|do i)|per favore|puoi|potresti|mi|riesci a|come)\s+)",
        r"(?:fix|repair|debug|finish it|complete it|corregg(?:i|ere|ilo|ila|erlo|erla)|",
        r"(?:ripar|sistem|complet)(?:a|i|are|alo|ala|arlo|arla)|risolv(?:i|ilo|ila|ere|erlo|erla))\b"
    ));
    if !problem.is_search(text) && !repair.is_search(text) {
        return None;
    }
    let discuss = pycompat::pyre!(concat!(
        r"(?:^|[.!?,;]\s*)(?:why|perch[ée]|come (?:si|posso|fare)|how (?:to|do|can|would))\b|",
        r"\b(?:explain|advice|read.only|not yet|hold off|(?:if|until|once) i|permission|consent|confirm\w*|",
        r"(?:do not|don'?t|never|without) (?:\w+ ){0,2}(?:make|run|start|touch\w*|fix\w*|chang\w*|edit\w*|modif\w*|proceed)|",
        r"my (?:ok|go.ahead|approval)|spiega\w*|mio (?:ok|via|consenso)|",
        r"(?:non|senza) (?:lo |la |mi )?(?:toccare|modificare|cambiare|correggere|riparare|sistemare|procedere|eseguire|avviare|fare|intervenire)|",
        r"non voglio modifiche|non ancora|aspetta|fermati|conferm\w*|autorizz\w*|permesso|",
        r"no (?:cambies|modifiques)|ne (?:modifie|change) rien|nichts ändern)\b"
    ));
    Some(if read_only_files(request) || discuss.is_search(text) {
        Focus::Discuss
    } else {
        Focus::Feedback
    })
}

fn source(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| developer_intent::source_runtime(ext).is_some() || matches!(ext, "html" | "css" | "jsx" | "tsx"))
}

/// Read the nearest job on this branch, not the last job in the store.
/// A new file, a cancelled task, an undo or a moved chat breaks the link.
pub(super) fn focus(projects: &Path, sink: &TurnSink, input: &TurnInput, request: &str, files: &[ChatFile]) -> Option<Focus> {
    let (current, earlier) = input.history.split_last()?;
    let chat = &input.conversation.id;
    if current.role != Role::User || current.conversation_id != *chat || earlier.is_empty() || input.conversation.project.is_none() {
        return None;
    }
    let focus = intent(request)?;
    let lower = request.to_lowercase();
    if files.iter().any(|f| {
        let name = f.attachment.name.to_lowercase();
        !source(&name) && context::mentions_file(&lower, &name)
    }) {
        return None;
    }
    let root = reference_root(projects, input.conversation.project.as_deref())?;
    for msg in earlier.iter().rev() {
        if msg.conversation_id != *chat {
            return None;
        }
        if let Some(id) = msg.parts.iter().rev().find_map(|p| match p {
            Part::Job { job_id } => Some(job_id),
            _ => None,
        }) {
            if msg.role != Role::Assistant || msg.status != MessageStatus::Complete {
                return None;
            }
            let job = sink.service().store_of(chat).read(|c| earendel_chat::store::get_job(c, id)).ok()?;
            let delivered = job.delivery.as_ref()?;
            return (job.conversation_id == *chat
                && job.message_id == msg.id
                && job.status == JobStatus::Delivered
                && job.undone != Some(true)
                && Path::new(&job.project_dir) == root
                && (delivered.files.is_empty()
                    || delivered.files.iter().any(|f| {
                        let name = f.name.to_lowercase();
                        source(&name) || name.ends_with(".zip")
                    })))
            .then_some(focus);
        }
        if !msg.attachments.is_empty()
            || msg.parts.iter().any(|p| matches!(p, Part::File { .. }))
            || (msg.role == Role::User && developer_intent::ends_project(&context::words_of(msg)))
        {
            return None;
        }
    }
    None
}
