//! Documents search in the chat's own SQLite (contract §3.7): a readable attachment's text is cut
//! into overlapping passages, indexed by words (FTS5, bm25) and, when an embedder is set, by
//! meaning (sqlite-vec, the engine's `qwen3-embedding:4b`). `GET /documents/search` merges both
//! rankings (reciprocal rank fusion), so a passage found both ways comes first; a turn reads a
//! file's passages as b17's chat does ([`retrieve`], with the person's Documents settings,
//! [`Retrieval`]). It replaces Open WebUI's Chroma for the new chat; nothing is sent off the Mac.

use crate::model::*;
use crate::service::ChatService;
use crate::store::{self, R};
use rusqlite::{params, Connection};
use std::collections::HashMap;
use tokio::sync::mpsc;

/// Turns passages into vectors (blocking; called off the async threads).
pub trait Embedder: Send + Sync {
    /// An embedder requiring its own model can wait for an actual semantic search.
    fn defer_until_search(&self) -> bool {
        false
    }
    /// The model's name, kept with the vectors: a different model rebuilds them.
    fn model(&self) -> String;
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String>;
}

pub const PASSAGE_CHARS: usize = 1200;
pub const OVERLAP_CHARS: usize = 200;
/// Text read from one attachment for search (a book is cut, not refused).
pub const TEXT_CHARS: usize = 2_000_000;
const RRF_K: f64 = 60.0;

/// How a turn finds a file's passages: Open WebUI's Documents settings (View › Admin › Documents,
/// its `config` table), which the host reads; [`Default`] is Open WebUI's own default (`config.py`).
#[derive(Clone, Debug, PartialEq)]
pub struct Retrieval {
    /// `rag.top_k`: the passages of one file.
    pub top_k: usize,
    /// `rag.top_k_reranker`: those kept after hybrid search scores them again.
    pub top_k_reranker: usize,
    /// `rag.enable_hybrid_search`: words and meaning; off, meaning alone.
    pub hybrid: bool,
    /// `rag.hybrid_bm25_weight`: 0 meaning alone, 1 words alone, between both (hybrid only).
    pub bm25_weight: f64,
    /// `rag.relevance_threshold`: under it a passage is dropped (hybrid only; 0 keeps all).
    pub relevance_threshold: f64,
    /// `rag.chunk_size` and `rag.chunk_overlap`, in characters: how a file is cut when indexed.
    pub chunk_size: usize,
    pub chunk_overlap: usize,
    /// The external reranker (`rag.reranking_engine` "external" with a model), hybrid only.
    pub reranker: Option<ExternalReranker>,
}

impl Default for Retrieval {
    fn default() -> Retrieval {
        Retrieval { top_k: 3, top_k_reranker: 3, hybrid: false, bm25_weight: 0.5, relevance_threshold: 0.0, chunk_size: 1000, chunk_overlap: 100, reranker: None }
    }
}

/// Open WebUI's `ExternalReranker`: `POST url {model, query, documents, top_n}` with
/// `Authorization: Bearer <key>`, answered `{results: [{index, relevance_score}]}`.
#[derive(Clone, Debug, PartialEq)]
pub struct ExternalReranker {
    pub url: String,
    pub api_key: String,
    pub model: String,
    /// `rag.external_reranker_timeout` in seconds; None: the host's own.
    pub timeout_s: Option<u64>,
}

/// Scores passages against a question with an external reranker (blocking): one score per
/// document, in their order, or why not.
pub trait Rerank: Send + Sync {
    fn rerank(&self, with: &ExternalReranker, query: &str, documents: &[String]) -> Result<Vec<f64>, String>;
}

impl Retrieval {
    /// From the saved settings (`key` → its JSON value); a missing or unreadable one keeps the default.
    pub fn from_settings(get: impl Fn(&str) -> Option<serde_json::Value>) -> Retrieval {
        let d = Retrieval::default();
        let number = |key: &str| get(key).and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()));
        let count = |key: &str, default: usize| number(key).filter(|n| *n >= 1.0).map_or(default, |n| n as usize);
        let chunk_size = count("rag.chunk_size", d.chunk_size);
        let overlap = number("rag.chunk_overlap").filter(|n| *n >= 0.0).map_or(d.chunk_overlap, |n| n as usize);
        Retrieval {
            top_k: count("rag.top_k", d.top_k),
            top_k_reranker: count("rag.top_k_reranker", d.top_k_reranker),
            hybrid: get("rag.enable_hybrid_search").and_then(|v| v.as_bool()).unwrap_or(d.hybrid),
            bm25_weight: number("rag.hybrid_bm25_weight").map_or(d.bm25_weight, |w| w.clamp(0.0, 1.0)),
            relevance_threshold: number("rag.relevance_threshold").unwrap_or(d.relevance_threshold),
            chunk_size,
            // Open WebUI refuses an overlap as large as the passage; here it is cut to half of it.
            chunk_overlap: if overlap >= chunk_size { chunk_size / 2 } else { overlap },
            reranker: {
                let text = |key: &str| get(key).and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
                let model = text("rag.reranking_model");
                (text("rag.reranking_engine") == "external" && !model.is_empty()).then(|| ExternalReranker {
                    url: text("rag.external_reranker_url"),
                    api_key: text("rag.external_reranker_api_key"),
                    model,
                    timeout_s: number("rag.external_reranker_timeout").filter(|t| *t > 0.0).map(|t| t as u64),
                })
            },
        }
    }
}

