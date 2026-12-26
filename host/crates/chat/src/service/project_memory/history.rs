//! Project continuity. Only index identifiers. A read projects structured
//! facts from the original job, so deletion and undo take effect immediately.
use super::recall::Query;
use super::*;

const RECENT: usize = 4;
const FILES: usize = 5;
const RUNS: usize = 4;

#[derive(Debug, Serialize)]
pub struct ProjectHistoryEntry {
    pub conversation_id: String,
    pub at: i64,
    pub source: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interruption: Option<&'static str>,
    pub files: Vec<String>,
    pub reviews: Vec<Review>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verification: Option<Verification>,
    pub runs: Vec<Run>,
    pub checks_passed: usize,
    pub checks_failed: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct Verification {
    pub status: String,
    pub exit_code: Option<i64>,
    pub checked_at: i64,
    #[serde(skip)]
    fingerprint: String,
}

#[derive(Debug, Serialize)]
pub struct Review {
    pub agent: String,
    pub status: String,
}

#[derive(Debug, Serialize)]
pub struct Run {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    pub exit_code: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
}

impl ChatService {
    /// Admission is opt-in at job start. A later switch to memory on must
    /// never make older jobs that ran with memory off eligible.
    pub fn remember_project_job(&self, chat: &str, id: &str, root: &Path) -> R<()> {
        self.store().write(|tx| {
            let (origin, folder) = self.saved_project(&tx.tx, chat)?;
            if origin.personal_memory && root.canonicalize()? == folder {
                tx.tx.execute(
                    "INSERT OR IGNORE INTO project_job_memory(job_id,conversation_id,workspace,started_at)
                     SELECT id,conversation_id,?3,started_at FROM jobs
                     WHERE id=?1 AND conversation_id=?2 AND status='running'",
                    params![id, chat, scope(&origin, &folder)?],
                )?;
            }
            Ok(())
        })
    }

    pub(crate) fn remember_project_edit(
        &self,
        c: &Connection,
        chat: &str,
        id: &str,
        root: &Path,
    ) -> R<()> {
        if self.0.config.project_folder.is_none() {
            return Ok(());
        }
        let (origin, folder) = self.saved_project(c, chat)?;
        if root != folder {
            return Err(StoreError::not_found("project folder"));
        }
        if origin.personal_memory {
            c.execute(
                "INSERT OR REPLACE INTO project_edit_memory(assignment_id,conversation_id,workspace,applied_at)
                 VALUES (?1,?2,?3,?4)",
                params![id, chat, scope(&origin, &folder)?, store::now_ms()],
            )?;
        }
        Ok(())
    }

    pub fn project_history(&self, chat: &str) -> R<Vec<ProjectHistoryEntry>> {
        let (folder, mut entries) = self.store().read(|c| {
            let (current, folder) = self.saved_project(c, chat)?;
            let entries = history(c, &current, &folder)?;
            Ok((folder, entries))
        })?;
        check_revisions(&folder, &mut entries);
        Ok(entries)
    }

