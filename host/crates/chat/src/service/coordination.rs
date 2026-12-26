//! Recorded handoffs and local, repeatable checks. Only the editor and its
//! expressly approved reviewer see a copy. No external reply enters the model.
use super::*;
use crate::terminal::assignments::{
    edits::{snapshot, Snapshot},
    workspace,
};
use earendel_sandbox::{HostConfig, Workspace};
use rusqlite::{params, Connection};
use std::{fs, os::unix::fs::DirBuilderExt, path::Path};
#[cfg(test)]
mod tests;

fn summary(edit: &Value, reviewer: Option<&str>, review: Option<&str>) -> Value {
    let dispatch = &edit["review_dispatch"];
    let mut status = edit["status"].as_str().unwrap_or("unavailable");
    if status == "completed" {
        if edit["proposal"]["files"]
            .as_array()
            .is_none_or(|a| a.is_empty())
        {
            status = "invalid_reply";
        } else if reviewer.is_some() {
            status = match dispatch["state"].as_str() {
                Some("queued") => "waiting",
                Some("launched") => match review {
                    Some("running") => "reviewing",
                    Some("completed") => "reviewed",
                    Some(other) => other,
                    None => "interrupted",
                },
                Some("blocked") => "blocked",
                _ => "interrupted",
            };
        } else {
            status = "proposed";
        }
    }
    let files = edit["proposal"]["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| f["path"].as_str())
        .collect::<Vec<_>>();
    json!({"assignment_id":edit["id"],"reviewer":reviewer.unwrap_or("none"),"status":status,"files":files,
        "proposal_state":edit["proposal"]["state"],
        "edit_status":edit["status"],"review_status":review,"recovered":dispatch["recovered"].as_bool().unwrap_or(false)})
}

impl TurnSink {
    /// Binding a fresh delegation is conditional: a project chosen while the
    /// card was visible must never become part of this previously empty chat.
    pub fn bind_new_delegation(&self, project: &str) -> R<()> {
        let _scope = lock(&self.svc.0.project_actions);
        self.svc.require_open()?;
        self.svc.store().write(|tx| {
            let mut conv = store::get_conversation(&tx.tx, &self.conversation_id)?;
            if self.stopped()
                || conv.archived
                || conv.temporary
                || conv.project.is_some()
                || conv.current_message_id.as_deref() != Some(&self.message_id)
            {
                return Err(StoreError::invalid(
                    "Conversation changed before delegation.",
                ));
            }
            conv.project = Some(project.to_owned());
            store::save_conversation(&tx.tx, &conv)?;
            tx.emit(
                Some(&self.conversation_id),
                EventBody::ConversationUpdated(conv),
            );
            Ok(())
        })
    }

    /// Roll back only our own empty reservation if launch was refused.
    /// A conversation using it, a file or a recorded assignment keeps it.
    pub fn release_new_delegation(&self, project: &str, key: &str) -> R<()> {
        let _scope = lock(&self.svc.0.project_actions);
        let dir = self.svc.saved_project_folder(&self.conversation_id)?;
        self.svc.store().write(|tx| {
            let mut conv = store::get_conversation(&tx.tx, &self.conversation_id)?;
            if conv.project.as_deref() != Some(project)
                || conv.current_message_id.as_deref() != Some(&self.message_id)
                || tx.tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM conversations WHERE project=?1 AND id<>?2)
                      OR EXISTS(SELECT 1 FROM external_assignments WHERE workspace=?3)
                      OR EXISTS(SELECT 1 FROM jobs WHERE conversation_id=?2)",
                    params![project, conv.id, key],
                    |r| r.get::<_, bool>(0),
                )?
                || workspace(&dir) != key
                || fs::remove_dir(&dir).is_err()
            {
                return Ok(());
            }
            conv.project = None;
            store::save_conversation(&tx.tx, &conv)?;
            tx.emit(
                Some(&self.conversation_id),
                EventBody::ConversationUpdated(conv),
            );
            Ok(())
        })
    }
}
impl ChatService {
    pub fn delegation_available(&self) -> bool {
        self.0.config.project_folder.is_some() && self.require_open().is_ok()
    }
    pub fn delegation_reviewers(&self) -> Option<DelegationReviewers> {
        if !self.delegation_available() {
            return None;
        }
        (self.0.config.delegation_reviewers)()
    }
    pub fn delegation_key(dir: &Path) -> String {
        workspace(dir)
    }
    pub fn delegation_progress(
        &self,
        chat: &str,
        project: &str,
        key: &str,
        id: &str,
        reviewer: Option<&str>,
    ) -> Option<Value> {
        let _scope = lock(&self.0.project_actions);
        let conv = self
            .store()
            .read(|c| store::get_conversation(c, chat))
            .ok()?;
        if conv.project.as_deref() != Some(project) || conv.temporary || conv.archived {
            return None;
        }
        let dir = self.saved_project_folder(chat).ok()?;
        if workspace(&dir) != key {
            return None;
        }
        let items = self.list_assignments(chat, &dir).ok()?;
        let edit = items
            .iter()
            .find(|row| row.id == id && row.mode == "edit" && row.agent == "codex")?;
        let root = edit;
        let revision = items.iter().find(|r| {
            r.revision_of.as_deref() == Some(id) && r.mode == "edit" && r.agent == "codex"
        });
        let edit = revision.unwrap_or(root);
        let child = edit
            .review_dispatch
            .as_ref()
            .and_then(|d| d.review_id.as_ref());
        let review = items.iter().find(|row| {
            Some(&row.id) == child
                && row.source_id.as_ref() == Some(&edit.id)
                && Some(row.agent.as_str()) == reviewer
                && row.mode == "review"
        });
        let mut data = summary(
            &serde_json::to_value(edit).ok()?,
            reviewer,
            review.map(|r| r.status.as_str()),
        );
        data["assignment_id"] = json!(id);
        if let Some(verdict) = review.and_then(|r| r.verdict.as_deref()) {
            data["verdict"] = json!(verdict);
        }
        let current = data["status"].as_str()?.to_owned();
        let status = current.as_str();
        if let Some(rev) = revision {
            data["revision_id"] = json!(rev.id);
            data["status"] = json!(match status {
                "running" => "repairing",
                "waiting" | "reviewing" => "rechecking",
                other => other,
            });
        } else if root.repair_state.as_deref() == Some("queued") {
            data["status"] = json!("repairing");
        } else if root.repair_state.as_deref() == Some("blocked") && status == "reviewed" {
            data["status"] = json!("blocked");
        }
        Some(data)
    }

