use super::*;
use earendel_job::journal::{self, Journal, Manifest};
use rusqlite::Connection;
use std::time::Instant;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("earendel-session-search-{name}-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir)
}

const ANNA: &str = "user-anna";
const BRUNO: &str = "user-bruno";

/// A `webui.db` with Open WebUI's chat columns, in WAL mode as Open WebUI keeps it.
fn webui(dir: &Path) -> Connection {
    let db = Connection::open(dir.join("webui.db")).unwrap();
    db.pragma_update(None, "journal_mode", "WAL").unwrap();
    db.execute_batch(
        "CREATE TABLE chat (id VARCHAR NOT NULL, user_id VARCHAR, title TEXT, created_at BIGINT, updated_at BIGINT,
            share_id TEXT, archived BOOLEAN, chat JSON, pinned BOOLEAN, meta JSON DEFAULT '{}' NOT NULL, folder_id TEXT,
            PRIMARY KEY (id));
         CREATE INDEX user_id_updated_at_id_idx ON chat (user_id, updated_at DESC, id);",
    )
    .unwrap();
    db
}

fn messages(texts: &[&str]) -> String {
    let list: Vec<Value> = texts
        .iter()
        .enumerate()
        .map(|(i, t)| json!({"id": format!("m{i}"), "role": if i % 2 == 0 { "user" } else { "assistant" }, "content": t, "timestamp": i}))
        .collect();
    json!({"messages": list}).to_string()
}

fn put_chat(db: &Connection, id: &str, user: &str, title: &str, updated: i64, texts: &[&str]) {
    db.execute(
        "INSERT OR REPLACE INTO chat (id, user_id, title, created_at, updated_at, archived, chat) VALUES (?1, ?2, ?3, ?4, ?4, 0, ?5)",
        params![id, user, title, updated, messages(texts)],
    )
    .unwrap();
}

fn sources(dir: &Path) -> Sources {
    Sources {
        webui_db: dir.join("webui.db"),
        projects: dir.join("Projects"),
        memory: dir.join("memory"),
        chat_db: dir.join("chat").join("chat.db"),
        chat_owner: Some(ANNA.into()),
    }
}

/// The new chat's store (`<support>/chat/chat.db`), made by the chat crate itself.
fn native(dir: &Path) -> earendel_chat::store::Store {
    std::fs::create_dir_all(dir.join("chat")).unwrap();
    earendel_chat::store::Store::open_at(&dir.join("chat").join("chat.db"), dir.join("chat").join("files")).unwrap()
}

/// One native conversation whose current branch is `branch` (each message the child of the one
/// before); `imported` is the Open WebUI chat it was imported from.
fn put_conversation(store: &earendel_chat::store::Store, id: &str, title: &str, updated_ms: i64, imported: Option<&str>, branch: &[Value]) {
    let current = branch.last().map(|m| m["id"].as_str().unwrap().to_string());
    let mut conv = json!({"id": id, "title": title, "created_at": updated_ms, "updated_at": updated_ms, "pinned": false,
        "archived": false, "current_message_id": current, "seq": 0});
    if let Some(source_id) = imported {
        conv["imported_from"] = json!({"source": "open-webui", "id": source_id, "imported_at": updated_ms});
    }
    let conv: earendel_chat::model::Conversation = serde_json::from_value(conv).unwrap();
    store
        .write(|tx| {
            earendel_chat::store::insert_conversation(&tx.tx, &conv, None)?;
            for m in branch {
                let mut m = m.clone();
                m["conversation_id"] = json!(id);
                let message: earendel_chat::model::Message = serde_json::from_value(m).unwrap();
                earendel_chat::store::insert_message(&tx.tx, &message)?;
            }
            Ok(())
        })
        .unwrap();
}

fn native_message(id: &str, parent: Option<&str>, role: &str, parts: Value) -> Value {
    json!({"id": id, "conversation_id": "", "parent_id": parent, "role": role, "status": "complete", "created_at": 1,
        "updated_at": 1, "parts": parts, "attachments": []})
}