/// Whether the attachment has text a search can read.
pub fn readable(name: &str, media_type: &str, bytes: &[u8]) -> bool {
    if media_type.starts_with("image/")
        || media_type.starts_with("audio/")
        || media_type.starts_with("video/")
    {
        return false;
    }
    earendel_documents::Kind::of(name).is_some()
        || earendel_documents::attachment_text(name, &bytes[..bytes.len().min(64 * 1024)]).is_some()
}

/// Plain attachment text for indexing and exact searches. Keep offsets stable.
pub fn text_of(name: &str, bytes: &[u8]) -> Result<String, String> {
    attachment_text(name, bytes, false)
}

/// Keep physical page references in the text supplied directly to the chat.
pub fn text_for_chat(name: &str, bytes: &[u8]) -> Result<String, String> {
    attachment_text(name, bytes, true)
}

fn attachment_text(name: &str, bytes: &[u8], label_pdf: bool) -> Result<String, String> {
    if let Some(kind) = earendel_documents::Kind::of(name) {
        let document = match earendel_documents::helper() {
            Some(program) => earendel_documents::extract_in_child(
                &program,
                kind,
                bytes,
                &earendel_documents::LIMITS,
            ),
            None => earendel_documents::extract_in_thread(kind, bytes, &earendel_documents::LIMITS),
        }?;
        if label_pdf && kind == earendel_documents::Kind::Pdf {
            return Ok(document.pdf_context());
        }
        let pages: Vec<String> = document.pages.into_iter().map(|p| p.text).collect();
        return Ok(pages.join("\n\n"));
    }
    earendel_documents::attachment_text(name, bytes).ok_or_else(|| "unreadable".to_string())
}

/// Passages of about [`PASSAGE_CHARS`] overlapping by [`OVERLAP_CHARS`], cut at whitespace when
/// one is near; `(start, end, text)` in characters of `text`.
pub fn passages(text: &str) -> Vec<(usize, usize, String)> {
    passages_of(text, PASSAGE_CHARS, OVERLAP_CHARS)
}

/// Passages of about `size` characters overlapping by `overlap` (as [`passages`]).
pub fn passages_of(text: &str, size: usize, overlap: usize) -> Vec<(usize, usize, String)> {
    let (size, overlap) = (size.max(2), overlap.min(size.max(2) / 2));
    let chars: Vec<char> = text.chars().take(TEXT_CHARS).collect();
    let mut out = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let mut end = (start + size).min(chars.len());
        if end < chars.len() {
            if let Some(space) = (start + size / 2..end)
                .rev()
                .find(|&i| chars[i].is_whitespace())
            {
                end = space + 1;
            }
        }
        let piece: String = chars[start..end].iter().collect();
        if !piece.trim().is_empty() {
            out.push((start, end, piece));
        }
        if end >= chars.len() {
            break;
        }
        let mut next = end.saturating_sub(overlap).max(start + 1);
        while next < end && !chars[next - 1].is_whitespace() {
            next += 1;
        }
        start = next;
    }
    out
}

/// Starts the task that indexes attachments, and queues those a previous run left `pending` (never
/// a job's delivered ZIP an earlier build left so).
pub fn start_indexer(svc: &ChatService) {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    *svc.0.indexer.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx.clone());
    let pending: Vec<String> = svc
        .store()
        .read(|c| {
            let mut stmt = c.prepare(
                "SELECT id FROM attachments WHERE text_status = 'pending' AND source != 'job' ORDER BY created_at",
            )?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            Ok(rows.collect::<Result<Vec<String>, _>>()?)
        })
        .unwrap_or_default();
    for id in pending {
        let _ = tx.send(id);
    }
    let svc = svc.clone();
    tokio::spawn(async move {
        while let Some(id) = rx.recv().await {
            let worker = svc.clone();
            let done = tokio::task::spawn_blocking(move || {
                let embedder = worker.0.config.embedder.as_deref().filter(|e| !e.defer_until_search());
                index_with(&worker, &id, embedder, true)
            }).await;
            if let Ok(Err(e)) = done {
                eprintln!("earendel-chat: documents index: {}", e.message);
            }
        }
    });
}

