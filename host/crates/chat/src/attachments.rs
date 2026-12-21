//! Attachments: bytes stored once by content, served as stored (contract §3.3, §5 fidelity).

use crate::model::*;
use crate::service::ChatService;
use crate::store::{self, StoreError, R};
use rusqlite::OptionalExtension;

/// Stores `bytes` as a new attachment (or, with a `client_request_id` already used for the same
/// bytes, returns the first one). Returns (201 new | 200 repeat, attachment).
#[allow(clippy::too_many_arguments)]
pub fn upload(
    svc: &ChatService,
    name: &str,
    media_type: &str,
    bytes: &[u8],
    source: AttachmentSource,
    conversation_id: Option<&str>,
    url: Option<&str>,
    client_request_id: Option<&str>,
) -> R<(u16, Attachment)> {
    if let Some(key) = client_request_id {
        if !store::valid_id(key) {
            return Err(StoreError::invalid(
                "client_request_id must be 1-64 characters of A-Z a-z 0-9 _ -",
            ));
        }
        // A temporary chat's files are in its store, in memory (1.39.0).
        let store = conversation_id.map_or(svc.store(), |c| svc.store_of(c));
        let found: Option<String> = store.read(|c| {
            Ok(c.query_row(
                "SELECT id FROM attachments WHERE client_request_id = ?1",
                [key],
                |r| r.get(0),
            )
            .ok())
        })?;
        if let Some(id) = found {
            let a = store.read(|c| store::get_attachment(c, &id))?;
            return if a.sha256 == store::sha256_hex(bytes) && a.name == name {
                Ok((200, a))
            } else {
                Err(StoreError::new(
                    "id_reused",
                    "client_request_id was used for another file",
                ))
            };
        }
    }
    let a = put(
        svc,
        name,
        media_type,
        bytes,
        source,
        conversation_id,
        None,
        None,
        url,
        client_request_id,
    )?;
    Ok((201, a))
}

/// Writes the bytes and the attachment row; readable files go to the documents indexer.
#[allow(clippy::too_many_arguments)]
pub fn put(
    svc: &ChatService,
    name: &str,
    media_type: &str,
    bytes: &[u8],
    source: AttachmentSource,
    conversation_id: Option<&str>,
    message_id: Option<&str>,
    project_path: Option<&str>,
    url: Option<&str>,
    client_request_id: Option<&str>,
) -> R<Attachment> {
    let name = clean_name(name);
    let store = conversation_id.map_or(svc.store(), |c| svc.store_of(c));
    if let Some(c) = conversation_id {
        store.read(|db| store::get_conversation(db, c))?;
    }
    let sha = store.put_bytes(bytes)?;
    // A job's delivered ZIP is the project's sources, already in the project: never indexed, so a
    // delivery never loads the engine's embedding model (0.5 stored it with `process=false`).
    let readable = source != AttachmentSource::Job && crate::documents::readable(&name, media_type, bytes);
    let a = Attachment {
        id: store::new_id(),
        name,
        media_type: if media_type.trim().is_empty() {
            "application/octet-stream".into()
        } else {
            media_type.trim().to_string()
        },
        size: bytes.len() as i64,
        sha256: sha,
        created_at: store::now_ms(),
        source,
        conversation_id: conversation_id.map(str::to_string),
        message_id: message_id.map(str::to_string),
        project_path: project_path.map(str::to_string),
        url: url.map(str::to_string),
        text_status: if readable {
            TextStatus::Pending
        } else {
            TextStatus::None
        },
    };
    store.write(|tx| store::insert_attachment(&tx.tx, &a, client_request_id, None))?;
    if readable {
        crate::documents::queue(svc, &a.id);
    }
    Ok(a)
}

/// The latest file named `name` Arc wrote in this conversation (`write_file`'s earlier file): never
/// a person's upload or a job's file.
pub fn latest_written(svc: &ChatService, conversation_id: &str, name: &str) -> R<Option<String>> {
    svc.store_of(conversation_id).read(|c| {
        Ok(c.query_row(
            "SELECT id FROM attachments WHERE conversation_id = ?1 AND name = ?2 AND source = 'arc' ORDER BY created_at DESC, rowid DESC LIMIT 1",
            rusqlite::params![conversation_id, clean_name(name)],
            |r| r.get::<_, String>(0),
        )
        .optional()?)
    })
}