fn project(dir: &Path, user: &str, name: &str) -> PathBuf {
    let path = dir.join("Projects").join(account_of(user)).join(name);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn receipt(dir: &Path, user: &str, project: &str, chat: &str) {
    let jobs = dir.join("Projects").join(account_of(user)).join(".earendel-jobs");
    std::fs::create_dir_all(&jobs).unwrap();
    let name = format!("{}.json", pycompat::text::sha256_hex(project.as_bytes()));
    std::fs::write(jobs.join(name), json!({"workspace_slug": project, "chat_id": chat, "state": "verified_build"}).to_string()).unwrap();
}

fn job(root: &Path, request: &str, goal: &str) -> Journal {
    let journal = Journal::start(root, &journal::new_job_id(), json!({"route": "developer", "request": request}), &Manifest::new()).unwrap();
    journal.plan(&json!({"goal": goal, "parts": []}), None, false);
    journal
}

fn titles(hits: &[Hit]) -> Vec<&str> {
    hits.iter().map(|h| h.title.as_str()).collect()
}

#[test]
fn native_project_session_search_is_scoped_before_ranking_and_opening_by_id() {
    let dir = scratch("project-boundary");
    let sources = sources(&dir.0);
    let store = native(&dir.0);
    project(&dir.0, ANNA, "studio");
    project(&dir.0, ANNA, "other");
    let legacy = webui(&dir.0);
    put_chat(&legacy, "web", ANNA, "legacy-only", 100, &["quartz"]);
    for (id, project, enabled, imported) in [
        ("here", Some("studio"), true, None),
        ("sibling", Some("studio"), true, None),
        ("elsewhere", Some("other"), true, None),
        ("off", Some("studio"), false, None),
        ("optout", Some("studio"), true, Some("old-off")),
        ("global", None, true, None),
    ] {
        let body = if id == "sibling" { "quartz eligible description behind several higher ranking rows" } else { "quartz" };
        put_conversation(
            &store,
            id,
            id,
            100,
            imported,
            &[native_message(&format!("message-{id}"), None, "user", json!([{"type":"text","text":body}]))],
        );
        store.conn().execute("UPDATE conversations SET project=?2,personal_memory=?3 WHERE id=?1", params![id, project, enabled]).unwrap();
    }
    let profile = crate::personal_memory::path_for_key(&sources.memory, &crate::personal_memory::key(ANNA)).unwrap();
    crate::personal_memory::set_chat_enabled(&profile, "old-off", false).unwrap();
    let search = |chat, args: Value| call(&sources, ANNA, Some(chat), &args).unwrap();
    // Prime the shared index. Unassigned chats still search outside a project.
    assert!(search("global", json!({"query":"quartz","limite":5})).contains("elsewhere"));
    let scoped = search("here", json!({"query":"quartz","limite":1,"project":"other"}));
    assert!(scoped.contains("sibling"), "unrelated hits must not consume the limit: {scoped}");
    for other in ["here", "elsewhere", "off", "optout", "global", "web"] {
        let opened = search("here", json!({"sessione":other}));
        assert!(!opened.contains("quartz"), "{other}: {opened}");
    }
    let open = || search("here", json!({"sessione":"sibling"}));
    assert!(open().contains("eligible description"));
    // Revocation and moving a source chat must work even when its index
    // timestamp, branch and content have not changed.
    store.conn().execute("UPDATE conversations SET personal_memory=0 WHERE id='sibling'", []).unwrap();
    assert!(!open().contains("eligible description"));
    store.conn().execute("UPDATE conversations SET personal_memory=1,project='other' WHERE id='sibling'", []).unwrap();
    assert!(!open().contains("eligible description"));
    assert!(!search("here", json!({"query":"quartz"})).contains(" id: "));
    assert!(search("global", json!({"sessione":"sibling"})).contains("eligible description"));
}

#[test]
fn project_session_search_never_falls_back_to_global_on_missing_or_changed_scope() {
    let dir = scratch("project-fail-closed");
    let sources = sources(&dir.0);
    let store = native(&dir.0);
    let root = project(&dir.0, ANNA, "studio");
    project(&dir.0, ANNA, "elsewhere");
    put_conversation(&store, "asker", "current", 100, None, &[]);
    store.conn().execute("UPDATE conversations SET project='studio' WHERE id='asker'", []).unwrap();
    let turn = earendel_chat::store::get_conversation(&store.conn(), "asker").unwrap();
    let search = |sources: &Sources| native_call(sources, ANNA, &turn, &json!({"query":"quartz"}));
    assert!(search(&sources).is_ok());
    let mut missing = sources.clone();
    missing.chat_db = dir.0.join("missing.db");
    assert!(search(&missing).is_err());
    let mut other = sources.clone();
    other.chat_owner = Some(BRUNO.into());
    assert!(search(&other).is_err());
    let profile = crate::personal_memory::path_for_key(&sources.memory, &crate::personal_memory::key(ANNA)).unwrap();
    crate::personal_memory::set_chat_enabled(&profile, "asker", false).unwrap();
    assert!(search(&sources).is_err());
    crate::personal_memory::set_chat_enabled(&profile, "asker", true).unwrap();
    store.conn().execute("UPDATE conversations SET personal_memory=0 WHERE id='asker'", []).unwrap();
    assert!(search(&sources).is_err());
    for changed in [Some("elsewhere"), None] {
        store.conn().execute("UPDATE conversations SET personal_memory=1, project=?1 WHERE id='asker'", [changed]).unwrap();
        assert!(search(&sources).is_err());
    }
    store.conn().execute("UPDATE conversations SET project='studio' WHERE id='asker'", []).unwrap();
    std::fs::rename(root, dir.0.join("moved")).unwrap();
    assert!(search(&sources).is_err());
    store.conn().execute("DELETE FROM conversations WHERE id='asker'", []).unwrap();
    assert!(search(&sources).is_err());
}

#[test]
fn pending_or_denied_memory_never_returns_through_a_project_search_or_its_title() {
    let dir = scratch("project-card");
    let sources = sources(&dir.0);
    let store = native(&dir.0);
    project(&dir.0, ANNA, "studio");
    put_conversation(&store, "asker", "current", 100, None, &[]);
    put_conversation(&store, "global", "unassigned", 100, None, &[]);
    put_conversation(
        &store,
        "past",
        "cinnabar from the first request",
        100,
        None,
        &[
            native_message("q1", None, "user", json!([{"type":"text","text":"cinnabar original"}])),
            native_message("a1", Some("q1"), "assistant", json!([{"type":"text","text":"vermillion response"}])),
            native_message("q2", Some("a1"), "user", json!([{"type":"text","text":"turquoise unrelated question"}])),
            native_message("a2", Some("q2"), "assistant", json!([{"type":"text","text":"other context"}])),
        ],
    );
    store.conn().execute("UPDATE conversations SET project='studio' WHERE id!='global'", []).unwrap();
    let ask = |chat, args: Value| call(&sources, ANNA, Some(chat), &args).unwrap();
    let open = || ask("asker", json!({"sessione":"past"}));
    assert!(open().contains("cinnabar"));
    for (status, allow) in [("pending", None), ("answered", Some(false)), ("withdrawn", None), ("expired", None), ("answered", Some(true))] {
        let approval: earendel_chat::model::Approval = serde_json::from_value(json!({
            "id":"card", "conversation_id":"past", "message_id":"a1", "kind":"memory",
            "status":status, "created_at":1, "expires_at":2, "text":"private suggestion",
            "answer":allow.map(|v|json!({"allow":v, "answered_at":2})),
        }))
        .unwrap();
        store.write(|tx| earendel_chat::store::save_approval(&tx.tx, &approval, Some("unrelated"))).unwrap();
        let whole = open();
        assert!(whole.contains("turquoise"), "keep the unrelated exchange");
        assert_eq!(whole.contains("cinnabar"), allow == Some(true), "{status}: {whole}");
        assert_eq!(whole.contains("vermillion"), allow == Some(true), "{status}: {whole}");
        let matched = ask("asker", json!({"query":"cinnabar vermillion"}));
        assert_eq!(matched.contains("id: past"), allow == Some(true), "{status}: {matched}");
        assert!(ask("global", json!({"sessione":"past"})).contains("cinnabar"));
    }
}

#[test]
fn the_sqlite_build_has_fts5_with_bm25_and_diacritics_folding() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE VIRTUAL TABLE t USING fts5(body, tokenize='unicode61 remove_diacritics 2'); INSERT INTO t VALUES ('Perché il parser CSV fallisce');").unwrap();
    let found: i64 = db.query_row("SELECT count(*) FROM t WHERE t MATCH '\"perche\" AND \"pars\"*' ORDER BY bm25(t)", [], |r| r.get(0)).unwrap();
    assert_eq!(found, 1);
    let options: Vec<String> = db.prepare("PRAGMA compile_options").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    assert!(options.iter().any(|o| o == "ENABLE_FTS5"), "{options:?}");
}

