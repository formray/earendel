//! Search in the person's past chats and jobs, without a model (Hermes study §3, point 5).
//!
//! An SQLite FTS5 index (BM25 ranking) in its own file, `session-index.sqlite3` (0600). It holds
//! a copy of the text it searches and nothing else; deleting it loses nothing, the next search
//! rebuilds it. Its sources are only read:
//! - Open WebUI's `webui.db`, opened read-only: the chats stay the person's data, written only
//!   by Open WebUI;
//! - the new chat's store, `<support>/chat/chat.db`, opened read-only: its conversations are the
//!   person's of this Mac, each its branch shown, text only; an Open WebUI chat imported there and
//!   not changed since is one session for Arc (its copy in the new chat);
//! - the job journals, `Projects/<account>/progetto-*/.earendel/journal/<job_id>.jsonl`, with
//!   the job receipts (`.earendel-jobs`) naming the chat of each project.
//!
//! The index follows its sources incrementally: a chat is reread only when its `updated_at`
//! changed, a journal only when its size or modification time changed, and what disappeared
//! from a source leaves the index. Native project searches use a separate in-memory index
//! populated only from the conversations and exchanges authorized at the time of the request.
//!
//! Who reads it:
//! - Arc, through the `cerca_sessioni` tool of the host's MCP endpoint for the chat
//!   ([`MCP_PATH`], [`mcp`]): short results, a session in full only when asked for by id;
//! - the 0.5 app's sidebar, through `GET /earendel/sessions/search?q=` (task_loop/workspace.rs):
//!   Open WebUI's chats and the jobs, which it opens in Open WebUI ([`Listing::Sidebar`]).
//!
//! Routine sessions (chats a routine ran in, and their jobs) come after the person's own: their
//! repeated words would otherwise cover them.

use crate::language::{tr, trf};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, UNIX_EPOCH};

/// The host's MCP endpoint for the chat's session search.
pub const MCP_PATH: &str = "/earendel/mcp/sessions";
/// Open WebUI's id for it: the models' tool ids read `server:mcp:earendel-sessioni`.
pub const OPEN_WEBUI_ID: &str = "earendel-sessioni";
pub const TOOL: &str = "cerca_sessioni";
/// The same server's second tool: proposes an entry of the asker's Memoria (personal_memory.rs).
/// Open WebUI's own memory tools are off (live test final26: add_memory kept «uso Zed» where the
/// Memoria page never looks), so there is one memory, the one the person sees.
pub const MEMORY_TOOL: &str = "ricorda";
/// The index file's schema; another value rebuilds it from the sources (2: chats read from their
/// history, A-058, so indexes holding only first messages are made again once).
const SCHEMA: i64 = 2;
/// One message or journal part is indexed up to this many characters.
const PART_CHARS: usize = 20_000;
/// FTS rows read per search, before grouping them by session.
const SCAN_ROWS: i64 = 400;
/// Sessions a search gives Arc by default, and at most.
pub const DEFAULT_SESSIONS: usize = 3;
pub const MAX_SESSIONS: usize = 5;
/// Arc reads a snippet cut here, a session's message cut here, a whole session up to here.
const SNIPPET_CHARS: usize = 300;
const MESSAGE_CHARS: usize = 2000;
const SESSION_CHARS: usize = 12_000;
/// The sidebar's search route (`?q=`) and how many chats it gives.
pub const SIDEBAR_PATH: &str = "/earendel/sessions/search";
pub const SIDEBAR_SESSIONS: usize = 50;

/// Where the sources are.
#[derive(Debug, Clone)]
pub struct Sources {
    /// Open WebUI's database (absent with the Docker chat: then only jobs are searched).
    pub webui_db: PathBuf,
    /// The Projects folder (`EARENDEL_PROJECTS_DIR`): one folder per account.
    pub projects: PathBuf,
    /// The Memoria profiles (personal_memory::dir), written by [`MEMORY_TOOL`].
    pub memory: PathBuf,
    /// The new chat's store (`<support>/chat/chat.db`): its conversations are the person's of this Mac.
    pub chat_db: PathBuf,
    /// Whose the new chat's conversations are: None is the person of this Mac
    /// (`identity::local_id`, asked only when a search runs).
    pub chat_owner: Option<String>,
}

impl Sources {
    /// The app's: `EARENDEL_OPENWEBUI_DATA` (chat_server) and `EARENDEL_PROJECTS_DIR` (developer_sessions).
    pub fn from_env() -> Sources {
        #[cfg(test)]
        if let Some(sources) = TEST_SOURCES.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return sources;
        }
        let support = support_dir();
        let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        Sources {
            webui_db: var("EARENDEL_OPENWEBUI_DATA").unwrap_or_else(|| support.join("open-webui")).join("webui.db"),
            projects: var("EARENDEL_PROJECTS_DIR").unwrap_or_else(|| support.join("Projects")),
            memory: crate::personal_memory::dir(),
            chat_db: crate::chat_v1::data_dir().join("chat.db"),
            chat_owner: None,
        }
    }
}

/// Tests' sources for the host's routes (never the founder's folders).
#[cfg(test)]
pub(crate) static TEST_SOURCES: Mutex<Option<Sources>> = Mutex::new(None);

fn support_dir() -> PathBuf {
    crate::resident_model::io::support_dir()
}

/// The account folder of an Open WebUI user id, as the job records use (`sha256(id)[:24]`).
pub fn account_of(user: &str) -> String {
    pycompat::text::sha256_hex(user.as_bytes())[..24].to_string()
}

/// What one refresh read again.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Refreshed {
    pub chats: usize,
    pub jobs: usize,
    pub removed: usize,
}

/// One session a search found.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// `chat` or `job`.
    pub kind: String,
    /// The id to read it with: the chat's id, or the job's.
    pub id: String,
    pub chat_id: Option<String>,
    pub project: Option<String>,
    pub title: String,
    pub at: f64,
    pub routine: bool,
    pub archived: bool,
    /// Up to two, cut at [`SNIPPET_CHARS`]; the matched words are between `[` and `]`.
    pub snippets: Vec<String>,
    /// A conversation of the new chat (its store), not one of Open WebUI's.
    pub native: bool,
}

/// Which sessions a search lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listing {
    /// Arc's search: every session, an Open WebUI chat imported into the new chat once.
    Sessions,
    /// The 0.5 app's sidebar, which opens what it lists in Open WebUI: its chats and the jobs.
    Sidebar,
}

/// One session read whole: its parts in order, each cut at [`MESSAGE_CHARS`].
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub hit: Hit,
    pub parts: Vec<(String, String)>,
    /// Parts or characters were left out to stay within [`SESSION_CHARS`].
    pub cut: bool,
}