/// A file Arc wrote, written again: its bytes replaced, its id kept, so every card of it opens the
/// latest (`write_file`, the Python tool's behaviour). Only Arc's own files; `attachment.updated`.
pub fn replace_written(svc: &ChatService, id: &str, media_type: &str, bytes: &[u8]) -> R<Attachment> {
    replace_written_if_current(svc, id, media_type, bytes, None)
}

/// A scoped revision must never overwrite a later edit that arrived while the model was thinking.
pub fn replace_written_if_current(svc: &ChatService, id: &str, media_type: &str, bytes: &[u8], expected: Option<&str>) -> R<Attachment> {
    let store = svc.store_of_row("attachments", id);
    let mut a = store.read(|c| store::get_attachment(c, id))?;
    if a.source != AttachmentSource::Arc {
        return Err(StoreError::invalid("only a file Arc wrote is replaced"));
    }
    a.sha256 = store.put_bytes(bytes)?;
    a.size = bytes.len() as i64;
    if !media_type.trim().is_empty() {
        a.media_type = media_type.trim().to_string();
    }
    let readable = crate::documents::readable(&a.name, &a.media_type, bytes);
    a.text_status = if readable { TextStatus::Pending } else { TextStatus::None };
    let saved = a.clone();
    store.write(|tx| {
        let affected = tx.tx.execute(
            "UPDATE attachments SET sha256 = ?2, size = ?3, media_type = ?4, text_status = ?5 WHERE id = ?1 AND (?6 IS NULL OR sha256 = ?6)",
            rusqlite::params![saved.id, saved.sha256, saved.size, saved.media_type, serde_json::to_value(saved.text_status)?.as_str(), expected],
        )?;
        if affected != 1 {
            return Err(StoreError::invalid("the file changed before this revision could be applied"));
        }
        crate::documents::delete_passages(&tx.tx, "attachment_id = ?1", &saved.id)?;
        tx.emit(saved.conversation_id.as_deref(), EventBody::AttachmentUpdated(saved.clone()));
        Ok(())
    })?;
    if readable {
        crate::documents::queue(svc, &a.id);
    }
    Ok(a)
}

/// A file name as a person sees it: no folders, no control characters, never empty.
pub fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = base.chars().filter(|c| !c.is_control()).collect();
    let clean = clean.trim();
    if clean.is_empty() || clean == "." || clean == ".." {
        "file".into()
    } else {
        clean.chars().take(255).collect()
    }
}

/// `%XX` decoding of the `X-Name` header (UTF-8; invalid sequences kept as they are).
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(v) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One `Range: bytes=…` over `len` bytes: the inclusive span, or None when absent or not one
/// satisfiable range (then the whole file is served, as RFC 9110 allows).
pub fn range(header: Option<&str>, len: u64) -> Option<(u64, u64)> {
    let spec = header?.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || len == 0 {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        if n == 0 {
            return None;
        }
        return Some((len.saturating_sub(n), len - 1));
    }
    let start: u64 = a.parse().ok()?;
    let end: u64 = if b.is_empty() {
        len - 1
    } else {
        b.parse::<u64>().ok()?.min(len - 1)
    };
    (start <= end && start < len).then_some((start, end))
}

/// A page read by Open WebUI's loader as b17's composer read one (`POST /api/v1/retrieval/process/url`
/// with `process=false`, oracle-b17 case 30): its text, as plain text. None
/// when Open WebUI cannot be asked or gives no text (an address that is a file: Open WebUI keeps the
/// file and answers its record, as in b17). Its name is the address's host (a name keeps no `/`); the
/// address itself is the attachment's `url`.
pub fn open_webui_page(webui: &dyn crate::service::OpenWebUi, url: &str) -> Option<(Vec<u8>, String, String)> {
    let answer = webui.post("/api/v1/retrieval/process/url?process=false", &serde_json::json!({"url": url, "collection_name": null})).ok()?;
    let text = answer["content"].as_str().filter(|t| !t.trim().is_empty())?;
    let host = url.split_once("://").map_or(url, |(_, rest)| rest).split(['/', '?', '#']).next().unwrap_or_default();
    Some((text.as_bytes().to_vec(), "text/plain; charset=utf-8".into(), if host.is_empty() { url.to_string() } else { host.to_string() }))
}