#[test]
fn a_shared_index_keeps_the_same_bm25_order_and_snippets_even_at_a_tie_across_the_limit() {
    let dir = scratch("ranking");
    let index = Index::open(&dir.0.join("index.sqlite3")).unwrap();
    // More equally ranked parts than the scan limit, plus stronger matches and an excluded chat.
    index.db.execute_batch(
        "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i < 600)
         INSERT INTO docs(id,key,kind,owner,ref,chat_id,title,at,stamp)
         SELECT i,i,'chat','user-anna',i,i,'title',i,'stamp' FROM n;
         INSERT INTO parts(doc,seq,role,body)
         SELECT id,1,'user', CASE WHEN id%17=0 THEN 'caffè caffè' ELSE 'caffè latte' END FROM docs ORDER BY id;"
    ).unwrap();
    let search = || index.search(ANNA, "caffe", 500, false, Some("17")).unwrap();
    let single = search();
    assert_eq!(single.len(), SCAN_ROWS as usize);
    assert_eq!(single[0].id, "34");
    assert_eq!(single[0].snippets, ["[caffè] [caffè]"]);
    // A second owner changes the query plan without changing the FTS corpus or eligible rows.
    index.db.execute("UPDATE docs SET owner = ?1 WHERE chat_id = '17'", [BRUNO]).unwrap();
    assert_eq!(single, search());
}

