//! The chat's store: one SQLite database (WAL) and a folder of attachment bytes by content.
//!
//! Every change a client can see is written together with its events in one transaction, so a
//! snapshot taken under the same lock and its `seq` always agree with the stream (contract §5).
//! Migrations are numbered by `PRAGMA user_version`.

use crate::model::*;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Once};
use tokio::sync::broadcast;

/// The app stream's key in `streams` and `events` (conversation streams use the conversation id).
pub const APP: &str = "";

#[derive(Debug)]
pub struct StoreError {
    pub code: &'static str,
    pub message: String,
}

impl StoreError {
    pub fn new(code: &'static str, message: impl Into<String>) -> StoreError {
        StoreError {
            code,
            message: message.into(),
        }
    }
    pub fn not_found(what: &str) -> StoreError {
        StoreError::new("not_found", format!("{what} not found"))
    }
    pub fn invalid(message: impl Into<String>) -> StoreError {
        StoreError::new("invalid", message)
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> StoreError {
        // A client id already used in this conversation by another command (send, edit,
        // regenerate) is a reused id, not a storage failure.
        if e.to_string().contains("messages.client_message_id") {
            return StoreError::new(
                "id_reused",
                "client_message_id was used by another command in this conversation",
            );
        }
        StoreError::new("storage", e.to_string())
    }
}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> StoreError {
        StoreError::new("storage", e.to_string())
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(e: serde_json::Error) -> StoreError {
        StoreError::new("storage", e.to_string())
    }
}

pub type R<T> = Result<T, StoreError>;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 128 random bits as 32 hex characters (`/dev/urandom`).
pub fn new_id() -> String {
    hex(&random_bytes(16))
}

pub fn random_bytes(n: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; n];
    let filled = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes));
    if filled.is_err() {
        // Never reached on macOS; a weak fallback still keeps ids distinct within the process.
        let seed = format!("{:?}{}", std::time::SystemTime::now(), std::process::id());
        bytes = Sha256::digest(seed.as_bytes())[..n.min(32)].to_vec();
    }
    bytes
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Contract §1: ids are 1–64 characters of `[A-Za-z0-9_-]`.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

static VEC: Once = Once::new();

/// Registers sqlite-vec with every connection opened after this (the bundled SQLite).
pub fn register_vec() {
    VEC.call_once(|| unsafe {
        rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute::<
            *const (),
            unsafe extern "C" fn(
                *mut rusqlite::ffi::sqlite3,
                *mut *mut std::os::raw::c_char,
                *const rusqlite::ffi::sqlite3_api_routines,
            ) -> std::os::raw::c_int,
        >(
            sqlite_vec::sqlite3_vec_init as *const ()
        )));
    });
}