    pub fn project_history_for_turn(
        &self,
        turn: &Conversation,
        root: &Path,
    ) -> R<Vec<ProjectHistoryEntry>> {
        if turn.temporary || !turn.personal_memory || turn.project.is_none() {
            return Ok(Vec::new());
        }
        let mut entries = self.store().read(|c| {
            let (current, folder) = self.saved_project(c, &turn.id)?;
            if current.project != turn.project || folder != root {
                return Ok(Vec::new());
            }
            history(c, &current, &folder)
        })?;
        check_revisions(root, &mut entries);
        Ok(entries)
    }
}

/// Snapshot the filtered project at most once, outside the database lock,
/// and only if a selected receipt was bound to a concrete revision.
pub(super) fn check_revisions(folder: &Path, entries: &mut [ProjectHistoryEntry]) {
    let current = std::cell::OnceCell::new();
    for row in entries {
        let Some(check) = &mut row.verification else {
            continue;
        };
        let recorded = std::mem::take(&mut check.fingerprint);
        if !recorded.is_empty()
            && current
                .get_or_init(|| crate::service::coordination::project_fingerprint(folder))
                .as_ref()
                != Some(&recorded)
        {
            check.status = "stale".into();
            check.exit_code = None;
            row.next = Some("test_modified_files");
        }
    }
}

fn history(c: &Connection, current: &Conversation, folder: &Path) -> R<Vec<ProjectHistoryEntry>> {
    if !current.personal_memory {
        return Ok(Vec::new());
    }
    selected_history(c, current, &scope(current, folder)?, &Query::default())
}

pub(super) fn selected_history(
    c: &Connection,
    current: &Conversation,
    workspace: &str,
    query: &Query,
) -> R<Vec<ProjectHistoryEntry>> {
    // The panel has no query and keeps its newest-first shortcut. A local
    // question may refer to a much older event. Retain at most four facts
    // at a time, independent of how many jobs the project contains.
    let limit = if query.searching() {
        -1_i64
    } else {
        RECENT as i64
    };
    let mut entries = Vec::new();
    let mut consider = |row: ProjectHistoryEntry| {
        entries.push((query.score(&row), row));
        entries.sort_by_key(|(score, row)| std::cmp::Reverse((*score, row.at)));
        entries.truncate(RECENT);
    };
    // Both indexes are populated only with memory on. Re-check the source
    // switch and project at read time too. Never search arbitrary old jobs.
    let mut jobs = c.prepare(
        "SELECT j.data FROM project_job_memory m
         JOIN conversations s ON s.id=m.conversation_id
         JOIN jobs j ON j.id=m.job_id AND j.conversation_id=s.id
         WHERE m.workspace=?1 AND s.project=?2 AND s.personal_memory=1
           AND j.status IN ('delivered','failed','stopped')
         ORDER BY m.started_at DESC LIMIT ?3",
    )?;
    let mut rows = jobs.query(params![workspace, current.project, limit])?;
    while let Some(row) = rows.next()? {
        if let rusqlite::types::ValueRef::Text(raw) = row.get_ref(0)? {
            // Borrow this single row. Never buffer a project's job bodies.
            consider(from_job(serde_json::from_slice(raw)?, query));
        }
    }
    // Do not read the task, response, manifest or any before/after content.
    let mut edits = c.prepare(
        "SELECT s.id,m.applied_at,a.agent,json_extract(e.proposal,'$.state'),
           (SELECT json_group_array(json_extract(f.value,'$.path')) FROM json_each(e.proposal,'$.files') f),
           e.assignment_id
         FROM project_edit_memory m
         JOIN conversations s ON s.id=m.conversation_id
         JOIN external_changes e ON e.assignment_id=m.assignment_id
         JOIN external_assignments a ON a.id=e.assignment_id AND a.conversation_id=s.id
         WHERE m.workspace=?1 AND s.project=?2 AND s.personal_memory=1
           AND a.agent='codex' AND a.status='completed' AND e.mode='edit'
           AND json_extract(e.proposal,'$.state') IN ('applied','undone')
         ORDER BY m.applied_at DESC LIMIT ?3",
    )?;
    let checks_available: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='external_checks')",
        [],
        |r| r.get(0),
    )?;
    let mut rows = edits.query(params![workspace, current.project, limit])?;
    while let Some(row) = rows.next()? {
        let paths: Vec<String> = serde_json::from_str(&row.get::<_, String>(4)?)?;
        let status: String = row.get(3)?;
        let id: String = row.get(5)?;
        let at: i64 = row.get(1)?;
        // A review is not an execution. Only the receipt for this exact
        // application can clear the suggested test. Never read its output.
        let verification = if status == "applied" && checks_available {
            c.query_row(
                "SELECT status,exit_code,checked_at,fingerprint FROM external_checks
                 WHERE assignment_id=?1 AND checked_at>=?2
                   AND status IN ('passed','failed','interrupted','stale','running','unsupported')",
                params![id, at],
                |r| {
                    Ok(Verification {
                        status: r.get(0)?,
                        exit_code: r.get(1)?,
                        checked_at: r.get(2)?,
                        fingerprint: r.get(3)?,
                    })
                },
            )
            .optional()?
        } else {
            None
        };
        let next = match verification.as_ref().map(|v| v.status.as_str()) {
            _ if status == "undone" => None,
            Some("passed" | "running") => None,
            Some("failed") => Some("review_failures"),
            Some("interrupted") => Some("inspect_interruption"),
            _ => Some("test_modified_files"),
        };
        consider(ProjectHistoryEntry {
            conversation_id: row.get(0)?,
            at,
            source: row.get(2)?,
            status,
            interruption: None,
            files: files(paths.iter().map(String::as_str), query),
            reviews: reviews(c, &id)?,
            verification,
            runs: Vec::new(),
            checks_passed: 0,
            checks_failed: 0,
            next,
        });
    }
    Ok(entries.into_iter().map(|(_, entry)| entry).collect())
}