#[test]
fn known_text_is_found_in_chats_and_jobs_and_only_for_their_owner() {
    let dir = scratch("known");
    let chats = webui(&dir.0);
    put_chat(&chats, "c1", ANNA, "Spese di ottobre", 100, &["Leggi scontrini.csv e somma gli importi", "Il totale è 312,40 euro"]);
    put_chat(&chats, "c2", ANNA, "Viaggio a Lisbona", 200, &["Che tempo fa a Lisbona a novembre?", "Mite, intorno ai 17 gradi"]);
    put_chat(&chats, "c3", BRUNO, "Scontrini di Bruno", 300, &["scontrini e importi di Bruno"]);
    let root = project(&dir.0, ANNA, "progetto-0123456789ab");
    let j = job(&root, "Scrivi un parser per i file GPX delle passeggiate", "Parser GPX con test");
    j.end("verified_build", &json!("tutti i test passano"), None);
    receipt(&dir.0, ANNA, "progetto-0123456789ab", "c9");

    let mut index = Index::open(&dir.0.join("index.sqlite3")).unwrap();
    let done = index.refresh(&sources(&dir.0), ANNA).unwrap();
    assert_eq!(done, Refreshed { chats: 2, jobs: 1, removed: 0 });

    let hits = index.search(ANNA, "importi scontrini", 3, true, None).unwrap();
    assert_eq!(titles(&hits), ["Spese di ottobre"], "Bruno's chat stays Bruno's");
    assert_eq!(hits[0].id, "c1");
    assert!(hits[0].snippets[0].contains("[scontrini]"), "{:?}", hits[0].snippets);

    // Accents and word beginnings, as a person types them; the title alone is enough.
    assert_eq!(titles(&index.search(ANNA, "totale e", 3, true, None).unwrap()), ["Spese di ottobre"]);
    assert_eq!(titles(&index.search(ANNA, "lisb", 3, false, None).unwrap()), ["Viaggio a Lisbona"]);
    let jobs = index.search(ANNA, "passeggiate GPX", 3, true, None).unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!((jobs[0].kind.as_str(), jobs[0].chat_id.as_deref(), jobs[0].project.as_deref()), ("job", Some("c9"), Some("progetto-0123456789ab")));
    assert!(index.search(ANNA, "giraffa", 3, true, None).unwrap().is_empty());

    // Bruno, refreshed in the same index, sees only his.
    index.refresh(&sources(&dir.0), BRUNO).unwrap();
    assert_eq!(titles(&index.search(BRUNO, "scontrini", 3, true, None).unwrap()), ["Scontrini di Bruno"]);
    assert!(index.session(BRUNO, "c1").unwrap().is_none(), "another person's session is not read");
}

#[test]
fn the_index_follows_its_sources_incrementally() {
    let dir = scratch("incremental");
    let chats = webui(&dir.0);
    put_chat(&chats, "c1", ANNA, "Uno", 100, &["la parola gelsomino"]);
    put_chat(&chats, "c2", ANNA, "Due", 100, &["la parola ortensia"]);
    let root = project(&dir.0, ANNA, "progetto-aaaaaaaaaaaa");
    let j = job(&root, "Costruisci il convertitore di unità", "Convertitore");
    let s = sources(&dir.0);
    let mut index = Index::open(&dir.0.join("index.sqlite3")).unwrap();
    assert_eq!(index.refresh(&s, ANNA).unwrap(), Refreshed { chats: 2, jobs: 1, removed: 0 });
    assert_eq!(index.refresh(&s, ANNA).unwrap(), Refreshed::default(), "nothing changed, nothing read");

    // One chat changes: only it is read again, and its old words leave the index.
    put_chat(&chats, "c1", ANNA, "Uno", 101, &["la parola tulipano"]);
    assert_eq!(index.refresh(&s, ANNA).unwrap(), Refreshed { chats: 1, jobs: 0, removed: 0 });
    assert!(index.search(ANNA, "gelsomino", 3, true, None).unwrap().is_empty());
    assert_eq!(titles(&index.search(ANNA, "tulipano", 3, true, None).unwrap()), ["Uno"]);

    // The journal grows: only that job is read again.
    j.end("failed", &json!("errore di compilazione nel modulo pollici"), None);
    assert_eq!(index.refresh(&s, ANNA).unwrap(), Refreshed { chats: 0, jobs: 1, removed: 0 });
    assert_eq!(index.search(ANNA, "pollici", 3, true, None).unwrap().len(), 1);

    // Deleted in Open WebUI, deleted from the index.
    chats.execute("DELETE FROM chat WHERE id = 'c2'", []).unwrap();
    assert_eq!(index.refresh(&s, ANNA).unwrap(), Refreshed { chats: 0, jobs: 0, removed: 1 });
    assert!(index.search(ANNA, "ortensia", 3, true, None).unwrap().is_empty());
    assert_eq!(index.count(ANNA).unwrap(), 2);

    // A reopened index keeps what it read.
    drop(index);
    let mut again = Index::open(&dir.0.join("index.sqlite3")).unwrap();
    assert_eq!(again.refresh(&s, ANNA).unwrap(), Refreshed::default());
}

#[test]
fn the_chat_database_is_only_read() {
    let dir = scratch("readonly");
    let chats = webui(&dir.0);
    put_chat(&chats, "c1", ANNA, "Uno", 100, &["testo da cercare"]);
    drop(chats);
    let files = |dir: &Path| -> Vec<(String, Vec<u8>)> {
        let mut out: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("webui.db"))
            .map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap()))
            .collect();
        out.sort();
        out
    };
    let before = files(&dir.0);
    let mut index = Index::open(&dir.0.join("index").join("index.sqlite3")).unwrap();
    index.refresh(&sources(&dir.0), ANNA).unwrap();
    assert_eq!(index.search(ANNA, "cercare", 3, true, None).unwrap().len(), 1);
    // A WAL reader may make the shared-memory file and an empty log (SQLite's own reader state);
    // the database bytes stay the same and no frame is written to the log.
    let after = files(&dir.0);
    assert_eq!(after.iter().find(|(n, _)| n == "webui.db"), before.iter().find(|(n, _)| n == "webui.db"), "webui.db is byte for byte the same");
    assert!(after.iter().filter(|(n, _)| n == "webui.db-wal").all(|(_, b)| b.is_empty()), "nothing was logged to write");
    let opened = open_chats(&dir.0.join("webui.db")).unwrap().unwrap();
    assert!(opened.execute("DELETE FROM chat", []).is_err(), "the connection cannot write");
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(dir.0.join("index").join("index.sqlite3")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600, "the index copy is the person's only");
}

