//! The one-time import of Open WebUI's chats (chat protocol §11): conversations with their whole
//! message tree (branches kept, the visible one current), titles, times, pins, archive, folders and
//! the files the messages carry. Idempotent: a chat already imported (`imported_from`) is skipped,
//! so running it again adds only what is new. The source is never written: the database (and its
//! `-wal`) is copied into a temporary folder and the copy is read.
//!
//! What has no place in the protocol is kept, not dropped: each message's original JSON goes in the
//! message's `extra` (`{"open_webui": …}`), the chat's tags and params in the conversation's.

use crate::model::{
    AttachmentSource, Conversation, EventBody, Folder, ImportFailure, ImportState, ImportStatus,
    ImportedFrom, Message, MessageStatus, NoticeLevel, Part, Reference, Role, Source, SourceKind,
    TextStatus, Usage,
};
use crate::service::ChatService;
use crate::store::{self, StoreError, R};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

pub const SOURCE: &str = "open-webui";
/// The record of the import at the first start, in the chat's folder ([`open_webui_once`]).
pub const ONCE_RECORD: &str = "open-webui-import.json";
/// A snapshot whose chats the source did not hold before or after it was taken is taken again, this many times.
const SNAPSHOT_TRIES: u32 = 5;

#[derive(Serialize, Debug, Default, Clone, PartialEq)]
pub struct Report {
    pub chats_in_source: usize,
    pub chats_imported: usize,
    /// Already imported by an earlier run.
    pub chats_skipped: usize,
    pub messages_in_source: usize,
    pub messages_imported: usize,
    pub folders_in_source: usize,
    pub folders_imported: usize,
    pub files_referenced: usize,
    pub files_imported: usize,
    /// Referenced by a message, but neither its row nor its bytes were found: a notice in the message.
    pub files_missing: Vec<String>,
    /// Chats that could not be imported, with why (nothing of them was written).
    pub failed: Vec<ImportFailure>,
    pub dry_run: bool,
}

/// An answer's `[n]` from b17's `sources`, numbered as `get_source_context` numbered them (by
/// `metadata.source`, else `source.id`, else one shared `N/A`), with what the model read of each
/// (`document`, 1.45.0). A cited chat, a file (`type: "file"`, its id) and a file b17 replaced with a
/// card or text (`type: "text"`, `earendel_file_id`) become sources; a file's `attachment_id` is set
/// after the chat's messages are read ([`file_sources`]). Other kinds (a web search…) are left out.
/// Two text items of one answer share their number, as b17 gave it (case i).
fn chat_sources(sources: &Value, local_of: &HashMap<String, String>) -> (Vec<Source>, Vec<(usize, String)>) {
    let mut numbers: HashMap<String, u32> = HashMap::new();
    let mut out: Vec<Source> = Vec::new();
    let mut files: Vec<(usize, String)> = Vec::new();
    let id_of = |v: &Value| match v {
        Value::Null | Value::Bool(false) => None,
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => Some(s.clone()),
        v => Some(v.to_string()),
    };
    for s in sources.as_array().into_iter().flatten() {
        let documents: Vec<String> = s["document"].as_array().into_iter().flatten().map(|d| d.as_str().map_or_else(|| d.to_string(), str::to_string)).collect();
        let kind = s["source"]["type"].as_str().unwrap_or_default();
        let file_id = match kind {
            "file" => s["source"]["id"].as_str(),
            "text" => s["source"]["earendel_file_id"].as_str(),
            _ => None,
        };
        let metadata: Vec<&Value> = s["metadata"].as_array().into_iter().flatten().take(documents.len()).collect();
        for (i, meta) in metadata.iter().enumerate() {
            let key = id_of(&meta["source"])
                .or_else(|| id_of(&s["source"]["id"]))
                .unwrap_or_else(|| "N/A".into());
            let next = numbers.len() as u32 + 1;
            let index = *numbers.entry(key).or_insert(next);
            let title = s["source"]["name"].as_str().or_else(|| meta["name"].as_str()).unwrap_or_default().to_string();
            let (source_kind, conversation_id) = match kind {
                "chat" => (SourceKind::Chat, s["source"]["id"].as_str().and_then(|c| local_of.get(c)).cloned()),
                "file" | "text" => (SourceKind::File, None),
                _ => continue,
            };
            // One source per item read: its passages are its documents under that number.
            let same = |o: &Source| o.index == index && o.kind == source_kind && o.title == title;
            if let Some(o) = out.iter_mut().find(|o| same(o)) {
                o.passages.get_or_insert_with(Vec::new).push(documents[i].clone());
                continue;
            }
            if let (SourceKind::File, Some(f)) = (source_kind, file_id) {
                files.push((out.len(), f.to_string()));
            }
            out.push(Source { index, kind: source_kind, conversation_id, attachment_id: None, knowledge_kind: None, knowledge_id: None, url: None, title, passages: Some(vec![documents[i].clone()]) });
        }
    }
    (out, files)
}