/// Only the latest technical outcome per reviewer. A plan alone has no
/// receipt. Restrict retries to this exact edit, workspace and source chat.
fn reviews(c: &Connection, edit: &str) -> R<Vec<Review>> {
    let mut statement = c.prepare(
        "SELECT r.agent,r.status FROM external_assignments a
         JOIN external_assignments r ON r.conversation_id=a.conversation_id AND r.workspace=a.workspace
         JOIN external_changes e ON e.assignment_id=r.id AND e.source_id=a.id
         WHERE a.id=?1 AND e.mode='review' AND r.agent IN ('claude','grok')
           AND r.status IN ('running','completed','failed','cancelled','interrupted')
         ORDER BY r.started_at DESC,r.rowid DESC",
    )?;
    let mut rows = statement.query([edit])?;
    let mut outcomes: Vec<Review> = Vec::new();
    while let Some(row) = rows.next()? {
        let agent: String = row.get(0)?;
        if !outcomes.iter().any(|r| r.agent == agent) {
            outcomes.push(Review {
                agent,
                status: row.get(1)?,
            });
        }
    }
    Ok(outcomes)
}

fn from_job(job: Job, query: &Query) -> ProjectHistoryEntry {
    let delivery = job.delivery.unwrap_or_default();
    let status = match job.status {
        _ if job.undone == Some(true) => "undone",
        JobStatus::Delivered if delivery.limit.is_some() => "partial",
        JobStatus::Delivered => "delivered",
        JobStatus::Failed => "failed",
        _ => "stopped",
    };
    let files = files(
        job.changes
            .iter()
            .map(|f| f.path.as_str())
            .chain(delivery.files.iter().map(|f| f.name.as_str())),
        query,
    );
    let checks_passed = delivery.checks.iter().filter(|check| check.ok).count();
    let checks_failed = delivery.checks.len() - checks_passed;
    // Prefer the commands after the final edit. Earlier attempts, if needed
    // as a fallback, provide exit codes only, never proof of the final result.
    let mut runs: Vec<_> = delivery
        .runs
        .iter()
        .rev()
        .take(RUNS)
        .map(|r| run(r, &files))
        .collect();
    if runs.is_empty() {
        if let Some(r) = delivery.run {
            runs.push(run(&r, &files));
        } else {
            runs.extend(
                delivery
                    .commands
                    .iter()
                    .rev()
                    .take(RUNS)
                    .map(|cmd| exit(cmd.exit_code)),
            );
        }
    }
    if runs.is_empty() {
        runs.extend(
            job.steps
                .iter()
                .rev()
                .filter(|s| {
                    matches!(s.kind, JobStepKind::Command | JobStepKind::Check)
                        && s.exit_code.is_some()
                })
                .take(RUNS)
                .map(|s| exit(s.exit_code)),
        );
    }
    runs.reverse();
    let next = if status == "undone" {
        None
    } else if checks_failed > 0
        || runs
            .iter()
            .any(|r| r.exit_code.is_some_and(|code| code != 0))
    {
        Some("review_failures")
    } else if matches!(status, "failed" | "stopped" | "partial") {
        Some("inspect_interruption")
    } else {
        None
    };
    ProjectHistoryEntry {
        conversation_id: job.conversation_id,
        at: job.finished_at.unwrap_or(job.started_at),
        source: "arc".into(),
        status: status.into(),
        interruption: (status == "failed" && job.error.as_deref() == Some(RESTARTED))
            .then_some("host_restart"),
        files,
        reviews: Vec::new(),
        verification: None,
        runs,
        checks_passed,
        checks_failed,
        next,
    }
}

fn exit(exit_code: Option<i64>) -> Run {
    Run {
        exit_code,
        script: None,
        number: None,
    }
}