#[test]
fn routine_sessions_come_last() {
    let dir = scratch("routines");
    let chats = webui(&dir.0);
    // The routine's chat says the word many times; the person's once.
    put_chat(&chats, "routine-chat", ANNA, "Controllo backup", 900, &["backup backup backup verificato", "backup ok backup"]);
    put_chat(&chats, "mine", ANNA, "Come configuro il disco", 100, &["voglio un backup del disco esterno"]);
    let root = project(&dir.0, ANNA, "progetto-bbbbbbbbbbbb");
    let routine = json!({"format": 1, "routines": [{
        "id": "r1", "name": "Backup", "request": "controlla il backup", "project_id": "progetto-bbbbbbbbbbbb",
        "schedule": {"kind": "daily", "time": "09:00"}, "enabled": true, "created": 1, "next_run": 2,
        "last_run": {"due": 1, "started": 1, "manual": false, "late": false, "session_id": "routine-chat", "outcome": "answered", "finished": 2, "detail": null},
        "history": [], "pending": null}]});
    std::fs::create_dir_all(root.join(".earendel")).unwrap();
    std::fs::write(root.join(crate::routines::store::FILE), routine.to_string()).unwrap();
    let mut index = Index::open(&dir.0.join("index.sqlite3")).unwrap();
    index.refresh(&sources(&dir.0), ANNA).unwrap();
    let hits = index.search(ANNA, "backup", 3, true, None).unwrap();
    assert_eq!(titles(&hits), ["Come configuro il disco", "Controllo backup"]);
    assert!(hits[1].routine && !hits[0].routine);
    assert!(results_text("backup", &hits).contains("routine"));
}

#[test]
fn a_session_is_read_whole_only_by_id_and_cut() {
    let dir = scratch("session");
    let chats = webui(&dir.0);
    let long = "parola ".repeat(1000);
    let texts: Vec<&str> = std::iter::repeat_n(long.as_str(), 12).collect();
    put_chat(&chats, "lunga", ANNA, "Chat lunga", 100, &texts);
    put_chat(&chats, "corta", ANNA, "Chat corta", 100, &["domanda breve", "risposta breve"]);
    let mut index = Index::open(&dir.0.join("index.sqlite3")).unwrap();
    index.refresh(&sources(&dir.0), ANNA).unwrap();

    let short = index.session(ANNA, "corta").unwrap().unwrap();
    assert_eq!(short.parts, [("persona".to_string(), "domanda breve".to_string()), ("arc".to_string(), "risposta breve".to_string())]);
    assert!(!short.cut);
    let whole = index.session(ANNA, "lunga").unwrap().unwrap();
    assert!(whole.cut);
    assert!(whole.parts.iter().all(|(_, b)| b.chars().count() <= MESSAGE_CHARS + 1));
    assert!(session_text(&whole).chars().count() < SESSION_CHARS + 500);

    // A search gives snippets, never a whole session.
    let found = index.search(ANNA, "parola", 3, true, None).unwrap();
    let text = results_text("parola", &found);
    assert!(text.chars().count() < 1000, "{} chars", text.chars().count());
    assert!(found.iter().all(|h| h.snippets.iter().all(|s| s.chars().count() <= SNIPPET_CHARS + 1)));
}

#[test]
fn chat_parts_read_both_message_forms_and_leave_out_reasoning() {
    let history = json!({"history": {"messages": {
        "b": {"role": "assistant", "timestamp": 2, "content": "<details type=\"reasoning\">penso <details>dentro</details> ancora</details>Ecco la risposta"},
        "a": {"role": "user", "timestamp": 1, "content": [{"type": "text", "text": "Una domanda"}, {"type": "image_url"}]},
        "s": {"role": "system", "timestamp": 0, "content": "istruzioni"}
    }}});
    assert_eq!(chat_parts(&history.to_string()), [("persona".into(), "Una domanda".into()), ("arc".into(), "Ecco la risposta".into())]);
    assert!(chat_parts("not json").is_empty());
}

