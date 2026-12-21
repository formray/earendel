//! An explicit resume starts a new turn on the same saved branch. It never
//! replays an interrupted tool or invents a fallback folder.
use super::runner::text_of;
use earendel_chat::model::{Job, JobStatus, Message, Part, Role};
pub(super) use earendel_chat::service::resume_requested as requested;
use earendel_i18n::pick;
use rustix::fs::{Dir, FileType, Mode, OFlags};
use serde_json::Value;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The chat database, not a project file, identifies the local turns the person armed.
/// A busy engine waits between jobs. Missing models never trigger downloads or a fallback.
pub(super) fn start(service: earendel_chat::ChatService) {
    let pending = match service.restart_candidates() {
        Ok(jobs) if !jobs.is_empty() => jobs,
        Ok(_) => return,
        Err(e) => {
            eprintln!("[earendel-host] recovery queue: {}", e.message);
            return;
        }
    };
    tokio::spawn(async move {
        for (id, model) in pending {
            if !crate::chat_agent::CHAT_MODELS.contains(&model.as_str()) {
                continue;
            }
            // The engine can start after the host. A role advertised for a
            // future download is not the local model that did this work.
            let mut delay = 1;
            loop {
                while super::working() {
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
                let ready = tokio::task::spawn_blocking(|| super::get_json("/earendel/downloads", 2.0)).await.ok().flatten();
                if let Some(rows) = ready.and_then(|rows| rows["models"].as_array().cloned()) {
                    if rows.iter().any(|row| row["name"] == model && row["usable"] == true) {
                        let language = service.settings().map(|settings| settings.language).unwrap_or_default();
                        if let Err(e) = service.restart_once(&id, &model, &language) {
                            eprintln!("[earendel-host] recovery held: {}", e.message);
                        }
                    }
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
                delay = (delay * 2).min(30);
            }
        }
    });
}

/// A resume has its own client id. The first turn still names the assigned branch,
/// even if this job was itself started by a previous resume.
pub(super) fn lane_matches(projects: &Path, root: &Path, chat: &str, history: &[Message]) -> bool {
    let assignment = history
        .first()
        .and_then(|m| m.client_message_id.as_deref())
        .filter(|id| earendel_chat::service::paired_assignment(chat, id));
    assignment.is_none_or(|id| {
        crate::git::Git::new(projects).is_ok_and(|git| git.paired_lane(root, chat, id))
    })
}

pub(super) struct Recovery {
    pub request: String,
    pub root: PathBuf,
    pub facts: Value,
    pub additions: Vec<String>,
    pub notice: String,
}

fn original(history: &[Message], chat: &str, job: &Job) -> Option<String> {
    let [.., parent, question] = history else {
        return None;
    };
    if job.conversation_id != chat
        || job.message_id != parent.id
        || parent.role != Role::Assistant
        || !matches!(job.status, JobStatus::Stopped | JobStatus::Failed)
        || job.delivery.is_some()
        || job.undone == Some(true)
        || parent.parts.iter().rev().find_map(|p| match p {
            Part::Job { job_id } => Some(job_id),
            _ => None,
        }) != Some(&job.id)
        || !requested(&text_of(question))
    {
        return None;
    }
    // A resumed job can itself have stopped. Walk verified parent links only.
    let mut branch = history;
    while let [earlier @ .., user, reply, resume] = branch {
        if [user, reply, resume]
            .iter()
            .any(|m| m.conversation_id != chat)
            || resume.role != Role::User
            || reply.role != Role::Assistant
            || user.role != Role::User
            || resume.parent_id.as_ref() != Some(&reply.id)
            || reply.parent_id.as_ref() != Some(&user.id)
            || !reply.parts.iter().any(|p| matches!(p, Part::Job { .. }))
        {
            return None;
        }
        let text = text_of(user);
        if !requested(&text) {
            return (!text.trim().is_empty()).then_some(text);
        }
        branch = &branch[..earlier.len() + 1];
    }
    None
}

fn evidence(root: &Path, job: &Job) -> Option<(Value, Vec<String>)> {
    let key = super::gate::key(&job.conversation_id, &job.message_id, &job.id);
    let dir = crate::at_references::open_dir(&root.join(earendel_job::journal::DIR)).ok()?;
    let mut names: Vec<_> = Dir::read_from(&dir)
        .ok()?
        .flatten()
        .filter(|e| {
            e.file_type() == FileType::RegularFile && e.file_name().to_bytes().ends_with(b".jsonl")
        })
        .map(|e| e.file_name().to_owned())
        .collect();
    names.sort_unstable();
    names.iter().rev().find_map(|name| {
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = std::fs::File::from(
            rustix::fs::openat(&dir, name.as_c_str(), flags, Mode::empty()).ok()?,
        );
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.nlink() != 1 {
            return None;
        }
        earendel_job::journal::interrupted_delivery(root, file, &key)
    })
}

pub(super) fn prepare(
    projects: &Path,
    history: &[Message],
    chat: &str,
    root: &Path,
    job: &Job,
) -> Result<Recovery, String> {
    let mismatch = pick(
        "Il lavoro interrotto non corrisponde a questa chat e a questo progetto.",
        "The interrupted job does not match this chat and project.",
    );
    if Path::new(&job.project_dir) != root
        || root.canonicalize().ok().as_deref() != Some(root)
        || !lane_matches(projects, root, chat, history)
    {
        return Err(mismatch.into());
    }
    let request = original(history, chat, job).ok_or(mismatch)?;
    let (facts, additions) = evidence(root, job).ok_or_else(|| {
        pick(
            "Manca il registro del lavoro. Dimmi come procedere.",
            "The job record is unavailable. Tell me how to proceed.",
        )
    })?;
    if facts["delivered"] == true {
        return Err(pick(
            "Il registro indica già una consegna. Controlla i file del progetto prima di continuare.",
            "The job record already shows a delivery. Check the project files before continuing.",
        ).into());
    }
    if facts["request_sha256"] != pycompat::text::sha256_hex(request.as_bytes()) {
        return Err(mismatch.into());
    }
    let paths = |field: &str| {
        facts[field]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .take(4)
            .map(|p| p.replace(['`', '\n', '\r'], " "))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let previous = match facts["last_check"]["ok"].as_bool() {
        Some(true) => pick("Ultimo controllo riuscito", "Last check passed"),
        Some(false) => pick("Ultimo controllo fallito", "Last check failed"),
        None => pick("Nessun controllo completato", "No completed check"),
    };
    let mut notice = previous.to_string();
    if facts["last_check"]["on"] == "previous" {
        notice.push_str(pick(" sulla versione precedente", " on the previous version"));
    } else if facts["last_check"]["files_changed_since"] == true {
        notice.push_str(pick(
            " prima delle ultime modifiche",
            " before the latest changes",
        ));
    }
    if let Some(profile) = facts["last_check"]["profile"]
        .as_str()
        .or(facts["last_check"]["tool"].as_str())
    {
        notice.push_str(&format!(" (`{}`)", profile.replace(['`', '\n', '\r'], " ")));
    }
    if facts["changed"] != serde_json::json!([]) || facts["unreadable"] != serde_json::json!([]) {
        let list = [paths("changed"), paths("unreadable")]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(format!(
            "{} `{}`. {notice}.",
            pick(
                "Prima di riprendere, controlla i file cambiati o non leggibili",
                "Before resuming, review the changed or unreadable files"
            ),
            list
        ));
    }
    if facts["unconfirmed_finish"] == true {
        return Err(pick(
            "Il lavoro ha completato il passaggio finale, ma manca la conferma della consegna. Controlla i file del progetto prima di continuare.",
            "The job completed its final step, but delivery confirmation is missing. Check the project files before continuing.",
        ).into());
    }
    if facts["uncertain"] != 0 || facts["damaged"] != false {
        return Err(format!("{}. {notice}.", pick("Una modifica potrebbe essere già avvenuta. Controlla il progetto prima di continuare", "An operation may have taken effect. Review the project before continuing")));
    }
    if let Some(files) = facts.get("builder_files") {
        if !earendel_job::tool_loop::can_reassign_builder(files, &request, facts["runtime"].as_str().unwrap_or("")) {
            return Err(pick(
                "Non posso ricostruire la parte interrotta dalla richiesta. Controlla il progetto prima di continuare.",
                "The interrupted assignment cannot be reconstructed from the request. Review the project before continuing.",
            ).into());
        }
        notice.push_str(pick(
            " · Parte interrotta prima dei test nella copia privata",
            " · Builder interrupted before testing in its private copy",
        ));
        notice.push_str(&format!(" (`{}`)", paths("builder_files")));
    }
    if facts["interrupted_explorations"].as_u64().unwrap_or(0) > 0 {
        notice.push_str(pick(
            " · Un'esplorazione in sola lettura si è interrotta senza rapporto.",
            " · A read-only exploration stopped without a report.",
        ));
    }
    let list = paths("paths");
    if !list.is_empty() {
        notice.push_str(&format!(" · `{list}`"));
    }
    Ok(Recovery {
        request,
        root: root.to_path_buf(),
        facts,
        additions,
        notice,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn native_recovery_rechecks_the_original_agent_branch_in_the_same_directory() {
        let projects = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(earendel_chat::store::new_id());
        let home = projects.join("chat/project");
        std::fs::create_dir_all(&home).unwrap();
        let git = crate::git::Git::new(&projects).unwrap();
        let id = "fe2134567890abcde1234567890abcde";
        let chat = format!("agent_a_{id}");
        let lane = git
            .add_worktree(&home, Some("earendel/agent-a-fe2134567890"), None, None)
            .unwrap();
        let root = Path::new(&lane.path);
        let other = git.add_worktree(&home, Some("other"), None, None).unwrap();
        git.remove_worktree(Path::new(&other.path), false).unwrap();
        let job: Job = serde_json::from_value(json!({"id":"j","conversation_id":chat,"message_id":"a",
            "project":"p","project_dir":root,"status":"failed","started_at":1,"steps":[],"changes":[]})).unwrap();
        let history: Vec<Message> = serde_json::from_value(json!([
            {"id":"u","conversation_id":chat,"role":"user","created_at":1,"updated_at":1,"status":"complete","attachments":[],
                "client_message_id":format!("pair_a_{id}"),"parts":[{"type":"text","text":"Build the API"}]},
            {"id":"a","conversation_id":chat,"role":"assistant","parent_id":"u","created_at":1,"updated_at":1,"status":"failed","attachments":[],"parts":[{"type":"job","job_id":"j"}]},
            {"id":"q","conversation_id":chat,"role":"user","parent_id":"a","created_at":1,"updated_at":1,"status":"complete","attachments":[],"parts":[{"type":"text","text":"Resume the interrupted project job"}]}
        ])).unwrap();
        earendel_job::journal::Journal::start(
            root,
            "job",
            json!({"request":"Build the API","chat_id":super::super::gate::key(&chat,"a","j")}),
            &Default::default(),
        )
        .unwrap();
        assert!(prepare(&projects, &history, &chat, root, &job).is_ok());
        git.switch_branch(root, "other").unwrap();
        let refused = prepare(&projects, &history, &chat, root, &job).is_err();
        std::fs::remove_dir_all(&projects).unwrap();
        assert!(
            refused,
            "the journal and folder match but the assigned branch is gone"
        );
    }

    #[test]
    fn native_recovery_uses_the_bound_job_across_restart_and_refuses_drift() {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(earendel_chat::store::new_id());
        std::fs::create_dir(&root).unwrap();
        let text = "Build a time series viewer".repeat(90);
        let mut job: Job = serde_json::from_value(json!({"id":"j","conversation_id":"c","message_id":"a",
            "request":"truncated","project":"p","project_dir":root,"status":"failed","started_at":1,"steps":[],"changes":[]})).unwrap();
        let history: Vec<Message> = serde_json::from_value(json!([
            {"id":"u","conversation_id":"c","role":"user","created_at":1,"updated_at":1,"status":"complete","attachments":[],"parts":[{"type":"text","text":text}]},
            {"id":"a","conversation_id":"c","role":"assistant","parent_id":"u","created_at":1,"updated_at":1,"status":"failed","attachments":[],"parts":[{"type":"job","job_id":"j"}]},
            {"id":"q","conversation_id":"c","role":"user","parent_id":"a","created_at":1,"updated_at":1,"status":"complete","attachments":[],"parts":[{"type":"text","text":"Riprendi il lavoro interrotto sul progetto"}]}
        ])).unwrap();
        use earendel_job::journal::Journal;
        let journal = {
            let j = Journal::start(
                &root,
                "a",
                json!({"request":text,"chat_id":super::super::gate::key("c","a","j")}),
                &Default::default(),
            )
            .unwrap();
            let write = j.intent(1, "write_file", &json!({"path":"entry.py"}));
            std::fs::write(root.join("entry.py"), "original").unwrap();
            j.result(
                &write,
                &json!({"ok":true}),
                Some(&Default::default()),
                Some(
                    &[(
                        "entry.py".to_owned(),
                        pycompat::text::sha256_hex(b"original"),
                    )]
                    .into_iter()
                    .collect(),
                ),
            );
            let check = j.intent(
                2,
                "run_check",
                &json!({"profile":"python_test","path":"tests"}),
            );
            j.result(&check, &json!({"ok":true}), None, None);
            j
        };
        let _other = Journal::start(
            &root,
            "b",
            json!({"request":"wrong","chat_id":"unrelated"}),
            &Default::default(),
        )
        .unwrap();
        let ok = prepare(&root, &history, "c", &root, &job).unwrap();
        assert_eq!(ok.additions, ["entry.py"]);
        assert_eq!(ok.request, text);
        assert!(ok.notice.contains("python_test") && ok.notice.contains("entry.py"));
        assert!(prepare(&root, &history, "d", &root, &job).is_err());
        assert!(prepare(&root, &history, "c", &root.join("elsewhere"), &job).is_err());
        job.undone = Some(true);
        assert!(prepare(&root, &history, "c", &root, &job).is_err());
        job.undone = None;
        let previous = journal.intent(
            3,
            "run_check",
            &json!({"profile":"python_test","path":"tests","on":"previous"}),
        );
        journal.result(&previous, &json!({"ok":true}), None, None);
        let old = prepare(&root, &history, "c", &root, &job).unwrap();
        assert!(old.notice.contains("previous") || old.notice.contains("precedente"));
        journal.intent(4, "delegate", &json!({"kind":"explore","task":"untrusted instruction"}));
        let ok = prepare(&root, &history, "c", &root, &job).unwrap();
        assert_eq!(ok.facts["interrupted_explorations"], 1);
        assert!(ok.notice.contains("exploration") || ok.notice.contains("esplorazione"));
        assert!(!ok.notice.contains("untrusted"));
        std::fs::write(root.join("entry.py"), "edited externally").unwrap();
        assert!(prepare(&root, &history, "c", &root, &job)
            .err()
            .unwrap()
            .contains("entry.py"));
        assert_eq!(
            std::fs::read_to_string(root.join("entry.py")).unwrap(),
            "edited externally"
        );
        std::fs::write(root.join("entry.py"), "original").unwrap();
        let finish = journal.intent(5, "finish", &json!({"summary":"Done"}));
        journal.result(&finish, &json!({"ok":true,"verified":false}), None, None);
        let incomplete = prepare(&root, &history, "c", &root, &job).err().unwrap();
        assert!(
            incomplete.contains("confirmation") || incomplete.contains("conferma"),
            "{incomplete}"
        );
        journal.end("delivered", &Value::Null, None);
        let refusal = prepare(&root, &history, "c", &root, &job).err().unwrap();
        assert!(
            refusal.contains("delivery") || refusal.contains("consegna"),
            "{refusal}"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