const MIGRATIONS: &[&str] = &[
    // 1: conversations, messages, attachments, folders, jobs, approvals, events, idempotency, settings.
    r#"
    CREATE TABLE conversations (
        id TEXT PRIMARY KEY, title TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
        pinned INTEGER NOT NULL DEFAULT 0, archived INTEGER NOT NULL DEFAULT 0, folder_id TEXT,
        project TEXT, model TEXT, reasoning TEXT, current_message_id TEXT, last_read_at INTEGER,
        imported_source TEXT, imported_id TEXT, imported_at INTEGER, extra TEXT);
    CREATE UNIQUE INDEX conversations_imported ON conversations (imported_source, imported_id) WHERE imported_id IS NOT NULL;
    CREATE INDEX conversations_updated ON conversations (archived, updated_at DESC);
    CREATE TABLE messages (
        id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
        parent_id TEXT, role TEXT NOT NULL, status TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
        model TEXT, parts TEXT NOT NULL, attachments TEXT NOT NULL, usage TEXT, error TEXT, client_message_id TEXT, extra TEXT);
    CREATE INDEX messages_conversation ON messages (conversation_id, created_at);
    CREATE UNIQUE INDEX messages_client ON messages (conversation_id, client_message_id) WHERE client_message_id IS NOT NULL;
    CREATE TABLE attachments (
        id TEXT PRIMARY KEY, name TEXT NOT NULL, media_type TEXT NOT NULL, size INTEGER NOT NULL, sha256 TEXT NOT NULL,
        created_at INTEGER NOT NULL, source TEXT NOT NULL, conversation_id TEXT, message_id TEXT, project_path TEXT,
        url TEXT, text_status TEXT NOT NULL, client_request_id TEXT UNIQUE, imported_id TEXT UNIQUE);
    CREATE INDEX attachments_conversation ON attachments (conversation_id);
    CREATE TABLE folders (
        id TEXT PRIMARY KEY, name TEXT NOT NULL, parent_id TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
        expanded INTEGER NOT NULL DEFAULT 0, imported_id TEXT UNIQUE);
    CREATE TABLE jobs (id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, status TEXT NOT NULL, started_at INTEGER NOT NULL, data TEXT NOT NULL);
    CREATE INDEX jobs_conversation ON jobs (conversation_id);
    CREATE TABLE approvals (id TEXT PRIMARY KEY, conversation_id TEXT, status TEXT NOT NULL, data TEXT NOT NULL, answer_id TEXT);
    CREATE TABLE streams (stream TEXT PRIMARY KEY, seq INTEGER NOT NULL, retained_from INTEGER NOT NULL DEFAULT 1);
    CREATE TABLE events (stream TEXT NOT NULL, seq INTEGER NOT NULL, type TEXT NOT NULL, conversation_id TEXT,
        at INTEGER NOT NULL, frame TEXT NOT NULL, PRIMARY KEY (stream, seq)) WITHOUT ROWID;
    CREATE TABLE commands (key TEXT PRIMARY KEY, body_sha256 TEXT NOT NULL, response TEXT NOT NULL, at INTEGER NOT NULL);
    CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE VIRTUAL TABLE message_text USING fts5 (text, conversation_id UNINDEXED, message_id UNINDEXED, tokenize = 'unicode61 remove_diacritics 2');
    "#,
    // 2: documents search: passages of readable attachments, words (FTS5) and vectors (sqlite-vec).
    r#"
    CREATE TABLE passages (id INTEGER PRIMARY KEY, attachment_id TEXT NOT NULL, start INTEGER NOT NULL, end INTEGER NOT NULL, text TEXT NOT NULL);
    CREATE INDEX passages_attachment ON passages (attachment_id);
    CREATE VIRTUAL TABLE passage_words USING fts5 (text, content = 'passages', content_rowid = 'id', tokenize = 'unicode61 remove_diacritics 2');
    CREATE TRIGGER passages_added AFTER INSERT ON passages BEGIN
        INSERT INTO passage_words (rowid, text) VALUES (new.id, new.text);
    END;
    CREATE TRIGGER passages_removed AFTER DELETE ON passages BEGIN
        INSERT INTO passage_words (passage_words, rowid, text) VALUES ('delete', old.id, old.text);
    END;
    CREATE TABLE passage_vectors_meta (model TEXT NOT NULL, dimensions INTEGER NOT NULL);
    "#,
    // 3: the person's rating of an answer (1.14.0). Its own column: `extra` holds the turn options,
    // and `save_message` (every delta) never writes it.
    r#"
    ALTER TABLE messages ADD COLUMN feedback TEXT;
    "#,
    // 4: the per-chat Memoria switch (1.28.0). On for every conversation saved before it.
    r#"
    ALTER TABLE conversations ADD COLUMN personal_memory INTEGER NOT NULL DEFAULT 1;
    "#,
    // 5: a chat's Controls (1.31.0): the person's system prompt and model parameters (JSON). None
    // for every conversation saved before them.
    r#"
    ALTER TABLE conversations ADD COLUMN system_prompt TEXT;
    ALTER TABLE conversations ADD COLUMN params TEXT;
    "#,
    // 6: chats imported from Open WebUI before 1.31.0 kept their Controls only in `extra`; a Rust
    // step (`controls::backfill_imported`) moves them to their columns, once.
    "",
    // 7: a chat's values for its prompt's `{{chat.variables.…}}` (1.34.0), JSON. None for every
    // conversation saved before them (an import fills an imported one's later).
    r#"
    ALTER TABLE conversations ADD COLUMN variables TEXT;
    "#,
    // 8: what a question named (1.36.0), JSON `Reference[]`. None for every message saved before.
    r#"
    ALTER TABLE messages ADD COLUMN refs TEXT;
    "#,
    // 9: the Open WebUI skills a question named with «$» (1.37.0), JSON `string[]`. None before.
    r#"
    ALTER TABLE messages ADD COLUMN skills TEXT;
    "#,
    // 10: the reasoning an answer ran with (1.52.0), JSON `ReasoningUsed`. None before.
    r#"
    ALTER TABLE messages ADD COLUMN reasoning TEXT;
    "#,
    // 11: the sidebar is by project (1.60.0, Giuseppe 2026-12-10, option B): every saved row
    // holds «date» because a PATCH writes the whole struct with its defaults, so a stored «date»
    // becomes «project» once. The schema version records it: a later choice of «date» stays.
    r#"
    UPDATE settings SET value = json_set(value, '$.EarendelSessionGrouping', 'project')
     WHERE key = 'preferences' AND json_valid(value) AND json_extract(value, '$.EarendelSessionGrouping') = 'date';
    "#,
    // 12: a chat's project is a stored fact (Giuseppe 2026-12-10, option A): a Rust step
    // ([`backfill_projects`]) writes, once, the project the sidebar and the runner inferred from a
    // chat's newest job, for the chats that name none.
    "",
    // 13: native model calls and file UI receipts only. No chat text or paths.
    // Temporary chats get the same table in memory. Deleting a chat erases its receipts.
    r#"
    CREATE TABLE IF NOT EXISTS turn_observations (
        message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
        at INTEGER NOT NULL, kind TEXT NOT NULL, name TEXT, outcome TEXT NOT NULL,
        duration_ms INTEGER, requested TEXT);
    CREATE INDEX IF NOT EXISTS turn_observations_message ON turn_observations(message_id);
    "#,
    // 14: private project notes and external agent assignments. A note keeps its
    // original workspace even if the person later moves its source conversation.
    r#"
    CREATE TABLE IF NOT EXISTS project_notes (
        id TEXT PRIMARY KEY, workspace TEXT NOT NULL,
        conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
        text TEXT NOT NULL, created_at INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS project_notes_workspace ON project_notes(workspace, created_at);
    CREATE INDEX IF NOT EXISTS project_notes_origin ON project_notes(conversation_id);
    CREATE TABLE IF NOT EXISTS external_assignments (
        id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
        workspace TEXT NOT NULL, agent TEXT NOT NULL, model TEXT, task TEXT NOT NULL, status TEXT NOT NULL,
        result TEXT NOT NULL DEFAULT '', started_at INTEGER NOT NULL, finished_at INTEGER, exit_code INTEGER);
    CREATE INDEX IF NOT EXISTS external_assignments_history ON external_assignments(conversation_id, workspace, started_at);
    "#,
    // 15: a proposed change and its explicit second opinions. Old reviews
    // need no backfill. The two opt-in history indexes contain no file text.
    r#"
    CREATE TABLE IF NOT EXISTS external_changes (
        assignment_id TEXT PRIMARY KEY REFERENCES external_assignments(id) ON DELETE CASCADE,
        mode TEXT NOT NULL, source_id TEXT, proposal TEXT, manifest TEXT);
    CREATE TABLE IF NOT EXISTS external_review_plans (
        assignment_id TEXT PRIMARY KEY REFERENCES external_changes(assignment_id) ON DELETE CASCADE,
        reviewer TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS project_job_memory (
        job_id TEXT PRIMARY KEY REFERENCES jobs(id) ON DELETE CASCADE,
        conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
        workspace TEXT NOT NULL, started_at INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS project_job_memory_workspace ON project_job_memory(workspace, started_at);
    CREATE TABLE IF NOT EXISTS project_edit_memory (
        assignment_id TEXT PRIMARY KEY REFERENCES external_changes(assignment_id) ON DELETE CASCADE,
        conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
        workspace TEXT NOT NULL, applied_at INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS project_edit_memory_workspace ON project_edit_memory(workspace, applied_at);
    "#,
    // 16: only newly authorized plans carry a project identity and can be
    // resumed. Legacy choices remain visible without granting a new send.
    r#"
    CREATE TABLE IF NOT EXISTS external_review_dispatch (
        assignment_id TEXT PRIMARY KEY REFERENCES external_review_plans(assignment_id) ON DELETE CASCADE,
        project TEXT NOT NULL, state TEXT NOT NULL, recovered INTEGER NOT NULL DEFAULT 0,
        review_id TEXT);
    CREATE INDEX IF NOT EXISTS external_changes_source ON external_changes(source_id);
    CREATE TABLE IF NOT EXISTS external_checks (
        assignment_id TEXT PRIMARY KEY REFERENCES external_changes(assignment_id) ON DELETE CASCADE,
        status TEXT NOT NULL, exit_code INTEGER, checked_at INTEGER NOT NULL,
        details TEXT NOT NULL, fingerprint TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS project_decision_memory (
        message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
        conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
        workspace TEXT NOT NULL, created_at INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS project_decision_memory_workspace ON project_decision_memory(workspace, created_at);
    "#,
    // 17: the one optional repair and its independent recheck. Old authorizations
    // grant no right to send a review back to the editor.
    r#"
    CREATE TABLE IF NOT EXISTS external_repair_cycles (
        root_id TEXT PRIMARY KEY REFERENCES external_review_dispatch(assignment_id) ON DELETE CASCADE,
        state TEXT NOT NULL CHECK(state IN ('waiting','queued','launched','done','blocked')),
        revision_id TEXT UNIQUE REFERENCES external_changes(assignment_id) ON DELETE CASCADE);
    CREATE TABLE IF NOT EXISTS external_review_verdicts (
        review_id TEXT PRIMARY KEY REFERENCES external_changes(assignment_id) ON DELETE CASCADE,
        verdict TEXT NOT NULL CHECK(verdict IN ('clear','changes_requested','unknown')));
    "#,
];

/// The migrations whose step is Rust, not SQL.
const BACKFILL_CONTROLS: i64 = 6;
const BACKFILL_PROJECTS: i64 = 12;

pub struct Store {
    conn: Mutex<Connection>,
    files: PathBuf,
    senders: Mutex<HashMap<String, broadcast::Sender<Arc<Event>>>>,
    /// Assistant messages being written: their parts change with every delta, so the row is
    /// written when a part is added or the turn ends, and snapshots read them from here.
    live: Mutex<HashMap<String, Message>>,
}

pub struct Tx<'a> {
    pub tx: Transaction<'a>,
    /// (conversation it is about, whether the conversation's stream carries it, body)
    events: Vec<(Option<String>, bool, EventBody)>,
}

impl<'a> Tx<'a> {
    /// Queue an event of `conversation`'s stream (and of the app stream when §5.2 lists it, or
    /// when there is no conversation); written with the transaction.
    pub fn emit(&mut self, conversation: Option<&str>, body: EventBody) {
        self.events.push((
            conversation.map(str::to_string),
            conversation.is_some(),
            body,
        ));
    }

    /// Queue an event for the app stream only, about `conversation` (one being deleted).
    pub fn emit_app(&mut self, conversation: Option<&str>, body: EventBody) {
        self.events
            .push((conversation.map(str::to_string), false, body));
    }
}

impl Store {
    /// Opens (and migrates) `dir/chat.db` with attachment bytes in `dir/files/`.
    pub fn open(dir: &Path) -> R<Store> {
        std::fs::create_dir_all(dir.join("files"))?;
        Store::open_at(&dir.join("chat.db"), dir.join("files"))
    }

    /// A store held only in memory (temporary chats, 1.39.0): the same tables, nothing on disk but
    /// the attachment bytes in `files`, which the caller empties.
    pub fn open_memory(files: PathBuf) -> R<Store> {
        register_vec();
        let conn = Connection::open_in_memory()?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        migrate(&conn, None)?;
        std::fs::create_dir_all(&files)?;
        Ok(Store {
            conn: Mutex::new(conn),
            files,
            senders: Mutex::new(HashMap::new()),
            live: Mutex::new(HashMap::new()),
        })
    }

    pub fn open_at(db: &Path, files: PathBuf) -> R<Store> {
        register_vec();
        let conn = Connection::open(db)?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;",
        )?;
        migrate(&conn, Some(db))?;
        std::fs::create_dir_all(&files)?;
        Ok(Store {
            conn: Mutex::new(conn),
            files,
            senders: Mutex::new(HashMap::new()),
            live: Mutex::new(HashMap::new()),
        })
    }

    pub fn live(&self) -> MutexGuard<'_, HashMap<String, Message>> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A message as clients see it now (the live copy while it is being written).
    pub fn message_now(&self, c: &Connection, id: &str) -> R<Message> {
        if let Some(m) = self.live().get(id) {
            return Ok(m.clone());
        }
        get_message(c, id)
    }

    /// A conversation's messages as clients see them now.
    pub fn messages_now(&self, c: &Connection, conversation: &str) -> R<Vec<Message>> {
        let live = self.live();
        Ok(messages_of(c, conversation)?
            .into_iter()
            .map(|m| live.get(&m.id).cloned().unwrap_or(m))
            .collect())
    }

    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn files_dir(&self) -> &Path {
        &self.files
    }

    /// Runs `f` in one transaction; the events it queued are numbered, written and, after the
    /// commit, sent to the live subscribers.
    pub fn write<T>(&self, f: impl FnOnce(&mut Tx<'_>) -> R<T>) -> R<T> {
        let mut conn = self.conn();
        let mut frames: Vec<(String, Arc<Event>)> = Vec::new();
        let value = {
            let tx = conn.transaction()?;
            let mut work = Tx {
                tx,
                events: Vec::new(),
            };
            let value = f(&mut work)?;
            let Tx { tx, events } = work;
            let at = now_ms();
            for (conversation, own_stream, body) in events {
                let mut streams: Vec<&str> = Vec::new();
                if let (Some(c), true) = (conversation.as_deref(), own_stream) {
                    streams.push(c);
                }
                if body.app_wide() || !own_stream {
                    streams.push(APP);
                }
                for stream in streams {
                    let seq = next_seq(&tx, stream)?;
                    let event = Event {
                        seq: Some(seq),
                        conversation_id: conversation.clone(),
                        at,
                        body: body.clone(),
                    };
                    let frame = serde_json::to_string(&event)?;
                    tx.execute(
                    "INSERT INTO events (stream, seq, type, conversation_id, at, frame) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![stream, seq, body.name(), conversation, at, frame],
                )?;
                    frames.push((stream.to_string(), Arc::new(event)));
                }
            }
            tx.commit()?;
            value
        };
        // Sent under the store's lock, so subscribers receive them in seq order.
        let senders = self.senders.lock().unwrap_or_else(|e| e.into_inner());
        for (stream, event) in frames {
            if let Some(sender) = senders.get(&stream) {
                let _ = sender.send(event);
            }
        }
        drop(senders);
        drop(conn);
        Ok(value)
    }

    /// Reads under the store's lock (consistent with `seq`).
    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> R<T>) -> R<T> {
        let conn = self.conn();
        f(&conn)
    }

    /// Ends `stream` for every reader: a temporary chat saved under another id (1.41.0).
    pub fn close_stream(&self, stream: &str) {
        self.senders.lock().unwrap_or_else(|e| e.into_inner()).remove(stream);
    }

    pub fn subscribe(&self, stream: &str) -> broadcast::Receiver<Arc<Event>> {
        let mut senders = self.senders.lock().unwrap_or_else(|e| e.into_inner());
        senders
            .entry(stream.to_string())
            .or_insert_with(|| broadcast::channel(4096).0)
            .subscribe()
    }

    /// Events of `stream` after `after`, oldest first, at most `limit`; `Err` with
    /// `snapshot_required` when `after` precedes what is kept.
    pub fn events_after(&self, stream: &str, after: i64, limit: i64) -> R<Vec<Event>> {
        self.read(|c| {
            let (seq, retained): (i64, i64) = c
                .query_row(
                    "SELECT seq, retained_from FROM streams WHERE stream = ?1",
                    [stream],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .unwrap_or((0, 1));
            if after + 1 < retained || after > seq {
                return Err(StoreError::new(
                    "snapshot_required",
                    format!("seq {after} is not kept (kept {retained}..{seq})"),
                ));
            }
            let mut stmt = c.prepare(
                "SELECT frame FROM events WHERE stream = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
            )?;
            let rows = stmt.query_map(params![stream, after, limit], |r| r.get::<_, String>(0))?;
            let mut out = Vec::new();
            for frame in rows {
                out.push(serde_json::from_str(&frame?)?);
            }
            Ok(out)
        })
    }

    pub fn stream_seq(&self, stream: &str) -> R<i64> {
        self.read(|c| seq_of(c, stream))
    }

    // --------------------------------------------------------------------------------------------
    // Attachments' bytes

    /// Stores `bytes` by content (`files/<aa>/<sha256>`), once; returns the sha256.
    pub fn put_bytes(&self, bytes: &[u8]) -> R<String> {
        let sha = sha256_hex(bytes);
        let path = self.bytes_path(&sha);
        if !path.exists() {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let temp = path.with_extension(format!("part-{}", new_id()));
            std::fs::write(&temp, bytes)?;
            std::fs::rename(&temp, &path)?;
        }
        Ok(sha)
    }

    pub fn bytes_path(&self, sha: &str) -> PathBuf {
        self.files.join(&sha[..2.min(sha.len())]).join(sha)
    }

    pub fn get_bytes(&self, sha: &str) -> R<Vec<u8>> {
        Ok(std::fs::read(self.bytes_path(sha))?)
    }
}

/// Brings `conn` to the last schema version. `db`, the file of a store on disk: when a step that
/// rewrites the person's rows ([`BACKFILL_PROJECTS`]) is still to run on a store that has some, a
/// consistent copy of it as the person had it is made beside it first (`chat.db.before-migration-12`,
/// never overwritten).
fn migrate(conn: &Connection, db: Option<&Path>) -> R<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if let Some(db) = db.filter(|_| version > 0 && version < BACKFILL_PROJECTS) {
        let mut name = db.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".before-migration-{BACKFILL_PROJECTS}"));
        let copy = db.with_file_name(name);
        if !copy.exists() {
            conn.execute("VACUUM INTO ?1", [copy.to_string_lossy()])?;
        }
    }
    for (i, sql) in MIGRATIONS.iter().enumerate() {
        let target = i as i64 + 1;
        if version < target && target == BACKFILL_CONTROLS {
            let tx = conn.unchecked_transaction()?;
            crate::controls::backfill_imported(&tx)?;
            tx.execute_batch(&format!("PRAGMA user_version = {target};"))?;
            tx.commit()?;
        } else if version < target && target == BACKFILL_PROJECTS {
            let tx = conn.unchecked_transaction()?;
            backfill_projects(&tx)?;
            tx.execute_batch(&format!("PRAGMA user_version = {target};"))?;
            tx.commit()?;
        } else if version < target {
            conn.execute_batch(&format!(
                "BEGIN; {sql} PRAGMA user_version = {target}; COMMIT;"
            ))?;
        }
    }
    Ok(())
}

/// A job's folder as the project id a conversation names (the sidebar's `projectIdOfDir`):
/// `…/chat/<name>` is `chat/<name>`, any other folder its last name; None for an empty path.
pub fn project_id_of_dir(dir: &str) -> Option<String> {
    let parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    let name = parts.last()?;
    Some(if parts.len() > 1 && parts[parts.len() - 2] == "chat" { format!("chat/{name}") } else { name.to_string() })
}

/// Store migration 12, and safe to run again: each conversation that names no project gets the one
/// its newest job worked in (what the sidebar showed and the runner followed before 1.60.0). A
/// conversation's own project is never changed; one with no job keeps none. The rows it filled.
pub fn backfill_projects(tx: &Transaction<'_>) -> R<usize> {
    let found: Vec<(String, String)> = {
        let mut s = tx.prepare(
            "SELECT c.id, (SELECT json_extract(j.data, '$.project_dir') FROM jobs j WHERE j.conversation_id = c.id \
             AND json_valid(j.data) ORDER BY j.started_at DESC, j.rowid DESC LIMIT 1) \
             FROM conversations c WHERE c.project IS NULL OR trim(c.project) = ''",
        )?;
        let rows = s.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))?;
        let mut found = Vec::new();
        for row in rows {
            let (id, dir) = row?;
            if let Some(project) = dir.as_deref().and_then(project_id_of_dir) {
                found.push((id, project));
            }
        }
        found
    };
    let mut filled = 0;
    for (id, project) in found {
        filled += tx.execute(
            "UPDATE conversations SET project = ?2 WHERE id = ?1 AND (project IS NULL OR trim(project) = '')",
            params![id, project],
        )?;
    }
    Ok(filled)
}