pub struct Index {
    db: Connection,
    /// The Open WebUI chats whose copy in the new chat is current (from the last refresh): Arc's
    /// search shows that copy only.
    covered: HashSet<String>,
}

impl Index {
    /// Open (or make) the index file. A file of another schema, or one SQLite cannot read, is
    /// made again: it holds nothing the sources do not.
    pub fn open(path: &Path) -> Result<Index, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        match Index::open_once(path) {
            Ok(index) => Ok(index),
            Err(_) => {
                for suffix in ["", "-wal", "-shm"] {
                    let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
                }
                Index::open_once(path)
            }
        }
    }

    fn open_once(path: &Path) -> Result<Index, String> {
        let fresh = !path.exists();
        let db = Connection::open(path).map_err(|e| e.to_string())?;
        if fresh {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
        }
        db.busy_timeout(Duration::from_secs(10)).map_err(|e| e.to_string())?;
        db.pragma_update(None, "journal_mode", "WAL").map_err(|e| e.to_string())?;
        db.pragma_update(None, "synchronous", "NORMAL").map_err(|e| e.to_string())?;
        Self::from_connection(db)
    }

    fn from_connection(db: Connection) -> Result<Index, String> {
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|e| e.to_string())?;
        if version != SCHEMA {
            db.execute_batch("DROP TABLE IF EXISTS parts_fts; DROP TABLE IF EXISTS parts; DROP TABLE IF EXISTS docs;").map_err(|e| e.to_string())?;
        }
        db.execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS docs(
                id INTEGER PRIMARY KEY, key TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, owner TEXT NOT NULL,
                ref TEXT NOT NULL, chat_id TEXT, project TEXT, title TEXT NOT NULL, at REAL NOT NULL,
                stamp TEXT NOT NULL, routine INTEGER NOT NULL DEFAULT 0, archived INTEGER NOT NULL DEFAULT 0);
             CREATE INDEX IF NOT EXISTS docs_owner ON docs(owner, kind);
             CREATE TABLE IF NOT EXISTS parts(id INTEGER PRIMARY KEY, doc INTEGER NOT NULL, seq INTEGER NOT NULL,
                role TEXT NOT NULL, body TEXT NOT NULL);
             CREATE INDEX IF NOT EXISTS parts_doc ON parts(doc, seq);
             CREATE VIRTUAL TABLE IF NOT EXISTS parts_fts USING fts5(body, content='parts', content_rowid='id',
                tokenize='unicode61 remove_diacritics 2');
             CREATE TRIGGER IF NOT EXISTS parts_ai AFTER INSERT ON parts BEGIN
                INSERT INTO parts_fts(rowid, body) VALUES (new.id, new.body); END;
             CREATE TRIGGER IF NOT EXISTS parts_ad AFTER DELETE ON parts BEGIN
                INSERT INTO parts_fts(parts_fts, rowid, body) VALUES ('delete', old.id, old.body); END;
             PRAGMA user_version = {SCHEMA};"
        ))
        .map_err(|e| e.to_string())?;
        Ok(Index { db, covered: HashSet::new() })
    }

    /// Bring `user`'s sessions up to date with the sources: only what changed is read again.
    pub fn refresh(&mut self, sources: &Sources, user: &str) -> Result<Refreshed, String> {
        let account = sources.projects.join(account_of(user));
        let routine_chats: HashSet<String> = crate::routines::service::chat_projects(&account).keys().cloned().collect();
        let mut done = Refreshed::default();
        let tx = self.db.transaction().map_err(|e| e.to_string())?;
        let known = known_docs(&tx, user)?;
        let mut seen: HashSet<String> = HashSet::new();
        // The new chat's conversations are the person's of this Mac (its owner asked only when
        // there is a store to read).
        let (mut imported, mut covered) = (HashMap::new(), HashSet::new());
        if sources.chat_db.is_file() && sources.chat_owner.clone().unwrap_or_else(crate::task_loop::identity::local_id) == user {
            match open_native(&sources.chat_db) {
                Ok(native) => imported = refresh_native(&tx, &native, user, &known, &routine_chats, &mut seen, &mut done, None)?,
                Err(error) => {
                    // Unreadable now (not gone): its conversations stay found as they were.
                    eprintln!("[earendel-host] session search: the chat's store: {error}");
                    seen.extend(known.keys().filter(|k| k.starts_with(NATIVE_KEY)).cloned());
                }
            }
        }
        if let Some(chats) = open_chats(&sources.webui_db)? {
            refresh_chats(&tx, &chats, user, &known, &routine_chats, &imported, &mut covered, &mut seen, &mut done)?;
        } else {
            // No chat database (the Docker chat): its chats are not searched, and none is removed.
            seen.extend(known.keys().filter(|k| k.starts_with("chat:")).cloned());
        }
        refresh_jobs(&tx, &account, user, &known, &routine_chats, &mut seen, &mut done)?;
        for (key, (doc, _)) in &known {
            if !seen.contains(key) {
                drop_doc(&tx, *doc)?;
                done.removed += 1;
            }
        }
        // A routine made after a session was indexed demotes it now.
        tx.execute(
            "UPDATE docs SET routine = 0 WHERE owner = ?1 AND routine = 1 AND (chat_id IS NULL OR chat_id NOT IN (SELECT value FROM json_each(?2)))",
            params![user, json!(routine_chats.iter().collect::<Vec<_>>()).to_string()],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE docs SET routine = 1 WHERE owner = ?1 AND routine = 0 AND chat_id IN (SELECT value FROM json_each(?2))",
            params![user, json!(routine_chats.iter().collect::<Vec<_>>()).to_string()],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        self.covered = covered;
        Ok(done)
    }

    /// `user`'s sessions matching `query`, best first and routines last. Every word must be in
    /// one message or journal part; with `loose`, sessions with only some of the words follow.
    /// `exclude` leaves out one chat (the conversation that asks).
    pub fn search(&self, user: &str, query: &str, limit: usize, loose: bool, exclude: Option<&str>) -> Result<Vec<Hit>, String> {
        self.search_in(user, query, limit, loose, exclude, Listing::Sessions)
    }

    /// [`Index::search`] for one listing.
    pub fn search_in(&self, user: &str, query: &str, limit: usize, loose: bool, exclude: Option<&str>, listing: Listing) -> Result<Vec<Hit>, String> {
        let words = words_of(query);
        if words.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let quoted: Vec<String> = words.iter().map(|w| format!("\"{w}\"*")).collect();
        let mut order: Vec<i64> = Vec::new();
        let mut snippets: HashMap<i64, Vec<String>> = HashMap::new();
        let mut expressions = vec![quoted.join(" AND ")];
        if loose && quoted.len() > 1 {
            expressions.push(quoted.join(" OR "));
        }
        for expression in expressions {
            self.matches(user, &expression, exclude, &mut order, &mut snippets)?;
            if order.len() >= limit * 4 {
                break;
            }
        }
        let mut hits = Vec::new();
        let mut lookup = self.hit_lookup()?;
        for doc in order {
            if let Some(mut hit) = Self::hit(&mut lookup, doc)? {
                let shown = match listing {
                    Listing::Sessions => hit.native || hit.kind != "chat" || !self.covered.contains(&hit.id),
                    Listing::Sidebar => !hit.native,
                };
                if !shown {
                    continue;
                }
                hit.snippets = snippets.remove(&doc).unwrap_or_default();
                hits.push(hit);
            }
        }
        // Stable: the order of relevance stays within each group.
        hits.sort_by_key(|h| h.routine);
        hits.truncate(limit);
        Ok(hits)
    }

    fn matches(&self, user: &str, expression: &str, exclude: Option<&str>, order: &mut Vec<i64>, snippets: &mut HashMap<i64, Vec<String>>) -> Result<(), String> {
        // FTS5's rank is the same unweighted BM25. Let FTS5 supply that order so the joins
        // stop at the limit. On shared indexes the owner filter can discard most matches,
        // so score only the eligible rows there. Both range checks use docs_owner.
        let shared: bool = self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM docs WHERE owner < ?1) OR EXISTS(SELECT 1 FROM docs WHERE owner > ?1)",
            [user], |r| r.get(0),
        ).map_err(|e| e.to_string())?;
        let score = if shared { "bm25(parts_fts)" } else { "parts_fts.rank" };
        let mut statement = self
            .db
            .prepare(&format!(
                "SELECT p.doc, snippet(parts_fts, 0, '[', ']', '…', 24) FROM parts_fts
                 JOIN parts p ON p.id = parts_fts.rowid JOIN docs d ON d.id = p.doc
                 WHERE parts_fts MATCH ?1 AND d.owner = ?2 AND (?3 IS NULL OR d.chat_id IS NOT ?3 OR d.kind != 'chat')
                 ORDER BY {score} LIMIT ?4",
            ))
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map(params![expression, user, exclude, SCAN_ROWS], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (doc, snippet) = row.map_err(|e| e.to_string())?;
            if !order.contains(&doc) {
                order.push(doc);
            }
            let kept = snippets.entry(doc).or_default();
            let snippet = cut(&one_line(&snippet), SNIPPET_CHARS);
            if kept.len() < 2 && !kept.contains(&snippet) {
                kept.push(snippet);
            }
        }
        Ok(())
    }

    /// Prepare the metadata lookup once for the whole result set.
    fn hit_lookup(&self) -> Result<rusqlite::Statement<'_>, String> {
        self.db
            .prepare("SELECT kind, ref, chat_id, project, title, at, routine, archived, key FROM docs WHERE id = ?1")
            .map_err(|e| e.to_string())
    }

    fn hit(statement: &mut rusqlite::Statement<'_>, doc: i64) -> Result<Option<Hit>, String> {
        statement
            .query_row([doc], |r| {
                Ok(Hit {
                    kind: r.get(0)?,
                    id: r.get(1)?,
                    chat_id: r.get(2)?,
                    project: r.get(3)?,
                    title: r.get(4)?,
                    at: r.get(5)?,
                    routine: r.get::<_, i64>(6)? != 0,
                    archived: r.get::<_, i64>(7)? != 0,
                    snippets: Vec::new(),
                    native: r.get::<_, String>(8)?.starts_with(NATIVE_KEY),
                })
            })
            .optional()
            .map_err(|e| e.to_string())
    }

    /// One of `user`'s sessions read whole, by its chat id or job id.
    pub fn session(&self, user: &str, id: &str) -> Result<Option<Session>, String> {
        let doc: Option<i64> = self
            .db
            .query_row("SELECT id FROM docs WHERE owner = ?1 AND ref = ?2 ORDER BY kind = 'job' LIMIT 1", params![user, id], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        let Some(doc) = doc else { return Ok(None) };
        let Some(hit) = Self::hit(&mut self.hit_lookup()?, doc)? else { return Ok(None) };
        let mut statement = self.db.prepare("SELECT role, body FROM parts WHERE doc = ?1 AND role != 'titolo' ORDER BY seq").map_err(|e| e.to_string())?;
        let rows = statement.query_map([doc], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|e| e.to_string())?;
        let (mut parts, mut used, mut cut_any) = (Vec::new(), 0usize, false);
        for row in rows {
            let (role, body) = row.map_err(|e| e.to_string())?;
            let shown = cut(&body, MESSAGE_CHARS);
            cut_any |= shown.chars().count() < body.chars().count();
            let size = shown.chars().count();
            if used + size > SESSION_CHARS {
                cut_any = true;
                break;
            }
            used += size;
            parts.push((role, shown));
        }
        Ok(Some(Session { hit, parts, cut: cut_any }))
    }

    /// Sessions indexed for `user` (tests and diagnostics).
    pub fn count(&self, user: &str) -> Result<i64, String> {
        self.db.query_row("SELECT count(*) FROM docs WHERE owner = ?1", [user], |r| r.get(0)).map_err(|e| e.to_string())
    }
}

