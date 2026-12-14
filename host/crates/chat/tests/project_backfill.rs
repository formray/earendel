//! A chat's project is a stored fact (Giuseppe, 2026-12-10, option A): the chats saved before it, whose
//! project the sidebar and the runner inferred from their newest job, get that project written once
//! (store migration 12). It only fills a chat with none, never changes one, and a second run changes
//! nothing; a copy of chat.db is made beside it first.

use earendel_chat::store::{self, Store};
use rusqlite::{params, Connection};
use std::path::Path;

fn job(c: &Connection, id: &str, chat: &str, started: i64, dir: &str) {
    let data = serde_json::json!({
        "id": id, "conversation_id": chat, "message_id": "m", "project": "x", "project_dir": dir,
        "status": "delivered", "started_at": started, "steps": [], "changes": []
    });
    c.execute("INSERT INTO jobs (id, conversation_id, status, started_at, data) VALUES (?1, ?2, 'delivered', ?3, ?4)", params![id, chat, started, data.to_string()]).unwrap();
}

fn chat(c: &Connection, id: &str, project: Option<&str>) {
    c.execute("INSERT INTO conversations (id, title, created_at, updated_at, project) VALUES (?1, ?1, 1, 1, ?2)", params![id, project]).unwrap();
}

fn projects(db: &Path) -> Vec<(String, Option<String>)> {
    let c = Connection::open(db).unwrap();
    let mut s = c.prepare("SELECT id, project FROM conversations ORDER BY id").unwrap();
    s.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
}

#[test]
fn the_chats_a_job_filed_under_a_project_get_it_stored_once() {
    let dir = std::env::temp_dir().join(format!("earendel-project-backfill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    drop(Store::open(&dir).unwrap());
    let db = dir.join("chat.db");
    {
        // A store as 0.6 before this change left it (rc.18: version 10), the job-made chats with no project.
        let c = Connection::open(&db).unwrap();
        chat(&c, "made", None);
        job(&c, "j1", "made", 1, "/s/Projects/chat/orione-aaaaaa");
        job(&c, "j2", "made", 2, "/s/Projects/chat/orione-bbbbbb");
        chat(&c, "named", Some("progetto-0123456789ab"));
        job(&c, "j3", "named", 3, "/s/Projects/chat/other-cccccc");
        chat(&c, "blank", Some("  "));
        job(&c, "j4", "blank", 4, "/s/Projects/owner1/progetto-ffffffffffff");
        chat(&c, "loose", None);
        c.execute_batch("PRAGMA user_version = 10;").unwrap();
    }
    let store = Store::open(&dir).unwrap();
    let after = vec![
        ("blank".to_string(), Some("progetto-ffffffffffff".to_string())),
        ("loose".to_string(), None),
        ("made".to_string(), Some("chat/orione-bbbbbb".to_string())),
        ("named".to_string(), Some("progetto-0123456789ab".to_string())),
    ];
    assert_eq!(projects(&db), after, "the newest job's folder, as the sidebar named it; a chat's own project kept");
    // The copy made before any step ran: the chats as they were, at the version they had.
    let copy = dir.join("chat.db.before-migration-12");
    assert_eq!(projects(&copy).iter().find(|(id, _)| id == "made").unwrap().1, None);
    let version: i64 = Connection::open(&copy).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, 10);
    // A second run changes nothing, nor does opening the store again.
    assert_eq!(store.write(|tx| store::backfill_projects(&tx.tx)).unwrap(), 0);
    drop(store);
    drop(Store::open(&dir).unwrap());
    assert_eq!(projects(&db), after);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_job_folder_is_named_as_the_sidebar_names_it() {
    assert_eq!(store::project_id_of_dir("/s/Projects/chat/orione-aaaaaa"), Some("chat/orione-aaaaaa".into()));
    assert_eq!(store::project_id_of_dir("/s/Projects/owner1/progetto-0123456789ab/"), Some("progetto-0123456789ab".into()));
    assert_eq!(store::project_id_of_dir(""), None);
}