fn next_seq(tx: &Transaction<'_>, stream: &str) -> R<i64> {
    tx.execute("INSERT INTO streams (stream, seq) VALUES (?1, 1) ON CONFLICT (stream) DO UPDATE SET seq = seq + 1", [stream])?;
    Ok(
        tx.query_row("SELECT seq FROM streams WHERE stream = ?1", [stream], |r| {
            r.get(0)
        })?,
    )
}

pub fn seq_of(c: &Connection, stream: &str) -> R<i64> {
    Ok(
        c.query_row("SELECT seq FROM streams WHERE stream = ?1", [stream], |r| {
            r.get(0)
        })
        .optional()?
        .unwrap_or(0),
    )
}

// ------------------------------------------------------------------------------------------------
// Rows

fn enum_text<T: serde::Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(s)) => s,
        _ => String::new(),
    }
}

fn enum_of<T: serde::de::DeserializeOwned>(text: &str) -> R<T> {
    Ok(serde_json::from_value(Value::String(text.to_string()))?)
}

pub const CONVERSATION_COLUMNS: &str =
    "id, title, created_at, updated_at, pinned, archived, folder_id, project, model, reasoning, \
    current_message_id, last_read_at, imported_source, imported_id, imported_at, personal_memory, \
    system_prompt, params, variables";