/// Open WebUI's real shape (webui.db, 2026-11-02): `chat.messages` stays at the first message,
/// `history` holds the whole conversation; the visible branch runs from `currentId` up the
/// `parentId`s, and a regenerated answer left behind is a sibling off that branch.
#[test]
fn a_chat_is_found_by_arc_s_answer_and_by_a_later_question() {
    let dir = scratch("history");
    let chats = webui(&dir.0);
    let body = json!({
        "messages": [{"id": "q1", "role": "user", "content": "Tieni a mente che voglio esempi in Rust."}],
        "history": {"currentId": "a2", "messages": {
            "q1": {"id": "q1", "parentId": null, "role": "user", "timestamp": 1, "content": "Tieni a mente che voglio esempi in Rust."},
            "old": {"id": "old", "parentId": "q1", "role": "assistant", "timestamp": 2, "content": "Risposta scartata con zanzibar"},
            "a1": {"id": "a1", "parentId": "q1", "role": "assistant", "timestamp": 3, "content": "Certo. Uso BufReader per leggere."},
            "q2": {"id": "q2", "parentId": "a1", "role": "user", "timestamp": 4, "content": "E adesso fammi vedere come si legge un file riga per riga."},
            "a2": {"id": "a2", "parentId": "q2", "role": "assistant", "timestamp": 5, "content": "Con lines() su un BufReader."}
        }}
    });
    chats
        .execute(
            "INSERT INTO chat (id, user_id, title, created_at, updated_at, archived, chat) VALUES ('rust', ?1, 'Tieni a mente', 100, 100, 0, ?2)",
            params![ANNA, body.to_string()],
        )
        .unwrap();
    let mut index = Index::open(&dir.0.join("index.sqlite3")).unwrap();
    index.refresh(&sources(&dir.0), ANNA).unwrap();

    for word in ["BufReader", "riga"] {
        let hits = index.search(ANNA, word, 5, false, None).unwrap();
        assert_eq!(hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["rust"], "{word}");
    }
    assert!(index.search(ANNA, "zanzibar", 5, false, None).unwrap().is_empty(), "a regenerated answer is not visible");
    let roles: Vec<String> = index.session(ANNA, "rust").unwrap().unwrap().parts.into_iter().map(|(r, _)| r).collect();
    assert_eq!(roles, ["persona", "arc", "persona", "arc"]);
}

#[test]
fn query_words_become_safe_prefix_terms() {
    assert_eq!(words_of("Dove abbiamo parlato del parser \"CSV\"? (ottobre) OR *"), ["dove", "abbiamo", "parlato", "del", "parser", "csv", "ottobre", "or"]);
    assert_eq!(words_of("a"), ["a"]);
    assert!(words_of("  ?!  ").is_empty());
    let dir = scratch("words");
    let index = Index::open(&dir.0.join("index.sqlite3")).unwrap();
    for query in ["\"", "NEAR(", "a*b", "-x", "col:valore", "AND OR NOT"] {
        assert!(index.search(ANNA, query, 3, true, None).is_ok(), "{query}");
    }
}

#[test]
fn the_mcp_endpoint_lists_the_tool_and_answers_for_the_asker() {
    let dir = scratch("mcp");
    let chats = webui(&dir.0);
    put_chat(&chats, "c1", ANNA, "Ricetta del pane", 100, &["Come faccio il lievito madre?", "Farina e acqua, rinfrescato ogni giorno"]);
    put_chat(&chats, "c-now", ANNA, "Chat di adesso", 200, &["dove avevo scritto del lievito?"]);
    let s = sources(&dir.0);
    let rpc = |body: Value, user: Option<&str>| {
        let (code, text) = mcp(&s, "POST", body.to_string().as_bytes(), user, Some("c-now"));
        assert_eq!(code, 200);
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let init = rpc(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}), None);
    assert_eq!(init["result"]["serverInfo"]["name"], json!(OPEN_WEBUI_ID));
    let listed = rpc(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}), None);
    assert_eq!(listed["result"]["tools"][0]["name"], json!(TOOL));
    let found = rpc(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": TOOL, "arguments": {"query": "lievito"}}}), Some(ANNA));
    let text = found["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Ricetta del pane") && text.contains("id: c1"), "{text}");
    assert!(!text.contains("Chat di adesso"), "the asking chat is left out: {text}");
    let read = rpc(json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": TOOL, "arguments": {"sessione": "c1"}}}), Some(ANNA));
    assert!(read["result"]["content"][0]["text"].as_str().unwrap().contains("rinfrescato ogni giorno"));
    let anonymous = rpc(json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": TOOL, "arguments": {"query": "lievito"}}}), None);
    assert_eq!(anonymous["result"]["isError"], json!(true));
    assert_eq!(mcp(&s, "POST", br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, None, None).0, 202);
    assert_eq!(mcp(&s, "GET", b"", None, None).0, 405);

    let sidebar = sidebar(&s, ANNA, "lievito").unwrap();
    let ids: Vec<&str> = sidebar["results"].as_array().unwrap().iter().map(|r| r["chat_id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), 2, "the sidebar keeps the open chat: {sidebar}");
}

/// Live test final26: the chat kept «uso Zed» with Open WebUI's add_memory, outside the Memoria
/// page. The same tool server gives every Arc model `ricorda`, which proposes it in the asker's
/// own Memoria profile.
#[test]
fn the_mcp_endpoint_proposes_a_memory_for_the_asker() {
    let dir = scratch("mcp-memory");
    let s = sources(&dir.0);
    let rpc = |body: Value, user: Option<&str>| {
        let (code, text) = mcp(&s, "POST", body.to_string().as_bytes(), user, Some("c-now"));
        assert_eq!(code, 200);
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let listed = rpc(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), None);
    let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, [TOOL, MEMORY_TOOL]);
    let call = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": MEMORY_TOOL, "arguments": {"testo": "Usa Zed come editor"}}});
    let anonymous = rpc(call.clone(), None);
    assert_eq!(anonymous["result"]["isError"], json!(true));
    assert!(!s.memory.exists(), "nobody asking writes nothing");
    let profile = crate::personal_memory::path_for_key(&s.memory, &crate::personal_memory::key(ANNA)).unwrap();
    crate::personal_memory::set_chat_enabled(&profile, "c-now", false).unwrap();
    let listed = rpc(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}), Some(ANNA));
    assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 1);
    assert_eq!(rpc(call.clone(), Some(ANNA))["result"]["isError"], true, "cached tool descriptions cannot bypass the choice");
    assert!(!profile.exists());
    assert!(crate::personal_memory::chat_enabled(&profile, "other-chat"));
    crate::personal_memory::set_chat_enabled(&profile, "c-now", true).unwrap();
    let done = rpc(call, Some(ANNA));
    assert_eq!(done["result"]["isError"], json!(false));
    assert!(done["result"]["content"][0]["text"].as_str().unwrap().contains("pagina Memoria"));
    let saved = crate::personal_memory::load(&s.memory.join(format!("{}.json", crate::personal_memory::key(ANNA)))).unwrap();
    assert_eq!(saved.entries.len(), 1);
    assert_eq!((saved.entries[0].text.as_str(), saved.entries[0].confirmed), ("Usa Zed come editor", false));
}