    // Persist together with the proposal. Recovery is confined to this local
    // check: no re-application, shell task, login or network request.
    pub(crate) fn queue_project_check(&self, db: &Connection, id: &str, undo: bool) -> R<()> {
        if undo {
            db.execute("DELETE FROM external_checks WHERE assignment_id=?1", [id])?;
        } else {
            db.execute(
                "INSERT INTO external_checks(assignment_id,status,checked_at,details,fingerprint)
                VALUES(?1,'running',?2,'','')",
                params![id, store::now_ms()],
            )?;
        }
        Ok(())
    }
    pub(crate) fn after_project_change(&self, chat: &str, dir: &Path, id: &str, undo: bool) {
        if !undo {
            self.spawn_check(chat, id, &workspace(dir));
        }
    }
    pub(crate) fn resume_project_checks(&self) {
        let pending = self.store().read(|c| {
            let mut query = c.prepare(
                "SELECT a.conversation_id,a.id,a.workspace FROM external_checks k
                JOIN external_assignments a ON a.id=k.assignment_id WHERE k.status='running'",
            )?;
            let rows = query.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        });
        if let Ok(rows) = pending {
            for (chat, id, key) in rows {
                self.spawn_check(&chat, &id, &key);
            }
        }
    }
    fn spawn_check(&self, chat: &str, id: &str, key: &str) {
        let s = self.clone();
        let (chat, job, key) = (chat.to_owned(), id.to_owned(), key.to_owned());
        let started = std::thread::Builder::new()
            .name("project-check".into())
            .spawn(move || {
                let report = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    s.inspect_edit(&chat, &job, &key)
                }))
                .ok()
                .flatten()
                .unwrap_or_else(|| Report::new("interrupted", ""));
                s.end_check(&job, &report);
            });
        if started.is_err() {
            self.end_check(id, &Report::new("interrupted", ""));
        }
    }
    fn end_check(&self, id: &str, report: &Report) {
        let _=self.store().conn().execute("UPDATE external_checks SET status=?2,details=?3,exit_code=?4,checked_at=?5,fingerprint=?6
            WHERE assignment_id=?1 AND status='running'",params![id,report.status,report.details,report.exit,store::now_ms(),report.fingerprint]);
    }
    fn inspect_edit(&self, chat: &str, id: &str, key: &str) -> Option<Report> {
        let conv = self
            .store()
            .read(|c| store::get_conversation(c, chat))
            .ok()?;
        if conv.temporary || conv.archived || !self.delegation_available() {
            return None;
        }
        let dir = self.saved_project_folder(chat).ok()?;
        if workspace(&dir) != key {
            return None;
        }
        let data:String=self.store().conn().query_row("SELECT e.proposal FROM external_changes e
            JOIN external_assignments a ON a.id=e.assignment_id JOIN external_checks k ON k.assignment_id=a.id
            WHERE a.id=?1 AND a.conversation_id=?2 AND a.workspace=?3 AND a.agent='codex' AND a.status='completed'
            AND e.mode='edit' AND k.status='running'",params![id,chat,key],|r|r.get(0)).ok()?;
        let applied: Value = serde_json::from_str(&data).ok()?;
        if applied["state"] != "applied" {
            return None;
        }
        let mut paths = Vec::new();
        let files = snapshot(&dir).ok()?;
        for change in applied["files"].as_array()? {
            let path = change["path"].as_str()?;
            if files.get(path).map(String::as_str) != Some(change["after"].as_str()?) {
                return Some(Report::new("stale", ""));
            }
            paths.push(path.to_owned());
        }
        if !(1..=8).contains(&paths.len()) {
            return None;
        }
        let before = fingerprint(&files);
        let mut report = run_checks(&files, &paths);
        let live = self.saved_project_folder(chat).ok()?;
        if workspace(&live) != key
            || snapshot(&live).ok().map(|f| fingerprint(&f)).as_ref() != Some(&before)
        {
            return Some(Report::new("stale", ""));
        }
        report.fingerprint = before;
        Some(report)
    }
    pub(crate) fn project_checks(&self, chat: &str, dir: &Path) -> Value {
        let receipts=self.store().read(|c|{
            let mut stmt=c.prepare("SELECT k.assignment_id,k.status,k.exit_code,k.checked_at,k.details,k.fingerprint
                FROM external_checks k JOIN external_assignments a ON k.assignment_id=a.id
                WHERE a.conversation_id=?1 AND a.workspace=?2 ORDER BY k.checked_at DESC LIMIT 50")?;
            let rows=stmt.query_map(params![chat,workspace(dir)],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,
                 r.get::<_,Option<i32>>(2)?,r.get::<_,i64>(3)?,r.get::<_,String>(4)?,r.get::<_,String>(5)?)))?;
            Ok(rows.collect::<Result<Vec<_>,_>>()?)
        }).unwrap_or_default();
        let mut out = json!({});
        if receipts.is_empty() {
            return out;
        }
        let current = snapshot(dir).ok().map(|f| fingerprint(&f));
        for (id, status, exit, at, detail, hash) in receipts {
            let stale = !hash.is_empty() && current.as_ref() != Some(&hash);
            let status = if stale { "stale" } else { &status };
            out[id] = json!({"status":status,"exit_code":if stale{None}else{exit},"checked_at":at,"details":detail});
        }
        out
    }
}