/// Open WebUI wrote seconds; a few fields milliseconds or nanoseconds. All become milliseconds.
pub fn millis(t: i64) -> i64 {
    match t {
        t if t <= 0 => 0,
        t if t < 100_000_000_000 => t * 1000,
        t if t < 100_000_000_000_000 => t,
        t => t / 1_000_000,
    }
}

/// `db` as a read-only SQLite URI. Not `readonly_shm`: a WAL database that nothing holds open (0.5 quit,
/// the state an upgrade finds) has no `-shm` and `-wal`, and a connection that may not create them
/// cannot read it at all («unable to open database file», rc.4 on Giuseppe's Mac, 2026-12-06). Read-only,
/// SQLite creates the two empty side files Open WebUI itself makes at its next start; no row changes.
fn read_only_uri(db: &Path) -> String {
    let mut path = String::new();
    for c in db.to_string_lossy().chars() {
        match c {
            '%' => path.push_str("%25"),
            ' ' => path.push_str("%20"),
            '?' => path.push_str("%3f"),
            '#' => path.push_str("%23"),
            c => path.push(c),
        }
    }
    format!("file:{path}?mode=ro")
}

fn chats_in(c: &Connection) -> R<i64> {
    Ok(c.query_row("SELECT count(*) FROM chat", [], |r| r.get(0))?)
}

/// A snapshot of the database in `into`, opened (the source is only read). Open WebUI runs beside the
/// host and may be writing it, checkpoints included: SQLite's `VACUUM INTO`, on a read-only
/// connection, writes one consistent state of it. Its chats are counted against the source's, read
/// before and after: a snapshot outside that range is taken again, [`SNAPSHOT_TRIES`] times.
fn open_copy(db: &Path, into: &Path) -> R<Connection> {
    std::fs::create_dir_all(into).map_err(|e| StoreError::new("storage", e.to_string()))?;
    let copy = into.join("webui.db");
    let src = Connection::open_with_flags(
        read_only_uri(db),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| StoreError::new("storage", format!("{}: {e}", db.display())))?;
    src.busy_timeout(std::time::Duration::from_secs(10))?;
    let mut seen = (0, 0, 0);
    for _ in 0..SNAPSHOT_TRIES {
        let before = chats_in(&src)?;
        let _ = std::fs::remove_file(&copy);
        src.execute("VACUUM INTO ?1", [copy.to_string_lossy()])
            .map_err(|e| StoreError::new("storage", format!("{}: {e}", db.display())))?;
        let after = chats_in(&src)?;
        let c = Connection::open_with_flags(&copy, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let snapshot = chats_in(&c)?;
        if (before.min(after)..=before.max(after)).contains(&snapshot) {
            return Ok(c);
        }
        seen = (before, snapshot, after);
    }
    Err(StoreError::new(
        "busy",
        format!(
            "Open WebUI's database ({}) held {} chats before its copy, {} in it and {} after, {SNAPSHOT_TRIES} times; it is read again at the next start",
            db.display(), seen.0, seen.1, seen.2
        ),
    ))
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        // Newer Open WebUI keeps a list of content blocks.
        Value::Array(items) => items
            .iter()
            .filter_map(|i| i["text"].as_str().or_else(|| i.as_str()))
            .collect::<Vec<_>>()
            .join("\n"),
        v => v.to_string(),
    }
}

fn usage(v: &Value) -> Option<Usage> {
    if !v.is_object() {
        return None;
    }
    let int = |keys: &[&str]| keys.iter().find_map(|k| v[*k].as_f64()).map(|x| x as i64);
    let u = Usage {
        prompt_tokens: int(&["prompt_tokens", "prompt_eval_count"]),
        // OpenAI-style prompt_tokens can already include the cached prefix.
        cached_tokens: if v["prompt_tokens"].is_number() { None } else { int(&["prompt_cached_count"]).filter(|n| *n >= 0) },
        first_token_ms: None,
        completion_tokens: int(&["completion_tokens", "eval_count"]),
        duration_ms: v["total_duration"]
            .as_f64()
            .map(|ns| (ns / 1_000_000.0) as i64),
        tokens_per_second: v["response_token/s"].as_f64(),
    };
    (u != Usage::default()).then_some(u)
}