pub fn conversation_row(c: &Connection, r: &rusqlite::Row<'_>) -> rusqlite::Result<Conversation> {
    let id: String = r.get(0)?;
    let source: Option<String> = r.get(12)?;
    let imported: Option<String> = r.get(13)?;
    let imported_at: Option<i64> = r.get(14)?;
    let seq = c
        .query_row("SELECT seq FROM streams WHERE stream = ?1", [&id], |r| {
            r.get(0)
        })
        .optional()?
        .unwrap_or(0);
    Ok(Conversation {
        title: r.get(1)?,
        created_at: r.get(2)?,
        updated_at: r.get(3)?,
        pinned: r.get::<_, i64>(4)? != 0,
        archived: r.get::<_, i64>(5)? != 0,
        folder_id: r.get(6)?,
        project: r.get(7)?,
        model: r.get(8)?,
        reasoning: r.get(9)?,
        current_message_id: r.get(10)?,
        last_read_at: r.get(11)?,
        personal_memory: r.get::<_, i64>(15)? != 0,
        system_prompt: r.get(16)?,
        params: r.get::<_, Option<String>>(17)?.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default(),
        variables: r.get::<_, Option<String>>(18)?.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default(),
        imported_from: match (source, imported) {
            (Some(source), Some(id)) => Some(ImportedFrom {
                source,
                id,
                imported_at: imported_at.unwrap_or(0),
            }),
            _ => None,
        },
        seq,
        temporary: is_temporary(&id),
        id,
    })
}

