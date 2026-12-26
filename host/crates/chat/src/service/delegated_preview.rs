//! A delegated preview never grants a web page access to the project folder.
//! Return only the applied files that still match the locally checked revision.
use super::{coordination::fingerprint, lock, store, ChatService};
use crate::terminal::assignments::{edits::snapshot, workspace};
use rusqlite::params;
use serde_json::Value;
use std::collections::BTreeMap;

impl ChatService {
    pub fn delegated_preview(&self, chat: &str, id: &str) -> Option<BTreeMap<String, String>> {
        self.delegated_files(chat, id, false)
    }

    pub fn delegated_service_files(
        &self,
        chat: &str,
        id: &str,
    ) -> Option<BTreeMap<String, String>> {
        self.delegated_files(chat, id, true)
    }

    fn delegated_files(
        &self,
        chat: &str,
        id: &str,
        service: bool,
    ) -> Option<BTreeMap<String, String>> {
        let _scope = lock(&self.0.project_actions);
        let conv = self
            .store()
            .read(|c| store::get_conversation(c, chat))
            .ok()?;
        if conv.temporary || conv.archived || !self.delegation_available() {
            return None;
        }
        let dir = self.saved_project_folder(chat).ok()?;
        let key = workspace(&dir);
        let (raw, checked): (String, String) = self.store().conn().query_row(
            "SELECT e.proposal, k.fingerprint FROM external_assignments a
             JOIN external_changes e ON e.assignment_id=a.id JOIN external_checks k ON k.assignment_id=a.id
             WHERE a.id=?1 AND a.conversation_id=?2 AND a.workspace=?3 AND a.agent='codex'
             AND a.status='completed' AND e.mode='edit'
             AND (k.status='passed' OR (NOT ?4 AND k.status='unsupported'))",
            params![id,chat,key,service], |r| Ok((r.get(0)?, r.get(1)?))
        ).ok()?;
        let proposal: Value = serde_json::from_str(&raw).ok()?;
        let changes = proposal["files"].as_array()?;
        if proposal["state"] != "applied" || !(1..=8).contains(&changes.len()) {
            return None;
        }
        let mut current = snapshot(&dir).ok()?;
        if fingerprint(&current) != checked
            || workspace(&self.saved_project_folder(chat).ok()?) != key
        {
            return None;
        }
        let mut files = BTreeMap::new();
        for change in changes {
            let path = change["path"].as_str()?;
            let contents = current.remove(path)?;
            if contents != change["after"].as_str()? {
                return None;
            }
            files.insert(path.to_owned(), contents);
        }
        if service {
            // A service may be split across edits. A check row is inserted
            // during apply, before the asynchronous checks can finish out of
            // order. Only the current check must cover the entire snapshot.
            // Earlier checks can contribute their own unchanged bytes only.
            let db = self.store().conn();
            let mut query = db
                .prepare(
                    "SELECT e.proposal, k.status='passed' AND k.fingerprint<>''
                 FROM external_checks k JOIN external_changes e ON e.assignment_id=k.assignment_id
                 JOIN external_assignments a ON a.id=e.assignment_id
                 WHERE a.conversation_id=?1 AND a.workspace=?2 AND a.agent='codex'
                 AND a.status='completed' AND e.mode='edit'
                 AND k.rowid < (SELECT rowid FROM external_checks WHERE assignment_id=?3)
                 ORDER BY k.rowid DESC LIMIT 50",
                )
                .ok()?;
            let mut rows = query.query(params![chat, key, id]).ok()?;
            while let Some(row) = rows.next().ok()? {
                let raw: String = row.get(0).ok()?;
                let passed: bool = row.get(1).ok()?;
                let edit: Value = serde_json::from_str(&raw).ok()?;
                if edit["state"] != "applied" {
                    continue;
                }
                let changes = edit["files"].as_array()?;
                if !(1..=8).contains(&changes.len()) {
                    return None;
                }
                for change in changes {
                    let path = change["path"].as_str()?;
                    // Consume each name at its most recent application, even
                    // when it failed checks or was subsequently altered.
                    if let Some(contents) = current.remove(path) {
                        if passed && contents == change["after"].as_str()? {
                            files.insert(path.to_owned(), contents);
                        }
                    }
                }
            }
        }
        Some(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CreateConversation;
    use crate::{Config, Runner, TurnFuture, TurnInput, TurnSink};
    use serde_json::json;
    use std::{fs, sync::Arc};

    struct Idle;
    impl Runner for Idle {
        fn run(&self, _: TurnInput, _: TurnSink) -> TurnFuture {
            panic!("a preview must not start a turn")
        }
    }

    fn project() -> (
        std::path::PathBuf,
        std::path::PathBuf,
        ChatService,
        String,
        String,
    ) {
        let base = std::env::temp_dir().join(store::new_id());
        fs::create_dir_all(base.join("project")).unwrap();
        let root = base.join("project").canonicalize().unwrap();
        fs::write(root.join("index.html"), "<h1>Hi</h1>").unwrap();
        fs::write(root.join("private.txt"), "not part of the proposal").unwrap();
        let folder = root.clone();
        let service = ChatService::open(
            &base.join("db"),
            Config {
                project_folder: Some(Box::new(move |name| Some((name.into(), folder.clone())))),
                terminal_level: Some(Box::new(|| "open".into())),
                ..Default::default()
            },
            Arc::new(Idle),
        )
        .unwrap();
        let new_chat = || {
            service
                .create_conversation(CreateConversation {
                    project: Some("example".into()),
                    ..Default::default()
                })
                .unwrap()
                .1
                .id
        };
        let (chat, other) = (new_chat(), new_chat());
        (base, root, service, chat, other)
    }

    #[test]
    fn only_a_current_applied_edit_in_its_own_chat_yields_files() {
        let (base, root, service, chat, other) = project();
        let key = workspace(&root);
        let hash = fingerprint(&snapshot(&root).unwrap());
        let db = service.store().conn();
        db.execute("INSERT INTO external_assignments(id,conversation_id,workspace,agent,task,status,started_at)
            VALUES('one',?1,?2,'codex','work','completed',1)", params![chat,key]).unwrap();
        db.execute(
            "INSERT INTO external_changes(assignment_id,mode) VALUES('one','edit')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO external_checks(assignment_id,status,checked_at,details,fingerprint)
            VALUES('one','passed',2,'',?1)",
            [&hash],
        )
        .unwrap();
        drop(db);
        let state = |state: &str| {
            let proposal = json!({"state":state,"files":[{"path":"index.html","before":null,"after":"<h1>Hi</h1>"}]});
            service
                .store()
                .conn()
                .execute(
                    "UPDATE external_changes SET proposal=?1 WHERE assignment_id='one'",
                    [proposal.to_string()],
                )
                .unwrap();
        };
        for value in ["pending", "undone"] {
            state(value);
            assert!(service.delegated_preview(&chat, "one").is_none());
        }
        state("applied");
        assert!(service.delegated_preview(&other, "one").is_none());
        assert_eq!(
            service.delegated_preview(&chat, "one").unwrap(),
            BTreeMap::from([("index.html".into(), "<h1>Hi</h1>".into())])
        );
        fs::write(root.join("private.txt"), "changed").unwrap();
        assert!(service.delegated_preview(&chat, "one").is_none());
        fs::write(root.join("index.html"), "changed").unwrap();
        let new_hash = fingerprint(&snapshot(&root).unwrap());
        service
            .store()
            .conn()
            .execute(
                "UPDATE external_checks SET fingerprint=?1 WHERE assignment_id='one'",
                [new_hash],
            )
            .unwrap();
        assert!(service.delegated_preview(&chat, "one").is_none());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn service_uses_only_matching_applied_files_from_the_same_checked_history() {
        let (base, root, service, chat, other) = project();
        let key = workspace(&root);
        let add = |id: &str,
                   owner: &str,
                   folder: &str,
                   state: &str,
                   status: &str,
                   paths: &[&str]| {
            let mut files = Vec::new();
            for path in paths {
                fs::write(root.join(path), id).unwrap();
                files.push(json!({"path":path,"before":null,"after":id}));
            }
            let db = service.store().conn();
            db.execute("INSERT INTO external_assignments(id,conversation_id,workspace,agent,task,status,started_at)
                VALUES(?1,?2,?3,'codex','work','completed',1)", params![id,owner,folder]).unwrap();
            db.execute(
                "INSERT INTO external_changes(assignment_id,mode,proposal) VALUES(?1,'edit',?2)",
                params![id, json!({"state":state,"files":files}).to_string()],
            )
            .unwrap();
            db.execute(
                "INSERT INTO external_checks(assignment_id,status,checked_at,details,fingerprint)
                VALUES(?1,?2,2,'',?3)",
                params![id, status, fingerprint(&snapshot(&root).unwrap())],
            )
            .unwrap();
        };
        add(
            "server",
            &chat,
            &key,
            "applied",
            "passed",
            &["server.py", "changed.py"],
        );
        fs::write(root.join("changed.py"), "local change").unwrap();
        add("other", &other, &key, "applied", "passed", &["other.py"]);
        add(
            "elsewhere",
            &chat,
            "elsewhere",
            "applied",
            "passed",
            &["elsewhere.py"],
        );
        for (id, state, status) in [
            ("pending", "pending", "passed"),
            ("undone", "undone", "passed"),
            ("failed", "applied", "failed"),
            ("unknown", "applied", "unsupported"),
        ] {
            add(id, &chat, &key, state, status, &[&format!("{id}.py")]);
        }
        add("audit", &chat, &key, "applied", "passed", &["audit.py"]);
        assert!(service.delegated_service_files(&chat, "server").is_none());
        assert!(service.delegated_service_files(&other, "audit").is_none());
        let latest = BTreeMap::from([("audit.py".to_owned(), "audit".to_owned())]);
        assert_eq!(
            service.delegated_preview(&chat, "audit"),
            Some(latest.clone())
        );
        let mut combined = latest.clone();
        combined.insert("server.py".into(), "server".into());
        assert_eq!(
            service.delegated_service_files(&chat, "audit"),
            Some(combined)
        );

        service
            .store()
            .conn()
            .execute(
                "UPDATE external_checks SET status='unsupported' WHERE assignment_id='audit'",
                [],
            )
            .unwrap();
        assert_eq!(service.delegated_preview(&chat, "audit"), Some(latest));
        assert!(service.delegated_service_files(&chat, "audit").is_none());
        service
            .store()
            .conn()
            .execute(
                "UPDATE external_checks SET status='passed' WHERE assignment_id='audit'",
                [],
            )
            .unwrap();
        fs::write(root.join("private.txt"), "changed").unwrap();
        assert!(service.delegated_service_files(&chat, "audit").is_none());
        fs::remove_dir_all(&base).unwrap();
    }
}