struct FileRow {
    name: String,
    media_type: String,
    path: Option<String>,
}

/// An item cited in Open WebUI's composer that is neither a chat nor a file, as a reference: its
/// `type` as the kind, its id (a web page's: its url) and its name (else the id). None without an id.
fn open_webui_item(kind: &str, f: &Value) -> Option<Reference> {
    let given = |k: &str| f[k].as_str().filter(|v| !v.is_empty());
    let id = if matches!(kind, "url" | "text") { given("url").or_else(|| given("id")) } else { given("id") }?;
    let name = given("name").unwrap_or(id);
    Some(Reference::OpenWebUi { kind: kind.into(), id: id.into(), name: name.into() })
}

/// A web page attached in Open WebUI (`type: "text"`): its name, its text and its url, when the
/// message kept the text.
fn page_text(f: &Value) -> Option<(String, String, Option<String>)> {
    let text = f["file"]["data"]["content"].as_str().filter(|t| !t.is_empty())?;
    let url = f["url"].as_str().or_else(|| f["file"]["meta"]["source"].as_str()).filter(|u| !u.is_empty());
    let name = f["file"]["meta"]["name"].as_str().or_else(|| f["name"].as_str()).filter(|n| !n.is_empty()).or(url).unwrap_or("page");
    Some((name.to_string(), text.to_string(), url.map(str::to_string)))
}

fn file_row(c: &Connection, id: &str) -> R<Option<FileRow>> {
    Ok(c.query_row(
        "SELECT filename, meta, path FROM file WHERE id = ?1",
        [id],
        |r| {
            let meta: Option<String> = r.get(1)?;
            let meta: Value = meta
                .and_then(|m| serde_json::from_str(&m).ok())
                .unwrap_or(Value::Null);
            Ok(FileRow {
                name: r
                    .get::<_, Option<String>>(0)?
                    .unwrap_or_else(|| "file".into()),
                media_type: meta["content_type"]
                    .as_str()
                    .unwrap_or("application/octet-stream")
                    .to_string(),
                path: r.get(2)?,
            })
        },
    )
    .optional()?)
}

/// The file's bytes: its recorded path, else the same name in `uploads`, else `<id>_<name>` there.
fn file_bytes(row: &FileRow, id: &str, uploads: Option<&Path>) -> Option<Vec<u8>> {
    let mut tries = Vec::new();
    if let Some(p) = &row.path {
        tries.push(PathBuf::from(p));
        if let (Some(u), Some(base)) = (uploads, Path::new(p).file_name()) {
            tries.push(u.join(base));
        }
    }
    if let Some(u) = uploads {
        tries.push(u.join(format!("{id}_{}", row.name)));
    }
    tries.into_iter().find_map(|p| std::fs::read(p).ok())
}

/// Every message of a chat: the JSON history, plus rows only in `chat_message` (newer Open WebUI).
fn source_messages(c: &Connection, chat_id: &str, chat: &Value) -> R<BTreeMap<String, Value>> {
    let mut out: BTreeMap<String, Value> = chat["history"]["messages"]
        .as_object()
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let has_table = c
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'chat_message'",
            [],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if !has_table {
        return Ok(out);
    }
    let mut q = c.prepare("SELECT id, role, parent_id, content, model_id, files, done, error, usage, created_at FROM chat_message WHERE chat_id = ?1")?;
    let rows = q.query_map([chat_id], |r| {
        let id: String = r.get(0)?;
        Ok((
            id,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, Option<String>>(5)?,
            r.get::<_, Option<bool>>(6)?,
            r.get::<_, Option<String>>(7)?,
            r.get::<_, Option<String>>(8)?,
            r.get::<_, Option<i64>>(9)?,
        ))
    })?;
    let parse = |s: Option<String>| {
        s.and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .unwrap_or(Value::Null)
    };
    for row in rows {
        let (id, role, parent, content, model, files, done, error, usage, created) = row?;
        let key = id
            .strip_prefix(&format!("{chat_id}-"))
            .unwrap_or(&id)
            .to_string();
        let parent = parent.map(|p| {
            p.strip_prefix(&format!("{chat_id}-"))
                .unwrap_or(&p)
                .to_string()
        });
        match out.get_mut(&key) {
            // The history has it: the table only adds its time when the history has none.
            Some(m) => {
                if m["timestamp"].is_null() {
                    if let Some(t) = created {
                        m["timestamp"] = json!(t);
                    }
                }
            }
            None => {
                out.insert(
                    key.clone(),
                    json!({"id": key, "role": role, "parentId": parent, "content": parse(content), "model": model, "files": parse(files),
                           "done": done, "error": parse(error), "usage": parse(usage), "timestamp": created}),
                );
            }
        }
    }
    Ok(out)
}