pub fn get_conversation(c: &Connection, id: &str) -> R<Conversation> {
    c.query_row(
        &format!("SELECT {CONVERSATION_COLUMNS} FROM conversations WHERE id = ?1"),
        [id],
        |r| conversation_row(c, r),
    )
    .optional()?
    .ok_or_else(|| StoreError::not_found("conversation"))
}

pub fn insert_conversation(
    tx: &Transaction<'_>,
    conv: &Conversation,
    extra: Option<&Value>,
) -> R<()> {
    let (source, imported, imported_at) = match &conv.imported_from {
        Some(i) => (
            Some(i.source.clone()),
            Some(i.id.clone()),
            Some(i.imported_at),
        ),
        None => (None, None, None),
    };
    tx.execute(
        &format!("INSERT INTO conversations ({CONVERSATION_COLUMNS}, extra) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)"),
        params![
            conv.id, conv.title, conv.created_at, conv.updated_at, conv.pinned as i64, conv.archived as i64, conv.folder_id,
            conv.project, conv.model, conv.reasoning, conv.current_message_id, conv.last_read_at, source, imported, imported_at,
            conv.personal_memory as i64, conv.system_prompt, params_text(&conv.params), variables_text(&conv.variables),
            extra.map(|v| v.to_string())
        ],
    )?;
    Ok(())
}

pub fn save_conversation(tx: &Transaction<'_>, conv: &Conversation) -> R<()> {
    tx.execute(
        "UPDATE conversations SET title = ?2, updated_at = ?3, pinned = ?4, archived = ?5, folder_id = ?6, project = ?7, model = ?8, \
         reasoning = ?9, current_message_id = ?10, last_read_at = ?11, personal_memory = ?12, \
         system_prompt = ?13, params = ?14, variables = ?15 WHERE id = ?1",
        params![
            conv.id, conv.title, conv.updated_at, conv.pinned as i64, conv.archived as i64, conv.folder_id, conv.project, conv.model,
            conv.reasoning, conv.current_message_id, conv.last_read_at, conv.personal_memory as i64, conv.system_prompt,
            params_text(&conv.params), variables_text(&conv.variables)
        ],
    )?;
    Ok(())
}