/// key → (doc id, stamp) of `user`'s indexed sessions.
fn known_docs(db: &Connection, user: &str) -> Result<HashMap<String, (i64, String)>, String> {
    let mut statement = db.prepare("SELECT key, id, stamp FROM docs WHERE owner = ?1").map_err(|e| e.to_string())?;
    let rows = statement.query_map([user], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))).map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

fn drop_doc(db: &Connection, doc: i64) -> Result<(), String> {
    db.execute("DELETE FROM parts WHERE doc = ?1", [doc]).map_err(|e| e.to_string())?;
    db.execute("DELETE FROM docs WHERE id = ?1", [doc]).map_err(|e| e.to_string())?;
    Ok(())
}

struct Doc<'a> {
    key: &'a str,
    kind: &'a str,
    owner: &'a str,
    reference: &'a str,
    chat_id: Option<&'a str>,
    project: Option<&'a str>,
    title: &'a str,
    at: f64,
    stamp: &'a str,
    routine: bool,
    archived: bool,
}

/// Replace a session's row and parts (the title is part 0, so a title alone is found too).
fn put_doc(db: &Connection, old: Option<i64>, doc: &Doc, parts: &[(String, String)]) -> Result<(), String> {
    if let Some(old) = old {
        drop_doc(db, old)?;
    }
    db.execute(
        "INSERT INTO docs(key, kind, owner, ref, chat_id, project, title, at, stamp, routine, archived) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![doc.key, doc.kind, doc.owner, doc.reference, doc.chat_id, doc.project, doc.title, doc.at, doc.stamp, doc.routine, doc.archived],
    )
    .map_err(|e| e.to_string())?;
    let id = db.last_insert_rowid();
    let mut insert = db.prepare("INSERT INTO parts(doc, seq, role, body) VALUES (?1, ?2, ?3, ?4)").map_err(|e| e.to_string())?;
    insert.execute(params![id, 0, "titolo", doc.title]).map_err(|e| e.to_string())?;
    for (seq, (role, body)) in parts.iter().enumerate() {
        insert.execute(params![id, seq as i64 + 1, role, cut(body, PART_CHARS)]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// -- chats -------------------------------------------------------------------------------------

/// Open WebUI's database, read-only; `None` when there is none or it has no chat table.
fn open_chats(path: &Path) -> Result<Option<Connection>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| e.to_string())?;
    db.busy_timeout(Duration::from_secs(5)).map_err(|e| e.to_string())?;
    let columns: Vec<String> = db
        .prepare("SELECT name FROM pragma_table_info('chat')")
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
        .map_err(|e| e.to_string())?;
    let has = |c: &str| columns.iter().any(|n| n == c);
    Ok(["id", "user_id", "title", "updated_at", "chat", "archived"].iter().all(|c| has(c)).then_some(db))
}

/// The key prefix of the new chat's conversations (`chat:` is Open WebUI's).
const NATIVE_KEY: &str = "conv:";

fn open_native(path: &Path) -> Result<Connection, String> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| e.to_string())?;
    db.busy_timeout(Duration::from_secs(5)).map_err(|e| e.to_string())?;
    Ok(db)
}