#[test]
fn the_connection_carries_who_asks_and_from_which_chat() {
    let entry = open_webui_connection(47321, "k");
    assert_eq!(entry["url"], json!("http://127.0.0.1:47321/earendel/mcp/sessions"));
    assert_eq!(entry["headers"]["X-Earendel-User"], json!("{{USER_ID}}"));
    assert_eq!(entry["info"]["id"], json!(OPEN_WEBUI_ID));
    assert_eq!(id_of(" 3f2a-b_c "), Some("3f2a-b_c"));
    assert_eq!(id_of("../x"), None);
    assert_eq!(id_of("{{USER_ID}}"), None);
}

/// A large index: 3000 chats of 20 messages (≈ 60 000 messages) and 300 jobs. Prints the times.
#[test]
fn a_large_index_answers_quickly_and_refreshes_without_rereading() {
    let dir = scratch("large");
    let chats = webui(&dir.0);
    // 5000 words drawn about as often as in real text (Zipf: the 10 commonest are in most
    // messages, most words are rare), from syllables so that none is a real word by chance.
    let syllables = ["ba", "ce", "di", "fo", "gu", "la", "me", "ni", "po", "ru", "sa", "te", "vi", "zo", "pra", "stri"];
    let vocabulary: Vec<String> = (0..5000).map(|n: usize| {
        let (a, b, c) = (n % 16, (n / 16) % 16, n / 256);
        format!("{}{}{}", syllables[a], syllables[b], if c == 0 { String::new() } else { syllables[c % 16].to_string() + &c.to_string() })
    }).collect();
    let mut seed = 7u64;
    let mut word = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let u = (seed >> 11) as f64 / (1u64 << 53) as f64;
        vocabulary[((vocabulary.len() as f64).powf(u) as usize).saturating_sub(1).min(vocabulary.len() - 1)].clone()
    };
    let started = Instant::now();
    let tx = chats.unchecked_transaction().unwrap();
    for c in 0..3000 {
        let texts: Vec<String> = (0..20).map(|_| (0..60).map(|_| word()).collect::<Vec<_>>().join(" ")).collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        put_chat(&tx, &format!("chat-{c}"), ANNA, &format!("Sessione {c}"), 1000 + c, &refs);
    }
    put_chat(&tx, "needle", ANNA, "Il bug del semaforo", 5000, &["il semaforo lampeggia giallo", "colpa del timer zebrato"]);
    tx.commit().unwrap();
    for p in 0..30 {
        let root = project(&dir.0, ANNA, &format!("progetto-{p:012x}"));
        for _ in 0..10 {
            let request = (0..30).map(|_| word()).collect::<Vec<_>>().join(" ");
            job(&root, &request, "obiettivo").end("verified_build", &json!("ok"), None);
        }
    }
    let made = started.elapsed();
    let s = sources(&dir.0);
    let mut index = Index::open(&dir.0.join("index.sqlite3")).unwrap();
    let t = Instant::now();
    let first = index.refresh(&s, ANNA).unwrap();
    let build = t.elapsed();
    assert_eq!((first.chats, first.jobs), (3001, 300));
    let t = Instant::now();
    assert_eq!(index.refresh(&s, ANNA).unwrap(), Refreshed::default());
    let unchanged = t.elapsed();
    put_chat(&chats, "chat-5", ANNA, "Sessione 5", 9999, &["ora parla di un ornitorinco"]);
    let t = Instant::now();
    assert_eq!(index.refresh(&s, ANNA).unwrap().chats, 1);
    let one_changed = t.elapsed();

    let mut times = Vec::new();
    // Rare words, the commonest words (in most messages: the slowest case), and a mix.
    let common = format!("{} {}", vocabulary[0], vocabulary[1]);
    let mixed = format!("{} {} {}", vocabulary[2], vocabulary[400], vocabulary[3000]);
    let rare = format!("{} {}", vocabulary[1500], vocabulary[4200]);
    for query in ["semaforo zebrato", "ornitorinco", common.as_str(), mixed.as_str(), rare.as_str(), vocabulary[5].as_str()] {
        let t = Instant::now();
        let hits = index.search(ANNA, query, 3, true, None).unwrap();
        times.push(t.elapsed());
        assert!(!hits.is_empty(), "{query}");
    }
    assert_eq!(index.search(ANNA, "semaforo zebrato", 3, true, None).unwrap()[0].id, "needle");
    times.sort();
    let slowest = *times.last().unwrap();
    let size = std::fs::metadata(dir.0.join("index.sqlite3")).unwrap().len() + std::fs::metadata(dir.0.join("index.sqlite3-wal")).map(|m| m.len()).unwrap_or(0);
    eprintln!(
        "session search, 3001 chats (60k messages) + 300 jobs: sources {made:?}; first build {build:?}; refresh, nothing changed {unchanged:?}; \
         one chat changed {one_changed:?}; search median {:?}, slowest {slowest:?}; index {} MB",
        times[times.len() / 2],
        size / 1_000_000
    );
    // The bound is the release build's (the app's); a debug build's SQLite is unoptimised C.
    let bound = if cfg!(debug_assertions) { 1500 } else { 150 };
    assert!(slowest < Duration::from_millis(bound), "search took {slowest:?}");
    assert!(unchanged < Duration::from_millis(500), "a refresh with nothing new took {unchanged:?}");
}