/// A chat's variables as stored: NULL when none is set.
fn variables_text(v: &serde_json::Map<String, Value>) -> Option<String> {
    (!v.is_empty()).then(|| Value::Object(v.clone()).to_string())
}

/// A chat's parameters as stored: NULL when none is set.
fn params_text(p: &crate::model::ChatParams) -> Option<String> {
    (!p.is_empty()).then(|| serde_json::to_string(p).unwrap_or_default())
}

pub const MESSAGE_COLUMNS: &str =
    "id, conversation_id, parent_id, role, status, created_at, updated_at, model, parts, attachments, usage, error, client_message_id, feedback, refs, skills, reasoning";

pub fn message_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<R<Message>> {
    let role: String = r.get(3)?;
    let status: String = r.get(4)?;
    let parts: String = r.get(8)?;
    let attachments: String = r.get(9)?;
    let usage: Option<String> = r.get(10)?;
    let feedback: Option<String> = r.get(13)?;
    let refs: Option<String> = r.get(14)?;
    let skills: Option<String> = r.get(15)?;
    let reasoning: Option<String> = r.get(16)?;
    let build = || -> R<Message> {
        Ok(Message {
            id: r.get(0)?,
            conversation_id: r.get(1)?,
            parent_id: r.get(2)?,
            role: enum_of(&role)?,
            status: enum_of(&status)?,
            created_at: r.get(5)?,
            updated_at: r.get(6)?,
            model: r.get(7)?,
            parts: serde_json::from_str(&parts)?,
            attachments: serde_json::from_str(&attachments)?,
            usage: usage.as_deref().map(serde_json::from_str).transpose()?,
            error: r.get(11)?,
            client_message_id: r.get(12)?,
            feedback: feedback.as_deref().map(serde_json::from_str).transpose()?,
            references: refs.as_deref().map(serde_json::from_str).transpose()?.unwrap_or_default(),
            skills: skills.as_deref().map(serde_json::from_str).transpose()?.unwrap_or_default(),
            reasoning: reasoning.as_deref().map(serde_json::from_str).transpose()?,
        })
    };
    Ok(build())
}

pub fn get_message(c: &Connection, id: &str) -> R<Message> {
    c.query_row(
        &format!("SELECT {MESSAGE_COLUMNS} FROM messages WHERE id = ?1"),
        [id],
        message_row,
    )
    .optional()?
    .ok_or_else(|| StoreError::not_found("message"))?
}

pub fn messages_of(c: &Connection, conversation: &str) -> R<Vec<Message>> {
    let mut stmt = c.prepare(&format!("SELECT {MESSAGE_COLUMNS} FROM messages WHERE conversation_id = ?1 ORDER BY created_at, rowid"))?;
    let rows = stmt.query_map([conversation], message_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row??);
    }
    Ok(out)
}

pub fn insert_message(tx: &Transaction<'_>, m: &Message) -> R<()> {
    tx.execute(
        &format!("INSERT INTO messages ({MESSAGE_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)"),
        params![
            m.id, m.conversation_id, m.parent_id, enum_text(&m.role), enum_text(&m.status), m.created_at, m.updated_at, m.model,
            serde_json::to_string(&m.parts)?, serde_json::to_string(&m.attachments)?,
            m.usage.as_ref().map(serde_json::to_string).transpose()?, m.error, m.client_message_id,
            m.feedback.as_ref().map(serde_json::to_string).transpose()?,
            (!m.references.is_empty()).then(|| serde_json::to_string(&m.references)).transpose()?,
            (!m.skills.is_empty()).then(|| serde_json::to_string(&m.skills)).transpose()?,
            m.reasoning.as_ref().map(serde_json::to_string).transpose()?
        ],
    )?;
    index_message(tx, m)?;
    Ok(())
}

pub fn set_message_extra(tx: &Transaction<'_>, id: &str, extra: &Value) -> R<()> {
    tx.execute(
        "UPDATE messages SET extra = ?2 WHERE id = ?1",
        params![id, extra.to_string()],
    )?;
    Ok(())
}

pub fn message_extra(c: &Connection, id: &str) -> R<Option<Value>> {
    let text: Option<String> = c
        .query_row("SELECT extra FROM messages WHERE id = ?1", [id], |r| {
            r.get::<_, Option<String>>(0)
        })
        .optional()?
        .flatten();
    Ok(text.as_deref().map(serde_json::from_str).transpose()?)
}

/// The rating alone: a turn's saves never touch it.
pub fn set_feedback(tx: &Transaction<'_>, id: &str, feedback: Option<&Feedback>) -> R<()> {
    tx.execute(
        "UPDATE messages SET feedback = ?2 WHERE id = ?1",
        params![id, feedback.map(serde_json::to_string).transpose()?],
    )?;
    Ok(())
}

pub fn save_message(tx: &Transaction<'_>, m: &Message) -> R<()> {
    tx.execute(
        "UPDATE messages SET status = ?2, updated_at = ?3, model = ?4, parts = ?5, attachments = ?6, usage = ?7, error = ?8, reasoning = ?9 WHERE id = ?1",
        params![
            m.id, enum_text(&m.status), m.updated_at, m.model, serde_json::to_string(&m.parts)?, serde_json::to_string(&m.attachments)?,
            m.usage.as_ref().map(serde_json::to_string).transpose()?, m.error, m.reasoning.as_ref().map(serde_json::to_string).transpose()?
        ],
    )?;
    Ok(())
}

/// The search index holds a message's final text (written when it is created or finishes).
pub fn index_message(tx: &Transaction<'_>, m: &Message) -> R<()> {
    tx.execute("DELETE FROM message_text WHERE message_id = ?1", [&m.id])?;
    let text = m.text();
    if !text.trim().is_empty() {
        tx.execute(
            "INSERT INTO message_text (text, conversation_id, message_id) VALUES (?1, ?2, ?3)",
            params![text, m.conversation_id, m.id],
        )?;
    }
    Ok(())
}