/// Keep only a known project script, never a command or its arguments.
/// A short integer printed alone is useful for calculations. Leave longer
/// digit strings (including PINs and OTPs) and all free text in the source.
fn run(r: &DeliveredRun, files: &[String]) -> Run {
    let mut fact = exit(r.exit_code);
    // A shell may append a report of the program's exit status. In that case
    // the outer status belongs to echo. Match the exact pair, never evaluate
    // any shell text or assume the last line of arbitrary output is a result.
    let command = r.command.trim();
    if command.contains(['\n', '\r']) {
        return fact;
    }
    let report = command.strip_suffix(r#"; echo "exit=$?""#);
    let mut words = report.unwrap_or(command).split_ascii_whitespace();
    if !matches!(
        words.next(),
        Some("python" | "python3" | "node" | "ruby" | "swift")
    ) {
        return fact;
    }
    let Some(name) = words
        .next()
        .map(|s| s.strip_prefix("./").unwrap_or(s))
        .filter(|s| files.iter().any(|f| f == s))
    else {
        return fact;
    };
    if words.any(|w| !w.chars().all(|c| c.is_alphanumeric() || "_-./".contains(c))) {
        return fact;
    }
    let mut number = r.output.trim();
    if report.is_some() {
        if r.exit_code != Some(0) {
            return fact;
        }
        let Some((value, code)) = number.rsplit_once("\nexit=") else {
            return exit(None);
        };
        let Ok(status) = code.parse::<u8>() else {
            return exit(None);
        };
        if code != status.to_string() {
            return exit(None);
        }
        fact.exit_code = Some(i64::from(status));
        number = value.trim();
    }
    fact.script = Some(name.into());
    if fact.exit_code == Some(0)
        && (1..=3).contains(&number.len())
        && number.bytes().all(|c| c.is_ascii_digit())
    {
        fact.number = Some(number.into());
    }
    fact
}

fn files<'a>(paths: impl Iterator<Item = &'a str>, query: &Query) -> Vec<String> {
    let mut names: Vec<(usize, &str)> = Vec::new();
    for path in paths.filter(|s| safe_path(s)) {
        if !names.iter().any(|(_, name)| *name == path) {
            names.push((query.file_score(path), path));
            names.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
            names.truncate(FILES);
            if names.len() == FILES && !query.searching() {
                break;
            }
        }
    }
    names.into_iter().map(|(_, name)| name.to_owned()).collect()
}

fn safe_path(path: &str) -> bool {
    if path.len() > 96
        || path.split('/').any(|p| {
            p.is_empty()
                || p.starts_with('.')
                || !p.chars().all(|c| c.is_alphanumeric() || "._-".contains(c))
        })
    {
        return false;
    }
    let lower = path.to_lowercase();
    ![
        "secret",
        "token",
        "bearer",
        "password",
        "passwd",
        "credential",
        "private",
        "id_rsa",
        "id_ed25519",
        "auth.json",
        "apikey",
        "api_key",
        "api-key",
        ".key",
        ".pem",
        ".p12",
        ".env",
        "sk-",
        "ghp_",
        "github_pat_",
        "earendel-inputs-",
    ]
    .iter()
    .any(|word| lower.contains(word))
        && !path
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|part| part.len() >= 24)
}

#[cfg(test)]
mod receipt_tests {
    use super::*;

    #[test]
    fn only_a_matching_status_report_can_preserve_a_short_result() {
        let extract = |cmd: &str, output: &str, exit_code| {
            run(
                &DeliveredRun {
                    command: cmd.into(),
                    output: output.into(),
                    exit_code,
                },
                &["count.py".into()],
            )
        };
        let cmd = "python3 count.py data.txt; echo \"exit=$?\"";
        let result = extract(cmd, "27\nexit=0\n", Some(0));
        assert_eq!(result.number.as_deref(), Some("27"));
        assert_eq!(result.script.as_deref(), Some("count.py"));
        assert_eq!(result.exit_code, Some(0));
        let failed = extract(cmd, "27\nexit=3", Some(0));
        assert_eq!(failed.exit_code, Some(3));
        assert!(failed.number.is_none());
        for text in [
            "27",
            "42\nPRIVATE\nexit=0",
            "42\nexit=0\nPRIVATE",
            "5678\nexit=0",
            "57\nexit=0\nexit=0",
        ] {
            assert!(extract(cmd, text, Some(0)).number.is_none());
        }
        for other in [
            "python3 count.py; echo 27; echo \"exit=$?\"",
            "python3 private.py; echo \"exit=$?\"",
            "python3 count.py; echo \"exit=0\"",
            "python3 count.py\nprintf 4; echo \"exit=$?\"",
        ] {
            assert!(extract(other, "27\nexit=0", Some(0)).number.is_none());
        }
        assert!(extract(cmd, "27\nexit=0", Some(1)).number.is_none());
        assert!(extract(cmd, "27\nexit=0", None).number.is_none());
        assert!(!serde_json::to_string(&result).unwrap().contains("data.txt"));
    }

    #[test]
    fn only_a_known_restart_is_named_in_the_interruption_history() {
        let history = |error| {
            let job = serde_json::from_value(serde_json::json!({
                "id":"a","conversation_id":"b","message_id":"c","project":"p",
                "project_dir":"/PRIVATE","status":"failed","started_at":1,"steps":[],
                "changes":[], "error":error
            }))
            .unwrap();
            serde_json::to_value(from_job(job, &Query::default())).unwrap()
        };
        assert_eq!(history(RESTARTED)["interruption"], "host_restart");
        let generic = history("PRIVATE");
        assert!(generic.get("interruption").is_none());
        assert!(!generic.to_string().contains("PRIVATE"));
    }
}