/// Imports from a copy of `db` made in `scratch`; `uploads` is Open WebUI's uploads folder.
pub fn open_webui(
    svc: &ChatService,
    db: &Path,
    uploads: Option<&Path>,
    scratch: &Path,
    dry_run: bool,
) -> R<Report> {
    open_webui_with(svc, db, uploads, scratch, dry_run, &mut |_| {})
}

/// The conversation id a chat of the source gets here when first imported: the same in every run, so
/// a chat cited by one imported before a stop finds it after ([`open_webui`] again).
fn local_id(source_id: &str) -> String {
    store::sha256_hex(format!("{SOURCE}:chat:{source_id}").as_bytes())[..32].to_string()
}

/// [`open_webui`], telling `progress` the report once the source's chats are counted and after each chat.
pub fn open_webui_with(
    svc: &ChatService,
    db: &Path,
    uploads: Option<&Path>,
    scratch: &Path,
    dry_run: bool,
    progress: &mut dyn FnMut(&Report),
) -> R<Report> {
    let src = open_copy(db, scratch)?;
    // The person's defaults (Settings › General › System Prompt and Advanced Parameters), where the
    // new chat has none yet.
    if !dry_run {
        if let Some((prompt, params)) = crate::controls::person_of_open_webui(&src)? {
            svc.adopt_person_controls(prompt, params)?;
        }
        // The person's variables (Settings › Account › User Variables), where none is set here.
        svc.adopt_person_variables(crate::controls::person_variables_of_open_webui(&src)?)?;
        // The person's profile (Settings › Account: email, bio, gender, birth date), field by field.
        svc.adopt_person_profile(crate::controls::person_profile_of_open_webui(&src)?)?;
    }
    // Each chat's variable values (`chat.variables`, 1.34.0).
    let mut chat_variables = crate::controls::chat_variables_of_open_webui(&src)?;
    let mut report = Report {
        dry_run,
        ..Report::default()
    };
    let now = store::now_ms();

    // Folders, parents first.
    let mut folders: Vec<(String, Option<String>, String, bool, i64, i64)> = Vec::new();
    {
        let mut q = src.prepare(
            "SELECT id, parent_id, name, is_expanded, created_at, updated_at FROM folder",
        )?;
        let rows = q.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get::<_, Option<bool>>(3)?.unwrap_or(false),
                r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                r.get::<_, Option<i64>>(5)?.unwrap_or(0),
            ))
        })?;
        for row in rows {
            folders.push(row?);
        }
    }
    report.folders_in_source = folders.len();
    let mut folder_ids: HashMap<String, String> = svc.store().read(|c| {
        let mut q =
            c.prepare("SELECT imported_id, id FROM folders WHERE imported_id IS NOT NULL")?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
    })?;
    let mut pending: Vec<_> = folders
        .into_iter()
        .filter(|f| !folder_ids.contains_key(&f.0))
        .collect();
    // A folder waits for its parent; a parent that is not there (gone, or in a loop) puts it at the top.
    while !pending.is_empty() {
        let waiting: std::collections::HashSet<String> =
            pending.iter().map(|f| f.0.clone()).collect();
        let (ready, rest): (Vec<_>, Vec<_>) = pending.into_iter().partition(|f| match &f.1 {
            None => true,
            Some(p) => folder_ids.contains_key(p) || !waiting.contains(p),
        });
        let stuck = ready.is_empty();
        let batch = if stuck { rest.clone() } else { ready };
        for (id, parent, name, expanded, created, updated) in batch {
            let parent_local = if stuck {
                None
            } else {
                parent.as_ref().and_then(|p| folder_ids.get(p).cloned())
            };
            let local = store::new_id();
            let folder = Folder {
                id: local.clone(),
                name,
                parent_id: parent_local,
                created_at: millis(created),
                updated_at: millis(updated),
                expanded,
            };
            if !dry_run {
                svc.store()
                    .write(|tx| store::save_folder(&tx.tx, &folder, Some(&id)))?;
            }
            folder_ids.insert(id, local);
            report.folders_imported += 1;
        }
        pending = if stuck { Vec::new() } else { rest };
    }

    // Chats, oldest first.
    let mut chats: Vec<(
        String,
        Option<String>,
        i64,
        i64,
        bool,
        bool,
        Option<String>,
        String,
    )> = Vec::new();
    {
        let mut q = src.prepare("SELECT id, title, created_at, updated_at, COALESCE(archived, 0), COALESCE(pinned, 0), folder_id, chat FROM chat ORDER BY created_at, id")?;
        let rows = q.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                r.get::<_, bool>(4)?,
                r.get::<_, bool>(5)?,
                r.get(6)?,
                r.get::<_, Option<String>>(7)?
                    .unwrap_or_else(|| "{}".into()),
            ))
        })?;
        for row in rows {
            chats.push(row?);
        }
    }
    report.chats_in_source = chats.len();
    // Each Open WebUI chat's conversation here, known before any is imported: a chat cited with
    // Reference Chats finds the one it cites, imported by an earlier run or later in this one.
    let mut local_of: HashMap<String, String> = svc.store().read(|c| {
        let mut q = c.prepare(
            "SELECT imported_id, id FROM conversations WHERE imported_source = ?1 AND imported_id IS NOT NULL",
        )?;
        let rows = q.query_map([SOURCE], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
    })?;
    for chat in &chats {
        local_of.entry(chat.0.clone()).or_insert_with(|| local_id(&chat.0));
    }
    let listed: Vec<(String, String)> = chats.iter().map(|c| (c.0.clone(), c.1.clone().unwrap_or_default())).collect();
    progress(&report);
    for (id, title, created, updated, archived, pinned, folder, chat) in chats {
        let chat: Value = serde_json::from_str(&chat).unwrap_or(Value::Null);
        let messages = source_messages(&src, &id, &chat)?;
        report.messages_in_source += messages.len();
        let seen = svc.store().read(|c| {
            Ok(c.query_row(
                "SELECT id FROM conversations WHERE imported_source = ?1 AND imported_id = ?2",
                [SOURCE, &id],
                |r| r.get::<_, String>(0),
            )
            .optional()?)
        })?;
        if let Some(seen) = seen {
            // A chat imported before 1.34.0 had no variables: they come now, never over its own.
            if !dry_run {
                svc.adopt_chat_variables(&seen, chat_variables.remove(&id).unwrap_or_default())?;
            }
            report.chats_skipped += 1;
            progress(&report);
            continue;
        }
        let shown = title.clone().unwrap_or_default();
        match import_chat(
            svc,
            &src,
            uploads,
            &id,
            title,
            created,
            updated,
            archived,
            pinned,
            folder.and_then(|f| folder_ids.get(&f).cloned()),
            &chat,
            chat_variables.remove(&id).unwrap_or_default(),
            &messages,
            &local_of,
            now,
            dry_run,
            &mut report,
        ) {
            Ok(n) => {
                report.chats_imported += 1;
                report.messages_imported += n;
            }
            Err(e) => report.failed.push(ImportFailure { chat_id: id, title: shown, reason: e.message }),
        }
        progress(&report);
    }
    // Every chat of the snapshot is here, or failed with its cause: read back, not assumed.
    if !dry_run {
        let here: std::collections::HashSet<String> = svc.store().read(|c| {
            let mut q = c.prepare("SELECT imported_id FROM conversations WHERE imported_source = ?1 AND imported_id IS NOT NULL")?;
            let rows = q.query_map([SOURCE], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })?;
        for (id, title) in listed {
            if !here.contains(&id) && !report.failed.iter().any(|f| f.chat_id == id) {
                report.failed.push(ImportFailure { chat_id: id, title, reason: "not in the chat after the import".into() });
            }
        }
    }
    Ok(report)
}

/// The import at the host's first start (§9): when `open_webui` (Open WebUI's data folder) has a
/// `webui.db` and the record in `chat_dir` does not say it is done. It runs on a private copy, tells
/// the app how far it is (`import.updated`, `GET /import`) and records how it ended. Done: never again.
/// Failed (the source unreadable, or chats that could not be imported): the cause is shown and the
/// next start tries again, adding only what is missing. None when nothing ran.
pub fn open_webui_once(svc: &ChatService, chat_dir: &Path, open_webui: &Path) -> Option<Result<Report, String>> {
    let record = chat_dir.join(ONCE_RECORD);
    let kept: Option<ImportStatus> = std::fs::read(&record).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let Some(done) = kept.filter(|k| k.state == ImportState::Done) {
        let _ = svc.set_import_status(done, false);
        return None;
    }
    let db = open_webui.join("webui.db");
    if !db.is_file() {
        return None;
    }
    let uploads = open_webui.join("uploads");
    let scratch = chat_dir.join(format!("import-{}", &store::new_id()[..8]));
    let mut status = ImportStatus {
        source: SOURCE.into(),
        state: ImportState::Running,
        chats_in_source: 0,
        chats_done: 0,
        chats_imported: 0,
        chats_skipped: 0,
        messages_imported: 0,
        files_imported: 0,
        files_missing: 0,
        failed: Vec::new(),
        error: None,
        started_at: store::now_ms(),
        finished_at: None,
    };
    let count = |status: &mut ImportStatus, r: &Report| {
        status.chats_in_source = r.chats_in_source;
        status.chats_done = r.chats_imported + r.chats_skipped + r.failed.len();
        status.chats_imported = r.chats_imported;
        status.chats_skipped = r.chats_skipped;
        status.messages_imported = r.messages_imported;
        status.files_imported = r.files_imported;
        status.files_missing = r.files_missing.len();
        status.failed = r.failed.clone();
    };
    let result = open_webui_with(svc, &db, uploads.is_dir().then_some(uploads.as_path()), &scratch, false, &mut |r| {
        count(&mut status, r);
        let _ = svc.set_import_status(status.clone(), true);
    });
    let _ = std::fs::remove_dir_all(&scratch);
    match &result {
        Ok(r) => {
            count(&mut status, r);
            status.state = if r.failed.is_empty() { ImportState::Done } else { ImportState::Failed };
        }
        Err(e) => {
            status.state = ImportState::Failed;
            status.error = Some(e.message.clone());
        }
    }
    status.finished_at = Some(store::now_ms());
    if let Ok(bytes) = serde_json::to_vec_pretty(&status) {
        let next = chat_dir.join(format!("{ONCE_RECORD}.next"));
        let _ = std::fs::write(&next, bytes).and_then(|()| std::fs::rename(&next, &record));
    }
    let _ = svc.set_import_status(status, true);
    Some(result.map_err(|e| e.message))
}

#[allow(clippy::too_many_arguments)]
fn import_chat(
    svc: &ChatService,
    src: &Connection,
    uploads: Option<&Path>,
    id: &str,
    title: Option<String>,
    created: i64,
    updated: i64,
    archived: bool,
    pinned: bool,
    folder: Option<String>,
    chat: &Value,
    variables: serde_json::Map<String, Value>,
    source: &BTreeMap<String, Value>,
    local_of: &HashMap<String, String>,
    now: i64,
    dry_run: bool,
    report: &mut Report,
) -> R<usize> {
    let conv_id = local_of.get(id).cloned().unwrap_or_else(store::new_id);
    let ids: HashMap<&str, String> = source
        .keys()
        .map(|k| (k.as_str(), store::new_id()))
        .collect();
    let created_ms = millis(created);
    let mut pending_files: Vec<(String, Vec<u8>, crate::model::Attachment)> = Vec::new();
    let mut messages: Vec<(Message, Value)> = Vec::new();
    // An answer's file sources: (its place in `messages`, its question's key, (source, file id)).
    let mut file_sources: Vec<(usize, String, Vec<(usize, String)>)> = Vec::new();
    let mut outside = Vec::new();
    for (key, m) in source {
        let role = match m["role"].as_str() {
            Some("user") => Role::User,
            Some("assistant") => Role::Assistant,
            // A system message has no place in a conversation's tree: kept in the conversation's extra.
            _ => {
                outside.push(m.clone());
                continue;
            }
        };
        let local = ids[key.as_str()].clone();
        let at = m["timestamp"].as_i64().map(millis).unwrap_or(created_ms);
        let mut parts = Vec::new();
        if role == Role::Assistant {
            let (sources, files) = chat_sources(&m["sources"], local_of);
            if !sources.is_empty() {
                parts.push(Part::Sources { sources });
                if let (false, Some(question)) = (files.is_empty(), m["parentId"].as_str()) {
                    file_sources.push((messages.len(), question.to_string(), files));
                }
            }
        }
        let mut references = Vec::new();
        let content = text(&m["content"]);
        if !content.is_empty() {
            parts.push(Part::Text { text: content });
        }
        let mut attachments = Vec::new();
        for f in m["files"].as_array().into_iter().flatten() {
            let kind = f["type"].as_str().unwrap_or("file");
            let page = (kind == "text").then(|| page_text(f)).flatten();
            // A chat cited with Reference Chats: the question's reference, read again at each turn.
            // Any other item Open WebUI keeps in its own tables (a note, a folder, a knowledge
            // collection, a web page by its url…): the question's reference by kind, id and name.
            if !matches!(kind, "file" | "image") && page.is_none() {
                let r = if kind == "chat" {
                    f["id"].as_str().and_then(|i| local_of.get(i)).map(|local| Reference::Conversation { conversation_id: local.clone() })
                } else {
                    open_webui_item(kind, f)
                };
                if let (Role::User, Some(r)) = (role, r) {
                    if !references.contains(&r) {
                        references.push(r);
                    }
                }
                continue;
            }
            // A web page attached in Open WebUI: its text is in the message, under no file id.
            let file_id = f["id"].as_str().or_else(|| f["file"]["id"].as_str());
            let source_id = match (&page, file_id) {
                (Some((_, text, _)), _) => format!("text:{}", store::sha256_hex(text.as_bytes())),
                (None, Some(file_id)) => file_id.to_string(),
                (None, None) => continue,
            };
            // One attachment per message and file: the same file on two questions is two attachments.
            let imported_id = format!("{source_id}:{conv_id}:{key}");
            if pending_files.iter().any(|(k, _, _)| k == &imported_id) {
                continue;
            }
            report.files_referenced += 1;
            let (file_name, media_type, bytes, url) = if let Some((name, text, url)) = page {
                (name, "text/plain".to_string(), text.into_bytes(), url)
            } else {
                let file_id = source_id.as_str();
                let row = file_row(src, file_id)?;
                let found = row
                    .as_ref()
                    .and_then(|r| file_bytes(r, file_id, uploads).map(|b| (r, b)));
                let Some((row, bytes)) = found else {
                    let name = f["name"].as_str().unwrap_or(file_id).to_string();
                    report.files_missing.push(format!("{id}/{key}: {name}"));
                    parts.push(Part::Notice { level: NoticeLevel::Warning, text: format!("The file «{name}» was not found among Open WebUI's uploads when the chat was imported.") });
                    continue;
                };
                (row.name.clone(), row.media_type.clone(), bytes, None)
            };
            let a = crate::model::Attachment {
                id: store::new_id(),
                name: crate::attachments::clean_name(&file_name),
                media_type: media_type.clone(),
                size: bytes.len() as i64,
                sha256: store::sha256_hex(&bytes),
                created_at: at,
                source: AttachmentSource::Import,
                conversation_id: Some(conv_id.clone()),
                message_id: Some(local.clone()),
                project_path: None,
                url,
                text_status: if crate::documents::readable(&file_name, &media_type, &bytes) {
                    TextStatus::Pending
                } else {
                    TextStatus::None
                },
            };
            if role == Role::User {
                attachments.push(store::attachment_ref(&a));
            } else {
                parts.push(Part::File {
                    attachment_id: a.id.clone(),
                });
            }
            pending_files.push((imported_id, bytes, a));
        }
        let error = match &m["error"] {
            Value::Null | Value::Bool(false) => None,
            Value::Object(o) => Some(
                o.get("content")
                    .map(text)
                    .unwrap_or_else(|| Value::Object(o.clone()).to_string()),
            ),
            v => Some(text(v)),
        };
        let status = if role == Role::User {
            MessageStatus::Complete
        } else if error.is_some() {
            MessageStatus::Failed
        } else if m["done"] == json!(false) {
            MessageStatus::Stopped
        } else if parts.iter().all(|p| matches!(p, Part::Sources { .. })) {
            MessageStatus::Empty
        } else {
            MessageStatus::Complete
        };
        let parent = m["parentId"].as_str().and_then(|p| ids.get(p)).cloned();
        let model = m["model"]
            .as_str()
            .map(str::to_string)
            .or_else(|| m["models"][0].as_str().map(str::to_string));
        let message = Message {
            id: local,
            conversation_id: conv_id.clone(),
            parent_id: parent,
            role,
            status,
            created_at: at,
            updated_at: at,
            model: if role == Role::Assistant { model } else { None },
            parts,
            attachments,
            usage: usage(&m["usage"]),
            error,
            client_message_id: None,
            feedback: None,
            reasoning: None,
            references,
            skills: vec![],
        };
        messages.push((message, json!({"open_webui": m})));
    }
    // A file source names the attachment its question brought over (one per question and file).
    for (at, question, files) in file_sources {
        for (i, file_id) in files {
            let imported = format!("{file_id}:{conv_id}:{question}");
            let local = pending_files.iter().find(|(k, _, _)| *k == imported).map(|(_, _, a)| a.id.clone());
            if let Some(Part::Sources { sources }) = messages[at].0.parts.first_mut() {
                if let Some(source) = sources.get_mut(i) {
                    source.attachment_id = local;
                }
            }
        }
    }
    // Open WebUI gives an answer its question's second: a child is made at least a millisecond
    // after its parent, so the order by time is the order of the tree.
    let index: HashMap<String, usize> = messages
        .iter()
        .enumerate()
        .map(|(i, (m, _))| (m.id.clone(), i))
        .collect();
    for _ in 0..messages.len() {
        let mut moved = false;
        for i in 0..messages.len() {
            let parent_at = messages[i]
                .0
                .parent_id
                .as_ref()
                .and_then(|p| index.get(p))
                .map(|&j| messages[j].0.created_at);
            if let Some(at) = parent_at.filter(|at| messages[i].0.created_at <= *at) {
                messages[i].0.created_at = at + 1;
                messages[i].0.updated_at = messages[i].0.updated_at.max(at + 1);
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    messages.sort_by_key(|(m, _)| m.created_at);
    let current = chat["history"]["currentId"]
        .as_str()
        .and_then(|c| ids.get(c))
        .cloned()
        .or_else(|| messages.last().map(|(m, _)| m.id.clone()));
    let conv = Conversation {
        id: conv_id.clone(),
        title: title
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| "Imported chat".into()),
        created_at: created_ms,
        updated_at: millis(updated).max(created_ms),
        pinned,
        archived,
        folder_id: folder,
        project: None,
        model: chat["models"][0].as_str().map(str::to_string),
        reasoning: None,
        current_message_id: current,
        last_read_at: None,
        // A chat the person turned Memoria off for in the Open WebUI chat stays off.
        personal_memory: !svc.chat_memory_off(&[id]),
        // Its Controls: the prompt in `params.system` and the parameters (the chat's top-level
        // `system` is the person's default copied when it was made: controls::of_open_webui_chat).
        system_prompt: crate::controls::of_open_webui_chat(chat).0,
        params: crate::controls::of_open_webui_chat(chat).1,
        variables,
        imported_from: Some(ImportedFrom {
            source: SOURCE.into(),
            id: id.to_string(),
            imported_at: now,
        }),
        seq: 0,
        temporary: false,
    };
    let count = messages.len();
    if dry_run {
        report.files_imported += pending_files.len();
        return Ok(count);
    }
    // The files' bytes first, each read back: a stop after this leaves no row naming a missing file.
    for (_, bytes, a) in &pending_files {
        let sha = svc.store().put_bytes(bytes)?;
        let back = svc.store().get_bytes(&sha)?;
        if store::sha256_hex(&back) != sha || sha != a.sha256 {
            return Err(StoreError::new("storage", format!("the file {} did not read back as written", a.name)));
        }
    }
    let extra = json!({"open_webui": {"tags": chat["tags"], "params": chat["params"], "system": chat["system"], "other_messages": outside}});
    svc.store().write(|tx| {
        store::insert_conversation(&tx.tx, &conv, Some(&extra))?;
        // Messages sorted by time can still name a parent written later (same second): defer the keys.
        tx.tx.execute_batch("PRAGMA defer_foreign_keys = ON")?;
        for (m, original) in &messages {
            store::insert_message(&tx.tx, m)?;
            store::set_message_extra(&tx.tx, &m.id, original)?;
        }
        for (imported, _, a) in &pending_files {
            store::insert_attachment(&tx.tx, a, None, Some(imported))?;
        }
        // Read back before it counts: every message and file row as written.
        let (written, files): (i64, i64) = tx.tx.query_row(
            "SELECT (SELECT count(*) FROM messages WHERE conversation_id = ?1), (SELECT count(*) FROM attachments WHERE imported_id IN (SELECT value FROM json_each(?2)))",
            rusqlite::params![conv.id, serde_json::to_string(&pending_files.iter().map(|(k, _, _)| k.as_str()).collect::<Vec<_>>()).unwrap_or_default()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if (written as usize, files as usize) != (messages.len(), pending_files.len()) {
            return Err(StoreError::new(
                "storage",
                format!("read back {written} of {} messages and {files} of {} files", messages.len(), pending_files.len()),
            ));
        }
        let stored = store::get_conversation(&tx.tx, &conv.id)?;
        tx.emit_app(Some(&conv.id), EventBody::ConversationCreated(stored));
        Ok(())
    })?;
    report.files_imported += pending_files.len();
    for (_, _, a) in &pending_files {
        if a.text_status == TextStatus::Pending {
            crate::documents::queue(svc, &a.id);
        }
    }
    Ok(count)
}