pub const ATTACHMENT_COLUMNS: &str =
    "id, name, media_type, size, sha256, created_at, source, conversation_id, message_id, project_path, url, text_status";

pub fn attachment_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<R<Attachment>> {
    let source: String = r.get(6)?;
    let status: String = r.get(11)?;
    let build = || -> R<Attachment> {
        Ok(Attachment {
            id: r.get(0)?,
            name: r.get(1)?,
            media_type: r.get(2)?,
            size: r.get(3)?,
            sha256: r.get(4)?,
            created_at: r.get(5)?,
            source: enum_of(&source)?,
            conversation_id: r.get(7)?,
            message_id: r.get(8)?,
            project_path: r.get(9)?,
            url: r.get(10)?,
            text_status: enum_of(&status)?,
        })
    };
    Ok(build())
}

pub fn get_attachment(c: &Connection, id: &str) -> R<Attachment> {
    c.query_row(
        &format!("SELECT {ATTACHMENT_COLUMNS} FROM attachments WHERE id = ?1"),
        [id],
        attachment_row,
    )
    .optional()?
    .ok_or_else(|| StoreError::not_found("attachment"))?
}

pub fn insert_attachment(
    tx: &Transaction<'_>,
    a: &Attachment,
    client_request_id: Option<&str>,
    imported_id: Option<&str>,
) -> R<()> {
    tx.execute(
        &format!("INSERT INTO attachments ({ATTACHMENT_COLUMNS}, client_request_id, imported_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)"),
        params![
            a.id, a.name, a.media_type, a.size, a.sha256, a.created_at, enum_text(&a.source), a.conversation_id, a.message_id,
            a.project_path, a.url, enum_text(&a.text_status), client_request_id, imported_id
        ],
    )?;
    Ok(())
}

pub fn attachment_ref(a: &Attachment) -> AttachmentRef {
    AttachmentRef {
        attachment_id: a.id.clone(),
        name: a.name.clone(),
        media_type: a.media_type.clone(),
        size: a.size,
    }
}

pub fn get_job(c: &Connection, id: &str) -> R<Job> {
    let data: String = c
        .query_row("SELECT data FROM jobs WHERE id = ?1", [id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| StoreError::not_found("job"))?;
    with_request(c, serde_json::from_str(&data)?)
}

/// The text of the question `answer` (an assistant message) answers, cut at [`REQUEST_CHARS`].
pub fn request_of(c: &Connection, answer: &str) -> R<Option<String>> {
    let parts: Option<String> = c
        .query_row(
            "SELECT q.parts FROM messages a JOIN messages q ON q.id = a.parent_id WHERE a.id = ?1",
            [answer],
            |r| r.get(0),
        )
        .optional()?;
    let Some(parts) = parts else { return Ok(None) };
    let parts: Vec<Part> = serde_json::from_str(&parts)?;
    let text = parts
        .iter()
        .filter_map(|p| match p {
            Part::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    Ok(Some(match text.char_indices().nth(REQUEST_CHARS) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }))
}

/// `job` with its request, read from its question when it was saved without one (before 1.10.0).
fn with_request(c: &Connection, mut job: Job) -> R<Job> {
    if job.request.is_none() {
        job.request = request_of(c, &job.message_id)?;
    }
    Ok(job)
}

/// The answers under way, oldest first.
pub fn running_turns(c: &Connection) -> R<Vec<RunningTurn>> {
    let mut stmt = c.prepare(
        "SELECT conversation_id, id, status, created_at, model FROM messages \
         WHERE role = 'assistant' AND status IN ('queued', 'running') ORDER BY created_at",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, Option<String>>(4)?))
    })?;
    let mut turns = Vec::new();
    for row in rows {
        let (conversation_id, message_id, status, created_at, model) = row?;
        let status = if status == "queued" { MessageStatus::Queued } else { MessageStatus::Running };
        turns.push(RunningTurn { conversation_id, message_id, status, created_at, model });
    }
    Ok(turns)
}

pub fn save_job(tx: &Transaction<'_>, job: &Job) -> R<()> {
    tx.execute(
        "INSERT INTO jobs (id, conversation_id, status, started_at, data) VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT (id) DO UPDATE SET status = excluded.status, data = excluded.data",
        params![job.id, job.conversation_id, enum_text(&job.status), job.started_at, serde_json::to_string(job)?],
    )?;
    Ok(())
}

pub fn jobs_where(c: &Connection, conversation: Option<&str>, running: bool) -> R<Vec<Job>> {
    let mut sql = String::from("SELECT data FROM jobs WHERE 1 = 1");
    if conversation.is_some() {
        sql.push_str(" AND conversation_id = ?1");
    }
    if running {
        sql.push_str(" AND status IN ('running', 'stopping')");
    }
    sql.push_str(" ORDER BY started_at");
    let mut stmt = c.prepare(&sql)?;
    let map = |r: &rusqlite::Row<'_>| r.get::<_, String>(0);
    let rows: Vec<String> = match conversation {
        Some(id) => stmt.query_map([id], map)?.collect::<Result<_, _>>()?,
        None => stmt.query_map([], map)?.collect::<Result<_, _>>()?,
    };
    rows.iter().map(|d| with_request(c, serde_json::from_str(d)?)).collect()
}