/// The new chat's conversations (its store, only read). Returns the Open WebUI chats imported into
/// it, with when their copy here last changed (ms), so an imported chat is one session.
#[allow(clippy::too_many_arguments)]
fn refresh_native(
    tx: &Connection,
    native: &Connection,
    user: &str,
    known: &HashMap<String, (i64, String)>,
    routines: &HashSet<String>,
    seen: &mut HashSet<String>,
    done: &mut Refreshed,
    scope: Option<&ProjectSearch<'_>>,
) -> Result<HashMap<String, i64>, String> {
    let mut list = native
        .prepare("SELECT id, title, updated_at, archived, current_message_id, imported_source, imported_id
                  FROM conversations WHERE ?1 IS NULL OR
                  (project=?1 AND personal_memory=1 AND id!=?2 AND (?3 IS NULL OR id=?3))")
        .map_err(|e| e.to_string())?;
    type Row = (String, String, i64, bool, Option<String>, Option<String>, Option<String>);
    let rows: Vec<Row> = list
        .query_map(params![scope.map(|s| s.project), scope.map(|s| s.asker), scope.and_then(|s| s.session)],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    let mut read = native
        .prepare("SELECT id, parent_id, role, parts FROM messages WHERE conversation_id = ?1 ORDER BY created_at, rowid")
        .map_err(|e| e.to_string())?;
    let mut imported = HashMap::new();
    let hidden = scope.map(|s| s.hidden_questions(native)).transpose().map_err(|e| e.to_string())?.unwrap_or_default();
    for (id, mut title, updated, archived, current, source, source_id) in rows {
        if scope.is_some_and(|s| !s.enabled(&id, source_id.as_deref())) {
            continue;
        }
        if let (Some(earendel_chat::import::SOURCE), Some(source_id)) = (source.as_deref(), source_id) {
            imported.insert(source_id, updated);
        }
        let key = format!("{NATIVE_KEY}{id}");
        seen.insert(key.clone());
        // A new message or another branch shown changes the conversation's time or its current message.
        let stamp = format!("{updated}:{}", current.as_deref().unwrap_or(""));
        let old = known.get(&key);
        if old.is_some_and(|(_, s)| *s == stamp) {
            continue;
        }
        let mut messages: Vec<(String, Option<String>, String, String)> = read
            .query_map([&id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        if scope.is_some() && current.as_ref().is_none_or(|head| !messages.iter().any(|m| &m.0 == head)) {
            continue; // Do not fall back to reading every branch.
        }
        if let Some(questions) = hidden.get(&id) {
            // Auto-titles can quote a private exchange. Preserve the parent links
            // so that unrelated messages on the displayed branch remain available.
            title.clear();
            for (mid, parent, role, body) in &mut messages {
                if questions.contains(mid.as_str()) || (role.as_str() == "assistant" && parent.as_ref().is_some_and(|p| questions.contains(p))) {
                    body.clear();
                }
            }
        }
        let parts = native_parts(&messages, current.as_deref());
        if scope.is_some() && parts.is_empty() {
            continue;
        }
        let title = Some(one_line(&title)).filter(|t| !t.is_empty()).unwrap_or_else(|| "Sessione senza titolo".into());
        let doc = Doc {
            key: &key,
            kind: "chat",
            owner: user,
            reference: &id,
            chat_id: Some(&id),
            project: None,
            title: &title,
            at: updated as f64 / 1000.0,
            stamp: &stamp,
            routine: routines.contains(&id),
            archived,
        };
        put_doc(tx, old.map(|(d, _)| *d), &doc, &parts)?;
        done.chats += 1;
    }
    Ok(imported)
}

/// A native conversation's messages as (role, text): the branch shown, from `current` up its
/// parents (without one, every message by time); only the text parts, never reasoning or tools.
fn native_parts(messages: &[(String, Option<String>, String, String)], current: Option<&str>) -> Vec<(String, String)> {
    let by_id: HashMap<&str, &(String, Option<String>, String, String)> = messages.iter().map(|m| (m.0.as_str(), m)).collect();
    let mut branch = Vec::new();
    let mut id = current;
    while let Some(message) = id.and_then(|i| by_id.get(i)) {
        if branch.len() >= messages.len() {
            break; // a parent loop
        }
        branch.push(*message);
        id = message.1.as_deref();
    }
    branch.reverse();
    if branch.is_empty() {
        branch = messages.iter().collect();
    }
    let mut parts = Vec::new();
    for (_, _, role, body) in branch {
        let role = match role.as_str() {
            "user" => "persona",
            "assistant" => "arc",
            _ => continue,
        };
        let items: Vec<Value> = serde_json::from_str(body).unwrap_or_default();
        let text = items.iter().filter(|p| p["type"] == "text").filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n");
        let text = text.trim();
        if !text.is_empty() {
            parts.push((role.to_string(), text.to_string()));
        }
    }
    parts
}

#[allow(clippy::too_many_arguments)]
fn refresh_chats(
    tx: &Connection,
    chats: &Connection,
    user: &str,
    known: &HashMap<String, (i64, String)>,
    routines: &HashSet<String>,
    imported: &HashMap<String, i64>,
    covered: &mut HashSet<String>,
    seen: &mut HashSet<String>,
    done: &mut Refreshed,
) -> Result<(), String> {
    // Only ids and times: the user_id/updated_at index answers it without reading a chat.
    let mut list = chats.prepare("SELECT id, updated_at FROM chat WHERE user_id = ?1").map_err(|e| e.to_string())?;
    let current: Vec<(String, i64)> = list
        .query_map([user], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0))))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    let mut read = chats.prepare("SELECT title, chat, archived FROM chat WHERE id = ?1").map_err(|e| e.to_string())?;
    for (id, updated) in current {
        // Imported into the new chat and not changed here since: Arc's search shows its copy there.
        if imported.get(&id).is_some_and(|there| *there >= earendel_chat::import::millis(updated)) {
            covered.insert(id.clone());
        }
        let key = format!("chat:{id}");
        seen.insert(key.clone());
        let stamp = updated.to_string();
        let old = known.get(&key);
        if old.is_some_and(|(_, s)| *s == stamp) {
            continue;
        }
        let row: Option<(Option<String>, Option<String>, Option<bool>)> =
            read.query_row([&id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().map_err(|e| e.to_string())?;
        let Some((title, body, archived)) = row else { continue };
        let parts = chat_parts(body.as_deref().unwrap_or(""));
        let title = title.map(|t| one_line(&t)).filter(|t| !t.is_empty()).unwrap_or_else(|| "Sessione senza titolo".into());
        // Open WebUI writes seconds (older versions nanoseconds).
        let at = if updated > 100_000_000_000 { updated as f64 / 1e9 } else { updated as f64 };
        let doc = Doc {
            key: &key,
            kind: "chat",
            owner: user,
            reference: &id,
            chat_id: Some(&id),
            project: None,
            title: &title,
            at,
            stamp: &stamp,
            routine: routines.contains(&id),
            archived: archived.unwrap_or(false),
        };
        put_doc(tx, old.map(|(d, _)| *d), &doc, &parts)?;
        done.chats += 1;
    }
    Ok(())
}

/// A chat's messages as (role, text): the history's visible branch, from `currentId` up its
/// `parentId`s (without one, all its messages by time); `chat.messages` only when there is no
/// history, because Open WebUI leaves it at the first message (A-058).
/// Reasoning and tool-call blocks (`<details>`) are left out.
pub fn chat_parts(body: &str) -> Vec<(String, String)> {
    let Ok(chat) = serde_json::from_str::<Value>(body) else { return Vec::new() };
    let mut messages: Vec<Value> = Vec::new();
    if let Some(map) = chat.pointer("/history/messages").and_then(Value::as_object).filter(|m| !m.is_empty()) {
        let mut id = chat.pointer("/history/currentId").and_then(Value::as_str);
        while let Some(message) = id.and_then(|i| map.get(i)) {
            if messages.len() > map.len() {
                break; // a parentId loop
            }
            messages.push(message.clone());
            id = message["parentId"].as_str();
        }
        messages.reverse();
        if messages.is_empty() || messages.len() > map.len() {
            messages = map.values().cloned().collect();
            messages.sort_by(|a, b| a["timestamp"].as_f64().unwrap_or(0.0).total_cmp(&b["timestamp"].as_f64().unwrap_or(0.0)));
        }
    } else {
        messages = chat.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    }
    let mut parts = Vec::new();
    for message in messages {
        let role = match message["role"].as_str() {
            Some("user") => "persona",
            Some("assistant") => "arc",
            _ => continue,
        };
        let text = match &message["content"] {
            Value::String(s) => s.clone(),
            Value::Array(items) => items.iter().filter_map(|i| i["text"].as_str()).collect::<Vec<_>>().join("\n"),
            _ => String::new(),
        };
        let text = without_details(&text);
        let text = text.trim();
        if !text.is_empty() {
            parts.push((role.to_string(), text.to_string()));
        }
    }
    parts
}

/// The text without its `<details …>…</details>` blocks (nested ones too).
fn without_details(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0usize;
    let mut rest = text;
    loop {
        let open = rest.find("<details");
        let close = rest.find("</details>");
        match (open, close) {
            (Some(o), c) if c.is_none_or(|c| o < c) => {
                if depth == 0 {
                    out.push_str(&rest[..o]);
                }
                depth += 1;
                rest = &rest[o + "<details".len()..];
            }
            (_, Some(c)) => {
                if depth == 0 {
                    out.push_str(&rest[..c]);
                }
                depth = depth.saturating_sub(1);
                rest = &rest[c + "</details>".len()..];
            }
            _ => {
                if depth == 0 {
                    out.push_str(rest);
                }
                return out;
            }
        }
    }
}

// -- jobs --------------------------------------------------------------------------------------

/// project folder name → the chat its newest receipt names.
fn project_chats(account: &Path) -> HashMap<String, String> {
    let mut newest: HashMap<String, (std::time::SystemTime, String)> = HashMap::new();
    let Ok(entries) = std::fs::read_dir(account.join(".earendel-jobs")) else { return HashMap::new() };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // Evidence files have a `-` in their name (workspace.rs: latest_receipts).
        if !name.ends_with(".json") || name.contains('-') {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() || meta.len() > 1024 * 1024 {
            continue;
        }
        let Some(receipt) = std::fs::read(entry.path()).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { continue };
        let (Some(project), Some(chat)) = (receipt["workspace_slug"].as_str(), receipt["chat_id"].as_str()) else { continue };
        let at = meta.modified().unwrap_or(UNIX_EPOCH);
        if newest.get(project).is_none_or(|(t, _)| *t < at) {
            newest.insert(project.to_string(), (at, chat.to_string()));
        }
    }
    newest.into_iter().map(|(p, (_, c))| (p, c)).collect()
}

fn project_ok(name: &str) -> bool {
    name.strip_prefix("progetto-").is_some_and(|h| h.len() == 12 && h.chars().all(|c| c.is_ascii_hexdigit()))
}

fn refresh_jobs(
    tx: &Connection,
    account: &Path,
    user: &str,
    known: &HashMap<String, (i64, String)>,
    routines: &HashSet<String>,
    seen: &mut HashSet<String>,
    done: &mut Refreshed,
) -> Result<(), String> {
    let Ok(projects) = std::fs::read_dir(account) else { return Ok(()) };
    let mut chats: Option<HashMap<String, String>> = None;
    for project in projects.flatten() {
        let name = project.file_name().to_string_lossy().into_owned();
        if !project_ok(&name) || !project.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(journals) = std::fs::read_dir(project.path().join(earendel_job::journal::DIR)) else { continue };
        for journal in journals.flatten() {
            let file = journal.file_name().to_string_lossy().into_owned();
            let Some(job_id) = file.strip_suffix(".jsonl") else { continue };
            let Ok(meta) = std::fs::symlink_metadata(journal.path()) else { continue };
            if !meta.is_file() {
                continue;
            }
            let key = format!("job:{name}/{job_id}");
            seen.insert(key.clone());
            let modified = meta.modified().unwrap_or(UNIX_EPOCH).duration_since(UNIX_EPOCH).unwrap_or_default();
            let stamp = format!("{}:{}", meta.len(), modified.as_nanos());
            let old = known.get(&key);
            if old.is_some_and(|(_, s)| *s == stamp) {
                continue;
            }
            let Ok(read) = earendel_job::journal::read(&journal.path()) else { continue };
            let (title, parts) = job_parts(&read.records);
            let chats = chats.get_or_insert_with(|| project_chats(account));
            let chat = chats.get(&name).map(String::as_str);
            let doc = Doc {
                key: &key,
                kind: "job",
                owner: user,
                reference: job_id,
                chat_id: chat,
                project: Some(&name),
                title: &title,
                at: modified.as_secs_f64(),
                stamp: &stamp,
                routine: chat.is_some_and(|c| routines.contains(c)),
                archived: false,
            };
            put_doc(tx, old.map(|(d, _)| *d), &doc, &parts)?;
            done.jobs += 1;
        }
    }
    Ok(())
}

/// A job's title (its request) and its searchable parts: the request, the plan, the commands,
/// the files changed, the checks and failed tool output, and how it ended.
pub fn job_parts(records: &[Value]) -> (String, Vec<(String, String)>) {
    let mut parts: Vec<(String, String)> = Vec::new();
    let mut title = String::new();
    let mut files: Vec<String> = Vec::new();
    let text = |v: &Value| match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    for record in records {
        match record["kind"].as_str().unwrap_or("") {
            "request" => {
                let request = text(&record["text"]);
                title = cut(&one_line(&request), 80);
                parts.push(("richiesta".into(), request));
            }
            "plan" => {
                let mut plan = text(&record["goal"]);
                if let Some(pieces) = record["parts"].as_array() {
                    for piece in pieces {
                        let piece = piece.get("goal").or_else(|| piece.get("name")).map(text).unwrap_or_else(|| text(piece));
                        plan.push_str(&format!("\n- {piece}"));
                    }
                }
                parts.push(("piano".into(), plan));
            }
            "command" => {
                let line = record.get("line").or_else(|| record.get("argv")).or_else(|| record.get("profile")).map(|v| match v {
                    Value::Array(items) => items.iter().map(text).collect::<Vec<_>>().join(" "),
                    other => text(other),
                });
                let exit = text(&record["exit_code"]);
                parts.push(("comando".into(), format!("$ {} (uscita {})", line.unwrap_or_default(), if exit.is_empty() { "?".into() } else { exit })));
            }
            "file" => {
                if let Some(path) = record["path"].as_str() {
                    if !files.iter().any(|f| f == path) {
                        files.push(path.to_string());
                    }
                }
            }
            "check" => {
                let reason = text(&record["reason"]);
                let ok = if record["ok"] == json!(true) { "riuscita" } else { "non riuscita" };
                parts.push(("verifica".into(), format!("{} {ok} {reason}", text(&record["stage"])).trim().to_string()));
            }
            "result" if record["ok"] == json!(false) => {
                let reason = text(&record["reason"]);
                let output = text(&record["summary"]["output"]);
                let failed = format!("{reason}\n{}", tail(&output, 1500));
                if !failed.trim().is_empty() {
                    parts.push(("errore".into(), failed.trim().to_string()));
                }
            }
            "end" => {
                parts.push(("esito".into(), format!("{} {}", text(&record["outcome"]), text(&record["reason"])).trim().to_string()));
            }
            _ => {}
        }
    }
    if !files.is_empty() {
        parts.push(("file".into(), files.join("\n")));
    }
    if title.is_empty() {
        title = crate::language::tr("Lavoro senza richiesta").into();
    }
    (title, parts)
}

// -- text --------------------------------------------------------------------------------------

/// The query's words (letters and digits), at most 12, as FTS5 prefix terms will read them.
pub fn words_of(query: &str) -> Vec<String> {
    let all: Vec<String> = query.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    let long: Vec<String> = all.iter().filter(|w| w.chars().count() >= 2).cloned().collect();
    let mut words = if long.is_empty() { all } else { long };
    words.dedup();
    words.truncate(12);
    words
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` cut to `chars` characters, with `…` when something was left out.
fn cut(text: &str, chars: usize) -> String {
    match text.char_indices().nth(chars) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

fn tail(text: &str, chars: usize) -> String {
    let count = text.chars().count();
    if count <= chars {
        return text.to_string();
    }
    let start = text.char_indices().nth(count - chars).map(|(i, _)| i).unwrap_or(0);
    format!("…{}", &text[start..])
}

/// `YYYY-MM-DD` (UTC) of seconds since the epoch.
fn day(at: f64) -> String {
    let days = (at / 86_400.0).floor() as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn label(hit: &Hit) -> String {
    let mut words = vec![if hit.kind == "job" { tr("lavoro") } else { "chat" }.to_string(), day(hit.at)];
    if let Some(project) = &hit.project {
        words.push(project.clone());
    }
    if hit.routine {
        words.push("routine".into());
    }
    if hit.archived {
        words.push(tr("archiviata").into());
    }
    words.join(" · ")
}

/// What Arc reads for a search.
pub fn results_text(query: &str, hits: &[Hit]) -> String {
    if hits.is_empty() {
        return trf!("Nessuna sessione passata contiene «{}».", one_line(query));
    }
    let mut out = trf!("Sessioni passate con «{}» ({}, le più pertinenti prima, le routine in fondo):\n", one_line(query), hits.len());
    for (n, hit) in hits.iter().enumerate() {
        out.push_str(&format!("\n{}. «{}» ({}) id: {}\n", n + 1, hit.title, label(hit), hit.id));
        for snippet in &hit.snippets {
            out.push_str(&format!("   {snippet}\n"));
        }
    }
    out.push_str(&trf!("\nPer leggerne una per intero: {} con sessione = il suo id.", TOOL));
    out
}

/// What Arc reads for a session read whole.
pub fn session_text(session: &Session) -> String {
    let hit = &session.hit;
    let mut out = format!("«{}» ({}) id: {}\n", hit.title, label(hit), hit.id);
    if let (Some(chat), "job") = (&hit.chat_id, hit.kind.as_str()) {
        out.push_str(&trf!("Avviato nella chat {}.\n", chat));
    }
    for (role, body) in &session.parts {
        out.push_str(&format!("\n[{role}] {body}\n"));
    }
    if session.cut {
        out.push_str(tr("\n[Testo tagliato: la sessione è più lunga.]"));
    }
    out
}

/// The sidebar's matches: one per chat (a job counts for the chat it ran in), best first.
pub fn sidebar_rows(hits: &[Hit]) -> Value {
    let mut rows: Vec<Value> = Vec::new();
    let mut chats: HashSet<String> = HashSet::new();
    for hit in hits {
        let Some(chat) = &hit.chat_id else { continue };
        if !chats.insert(chat.clone()) {
            continue;
        }
        rows.push(json!({
            "chat_id": chat,
            "kind": hit.kind,
            "title": hit.title,
            "snippet": hit.snippets.first().cloned().unwrap_or_default(),
            "routine": hit.routine,
        }));
    }
    json!({"results": rows})
}

// -- the host's index --------------------------------------------------------------------------

/// The index the host keeps (`session-index.sqlite3` in Application Support, or
/// `EARENDEL_SESSION_INDEX`), opened on first use.
pub fn shared() -> &'static Mutex<Option<Index>> {
    static INDEX: OnceLock<Mutex<Option<Index>>> = OnceLock::new();
    INDEX.get_or_init(|| Mutex::new(None))
}

fn index_path() -> PathBuf {
    // Tests share one scratch index; each test asks as its own user.
    if cfg!(test) {
        return std::env::temp_dir().join(format!("earendel-session-index-{}.sqlite3", std::process::id()));
    }
    std::env::var_os("EARENDEL_SESSION_INDEX").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| support_dir().join("session-index.sqlite3"))
}

/// Refresh `user`'s sessions and run `f` on the index. Blocking: run it off the loop.
pub fn with_index<T>(sources: &Sources, user: &str, f: impl FnOnce(&Index) -> Result<T, String>) -> Result<T, String> {
    let mut guard = shared().lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        *guard = Some(Index::open(&index_path())?);
    }
    let index = guard.as_mut().unwrap();
    index.refresh(sources, user)?;
    f(index)
}

/// The key Open WebUI sends to [`MCP_PATH`] (`session-search-key`, 0600, made once).
pub fn local_key() -> Option<&'static str> {
    static KEY: OnceLock<Option<String>> = OnceLock::new();
    let path = if cfg!(test) { std::env::temp_dir().join(format!("earendel-session-search-key-{}", std::process::id())) } else { support_dir().join("session-search-key") };
    KEY.get_or_init(|| crate::web_search::key_in(&path)).as_deref()
}

/// The `TOOL_SERVER_CONNECTIONS` entry for the chat: [`MCP_PATH`] with the local key; Open WebUI
/// fills in who asks and from which chat.
pub fn open_webui_connection(port: u16, key: &str) -> Value {
    json!({
        "type": "mcp",
        "url": format!("http://127.0.0.1:{port}{MCP_PATH}"),
        "path": "",
        "auth_type": "bearer",
        "key": key,
        "config": {"enable": true},
        "headers": {"X-Earendel-User": "{{USER_ID}}", "X-Earendel-Chat": "{{CHAT_ID}}"},
        "info": {"id": OPEN_WEBUI_ID, "name": tr("Sessioni passate"), "description": tr("Cerca nelle chat e nei lavori passati e propone voci della Memoria, sul Mac.")},
    })
}

pub fn tool_schema() -> Value {
    json!({
        "name": TOOL,
        "description": tr("Cerca nelle chat e nei lavori passati di questa persona, per parole esatte (non usa il modello). \
            Usalo quando la persona si riferisce a qualcosa detto o fatto in un'altra sessione. \
            Dà poche sessioni con brevi estratti; con sessione = un id letto nei risultati legge quella sessione per intero."),
        "inputSchema": {"type": "object", "properties": {
            "query": {"type": "string", "description": tr("Le parole da cercare.")},
            "sessione": {"type": "string", "description": tr("L'id di una sessione dei risultati, per leggerla per intero.")},
            "limite": {"type": "integer", "minimum": 1, "maximum": MAX_SESSIONS, "description": tr("Quante sessioni (3 se omesso).")}
        }},
    })
}

pub fn memory_tool_schema() -> Value {
    json!({
        "name": MEMORY_TOOL,
        "description": tr(crate::personal_memory::TOOL_DESCRIPTION),
        "inputSchema": {"type": "object", "properties": {
            "testo": {"type": "string", "description": tr("Una frase breve, con le parole della persona (es. «Usa Zed come editor»).")}
        }, "required": ["testo"]},
    })
}

/// An Open WebUI user id or chat id from a header, when it looks like one.
pub fn id_of(header: &str) -> Option<&str> {
    let id = header.trim();
    (!id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then_some(id)
}

/// One JSON-RPC message from Open WebUI's MCP client: (HTTP status, JSON body or empty).
/// `user` and `chat` come from the connection's headers.
pub fn mcp(sources: &Sources, method: &str, body: &[u8], user: Option<&str>, chat: Option<&str>) -> (u16, String) {
    if method != "POST" {
        return (405, String::new());
    }
    let Ok(message) = serde_json::from_slice::<Value>(body) else {
        return (400, json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}}).to_string());
    };
    let Some(name) = message.get("method").and_then(Value::as_str) else {
        return (if message.get("id").is_some() { 202 } else { 400 }, String::new());
    };
    let Some(id) = message.get("id").cloned() else { return (202, String::new()) };
    let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
    let answer = |result: Value| (200, json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string());
    let tool_text = |text: String, error: bool| json!({"content": [{"type": "text", "text": text}], "isError": error});
    let memory_available = || match (user, chat) {
        (Some(user), Some(chat)) => crate::personal_memory::path_for_key(&sources.memory, &crate::personal_memory::key(user))
            .is_some_and(|p| crate::personal_memory::chat_enabled(&p, chat)),
        _ => true,
    };
    match name {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
            let version = if ["2025-06-18", "2025-03-26"].contains(&asked) { asked } else { "2025-06-18" };
            answer(json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": OPEN_WEBUI_ID, "version": env!("CARGO_PKG_VERSION")},
            }))
        }
        "ping" => answer(json!({})),
        "tools/list" => {
            let mut tools = vec![tool_schema()];
            if memory_available() { tools.push(memory_tool_schema()); }
            answer(json!({"tools": tools}))
        }
        "tools/call" if params.get("name").and_then(Value::as_str) == Some(MEMORY_TOOL) => {
            if !memory_available() {
                return answer(tool_text(crate::language::pick("Memoria disattivata per questa chat.", "Memory is off for this chat.").to_string(), true));
            }
            let Some(user) = user else { return answer(tool_text(tr("Non so chi sta chiedendo: non ho proposto nulla.").into(), true)) };
            let Some(path) = crate::personal_memory::path_for_key(&sources.memory, &crate::personal_memory::key(user)) else {
                return answer(tool_text(tr("Non ho proposto nulla.").into(), true));
            };
            let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
            let (text, error) = crate::personal_memory::tool_answer(&path, params.get("arguments").unwrap_or(&Value::Null), now, chat);
            answer(tool_text(text, error))
        }
        "tools/call" => {
            if params.get("name").and_then(Value::as_str) != Some(TOOL) {
                return answer(tool_text(trf!("Strumento sconosciuto: {}", params["name"]), true));
            }
            if !memory_available() {
                return answer(tool_text(crate::language::pick("Memoria disattivata per questa chat.", "Memory is off for this chat.").to_string(), true));
            }
            let Some(user) = user else { return answer(tool_text(tr("Non so chi sta chiedendo: ricerca non disponibile.").into(), true)) };
            let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            answer(match call(sources, user, chat, &arguments) {
                Ok(text) => tool_text(text, false),
                Err(error) => {
                    eprintln!("[earendel-host] session search: {error}");
                    tool_text(tr("La ricerca nelle sessioni non è riuscita.").into(), true)
                }
            })
        }
        other => (200, json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("method not found: {other}")}}).to_string()),
    }
}

/// `cerca_sessioni`'s answer for `user` asking from `chat`.
pub fn call(sources: &Sources, user: &str, chat: Option<&str>, arguments: &Value) -> Result<String, String> {
    call_in(sources, user, chat, None, arguments)
}

/// Retain the native turn's project even if the person moved the chat or
/// the source became unavailable while the model was choosing its tools.
pub(crate) fn native_call(
    sources: &Sources,
    user: &str,
    chat: &earendel_chat::model::Conversation,
    arguments: &Value,
) -> Result<String, String> {
    if !chat.personal_memory || (chat.temporary && chat.project.is_some()) {
        return Err("session memory unavailable".into());
    }
    call_in(sources, user, Some(&chat.id), chat.project.as_deref(), arguments)
}

struct ProjectSearch<'a> {
    project: &'a str,
    asker: &'a str,
    session: Option<&'a str>,
    profile: PathBuf,
}

impl ProjectSearch<'_> {
    fn enabled(&self, id: &str, imported: Option<&str>) -> bool {
        crate::personal_memory::chat_enabled(&self.profile, id)
            && imported.is_none_or(|old| crate::personal_memory::chat_enabled(&self.profile, old))
    }

    /// A memory card is attached to the assistant's reply, not to the question.
    /// Use the same read snapshot as the messages, even for direct id lookups.
    fn hidden_questions(&self, db: &Connection) -> rusqlite::Result<HashMap<String, HashSet<String>>> {
        let mut stmt = db.prepare(
            "SELECT c.id, reply.parent_id FROM approvals a
             JOIN conversations c ON c.id=a.conversation_id
             JOIN messages reply ON reply.id=json_extract(a.data,'$.message_id')
                 AND reply.conversation_id=c.id AND reply.role='assistant'
             WHERE c.project=?1 AND c.personal_memory=1 AND c.id!=?2 AND (?3 IS NULL OR c.id=?3)
               AND json_extract(a.data,'$.kind')='memory'
               AND (a.status!='answered' OR json_type(a.data,'$.answer.allow') IS NOT 'true')",
        )?;
        let mut hidden: HashMap<String, HashSet<String>> = HashMap::new();
        let mut rows = stmt.query(params![self.project, self.asker, self.session])?;
        while let Some(row) = rows.next()? {
            hidden.entry(row.get(0)?).or_default().insert(row.get(1)?);
        }
        Ok(hidden)
    }
}

/// A project search has its own short-lived index. Restrict its inputs
/// before ranking or opening a session by id. The global index (including
/// jobs, Open WebUI originals and stale cached copies) is never consulted.
fn project_index(sources: &Sources, user: &str, chat: &str, expected: Option<&str>, session: Option<&str>) -> Result<Option<Index>, String> {
    let unavailable = || "project session search unavailable".to_string();
    let unbound = || if expected.is_some() { Err(unavailable()) } else { Ok(None) };
    if !sources.chat_db.is_file() || sources.chat_owner.clone().unwrap_or_else(crate::task_loop::identity::local_id) != user {
        return unbound();
    }
    let mut db = open_native(&sources.chat_db)?;
    let snapshot = db.transaction().map_err(|e| e.to_string())?;
    let origin = snapshot
        .query_row("SELECT project, personal_memory, imported_id FROM conversations WHERE id=?1", [chat], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, bool>(1)?, r.get::<_, Option<String>>(2)?))
        })
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((Some(project), enabled, imported)) = origin else { return unbound() };
    if !enabled
        || expected.is_some_and(|name| name != project)
        || crate::chat_v1::runner::named_folder(&sources.projects, &account_of(user), Some(&project)).is_none()
    {
        return Err(unavailable());
    }
    let profile = crate::personal_memory::path_for_key(&sources.memory, &crate::personal_memory::key(user)).ok_or_else(unavailable)?;
    let scope = ProjectSearch { project: &project, asker: chat, session, profile };
    if !scope.enabled(chat, imported.as_deref()) {
        return Err(unavailable());
    }
    let index = Index::from_connection(Connection::open_in_memory().map_err(|e| e.to_string())?)?;
    refresh_native(&index.db, &snapshot, user, &HashMap::new(), &HashSet::new(), &mut HashSet::new(), &mut Refreshed::default(), Some(&scope))?;
    Ok(Some(index))
}

fn call_in(sources: &Sources, user: &str, chat: Option<&str>, expected: Option<&str>, arguments: &Value) -> Result<String, String> {
    let session = arguments["sessione"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let query = arguments["query"].as_str().unwrap_or("").to_string();
    let limit = arguments["limite"].as_u64().map_or(DEFAULT_SESSIONS, |n| (n as usize).clamp(1, MAX_SESSIONS));
    let answer = |index: &Index| match &session {
        Some(id) => Ok(match index.session(user, id)? {
            Some(found) => session_text(&found),
            None => trf!("Nessuna sessione con id {}.", id),
        }),
        None if words_of(&query).is_empty() => Ok(tr("Scrivi le parole da cercare (query).").into()),
        None => Ok(results_text(&query, &index.search(user, &query, limit, true, chat)?)),
    };
    if let Some(chat) = chat {
        if let Some(index) = project_index(sources, user, chat, expected, session.as_deref())? {
            return answer(&index);
        }
    }
    with_index(sources, user, answer)
}

/// The sidebar's search for `user`.
pub fn sidebar(sources: &Sources, user: &str, query: &str) -> Result<Value, String> {
    with_index(sources, user, |index| Ok(sidebar_rows(&index.search_in(user, query, SIDEBAR_SESSIONS, false, None, Listing::Sidebar)?)))
}

#[cfg(test)]
mod tests;