/// Whether this service's indexer runs ([`start_indexer`]): a `pending` attachment will be indexed.
pub fn indexer_running(svc: &ChatService) -> bool {
    svc.0.indexer.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

pub fn queue(svc: &ChatService, attachment_id: &str) {
    if let Some(tx) = svc
        .0
        .indexer
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        let _ = tx.send(attachment_id.to_string());
    }
}

/// Explicitly index one attachment now, including its vectors when configured.
pub fn index(svc: &ChatService, attachment_id: &str) -> R<TextStatus> {
    index_with(svc, attachment_id, svc.0.config.embedder.as_deref(), false)
}

fn embed_passages(e: &dyn Embedder, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
    let mut all = Vec::with_capacity(texts.len());
    for batch in texts.chunks(16) {
        let vectors = e.embed(batch)?;
        if vectors.len() != batch.len() {
            return Err("the embedder returned another count".into());
        }
        all.extend(vectors);
    }
    if all.iter().any(|v| v.is_empty() || v.len() != all[0].len()) {
        return Err("the embedder returned inconsistent dimensions".into());
    }
    Ok(all)
}

fn index_with(svc: &ChatService, attachment_id: &str, embedder: Option<&dyn Embedder>, pending_only: bool) -> R<TextStatus> {
    let store = svc.store_of_row("attachments", attachment_id);
    let a = store.read(|c| store::get_attachment(c, attachment_id))?;
    // Pending recovery, an upload and rapid replacements can queue the same ID.
    // Only an explicit index request should rebuild a completed revision.
    if pending_only && a.text_status != TextStatus::Pending {
        return Ok(a.text_status);
    }
    let bytes = store.get_bytes(&a.sha256)?;
    let cut = svc.retrieval();
    let pieces = text_of(&a.name, &bytes).map(|t| passages_of(&t, cut.chunk_size, cut.chunk_overlap));
    let vectors = match (&pieces, embedder) {
        (Ok(p), Some(e)) if !p.is_empty() => {
            let texts: Vec<String> = p.iter().map(|(_, _, t)| t.clone()).collect();
            match embed_passages(e, &texts) {
                Ok(all) => Some((e.model(), all)),
                Err(err) => {
                    eprintln!(
                        "earendel-chat: no vectors for {}: {err}; words only",
                        a.name
                    );
                    None
                }
            }
        }
        _ => None,
    };
    let status = if pieces.is_ok() {
        TextStatus::Ready
    } else {
        TextStatus::Failed
    };
    store.write(|tx| {
        let t = &tx.tx;
        let mut a = match store::get_attachment(t, attachment_id) {
            // The card keeps its ID when Arc rewrites it. Never publish old passages
            // over the new revision or change its pending status to ready.
            Ok(current) if current.sha256 != a.sha256 => return Ok(current.text_status),
            Ok(current) => current,
            Err(_) => return Ok(TextStatus::None), // deleted meanwhile
        };
        delete_passages(t, "attachment_id = ?1", attachment_id)?;
        if let Ok(pieces) = &pieces {
            let table = match &vectors {
                Some((model, v)) if !v.is_empty() => Some(vector_table(t, model, v[0].len())?),
                _ => None,
            };
            for (i, (start, end, text)) in pieces.iter().enumerate() {
                t.execute("INSERT INTO passages (attachment_id, start, end, text) VALUES (?1, ?2, ?3, ?4)", params![attachment_id, *start as i64, *end as i64, text])?;
                let rowid = t.last_insert_rowid();
                if let (Some(table), Some((_, v))) = (&table, &vectors) {
                    if v[i].len() == table.1 {
                        t.execute("INSERT INTO passage_vectors (rowid, embedding) VALUES (?1, ?2)", params![rowid, blob(&v[i])])?;
                    }
                }
            }
        }
        a.text_status = status;
        t.execute("UPDATE attachments SET text_status = ?2 WHERE id = ?1", params![attachment_id, serde_json::to_value(status)?.as_str()])?;
        let conversation = a.conversation_id.clone();
        tx.emit(conversation.as_deref(), EventBody::AttachmentUpdated(a));
        Ok(status)
    })
}