pub fn get_approval(c: &Connection, id: &str) -> R<Approval> {
    let data: String = c
        .query_row("SELECT data FROM approvals WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?
        .ok_or_else(|| StoreError::not_found("approval"))?;
    Ok(serde_json::from_str(&data)?)
}

pub fn save_approval(tx: &Transaction<'_>, a: &Approval, answer_id: Option<&str>) -> R<()> {
    tx.execute(
        "INSERT INTO approvals (id, conversation_id, status, data, answer_id) VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT (id) DO UPDATE SET status = excluded.status, data = excluded.data, answer_id = COALESCE(excluded.answer_id, answer_id)",
        params![a.id, a.conversation_id, enum_text(&a.status), serde_json::to_string(a)?, answer_id],
    )?;
    Ok(())
}

pub fn approvals_where(
    c: &Connection,
    conversation: Option<&str>,
    pending_only: bool,
) -> R<Vec<Approval>> {
    approvals_with(c, conversation, pending_only.then_some("pending"))
}

/// The approvals of `conversation` (all when None) whose status is `status` (any when None),
/// oldest first.
pub fn approvals_with(
    c: &Connection,
    conversation: Option<&str>,
    status: Option<&str>,
) -> R<Vec<Approval>> {
    let mut stmt = c.prepare("SELECT data FROM approvals WHERE (?1 IS NULL OR conversation_id = ?1) AND (?2 IS NULL OR status = ?2) ORDER BY rowid")?;
    let rows: Vec<String> = stmt
        .query_map(rusqlite::params![conversation, status], |r| r.get::<_, String>(0))?
        .collect::<Result<_, _>>()?;
    rows.iter().map(|d| Ok(serde_json::from_str(d)?)).collect()
}

pub fn folder_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Folder> {
    Ok(Folder {
        id: r.get(0)?,
        name: r.get(1)?,
        parent_id: r.get(2)?,
        created_at: r.get(3)?,
        updated_at: r.get(4)?,
        expanded: r.get::<_, i64>(5)? != 0,
    })
}

pub fn folders(c: &Connection) -> R<Vec<Folder>> {
    let mut stmt = c.prepare(
        "SELECT id, name, parent_id, created_at, updated_at, expanded FROM folders ORDER BY name",
    )?;
    let rows = stmt.query_map([], folder_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The Open WebUI folder the folder `id` was imported from; None when it was not imported or is not
/// there.
pub fn folder_imported_id(c: &Connection, id: &str) -> R<Option<String>> {
    Ok(c.query_row("SELECT imported_id FROM folders WHERE id = ?1", [id], |r| r.get::<_, Option<String>>(0)).optional()?.flatten())
}

pub fn save_folder(tx: &Transaction<'_>, f: &Folder, imported_id: Option<&str>) -> R<()> {
    tx.execute(
        "INSERT INTO folders (id, name, parent_id, created_at, updated_at, expanded, imported_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, parent_id = excluded.parent_id, updated_at = excluded.updated_at, expanded = excluded.expanded",
        params![f.id, f.name, f.parent_id, f.created_at, f.updated_at, f.expanded as i64, imported_id],
    )?;
    Ok(())
}

// ------------------------------------------------------------------------------------------------
// Idempotent commands (contract §4.1)

pub enum Replay {
    /// Not seen: do it.
    New,
    /// Seen with the same body: answer this.
    Same(Value),
    /// Seen with another body.
    Conflict,
}

pub fn replay(c: &Connection, key: &str, body: &[u8]) -> R<Replay> {
    let found: Option<(String, String)> = c
        .query_row(
            "SELECT body_sha256, response FROM commands WHERE key = ?1",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match found {
        None => Replay::New,
        Some((sha, response)) if sha == sha256_hex(body) => {
            Replay::Same(serde_json::from_str(&response)?)
        }
        Some(_) => Replay::Conflict,
    })
}

pub fn remember(tx: &Transaction<'_>, key: &str, body: &[u8], response: &Value) -> R<()> {
    tx.execute(
        "INSERT OR REPLACE INTO commands (key, body_sha256, response, at) VALUES (?1, ?2, ?3, ?4)",
        params![key, sha256_hex(body), response.to_string(), now_ms()],
    )?;
    Ok(())
}

// ------------------------------------------------------------------------------------------------
// Settings

pub fn default_settings() -> Settings {
    Settings {
        language: "en".into(),
        appearance: "system".into(),
        reasoning_default: None,
        tool_calls: "technical".into(),
        avatar: None,
        voice: VoiceSettings {
            enabled: true,
            voice: None,
            interruption: true,
        },
        web_search_default: true,
        person: Person::default(),
        onboarding_seen: false,
        system_prompt: None,
        params: Default::default(),
        variables: Default::default(),
    }
}

pub fn settings(c: &Connection) -> R<Settings> {
    let saved: Option<String> = c
        .query_row(
            "SELECT value FROM settings WHERE key = 'settings'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let mut s: Settings = match saved {
        Some(text) => serde_json::from_str(&text)?,
        None => default_settings(),
    };
    // Web search is on unless the person turned it off (as in 0.5, coordinator 2026-12-11): a store saved before
    // this default holds a `false` nobody chose, so only a choice the person made counts.
    if let Some(chosen) = web_search_chosen(c)? {
        s.web_search_default = chosen;
    } else {
        s.web_search_default = true;
    }
    Ok(s)
}

/// The person's own choice of web search by default, once they set it (`PATCH /settings`).
fn web_search_chosen(c: &Connection) -> R<Option<bool>> {
    let saved: Option<String> = c.query_row("SELECT value FROM settings WHERE key = 'web_search_chosen'", [], |r| r.get(0)).optional()?;
    Ok(saved.map(|v| v == "true"))
}

/// Records the person's choice of web search by default.
pub fn save_web_search_chosen(tx: &Transaction<'_>, on: bool) -> R<()> {
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('web_search_chosen', ?1)", [if on { "true" } else { "false" }])?;
    Ok(())
}

/// The preferences (1.21.0), today's defaults for a key never saved.
pub fn preferences(c: &Connection) -> R<Preferences> {
    let saved: Option<String> = c.query_row("SELECT value FROM settings WHERE key = 'preferences'", [], |r| r.get(0)).optional()?;
    Ok(match saved {
        Some(text) => serde_json::from_str(&text)?,
        None => Preferences::default(),
    })
}

pub fn save_preferences(tx: &Transaction<'_>, p: &Preferences) -> R<()> {
    tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('preferences', ?1)", [serde_json::to_string(p)?])?;
    Ok(())
}

pub fn save_settings(tx: &Transaction<'_>, s: &Settings) -> R<()> {
    tx.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('settings', ?1)",
        [serde_json::to_string(s)?],
    )?;
    Ok(())
}