// Compare the entire filtered snapshot, not only the top-level entry point.
pub(super) fn project_fingerprint(dir: &Path) -> Option<String> {
    snapshot(dir).ok().map(|files| fingerprint(&files))
}
pub(super) fn fingerprint(files: &Snapshot) -> String {
    store::sha256_hex(&serde_json::to_vec(files).expect("a map of UTF-8 strings"))
}
struct Report {
    status: &'static str,
    exit: Option<i32>,
    details: String,
    fingerprint: String,
}
impl Report {
    fn new(status: &'static str, detail: &str) -> Self {
        Self {
            status,
            exit: None,
            details: detail.into(),
            fingerprint: String::new(),
        }
    }
}
struct Isolated(PathBuf);
impl Drop for Isolated {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn isolated(files: &Snapshot) -> Option<(Isolated, Workspace)> {
    let base = std::env::temp_dir()
        .canonicalize()
        .ok()?
        .join(format!("earendel-verify-{}", store::new_id()));
    fs::DirBuilder::new().mode(0o700).create(&base).ok()?;
    let dir = Isolated(base);
    // Sources come exclusively from the validated snapshot. Do not copy
    // link targets, host dot files or an executable from a provider.
    for (name, content) in files {
        if !Path::new(name)
            .components()
            .all(|p| matches!(p, std::path::Component::Normal(_)))
        {
            return None;
        }
        let file = dir.0.join(name);
        if file.try_exists().ok()? {
            return None;
        }
        fs::create_dir_all(file.parent()?).ok()?;
        fs::write(file, content).ok()?;
    }
    let exe = std::env::current_exe().ok()?;
    let bundled = exe.parent()?;
    let python = bundled.join("python/bin/python3");
    let config = HostConfig {
        python: if python.is_file() {
            python.to_string_lossy().into_owned()
        } else {
            "/usr/bin/python3".into()
        },
        support_dir: Some(bundled.join("developer-support")),
    };
    let ws = Workspace::new(&dir.0, &config).ok()?;
    Some((dir, ws))
}
fn run_checks(files: &Snapshot, paths: &[String]) -> Report {
    let mut copy = None;
    let mut passed = Vec::new();
    let mut code = None;
    for name in paths {
        let Some(body) = files.get(name) else {
            return Report::new("stale", "");
        };
        let profile = match name
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "html" | "htm" => "WebKit",
            "py" => "python_check",
            "js" | "mjs" | "cjs" => "node_check",
            "json" => {
                if serde_json::from_str::<Value>(body).is_err() {
                    return Report::new("failed", "JSON");
                }
                passed.push("JSON");
                continue;
            }
            _ => continue,
        };
        if copy.is_none() {
            copy = isolated(files);
        }
        let Some((_, ws)) = copy.as_mut() else {
            return Report::new("interrupted", profile);
        };
        if profile == "WebKit" {
            match ws.check_web(name, &json!([]), None) {
                Ok(result) if result["ok"] == true => (),
                Ok(result)
                    if matches!(
                        result["reason"].as_str(),
                        Some("load_failed" | "page_errors" | "timeout" | "http_404")
                    ) =>
                {
                    return Report::new("failed", profile)
                }
                _ => return Report::new("interrupted", profile),
            }
        } else {
            let Ok(result) = ws.run(profile, name, None, 30.0) else {
                return Report::new("interrupted", profile);
            };
            code = result.exit_code;
            if !result.ok {
                let mut r = Report::new(
                    if code.is_some() {
                        "failed"
                    } else {
                        "interrupted"
                    },
                    profile,
                );
                r.exit = code;
                return r;
            }
        }
        passed.push(profile);
    }
    if passed.is_empty() {
        return Report::new("unsupported", "");
    }
    passed.sort_unstable();
    passed.dedup();
    let mut report = Report::new("passed", &passed.join(" · "));
    report.exit = code;
    report
}