/// 0.5's Past sessions searched every chat; the 0.6 chat keeps its conversations in its own store,
/// which the search did not read (rc.4: a chat made in the new chat was never found).
#[test]
fn conversations_of_the_new_chat_are_found_once_and_only_by_the_person_of_this_mac() {
    let dir = scratch("native");
    let chats = webui(&dir.0);
    put_chat(&chats, "w1", ANNA, "Ricetta del pesto", 100, &["Quanto basilico serve?", "Due mazzi di basilico e pinoli"]);
    let store = native(&dir.0);
    // The Open WebUI chat imported unchanged: one session, not two.
    put_conversation(&store, "n1", "Ricetta del pesto", 100_000, Some("w1"), &[
        native_message("a1", None, "user", json!([{"type": "text", "text": "Quanto basilico serve?"}])),
        native_message("a2", Some("a1"), "assistant", json!([{"type": "text", "text": "Due mazzi di basilico e pinoli"}])),
    ]);
    // A conversation made in the new chat, with reasoning and a branch left behind.
    let question = native_message("b1", None, "user", json!([{"type": "text", "text": "Quando arriva il furgone del trasloco?"}]));
    let left = native_message("b2", Some("b1"), "assistant", json!([{"type": "text", "text": "Risposta di un ramo abbandonato"}]));
    let answer = native_message("b3", Some("b1"), "assistant", json!([
        {"type": "thinking", "text": "pensiero nascosto sul calendario"},
        {"type": "text", "text": "Il furgone arriva giovedì mattina"}
    ]));
    put_conversation(&store, "n2", "Piano del trasloco", 200_000, None, &[question, left, answer]);

    let mut index = Index::open(&dir.0.join("index.sqlite3")).unwrap();
    index.refresh(&sources(&dir.0), ANNA).unwrap();
    let hits = index.search(ANNA, "furgone giovedi", 3, true, None).unwrap();
    assert_eq!(titles(&hits), ["Piano del trasloco"]);
    assert_eq!((hits[0].id.as_str(), hits[0].chat_id.as_deref()), ("n2", Some("n2")));
    assert_eq!(index.search(ANNA, "basilico pinoli", 5, true, None).unwrap().len(), 1, "an imported chat is one session");
    assert!(index.search(ANNA, "abbandonato", 3, true, None).unwrap().is_empty(), "only the branch shown");
    assert!(index.search(ANNA, "calendario", 3, true, None).unwrap().is_empty(), "reasoning is left out");
    assert!(index.search(ANNA, "furgone", 3, true, Some("n2")).unwrap().is_empty(), "the asking chat is left out");
    let session = index.session(ANNA, "n2").unwrap().unwrap();
    assert!(session.parts.iter().any(|(role, body)| role == "arc" && body.contains("giovedì")), "{:?}", session.parts);

    // The 0.5 app's sidebar opens what it lists in Open WebUI: its chats and jobs only, as before.
    let side = |q: &str| index.search_in(ANNA, q, 5, false, None, Listing::Sidebar).unwrap();
    assert!(side("furgone").is_empty());
    assert_eq!(side("basilico").iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["w1"]);

    // Continued in Open WebUI after the import: what was said there is found too.
    put_chat(&chats, "w1", ANNA, "Ricetta del pesto", 300, &["Quanto basilico serve?", "Aggiungi anche le noci"]);
    index.refresh(&sources(&dir.0), ANNA).unwrap();
    assert_eq!(titles(&index.search(ANNA, "noci", 3, true, None).unwrap()), ["Ricetta del pesto"]);

    // The new chat's conversations are the Mac's person's, never another Open WebUI account's.
    index.refresh(&sources(&dir.0), BRUNO).unwrap();
    assert!(index.search(BRUNO, "furgone", 3, true, None).unwrap().is_empty());
}