/// Fill the requested scope from the existing text index. No second extraction or OCR,
/// and no SQLite lock held during inference. Commit all passages of a file together.
fn embed_missing(store: &store::Store, e: &dyn Embedder, dims: usize, conversation: Option<&str>, file: Option<&str>) -> R<()> {
    let model = e.model();
    let ids = store.read(|c| {
        let mut sql = String::from(
            "SELECT a.id FROM attachments a WHERE a.text_status = 'ready' AND a.source != 'job'
             AND (?1 IS NULL OR a.conversation_id = ?1) AND (?2 IS NULL OR a.id = ?2)
             AND EXISTS (SELECT 1 FROM passages p WHERE p.attachment_id = a.id)"
        );
        if vector_space(c, &model, dims)? {
            sql.push_str(" AND NOT EXISTS (SELECT 1 FROM passages p JOIN passage_vectors v ON v.rowid = p.id WHERE p.attachment_id = a.id)");
        }
        let mut stmt = c.prepare(&sql)?;
        let rows = stmt.query_map(params![conversation, file], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<String>, _>>()?)
    })?;
    for id in ids {
        let passages = |c: &Connection| -> R<(Vec<i64>, Vec<String>)> {
            let mut stmt = c.prepare(
                "SELECT p.id, p.text FROM passages p JOIN attachments a ON a.id = p.attachment_id
                 WHERE p.attachment_id = ?1 AND (?2 IS NULL OR a.conversation_id = ?2) ORDER BY p.id"
            )?;
            let rows = stmt.query_map(params![id, conversation], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?.into_iter().unzip())
        };
        let snapshot = store.read(passages)?;
        if snapshot.0.is_empty() {
            continue;
        }
        let vectors = match embed_passages(e, &snapshot.1) {
            Ok(v) if v[0].len() == dims => v,
            _ => {
                eprintln!("earendel-chat: could not embed passages; words only");
                break;
            }
        };
        store.write(|tx| {
            let c = &tx.tx;
            if passages(c)? != snapshot {
                return Ok(()); // Removed or reindexed while the engine was working.
            }
            vector_table(c, &model, dims)?;
            let mut insert = c.prepare(
                "INSERT INTO passage_vectors (rowid, embedding) SELECT ?1, ?2
                 WHERE NOT EXISTS (SELECT 1 FROM passage_vectors WHERE rowid = ?1)"
            )?;
            for (row, vector) in snapshot.0.iter().zip(&vectors) {
                insert.execute(params![row, blob(vector)])?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn vector_space(c: &Connection, model: &str, dimensions: usize) -> R<bool> {
    Ok(c.query_row(
        "SELECT EXISTS (SELECT 1 FROM passage_vectors_meta WHERE model = ?1 AND dimensions = ?2)",
        params![model, dimensions as i64],
        |r| r.get(0),
    )?)
}

/// The vector table for `model` with `dimensions`; a different model or size starts it again.
fn vector_table(c: &Connection, model: &str, dimensions: usize) -> R<(String, usize)> {
    if !vector_space(c, model, dimensions)? {
        c.execute_batch("DROP TABLE IF EXISTS passage_vectors; DELETE FROM passage_vectors_meta;")?;
        c.execute_batch(&format!(
            "CREATE VIRTUAL TABLE passage_vectors USING vec0(embedding float[{dimensions}])"
        ))?;
        c.execute(
            "INSERT INTO passage_vectors_meta (model, dimensions) VALUES (?1, ?2)",
            params![model, dimensions as i64],
        )?;
    }
    Ok((model.to_string(), dimensions))
}

fn has_vectors(c: &Connection) -> R<bool> {
    Ok(c.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE name = 'passage_vectors'",
        [],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

/// Gives the attachment `to` the passages (and vectors) of `from`, which reads the same bytes: a
/// fork's copy of a file is searchable at once, without reading or embedding it again.
pub fn copy_passages(c: &Connection, from: &str, to: &str) -> R<()> {
    let vectors = has_vectors(c)?;
    let rows: Vec<(i64, i64, i64, String)> = {
        let mut stmt = c.prepare("SELECT id, start, end, text FROM passages WHERE attachment_id = ?1 ORDER BY id")?;
        let rows = stmt.query_map([from], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    for (old, start, end, text) in rows {
        c.execute("INSERT INTO passages (attachment_id, start, end, text) VALUES (?1, ?2, ?3, ?4)", params![to, start, end, text])?;
        if vectors {
            let rowid = c.last_insert_rowid();
            c.execute("INSERT INTO passage_vectors (rowid, embedding) SELECT ?1, embedding FROM passage_vectors WHERE rowid = ?2", params![rowid, old])?;
        }
    }
    Ok(())
}

/// Deletes the passages (and their vectors) of the attachments `filter` selects (`?1` = `arg`).
pub fn delete_passages(c: &Connection, filter: &str, arg: &str) -> R<()> {
    if has_vectors(c)? {
        c.execute(&format!("DELETE FROM passage_vectors WHERE rowid IN (SELECT id FROM passages WHERE {filter})"), [arg])?;
    }
    c.execute(&format!("DELETE FROM passages WHERE {filter}"), [arg])?;
    Ok(())
}

fn blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

/// An FTS5 query that matches any of the words (each quoted: no operator injection).
pub fn words_query(q: &str) -> Option<String> {
    let words: Vec<String> = q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(32)
        .map(|w| format!("\"{}\"", w.to_lowercase()))
        .collect();
    (!words.is_empty()).then(|| words.join(" OR "))
}

/// `GET /documents/search`: passages of the conversation's readable attachments (or all).
pub fn search(
    svc: &ChatService,
    q: &str,
    conversation: Option<&str>,
    limit: usize,
) -> R<DocumentHits> {
    let limit = limit.clamp(1, 50);
    let pool = (limit * 4).max(40) as i64;
    let embedder = svc.0.config.embedder.clone();
    let query_vector = match &embedder {
        Some(e) if !q.trim().is_empty() => e.embed(&[q.to_string()]).ok().and_then(|mut v| v.pop().filter(|v| !v.is_empty())),
        _ => None,
    };
    // A temporary chat's files are searched in its own store; every other search is the person's.
    let store = conversation.map_or(svc.store(), |c| svc.store_of(c));
    if let (Some(e), Some(v)) = (&embedder, &query_vector) {
        embed_missing(store, e.as_ref(), v.len(), conversation, None)?;
    }
    store.read(|c| {
        let scope = "a.id = p.attachment_id AND (?2 IS NULL OR a.conversation_id = ?2)";
        let mut ranks: HashMap<i64, (f64, bool, bool)> = HashMap::new();
        if let Some(fts) = words_query(q) {
            let mut stmt = c.prepare(&format!(
                "SELECT p.id FROM passage_words w JOIN passages p ON p.id = w.rowid JOIN attachments a ON {scope} \
                 WHERE passage_words MATCH ?1 ORDER BY bm25(passage_words) LIMIT ?3"
            ))?;
            let ids = stmt.query_map(params![fts, conversation, pool], |r| r.get::<_, i64>(0))?;
            for (rank, id) in ids.enumerate() {
                let e = ranks.entry(id?).or_insert((0.0, false, false));
                e.0 += 1.0 / (RRF_K + rank as f64 + 1.0);
                e.1 = true;
            }
        }
        if let (Some(e), Some(v)) = (&embedder, &query_vector) {
            if vector_space(c, &e.model(), v.len())? {
                // In one conversation: its own passages ranked by distance (a global nearest-k
                // filtered afterwards would lose them when other chats hold nearer ones).
                // Everywhere: sqlite-vec's nearest-k.
                let sql = if conversation.is_some() {
                    "SELECT p.id FROM passages p JOIN attachments a ON a.id = p.attachment_id JOIN passage_vectors v ON v.rowid = p.id \
                     WHERE a.conversation_id = ?2 ORDER BY vec_distance_l2(v.embedding, ?1) LIMIT ?3"
                        .to_string()
                } else {
                    format!(
                        "SELECT p.id FROM (SELECT rowid, distance FROM passage_vectors WHERE embedding MATCH ?1 AND k = ?3) v \
                         JOIN passages p ON p.id = v.rowid JOIN attachments a ON {scope} ORDER BY v.distance"
                    )
                };
                let mut stmt = c.prepare(&sql)?;
                let ids = stmt.query_map(params![blob(v), conversation, pool], |r| r.get::<_, i64>(0))?;
                for (rank, id) in ids.enumerate() {
                    let e = ranks.entry(id?).or_insert((0.0, false, false));
                    e.0 += 1.0 / (RRF_K + rank as f64 + 1.0);
                    e.2 = true;
                }
            }
        }
        let mut ordered: Vec<(i64, (f64, bool, bool))> = ranks.into_iter().collect();
        ordered.sort_by(|a, b| b.1 .0.partial_cmp(&a.1 .0).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
        let mut hits = Vec::new();
        for (id, (score, words, vector)) in ordered.into_iter().take(limit) {
            let hit = c.query_row(
                "SELECT p.attachment_id, a.name, p.text, p.start, p.end FROM passages p JOIN attachments a ON a.id = p.attachment_id WHERE p.id = ?1",
                [id],
                |r| {
                    Ok(DocumentHit {
                        attachment_id: r.get(0)?,
                        name: r.get(1)?,
                        passage: r.get(2)?,
                        start: r.get(3)?,
                        end: r.get(4)?,
                        score,
                        matched: match (words, vector) {
                            (true, true) => MatchKind::Both,
                            (false, true) => MatchKind::Vector,
                            _ => MatchKind::Text,
                        },
                    })
                },
            )?;
            hits.push(hit);
        }
        Ok(DocumentHits { hits })
    })
}

/// One file's passages for a question, best first, as b17's chat finds a file's
/// (`query_doc`, `query_doc_with_hybrid_search` and `RerankCompressor` in Open WebUI's
/// `retrieval/utils.py`, no reranker): hybrid off, the `top_k` nearest the question by meaning
/// (cosine). Hybrid on, the `top_k` by words and the `top_k` by meaning (one side alone at weight 1
/// or 0), scored again by cosine, those under the threshold dropped, the best
/// `min(top_k, top_k_reranker)` kept. A file indexed with no vectors is embedded on demand
/// before the answer, when the question's own vector came back (b17
/// embeds a file before it is asked about); with no vectors still, it is read by words: its `top_k`
/// by bm25, `matched: text`.
/// What a search went without, of what the person's settings ask, is in [`Retrieved::fallbacks`].
pub fn retrieve(svc: &ChatService, q: &str, conversation: &str, attachment: &str, r: &Retrieval) -> R<Retrieved> {
    let mut fallbacks = Vec::new();
    let query_vector = match &svc.0.config.embedder {
        Some(e) if !q.trim().is_empty() => match e.embed(&[q.to_string()]).map(|mut v| v.pop().filter(|v| !v.is_empty())) {
            Ok(Some(v)) => Some(v),
            Ok(None) => {
                fallbacks.push(Fallback::QuestionNotEmbedded("no vector came back".into()));
                None
            }
            Err(e) => {
                fallbacks.push(Fallback::QuestionNotEmbedded(e));
                None
            }
        },
        _ => None,
    };
    if let (Some(e), Some(v)) = (&svc.0.config.embedder, &query_vector) {
        embed_missing(svc.store_of(conversation), e.as_ref(), v.len(), Some(conversation), Some(attachment))?;
    }
    let (hits, unembedded, reranker) = rank(svc, q, query_vector.as_deref(), conversation, attachment, r)?;
    if unembedded {
        fallbacks.push(Fallback::FileNotEmbedded);
    }
    fallbacks.extend(reranker.map(Fallback::RerankerFailed));
    Ok(Retrieved { hits, fallbacks })
}

/// The `call_id` prefix of the step a turn shows while it searches a file (a `search_document`
/// tool call made by the host, not by the model).
pub const SEARCH_STEP: &str = "search-document-";

/// A file's passages for a question ([`retrieve`]) and what the search went without.
#[derive(Debug, Clone)]
pub struct Retrieved {
    pub hits: Vec<DocumentHit>,
    pub fallbacks: Vec<Fallback>,
}

/// What a search went without, of what the person's settings ask.
#[derive(Debug, Clone, PartialEq)]
pub enum Fallback {
    /// The engine gave no vector for the question (its error): by words only.
    QuestionNotEmbedded(String),
    /// The file has no vectors and the engine could not embed it now: by words only.
    FileNotEmbedded,
    /// The reranker failed (its error): the candidates in the search's own order.
    RerankerFailed(String),
}

/// [`retrieve`]'s ranking; whether the file is ready with passages but none embedded while the
/// question has a vector; the reranker's failure.
fn rank(svc: &ChatService, q: &str, query_vector: Option<&[f32]>, conversation: &str, attachment: &str, r: &Retrieval) -> R<(Vec<DocumentHit>, bool, Option<String>)> {
    let mut rerank_failed = None;
    let store = svc.store_of(conversation);
    let k = r.top_k.max(1) as i64;
    let reranker = match (&r.reranker, &svc.0.config.reranker) {
        (Some(with), Some(rerank)) if r.hybrid => Some((with, rerank)),
        _ => None,
    };
    let (plan, unembedded) = store.read(|c| {
        let embedded = match (query_vector, &svc.0.config.embedder) {
            (Some(v), Some(e)) => {
                vector_space(c, &e.model(), v.len())?
                    && c.query_row(
                        "SELECT EXISTS (SELECT 1 FROM passages p JOIN passage_vectors v ON v.rowid = p.id WHERE p.attachment_id = ?1)",
                        [attachment],
                        |r| r.get::<_, bool>(0),
                    )?
            }
            _ => false,
        };
        let by_words = |limit: i64| -> R<Vec<(i64, f64)>> {
            let Some(fts) = words_query(q) else { return Ok(Vec::new()) };
            let mut stmt = c.prepare(
                "SELECT p.id, -bm25(passage_words) FROM passage_words w JOIN passages p ON p.id = w.rowid \
                 WHERE passage_words MATCH ?1 AND p.attachment_id = ?2 ORDER BY bm25(passage_words) LIMIT ?3",
            )?;
            let rows = stmt.query_map(params![fts, attachment, limit], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        };
        let plan = match (query_vector, embedded) {
            (Some(v), true) => {
                let query = blob(v);
                // Cosine similarity, as Chroma's `hnsw:space: cosine` and the compressor give it.
                let by_meaning = |limit: i64| -> R<Vec<(i64, f64)>> {
                    let mut stmt = c.prepare(
                        "SELECT p.id, 1.0 - vec_distance_cosine(v.embedding, ?1) AS s FROM passages p JOIN passage_vectors v ON v.rowid = p.id \
                         WHERE p.attachment_id = ?2 ORDER BY s DESC, p.id LIMIT ?3",
                    )?;
                    let rows = stmt.query_map(params![query, attachment, limit], |r| Ok((r.get(0)?, r.get(1)?)))?;
                    Ok(rows.collect::<Result<_, _>>()?)
                };
                if !r.hybrid {
                    Plan::Ranked(by_meaning(k)?.into_iter().map(|(id, s)| (id, s, MatchKind::Vector)).collect())
                } else {
                    let words: Vec<i64> = if r.bm25_weight > 0.0 { by_words(k)?.into_iter().map(|(id, _)| id).collect() } else { Vec::new() };
                    let meaning: Vec<i64> = if r.bm25_weight < 1.0 { by_meaning(k)?.into_iter().map(|(id, _)| id).collect() } else { Vec::new() };
                    // The ensemble (`EnsembleRetriever`): each side's weight over (rank + 60), the two
                    // weights at 1 when one side is alone, in order of first appearance.
                    let (w_words, w_meaning) = if r.bm25_weight >= 1.0 {
                        (1.0, 0.0)
                    } else if r.bm25_weight <= 0.0 {
                        (0.0, 1.0)
                    } else {
                        (r.bm25_weight, 1.0 - r.bm25_weight)
                    };
                    let mut candidates: Vec<Candidate> = Vec::new();
                    for id in words.iter().chain(&meaning) {
                        if candidates.iter().any(|c| c.id == *id) {
                            continue;
                        }
                        let rrf = |list: &[i64], weight: f64| list.iter().position(|x| x == id).map_or(0.0, |p| weight / (p as f64 + 1.0 + 60.0));
                        let cosine: f64 = c.query_row(
                            "SELECT 1.0 - vec_distance_cosine(embedding, ?1) FROM passage_vectors WHERE rowid = ?2",
                            params![query, id],
                            |r| r.get(0),
                        )?;
                        let text: String = c.query_row("SELECT text FROM passages WHERE id = ?1", [id], |r| r.get(0))?;
                        let kind = match (words.contains(id), meaning.contains(id)) {
                            (true, true) => MatchKind::Both,
                            (true, false) => MatchKind::Text,
                            _ => MatchKind::Vector,
                        };
                        candidates.push(Candidate { id: *id, text, kind, cosine, fused: rrf(&words, w_words) + rrf(&meaning, w_meaning) });
                    }
                    candidates.sort_by(|a, b| b.fused.partial_cmp(&a.fused).unwrap_or(std::cmp::Ordering::Equal));
                    Plan::Candidates(candidates)
                }
            }
            _ => Plan::Ranked(by_words(k)?.into_iter().map(|(id, s)| (id, s, MatchKind::Text)).collect()),
        };
        // A ready file can still lack vectors after a failed embedding request.
        let ready = c.query_row(
            "SELECT EXISTS (SELECT 1 FROM attachments a JOIN passages p ON p.attachment_id = a.id WHERE a.id = ?1 AND a.text_status = 'ready')",
            [attachment],
            |r| r.get::<_, bool>(0),
        )?;
        Ok((plan, query_vector.is_some() && !embedded && ready))
    })?;
    let ranked: Vec<(i64, f64, MatchKind)> = match plan {
        Plan::Ranked(ranked) => ranked,
        // `RerankCompressor`: the reranker's scores (no reranker: cosine), the threshold when it is
        // not 0, the best `top_k_reranker`, then `top_k` when it is smaller. A reranker that fails
        // leaves the ensemble's order, uncut but for `top_k` under `top_k_reranker`, as b17 does.
        Plan::Candidates(candidates) => {
            let texts: Vec<String> = candidates.iter().map(|c| c.text.clone()).collect();
            let scores = match reranker {
                Some((with, rerank)) => match rerank.rerank(with, q, &texts) {
                    Ok(scores) if scores.len() == candidates.len() => Some(scores),
                    Ok(scores) => {
                        eprintln!("earendel-chat: the reranker gave another count of scores; the ensemble's order");
                        rerank_failed = Some(format!("{} scores for {} passages", scores.len(), candidates.len()));
                        None
                    }
                    Err(e) => {
                        eprintln!("earendel-chat: reranker: {e}; the ensemble's order");
                        rerank_failed = Some(e);
                        None
                    }
                },
                None => Some(candidates.iter().map(|c| c.cosine).collect()),
            };
            match scores {
                Some(scores) => {
                    let mut scored: Vec<(i64, f64, MatchKind)> = candidates.iter().zip(scores).map(|(c, s)| (c.id, s, c.kind)).collect();
                    if r.relevance_threshold != 0.0 {
                        scored.retain(|(_, s, _)| *s >= r.relevance_threshold);
                    }
                    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
                    scored.truncate(r.top_k.min(r.top_k_reranker).max(1));
                    scored
                }
                None => {
                    let mut kept: Vec<(i64, f64, MatchKind)> = candidates.iter().map(|c| (c.id, c.fused, c.kind)).collect();
                    if r.top_k < r.top_k_reranker {
                        kept.truncate(r.top_k.max(1));
                    }
                    kept
                }
            }
        }
    };
    let hits = store.read(|c| {
        let mut hits = Vec::new();
        for (id, score, matched) in ranked {
            hits.push(c.query_row(
                "SELECT p.attachment_id, a.name, p.text, p.start, p.end FROM passages p JOIN attachments a ON a.id = p.attachment_id WHERE p.id = ?1",
                [id],
                |r| Ok(DocumentHit { attachment_id: r.get(0)?, name: r.get(1)?, passage: r.get(2)?, start: r.get(3)?, end: r.get(4)?, score, matched }),
            )?);
        }
        Ok(hits)
    })?;
    Ok((hits, unembedded, rerank_failed))
}

/// What [`rank`] found in the store: the passages in their order, or hybrid search's candidates for
/// the compressor (scored again by the reranker or by cosine).
enum Plan {
    Ranked(Vec<(i64, f64, MatchKind)>),
    Candidates(Vec<Candidate>),
}

/// A hybrid candidate: its passage, how it was found, its cosine with the question and its score in
/// the ensemble (weighted reciprocal rank).
struct Candidate {
    id: i64,
    text: String,
    kind: MatchKind,
    cosine: f64,
    fused: f64,
}

/// `GET /search`: conversations by title and by the words of their questions and answers.
pub fn search_chats(svc: &ChatService, q: &str, limit: usize) -> R<SearchHits> {
    let limit = limit.clamp(1, 100) as i64;
    let q = q.trim();
    if q.is_empty() {
        return Ok(SearchHits { hits: vec![] });
    }
    svc.store().read(|c| {
        let mut hits = Vec::new();
        let like = format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let mut stmt = c.prepare("SELECT id, title, updated_at FROM conversations WHERE title LIKE ?1 ESCAPE '\\' ORDER BY updated_at DESC LIMIT ?2")?;
        let rows = stmt.query_map(params![like, limit], |r| Ok(SearchHit { conversation_id: r.get(0)?, message_id: None, title: r.get::<_, String>(1)?, snippet: String::new(), at: r.get(2)? }))?;
        for row in rows {
            let mut hit = row?;
            hit.snippet = hit.title.clone();
            hits.push(hit);
        }
        if let Some(fts) = words_query(q) {
            let mut stmt = c.prepare(
                "SELECT t.conversation_id, t.message_id, c.title, snippet(message_text, 0, '', '', '…', 16), m.created_at \
                 FROM message_text t JOIN conversations c ON c.id = t.conversation_id JOIN messages m ON m.id = t.message_id \
                 WHERE message_text MATCH ?1 ORDER BY bm25(message_text) LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![fts, limit], |r| Ok(SearchHit { conversation_id: r.get(0)?, message_id: r.get(1)?, title: r.get(2)?, snippet: r.get(3)?, at: r.get(4)? }))?;
            for row in rows {
                hits.push(row?);
            }
        }
        hits.truncate(limit as usize);
        Ok(SearchHits { hits })
    })
}
