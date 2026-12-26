//! Earendel's own chat (0.5.0, docs/0.5.0/chat-protocol.md), served by the host under
//! `/earendel/chat/v1` next to Open WebUI, which keeps running untouched until the new interface
//! replaces it. Storage, API and event stream are the `earendel-chat` crate; this module gives it
//! the host's pieces: Arc's turns ([`runner`]), the command approvals of its jobs ([`gate`]), the
//! engine's readiness and models, page fetching and, when turned on, embeddings for documents.
//!
//! Data: `<support>/chat/` (chat.db, files/, session-token). The session token is the only gate
//! on these routes (§2): the app reads it from the file and hands it to its web view.

pub mod gate;
pub mod fence;
pub mod journal;
pub mod diagnostics;
pub mod pdf_preview;
mod project_inputs;
mod recovery;
pub mod project_git;
pub mod runner;
mod titles;
pub mod tools;
pub mod context;
pub mod vision;
pub mod web;
pub mod person;
pub mod onboarding;
pub mod speech;
pub mod arc;
pub mod developer;
pub mod cloud;
pub mod language;
pub mod open_webui;
pub mod skills;
mod auto_skills;
pub mod workspace_model;
pub mod time;
pub mod tool_menu;
pub mod builtins;
pub mod knowledge;

use earendel_chat::model::{ModelChoice, ModelList, Ready, ReasoningLevel};
use earendel_chat::{ChatService, Config};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

static SERVICE: OnceLock<Option<ChatService>> = OnceLock::new();
/// The person typed in the chat (`POST /activity`): the app's own check stops (see [`watch_activity`]).
static ACTIVITY: OnceLock<tokio::sync::mpsc::UnboundedSender<()>> = OnceLock::new();

/// The host's admission (`Host::admission`): a restore, a data change or a recipe edit holds it while
/// it writes a project, and an Open WebUI chat's job while it starts. Set once at the host's start.
static ADMISSION: OnceLock<Arc<tokio::sync::Mutex<()>>> = OnceLock::new();

/// At the host's start: the chat's jobs start only when the host admits them, as the Open WebUI
/// chat's jobs do.
pub fn set_admission(admission: Arc<tokio::sync::Mutex<()>>) {
    let _ = ADMISSION.set(admission);
}

/// The host's admission, None before the host set it (a test without a host).
pub fn admission() -> Option<Arc<tokio::sync::Mutex<()>>> {
    ADMISSION.get().cloned()
}

/// Whether a job of this chat is running or stopping. Only when the chat is open: one that never
/// opened has no jobs. A store that cannot be read counts as working (never write under a job).
pub fn jobs_running() -> bool {
    any_of("SELECT EXISTS (SELECT 1 FROM jobs WHERE status IN ('running', 'stopping'))")
}

/// Whether this chat is working: an answer queued or being written, or a job running or stopping.
/// Background model work waits for it as for the Open WebUI chat's turns (`Host::idle`).
pub fn working() -> bool {
    any_of(
        "SELECT EXISTS (SELECT 1 FROM messages WHERE role = 'assistant' AND status IN ('queued', 'running')) \
            OR EXISTS (SELECT 1 FROM jobs WHERE status IN ('running', 'stopping'))",
    )
}

/// This chat's working conversations as the status bar's rows (`{chat_id, model, elapsed_ms}`): an
/// answer queued or being written (its model, counted from its start), else a job running or
/// stopping (its answer's model, the job's, else its conversation's; counted from the job's start).
/// Only once the chat is open.
pub fn working_turns() -> Vec<Value> {
    let Some(chat) = SERVICE.get().and_then(Option::as_ref) else { return Vec::new() };
    let now = earendel_chat::store::now_ms();
    // Temporary chats work too (1.39.0): both stores.
    let read = chat.stores().iter().try_fold(Vec::new(), |mut all, store| store.read(|c| {
        let mut stmt = c.prepare(
            "SELECT m.conversation_id, COALESCE(m.model, c.model, ''), MIN(m.created_at) FROM messages m \
               JOIN conversations c ON c.id = m.conversation_id \
               WHERE m.role = 'assistant' AND m.status IN ('queued', 'running') GROUP BY m.conversation_id \
             UNION ALL \
             SELECT j.conversation_id, COALESCE(jm.model, c.model, ''), MIN(j.started_at) FROM jobs j \
               LEFT JOIN conversations c ON c.id = j.conversation_id \
               LEFT JOIN messages jm ON jm.id = json_extract(j.data, '$.message_id') \
               WHERE j.status IN ('running', 'stopping') AND j.conversation_id NOT IN \
                 (SELECT conversation_id FROM messages WHERE role = 'assistant' AND status IN ('queued', 'running')) \
               GROUP BY j.conversation_id",
        )?;
        let rows = stmt.query_map([], |r| {
            let started: i64 = r.get(2)?;
            Ok(serde_json::json!({"chat_id": r.get::<_, String>(0)?, "model": r.get::<_, String>(1)?, "elapsed_ms": (now - started).max(0)}))
        })?;
        all.extend(rows.collect::<Result<Vec<_>, _>>()?);
        Ok(all)
    }));
    read.unwrap_or_else(|e| {
        eprintln!("[earendel-host] chat: the working conversations: {}", e.message);
        Vec::new()
    })
}

fn any_of(sql: &str) -> bool {
    let Some(chat) = SERVICE.get().and_then(Option::as_ref) else { return false };
    chat.stores().iter().try_fold(false, |any, store| Ok::<_, earendel_chat::store::StoreError>(any || store.read(|c| Ok(c.query_row(sql, [], |r| r.get::<_, bool>(0))?))?)).unwrap_or_else(|e| {
        eprintln!("[earendel-host] chat: what is working: {}", e.message);
        true
    })
}

/// Inside the host's LocalSet: «Verifica Earendel» gives the engine back when the person types in
/// the chat, as the old chat page's ping did (`/earendel/verification/activity`). One person on
/// this Mac: the chat's session is enough to stop it.
pub fn watch_activity(host: std::sync::Arc<crate::task_loop::Host>) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    if ACTIVITY.set(tx).is_err() {
        return;
    }
    tokio::task::spawn_local(async move {
        while rx.recv().await.is_some() {
            let runner = &host.services.verification;
            if runner.busy() {
                let _ = runner.stop("user_activity").await;
            }
        }
    });
}

/// `<support>/chat`.
pub fn data_dir() -> PathBuf {
    crate::external::support_dir().join("chat")
}

fn get_json(path: &str, timeout: f64) -> Option<Value> {
    use crate::resident_model::io::{urlopen, HttpRequest, Overrides};
    let request = HttpRequest {
        url: format!("{}{path}", crate::chat_agent::ollama_url()),
        method: Some("GET".into()),
        data: None,
        headers: vec![],
        timeout: Some(timeout),
        as_request: false,
        read_limit: None,
    };
    serde_json::from_slice(&urlopen(&Overrides::none(), &request).ok()?).ok()
}

/// The engine's models now (`/api/tags`), by caller name.
fn installed() -> Option<Vec<String>> {
    let tags = get_json("/api/tags", 1.0)?;
    Some(tags["models"].as_array()?.iter().filter_map(|m| m["name"].as_str().map(str::to_string)).collect())
}

/// Whether `earendel-setup setup-runner` is running: `<support>/setup-running` names a live process.
pub fn setup_running(support: &std::path::Path) -> bool {
    let Some(pid) = std::fs::read_to_string(support.join("setup-running")).ok().and_then(|t| t.trim().parse::<i32>().ok()).filter(|p| *p > 0) else {
        return false;
    };
    // SAFETY: signal 0 only asks whether the process exists; EPERM means it does (another user's).
    unsafe { libc::kill(pid, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
}

fn readiness() -> (Ready, Vec<String>) {
    let (ready, mut reasons) = engine_readiness();
    if setup_running(&crate::external::support_dir()) {
        reasons.push("setup_running".into());
    }
    (ready, reasons)
}

fn engine_readiness() -> (Ready, Vec<String>) {
    match installed() {
        None => (Ready { host: true, engine: false, models: false }, vec!["engine_unreachable".into()]),
        Some(names) => {
            let models = crate::chat_agent::CHAT_MODELS.iter().any(|m| names.iter().any(|n| n == m));
            let reasons = if models { vec![] } else { vec!["no_chat_model".into()] };
            (Ready { host: true, engine: true, models }, reasons)
        }
    }
}

/// A model's download under way (the engine's `GET /earendel/downloads`, rows by caller name).
fn downloading(rows: &Option<Value>, id: &str) -> Option<earendel_chat::model::Progress> {
    let row = rows.as_ref()?["models"].as_array()?.iter().find(|r| r["name"] == id)?;
    matches!(row["state"].as_str(), Some("downloading" | "queued")).then(|| earendel_chat::model::Progress {
        done: row["done_bytes"].as_i64().unwrap_or(0),
        total: row["total_bytes"].as_i64().unwrap_or(0),
    })
}

/// Native chat and the bundled engine share these markers. Ollama preserves
/// only the error string on a refused turn, not extra JSON fields.
pub const MEMORY_REFUSAL: &str = "earendel_memory_refusal: ";
pub const AUTO_STAND_IN: &str = "earendel_auto_stand_in";

/// Never pick an arbitrary loaded level. The engine must have admitted this
/// resident for the exact planned model in the same snapshot.
fn auto_stand_in(rows: &Option<Value>) -> Option<&str> {
    let rows = rows.as_ref()?;
    let advice = &rows["auto_stand_in"];
    let asked = rows["working"].as_str()?;
    let by = advice["model"].as_str()?;
    if advice["asked"] != asked || asked == by
        || ![asked, by].iter().all(|id| crate::chat_agent::CHAT_MODELS.contains(id)) {
        return None;
    }
    let models = rows["models"].as_array()?;
    let ready = |id: &str, state: &str| models.iter().any(|m| m["name"] == id && m["usable"] == true && m["state"] == state);
    (ready(asked, "downloaded") && ready(by, "loaded")).then_some(by)
}

/// Auto's model (no model chosen): the current stand-in or the engine's working level (`GET /earendel/downloads` «working», a
/// chat level's caller name), as 0.5.0's chat had it for its default (setup pinned Open WebUI's
/// DEFAULT_MODELS to it); else Light's name, as before. Light's name in a person's call is their pick
/// to an engine that keeps one model (6a, trunk build 9b9198f22: the 64 GB Mac sent Qwen4 away for
/// Gemma 4 E4B, 11 s, and back for the job).
pub(crate) fn auto_model_in(rows: &Option<Value>) -> String {
    auto_stand_in(rows)
        .or_else(|| rows.as_ref().and_then(|r| r["working"].as_str()))
        .filter(|w| crate::chat_agent::CHAT_MODELS.contains(w))
        .unwrap_or(crate::chat_agent::DEFAULT_MODEL)
        .to_string()
}

/// A chat level not on this Mac yet (`rows`: the engine's `GET /earendel/downloads`) answers with
/// the engine's stand-in asked by its own name, and the answer opens with the line the engine would
/// write. `(stand-in's name, opening line)`; `None` when `model` is there, skipped for memory, or
/// nothing can stand in. The engine answers a missing level under its stand-in's name, and the
/// turn's stream refuses another name (rc.6 from zero, 2026-12-07: Auto asked Arc Heavy at 4 %,
/// Arc Light answered and the first message failed `local_model_invalid` in 66 ms), as a project
/// job did before `job_stand_in` (2026-12-01).
pub(crate) fn chat_stand_in(rows: &Option<Value>, model: &str) -> Option<(String, String)> {
    let rows = rows.as_ref()?;
    let models = rows["models"].as_array()?;
    let row = models.iter().find(|m| m["name"] == model)?;
    if row["usable"] == true || row["state"] == "skipped" {
        return None;
    }
    let stand_in = crate::developer_runtime::download_stand_in(rows, models, row)?;
    let (name, answering, label) = (stand_in["name"].as_str()?, stand_in["label"].as_str()?, row["label"].as_str()?);
    let downloading = row["state"] == "downloading";
    let percent = row["percent"].as_f64().filter(|_| downloading);
    let eta = row["eta_s"].as_f64().filter(|_| downloading);
    Some((name.to_string(), crate::heavy_model::downloading_chat_note(label, percent, eta, answering)))
}

/// A chat level not on this Mac yet with nothing to stand in for it (Light at first start, the person
/// in the chat through «Enter now» before it arrived): the answer says so and when, as the engine says
/// it for pictures, never a model error. `None` when `model` is there or something stands in.
pub(crate) fn chat_waiting(rows: &Option<Value>, model: &str) -> Option<String> {
    let rows = rows.as_ref()?;
    let models = rows["models"].as_array()?;
    let row = models.iter().find(|m| m["name"] == model)?;
    if row["usable"] == true || row["state"] == "skipped" || crate::developer_runtime::download_stand_in(rows, models, row).is_some() {
        return None;
    }
    // The level that arrives first is the one downloading now (Light at first start, while Auto's Heavy
    // waits in the queue: rc.7 from zero named Heavy, 2026-12-08).
    let chat = |m: &&Value| matches!(m["role"].as_str(), Some("light" | "medium" | "heavy"));
    let first = models.iter().filter(chat).find(|m| m["state"] == "downloading").unwrap_or(row);
    let downloading = first["state"] == "downloading";
    let progress = crate::heavy_model::downloading_text(first["percent"].as_f64().filter(|_| downloading), first["eta_s"].as_f64().filter(|_| downloading));
    Some(crate::language::trf!("{} {}: è il primo modello di chat, e ti rispondo appena ha finito. Riprova tra poco.", first["label"].as_str()?, progress))
}

/// The model a project job runs on, and the line it opens with when another level stands in:
/// the person's pick (`picked`, `model` already resolved for the answer: a workspace model's base, a
/// level still downloading by its stand-in), else the engine's working level. Older engines
/// without a plan default to Heavy. `said`: the answer already opened with the stand-in's line.
pub(crate) fn job_model(picked: bool, model: &str, rows: &Option<Value>, said: bool) -> (String, Option<String>) {
    if (picked && crate::chat_agent::CHAT_MODELS.contains(&model)) || auto_stand_in(rows) == Some(model) {
        return (model.to_string(), None);
    }
    // A model can be installed from a previous, larger budget. "downloaded" says
    // nothing about whether it fits. Keep the engine's plan from this same turn.
    if !picked && crate::chat_agent::CHAT_MODELS.contains(&model)
        && rows.as_ref().is_some_and(|r| r["working"] == model
            && r["models"].as_array().is_some_and(|ms| ms.iter().any(|m| m["name"] == model && m["usable"] == true))) {
        return (model.to_string(), None);
    }
    // Heavy skipped for this Mac's memory never arrives: Auto's project runs on the answer's model.
    if rows.as_ref().and_then(crate::heavy_model::skipped_heavy_text).is_some() && crate::chat_agent::CHAT_MODELS.contains(&model) {
        return (model.to_string(), None);
    }
    match chat_stand_in(rows, crate::heavy_model::MODEL) {
        Some((name, line)) => (name, (!said).then_some(line)),
        None => (crate::heavy_model::MODEL.to_string(), None),
    }
}

/// [`auto_model_in`] of the engine now.
pub(crate) fn auto_model() -> String {
    auto_model_in(&get_json("/earendel/downloads", 1.0))
}

fn models() -> ModelList {
    // The reasoning table reads each model file's template: the page waits up to 3 s for it too.
    model_list(&get_json("/api/tags", 1.0).unwrap_or(Value::Null), &get_json("/earendel/downloads", 1.0), &get_json("/earendel/reasoning", 3.0))
}

/// An Arc level's words, as the engine's `Role::label` says them.
fn slot_words(slot: &str) -> &'static str {
    match slot {
        "light" => "Arc Light",
        "medium" => "Arc Medium",
        _ => "Arc Heavy",
    }
}

/// A model's reasoning levels from the engine's table (`GET /earendel/reasoning`, keyed by the caller's
/// name: what the template of the file the level holds really reads, earendel_core::thinking), ids
/// verbatim and in order, words in the app's language, as the page and Settings show them; `fallback`
/// when the table has no row for it.
fn levels(table: &Option<Value>, id: &str, fallback: Vec<ReasoningLevel>) -> Vec<ReasoningLevel> {
    let english = earendel_i18n::english();
    let Some(rows) = table.as_ref().and_then(|t| t["models"][id]["levels"].as_array()) else { return fallback };
    rows.iter()
        .filter_map(|l| {
            let id = l["id"].as_str().filter(|s| !s.is_empty())?;
            let (name, hint) = if english { ("en", "hint_en") } else { ("it", "hint_it") };
            Some(ReasoningLevel {
                id: id.into(),
                name: l[name].as_str().unwrap_or(id).into(),
                hint: l[hint].as_str().filter(|h| !h.is_empty()).map(String::from),
            })
        })
        .collect()
}

/// On and off, the levels the engine maps for every model (the page's own rows while the table is not known).
fn on_off() -> Vec<ReasoningLevel> {
    let english = earendel_i18n::english();
    earendel_core::thinking::levels(earendel_core::thinking::Control::Unknown)
        .iter()
        .map(|l| ReasoningLevel { id: l.id.into(), name: (if english { l.en } else { l.it }).into(), hint: Some((if english { l.hint_en } else { l.hint_it }).into()) })
        .collect()
}

/// The three chat models, then the cloud models the engine lists now (`cloud::listed`: on, keyed
/// and priced, or the ChatGPT plan signed in), from the engine's `/api/tags` body. Each level is named
/// by the model it holds now and its quantization (`/earendel/downloads`: title, quant, as the page's
/// selector), and offers that model's own reasoning levels (`/earendel/reasoning`, `table`).
fn model_list(tags: &Value, rows: &Option<Value>, table: &Option<Value>) -> ModelList {
    let names: Vec<&str> = tags["models"].as_array().into_iter().flatten().filter_map(|m| m["name"].as_str()).collect();
    let slots = ["light", "medium", "heavy"];
    let mut models: Vec<ModelChoice> = crate::chat_agent::CHAT_MODELS
        .iter()
        .zip(slots)
        .map(|(id, slot)| {
            let row = rows.as_ref().and_then(|r| r["models"].as_array()?.iter().find(|r| r["name"] == *id).cloned());
            let text = |key: &str| row.as_ref().and_then(|r| r[key].as_str()).filter(|s| !s.is_empty()).map(String::from);
            let title = text("title").or_else(|| table.as_ref().and_then(|t| t["models"][*id]["title"].as_str()).filter(|s| !s.is_empty()).map(String::from));
            let words = text("label").unwrap_or_else(|| slot_words(slot).into());
            ModelChoice {
                id: id.to_string(),
                slot: Some(slot.into()),
                label: title.is_some().then(|| words.clone()),
                quant: title.as_ref().and(text("quant")),
                name: title.unwrap_or(words),
                // A level the engine lists but keeps for a download on request (Medium on a first start: «On
                // this Mac» with no file, founder 2026-12-08) offers its download instead of a choice.
                available: names.iter().any(|n| n == id) && !row.as_ref().is_some_and(|r| r["state"] == "on_request" && r["usable"] != true),
                reason: None,
                downloading: downloading(rows, id),
                state: text("state"),
                reasoning: levels(table, id, on_off()),
                // It reads pictures with its projector, once on disk (2026-12-11).
                vision: tags["models"].as_array().into_iter().flatten().any(|m| m["name"] == *id && m["earendel_vision"] == true),
                cloud: false,
                base: None,
                description: None,
                defaults: None,
            }
        })
        .collect();
    models.extend(cloud::listed(tags).into_iter().map(|m| ModelChoice {
        reasoning: levels(table, &m.name, Vec::new()),
        id: m.name,
        slot: None,
        name: m.label,
        label: None,
        quant: None,
        available: true,
        reason: None,
        downloading: None,
        state: None,
        vision: false,
        cloud: true,
        base: None,
        description: None,
        defaults: None,
    }));
    ModelList { models, default: Some(auto_model_in(rows)) }
}

/// How the chat's files are searched: by meaning through the engine ([`EngineEmbedder`]), with the
/// person's Documents settings ([`documents_settings`]), as b17's chat searches them (1.44.0).
pub fn documents_search() -> (
    Option<Arc<dyn earendel_chat::documents::Embedder>>,
    Option<Box<dyn Fn() -> earendel_chat::documents::Retrieval + Send + Sync>>,
    Option<Arc<dyn earendel_chat::documents::Rerank>>,
) {
    (Some(Arc::new(EngineEmbedder)), Some(Box::new(documents_settings)), Some(Arc::new(ExternalRerank)))
}

/// The person's external reranker, called as Open WebUI's `ExternalReranker` calls it: `POST url`
/// with `{model, query, documents, top_n}` and `Authorization: Bearer <key>`; the scores are the
/// `results`' `relevance_score` in the order of their `index`. With no timeout in the settings it
/// waits [`RERANK_TIMEOUT_S`] (Open WebUI would wait without end).
pub struct ExternalRerank;

/// How long a reranker may take when the settings give no timeout.
pub const RERANK_TIMEOUT_S: u64 = 30;

impl earendel_chat::documents::Rerank for ExternalRerank {
    fn rerank(&self, with: &earendel_chat::documents::ExternalReranker, query: &str, documents: &[String]) -> Result<Vec<f64>, String> {
        use crate::resident_model::io::{urlopen, HttpRequest, Overrides};
        if !with.url.starts_with("http://") && !with.url.starts_with("https://") {
            return Err(format!("no reranker address ({:?})", with.url));
        }
        let body = serde_json::json!({"model": with.model, "query": query, "documents": documents, "top_n": documents.len()});
        let request = HttpRequest {
            url: with.url.clone(),
            method: Some("POST".into()),
            data: Some(body.to_string().into_bytes()),
            headers: vec![("Content-Type".into(), "application/json".into()), ("Authorization".into(), format!("Bearer {}", with.api_key))],
            timeout: Some(with.timeout_s.unwrap_or(RERANK_TIMEOUT_S) as f64),
            as_request: false,
            read_limit: Some(16 << 20),
        };
        let raw = urlopen(&Overrides::none(), &request).map_err(|e| e.message.clone())?;
        let reply: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
        let mut results: Vec<(u64, f64)> = reply["results"]
            .as_array()
            .ok_or("no results in the reranker's answer")?
            .iter()
            .map(|r| Ok((r["index"].as_u64().ok_or("a result without index")?, r["relevance_score"].as_f64().ok_or("a result without relevance_score")?)))
            .collect::<Result<_, String>>()?;
        results.sort_by_key(|(i, _)| *i);
        Ok(results.into_iter().map(|(_, s)| s).collect())
    }
}

/// The person's Documents settings (View › Admin › Documents), from Open WebUI's `config` table,
/// opened read only (`EARENDEL_OPENWEBUI_DATA`, else its folder in Application Support); Open
/// WebUI's defaults when it has none. Never the real support folder under test isolation.
pub fn documents_settings() -> earendel_chat::documents::Retrieval {
    use earendel_chat::documents::Retrieval;
    let data = std::env::var("EARENDEL_OPENWEBUI_DATA")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::external::support_dir().join("open-webui"));
    let file = data.join("webui.db");
    if !file.is_file() || (crate::resident_model::io::test_isolation() && crate::resident_model::io::in_real_support(&file)) {
        return Retrieval::default();
    }
    let Ok(db) = rusqlite::Connection::open_with_flags(&file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return Retrieval::default();
    };
    let _ = db.busy_timeout(Duration::from_millis(500));
    Retrieval::from_settings(|key| {
        let raw: String = db.query_row("SELECT CAST(value AS TEXT) FROM config WHERE key = ?1", [key], |r| r.get(0)).ok()?;
        serde_json::from_str(&raw).ok()
    })
}

/// `qwen3-embedding:4b` through the engine's `/api/embed`, as b17's chat embeds a file and a
/// question (`RAG_EMBEDDING_ENGINE=ollama`, the same body: no `keep_alive`, `truncate`): the chat's
/// files are searched by meaning, as the person's Documents settings say. The engine failing, a
/// file is read by words (FTS5). The lessons keep their own switch (`EARENDEL_LESSON_EMBED`).
pub struct EngineEmbedder;

/// How long one embedding request may take (a batch of 16 passages, or a question). Not measured yet:
/// to be set from the p95 of one embed in the engine window, with a margin. While a turn waits on it
/// the answer shows its file search's step (1.45.2).
pub const EMBED_TIMEOUT_S: f64 = 120.0;

impl earendel_chat::documents::Embedder for EngineEmbedder {
    // Whole files and tables already have a direct path to the working model.
    fn defer_until_search(&self) -> bool {
        true
    }

    fn model(&self) -> String {
        crate::lessons::EMBED_MODEL.into()
    }
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        use crate::resident_model::io::{urlopen, HttpRequest, Overrides};
        let body = serde_json::json!({"input": texts, "model": crate::lessons::EMBED_MODEL, "truncate": true});
        let request = HttpRequest {
            url: format!("{}/api/embed", crate::chat_agent::ollama_url()),
            method: Some("POST".into()),
            data: Some(body.to_string().into_bytes()),
            headers: vec![("Content-Type".into(), "application/json".into())],
            timeout: Some(EMBED_TIMEOUT_S),
            as_request: false,
            read_limit: None,
        };
        let raw = urlopen(&Overrides::none(), &request).map_err(|e| e.message.clone())?;
        let reply: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
        let rows = reply["embeddings"].as_array().ok_or("no embeddings")?;
        Ok(rows.iter().map(|r| r.as_array().map(|v| v.iter().filter_map(Value::as_f64).map(|x| x as f32).collect()).unwrap_or_default()).collect())
    }
}

/// A page for `POST /attachments/url`, through the host's web reader.
fn fetch(url: &str) -> Result<(Vec<u8>, String, String), String> {
    let web = crate::web_search::shared().ok_or("web reading is off")?;
    let page = web.page(url, 0, earendel_web::MAX_PAGE_CHARS);
    if page.status != earendel_web::PageStatus::Ok {
        return Err(if page.message.is_empty() { format!("{:?}", page.status) } else { page.message });
    }
    let name = if page.title.trim().is_empty() { page.final_url.clone() } else { page.title.clone() };
    Ok((page.text.into_bytes(), "text/plain; charset=utf-8".into(), name))
}

/// The new chat's conversations with an answer queued or running, or a job still running: the
/// routines wait for them as for the old chat's turns, and a routine's run in one has not ended.
pub fn working_conversations() -> Vec<String> {
    let Some(chat) = service() else { return Vec::new() };
    let read = chat.stores().iter().try_fold(Vec::new(), |mut all, store| store.read(|c| {
        let mut stmt = c.prepare(
            "SELECT conversation_id FROM messages WHERE role = 'assistant' AND status IN ('queued', 'running') \
             UNION SELECT conversation_id FROM jobs WHERE status IN ('running', 'stopping')",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        all.extend(rows.collect::<Result<Vec<_>, _>>()?);
        Ok(all)
    }));
    match read {
        Ok(ids) => ids,
        Err(e) => {
            eprintln!("[earendel-host] chat: the working conversations: {}", e.message);
            Vec::new()
        }
    }
}

/// How a conversation of this chat ended, as the routines read a run's end (`state::job_result`'s
/// words): None while an answer or a job of it still works, or when it has no answer yet; else its
/// last answer's job delivered → `delivered`, stopped → `cancelled`, failed → `failed`; an answer with
/// no job → `answered`; a stopped answer `cancelled`; a failed or empty one `failed`.
pub fn conversation_end(id: &str) -> Option<&'static str> {
    let chat = service()?;
    let read = chat.store_of(id).read(|c| {
        use rusqlite::OptionalExtension;
        let working: i64 = c.query_row(
            "SELECT (SELECT COUNT(*) FROM messages WHERE conversation_id = ?1 AND role = 'assistant' AND status IN ('queued', 'running')) \
                  + (SELECT COUNT(*) FROM jobs WHERE conversation_id = ?1 AND status IN ('running', 'stopping'))",
            [id],
            |r| r.get(0),
        )?;
        if working > 0 {
            return Ok(None);
        }
        let last = c
            .query_row(
                "SELECT id, status FROM messages WHERE conversation_id = ?1 AND role = 'assistant' ORDER BY created_at DESC LIMIT 1",
                [id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        let Some((message, status)) = last else { return Ok(None) };
        let job = c
            .query_row(
                "SELECT status FROM jobs WHERE conversation_id = ?1 AND json_extract(data, '$.message_id') = ?2 ORDER BY started_at DESC LIMIT 1",
                [id, message.as_str()],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        Ok(Some(end_word(&status, job.as_deref())))
    });
    match read {
        Ok(end) => end,
        Err(e) => {
            eprintln!("[earendel-host] chat: how conversation {id} ended: {}", e.message);
            None
        }
    }
}

/// [`conversation_end`]'s word for an answer's status and its job's.
pub fn end_word(answer: &str, job: Option<&str>) -> &'static str {
    match (answer, job) {
        (_, Some("delivered")) => "delivered",
        (_, Some("stopped")) | ("stopped", _) => "cancelled",
        (_, Some(_)) => "failed",
        ("complete", None) => "answered",
        _ => "failed",
    }
}

/// The built web chat (chat protocol §2.1): `EARENDEL_CHAT_UI_DIR`, else `chat-ui` beside the
/// host's binary (the app's Resources), when it holds an `index.html`.
pub fn ui_dir() -> Option<PathBuf> {
    let dir = match std::env::var("EARENDEL_CHAT_UI_DIR") {
        Ok(d) if !d.trim().is_empty() => PathBuf::from(d),
        _ => std::env::current_exe().ok()?.parent()?.join("chat-ui"),
    };
    dir.join("index.html").is_file().then_some(dir)
}

/// Opens the chat (once; `None` when it cannot, with the reason in the host's log).
/// The chat, when it is already open (never opened here).
pub fn opened() -> Option<&'static ChatService> {
    SERVICE.get().and_then(Option::as_ref)
}

pub fn service() -> Option<&'static ChatService> {
    SERVICE
        .get_or_init(|| {
            let dir = data_dir();
            if crate::resident_model::io::test_isolation() && crate::resident_model::io::in_real_support(&dir) {
                eprintln!("[earendel-host] chat: refused the real support folder under test isolation");
                return None;
            }
            let (embedder, retrieval, reranker) = documents_search();
            let config = Config {
                host_version: env!("CARGO_PKG_VERSION").into(),
                approval_wait: Box::new(|| crate::command_approval::shared().wait()),
                readiness: Box::new(readiness),
                models: Box::new(models),
                // `GET /models`' ids: a client's unknown id is refused, not saved (6a, 1.15.5).
                // A cloud id only while the engine lists it (`cloud::listed`).
                known_model: Some(Box::new(|m| {
                    crate::chat_agent::CHAT_MODELS.contains(&m)
                        || (cloud::is_cloud(m) && get_json("/api/tags", 1.0).is_some_and(|tags| cloud::listed(&tags).iter().any(|c| c.name == m)))
                })),
                fetch_url: Some(Box::new(fetch)),
                token_file: Some(dir.join("session-token")),
                embedder,
                retrieval,
                reranker,
                job_journal: Some(Arc::new(journal::Journals)),
                // Repositories, branches and worktree lanes of the projects (§4.9, Hermes' desktop).
                project_git: Some(Arc::new(project_git::HostGit { projects: crate::task_loop::services::projects_dir() })),
                // The 0.5 app's «presentation done» marker, so a Mac that finished it is not asked again.
                onboarding_marker: Some(crate::external::support_dir().join("onboarding-seen")),
                person_memory: Some(Arc::new(onboarding::HostMemory)),
                greeter: Some(Arc::new(onboarding::LoadedGreeter)),
                speaker: Some(Arc::new(speech::EngineSpeaker)),
                // Dictation, which sides the app ships (the engine's voice manifest, not Open WebUI's
                // folder) and the call's numbers in <support>/voice.log, as the 0.5 app's bridge wrote them.
                listener: Some(Arc::new(speech::EngineListener)),
                voice: Some(Box::new(speech::sides)),
                voice_log: Some(crate::external::support_dir().join("voice.log")),
                // One language: the page's choice is the host's, and the 0.5 app's is the page's.
                app_language: Some(Arc::new(language::HostLanguage)),
                terminal_level: Some(Box::new(|| crate::arc_settings::ArcSettings::current().terminal_level)),
                terminal_fence: Some(Arc::new(fence::Fences)),
                ui_dir: ui_dir(),
                // The composer's «/», «$» and Workspace lists, read from this host's Open WebUI (1.37.0).
                open_webui: open_webui::Workspace::from_env().map(|w| Arc::new(w) as _),
                download_model: Some(Box::new(crate::cloud_gate::download_chat_model)),
                // The composer's tools menu as 0.5 had it (1.53.0).
                tools: Some(Box::new(tool_menu::entries)),
                // The `@` picker lists what `references: [{path}]` can read (at_references).
                project_files: Some(Box::new(|dir| crate::at_references::list_files(dir).map_err(str::to_string))),
                // Files, the terminal and `@` show the project the chip names, found as the runner
                // finds the folder of the next job (`runner::named_folder`).
                project_folder: Some(Box::new(|named| {
                    let owner = crate::routines::service::owner_of(&crate::task_loop::identity::local_id());
                    runner::named_folder(&crate::task_loop::services::projects_dir(), &owner, Some(named))
                })),
                activity: Some(Box::new(|| {
                    if let Some(tx) = ACTIVITY.get() {
                        let _ = tx.send(());
                    }
                })),
                ..Config::for_port(crate::task_loop::app::listen_port())
            };
            let projects = crate::task_loop::services::projects_dir();
            match ChatService::open(&dir, config, Arc::new(runner::ArcRunner { projects, engine_port: None, web: crate::web_search::shared() })) {
                Ok(svc) => {
                    if let Ok(settings) = svc.settings() {
                        language::fill(&earendel_i18n::file(), settings.language == "en");
                    }
                    gate::attach(svc.clone());
                    learned_line(svc.clone());
                    Some(svc)
                }
                Err(e) => {
                    eprintln!("[earendel-host] chat: {}", e.message);
                    None
                }
            }
        })
        .as_ref()
}

/// A skill learned from one of this chat's jobs (the idle drain, after the person let the job stand)
/// is one quiet line in that job's conversation, as Hermes's «Self-improvement review» (2026-12-10).
fn learned_line(svc: ChatService) {
    crate::developer_runtime::learn::native::on_learned(Box::new(move |record| {
        let (Some(job), Some(name)) = (record["job"].as_str(), record["name"].as_str()) else { return };
        let _ = svc.notice_after_job(job, earendel_chat::model::NoticeLevel::Info, &learned_text(name));
    }));
}

/// The line, in the app's language.
pub fn learned_text(name: &str) -> String {
    crate::language::trf!("Ho imparato una guida: {}. È in Memoria › Cosa ho imparato.", name)
}

/// In the chat's folder, the record of the first start's Open WebUI import: how it ended (1.51.0).
pub const IMPORT_RECORD: &str = earendel_chat::import::ONCE_RECORD;

/// The first start's import of a 0.5 install's chats (chat protocol §9; 6c, rc.1 row 10.35: an upgrade
/// to 0.6 with the native chat showed none of them): [`earendel_chat::import::open_webui_once`], which
/// shows its progress and outcome to the app and runs again at each start until it is done. A test
/// never reads the real support folder's Open WebUI. None: nothing ran.
pub fn import_open_webui_once(svc: &ChatService, chat_dir: &std::path::Path, open_webui: &std::path::Path) -> Option<Result<earendel_chat::import::Report, String>> {
    if crate::resident_model::io::test_isolation() && crate::resident_model::io::in_real_support(&open_webui.join("webui.db")) {
        return None;
    }
    let result = earendel_chat::import::open_webui_once(svc, chat_dir, open_webui)?;
    match &result {
        Ok(r) => eprintln!(
            "[earendel-host] chat: imported {} of {} Open WebUI chats ({} already here, {} not carried)",
            r.chats_imported, r.chats_in_source, r.chats_skipped, r.failed.len()
        ),
        Err(e) => eprintln!("[earendel-host] chat: the Open WebUI import did not run: {e}"),
    }
    Some(result)
}

/// At the host's start, inside its runtime: opens the chat (which ends what a previous host left
/// running, §6.4), indexes pending documents, imports a 0.5 install's Open WebUI chats once
/// ([`import_open_webui_once`]) and prunes old events once an hour.
pub fn start() {
    let Some(svc) = service() else { return };
    earendel_chat::documents::start_indexer(svc);
    recovery::start(svc.clone());
    // A 0.5 install's chats, once, off the start's path (§9): each appears as it is imported.
    let importing = svc.clone();
    tokio::task::spawn_blocking(move || {
        import_open_webui_once(&importing, &data_dir(), &crate::chat_server::Config::data_dir());
    });
    let svc = svc.clone();
    tokio::spawn(async move {
        loop {
            // §5: events are kept at least 24 hours; a week here.
            let _ = svc.prune_events(Duration::from_secs(7 * 24 * 3600));
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}

/// One request under `/earendel/chat/v1`: answered by the chat crate, written through the host's
/// writer (a stream chunk by chunk, as it comes).
pub async fn serve(
    method: &str,
    target: &str,
    headers: &crate::task_loop::view::Headers,
    reader: &mut tokio::net::tcp::OwnedReadHalf,
    rest: Vec<u8>,
    writer: &crate::task_loop::services::Writer,
) -> crate::task_loop::Res<()> {
    use earendel_chat::{Body, Reply, Request};
    let pairs: Vec<(String, String)> = headers.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string())).collect();
    let length: usize = headers.get("content-length").and_then(Value::as_str).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    let reply = if length > earendel_chat::http::BODY_LIMIT {
        Reply::error(413, "too_large", "the body is too large")
    } else {
        let body = if length > 0 { crate::task_loop::http::read_exact_body(reader, rest, length).await? } else { Vec::new() };
        match service() {
            Some(svc) => {
                let request = Request { method: method.to_string(), target: target.to_string(), headers: pairs, body };
                match arc_reply(&svc, &request, writer) {
                    Some(reply) => reply,
                    None => svc.handle(request).await,
                }
            }
            None => Reply::error(503, "unavailable", "the chat could not open its storage"),
        }
    };
    let head = earendel_chat::http::reply_head(&reply);
    match reply.body {
        Body::Bytes(bytes) => {
            let mut all = head.into_bytes();
            all.extend_from_slice(&bytes);
            writer.write(&all).await
        }
        Body::Stream(mut rx) => {
            writer.write(head.as_bytes()).await?;
            while let Some(chunk) = rx.recv().await {
                if writer.write(&chunk).await.is_err() {
                    break;
                }
            }
            Ok(())
        }
    }
}

/// Arc's settings (`/arc-settings`, with the chat's session) and the shell's confirmation of a held
/// change (`/settings/pending/{id}`, with the shell's key alone): answered here, where the host's
/// settings file and key are (`arc`). None: the chat answers (its preflight, its refusals).
fn arc_reply(svc: &ChatService, request: &earendel_chat::Request, writer: &crate::task_loop::services::Writer) -> Option<earendel_chat::Reply> {
    use earendel_chat::Reply;
    let route = request.target.split('?').next().unwrap_or("");
    let settings = route == arc::ROUTE;
    let held = route.strip_prefix(arc::PENDING);
    let developer = route == developer::ROUTE;
    if (!settings && held.is_none() && !developer) || request.method == "OPTIONS" {
        return None;
    }
    let reply = |a: arc::Answer| Reply::json(a.status, &a.body).header("Cache-Control", "no-store");
    if developer {
        if !svc.admits(request) {
            return None;
        }
        if let Some(origin) = request.header("Origin").filter(|o| svc.allows_origin(o)) {
            writer.allow_origin(origin);
        }
        let Ok(path) = crate::developer_settings::current_path() else {
            return Some(Reply::error(503, "unavailable", "the host has no support folder"));
        };
        return Some(match request.method.as_str() {
            "GET" => reply(developer::get(&path)),
            "PATCH" => reply(developer::patch(&path, &request.body)),
            _ => Reply::error(405, "invalid", "method not allowed here"),
        });
    }
    let Some(path) = crate::arc_settings::path() else {
        return Some(Reply::error(503, "unavailable", "the host has no support folder"));
    };
    let key = crate::shell_key::key();
    let now = std::time::Instant::now();
    if settings {
        if !svc.admits(request) {
            return None;
        }
        if let Some(origin) = request.header("Origin").filter(|o| svc.allows_origin(o)) {
            writer.allow_origin(origin);
        }
        return Some(match request.method.as_str() {
            "GET" => reply(arc::get(&path, arc::store(), now)),
            "PATCH" => reply(arc::patch(&path, key.as_ref(), arc::store(), &request.body, now)),
            _ => Reply::error(405, "invalid", "method not allowed here"),
        });
    }
    let caller = arc::Caller {
        presented: request.header(crate::shell_key::HEADER),
        origin: request.header("Origin"),
        fetch_site: request.header("Sec-Fetch-Site"),
    };
    let segments: Vec<&str> = held.unwrap_or("").split('/').collect();
    Some(match (request.method.as_str(), segments.as_slice()) {
        ("GET", [id]) if !id.is_empty() => reply(arc::pending(key.as_ref(), arc::store(), id, &caller, now)),
        ("POST", [id, "confirm"]) if !id.is_empty() => reply(arc::confirm(&path, key.as_ref(), arc::store(), id, &caller, now)),
        _ => Reply::error(404, "not_found", "no such route"),
    })
}

/// The address that opens the running host's chat page in a browser once (chat protocol §2.1): a
/// ticket asked with the session token, which only the person's own processes can read.
fn open_address() -> Result<String, String> {
    use crate::resident_model::io::{urlopen, HttpRequest, Overrides};
    let token = std::fs::read_to_string(data_dir().join("session-token")).map_err(|e| format!("the session token cannot be read: {e}"))?;
    let base = format!("http://127.0.0.1:{}", crate::task_loop::app::listen_port());
    let request = HttpRequest {
        url: format!("{base}{}/session/ticket", earendel_chat::api::BASE),
        method: Some("POST".into()),
        data: Some(Vec::new()),
        headers: vec![("Authorization".into(), format!("Bearer {}", token.trim()))],
        timeout: Some(5.0),
        as_request: false,
        read_limit: None,
    };
    let raw = urlopen(&Overrides::none(), &request).map_err(|e| format!("the host did not answer: {}", e.message))?;
    let ticket: earendel_chat::model::SessionTicket = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    Ok(format!("{base}{}", ticket.path))
}

/// `earendel-host chat …`: `import-open-webui --from <webui.db> [--uploads <dir>] [--dry-run]`
/// imports Open WebUI's chats once (the source is only read, through a copy); `token` prints the
/// session token's file; `open` prints a one-time address of the running host's chat page. The support folder is `EARENDEL_SUPPORT_DIR` when set.
pub fn cli(args: &[String]) -> i32 {
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    match args.first().map(String::as_str) {
        Some("import-open-webui") => {
            let Some(from) = value("--from") else {
                eprintln!("usage: earendel-host chat import-open-webui --from <webui.db> [--uploads <dir>] [--dry-run]");
                return 2;
            };
            let Some(svc) = service() else { return 1 };
            let uploads = value("--uploads").map(PathBuf::from);
            let scratch = data_dir().join(format!("import-{}", &earendel_chat::store::new_id()[..8]));
            let dry = args.iter().any(|a| a == "--dry-run");
            let result = earendel_chat::import::open_webui(svc, std::path::Path::new(&from), uploads.as_deref(), &scratch, dry);
            // The copy was made here by this run: it goes now.
            let _ = std::fs::remove_dir_all(&scratch);
            match result {
                Ok(report) => {
                    println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
                    if report.failed.is_empty() { 0 } else { 1 }
                }
                Err(e) => {
                    eprintln!("import: {}", e.message);
                    1
                }
            }
        }
        Some("token") => {
            println!("{}", data_dir().join("session-token").display());
            0
        }
        Some("open") => match open_address() {
            Ok(url) => {
                println!("{url}");
                0
            }
            Err(e) => {
                eprintln!("chat open: {e}");
                1
            }
        },
        _ => {
            eprintln!("usage: earendel-host chat import-open-webui --from <webui.db> [--uploads <dir>] [--dry-run] | chat token | chat open");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::end_word;

    /// `GET /models`: the chat models, then each cloud model the engine lists, by its label.
    #[test]
    fn the_engines_cloud_models_follow_the_chat_models() {
        let tags = serde_json::json!({"models": [
            {"name": "qwen3.5:9b", "details": {"format": "gguf"}},
            {"name": "cloud/anthropic/claude-sonnet-5-5", "details": {"format": "cloud", "family": "anthropic", "label": "Claude Sonnet 5.5"}},
        ]});
        let list = super::model_list(&tags, &None, &None);
        let rows: Vec<(&str, bool, bool)> = list.models.iter().map(|m| (m.id.as_str(), m.available, m.cloud)).collect();
        assert_eq!(rows.len(), crate::chat_agent::CHAT_MODELS.len() + 1);
        assert_eq!(rows[0], ("qwen3.5:9b", true, false));
        assert_eq!(rows.last().copied(), Some(("cloud/anthropic/claude-sonnet-5-5", true, true)));
        assert_eq!(list.models.last().map(|m| m.name.as_str()), Some("Claude Sonnet 5.5"));
        assert!(super::model_list(&serde_json::Value::Null, &None, &None).models.iter().all(|m| !m.cloud && !m.available), "no engine: no cloud model");
    }

    /// A usable level whose picture projector downloads (an install from before 2026-12-11: the engine's row says
    /// «downloading» with `usable` true) answers itself: no stand-in, no «still downloading» line, its project too.
    #[test]
    fn a_usable_level_whose_projector_downloads_answers_itself() {
        let rows = Some(serde_json::json!({"working": "qwen3.6:35b-coding", "models": [
            {"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "loaded", "usable": true},
            {"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "state": "downloading", "usable": true, "percent": 40.0, "eta_s": 30.0},
        ]}));
        assert_eq!(super::chat_stand_in(&rows, "qwen3.6:35b-coding"), None);
        assert_eq!(super::chat_waiting(&rows, "qwen3.6:35b-coding"), None);
        assert_eq!(super::job_model(false, "qwen3.6:35b-coding", &rows, false), ("qwen3.6:35b-coding".to_string(), None));
    }

    /// The composer's eye: a level reads pictures once its projector is on disk (`earendel_vision` in the engine's
    /// `/api/tags`, 2026-12-11); a level whose projector is still downloading does not say so yet.
    #[test]
    fn a_level_sees_pictures_when_the_engine_says_its_projector_is_on_disk() {
        let tags = serde_json::json!({"models": [{"name": "qwen3.5:9b", "earendel_vision": true}, {"name": "qwen3.6:35b-coding"}]});
        let list = super::model_list(&tags, &None, &None);
        let seeing: Vec<(&str, bool)> = list.models.iter().map(|m| (m.id.as_str(), m.vision)).collect();
        assert_eq!(seeing, [("qwen3.5:9b", true), ("qwen3.8:27b", false), ("qwen3.6:35b-coding", false)]);
    }

    /// The engine's row for a level (`GET /earendel/downloads`): its words, the model it holds now.
    fn download(name: &str, label: &str, role: &str, title: &str) -> serde_json::Value {
        serde_json::json!({"name": name, "label": label, "role": role, "title": title, "quant": "Q8_0", "state": "downloaded", "usable": true})
    }

    /// The engine's reasoning row (`GET /earendel/reasoning`) for a family, as `reasoning_table` makes it.
    fn reasoning_row(family: &str, title: &str) -> serde_json::Value {
        let family = earendel_core::thinking::FAMILIES.iter().find(|f| f.id == family).expect("a known family");
        let mut row = earendel_core::thinking::describe(family);
        row["title"] = serde_json::json!(title);
        row
    }

    /// The level ids and names the person sees for a family, in the app's language.
    fn levels_of(family: &str) -> Vec<(String, String)> {
        let english = earendel_i18n::english();
        let family = earendel_core::thinking::FAMILIES.iter().find(|f| f.id == family).expect("a known family");
        earendel_core::thinking::levels(family.control).iter().map(|l| (l.id.to_string(), (if english { l.en } else { l.it }).to_string())).collect()
    }

    fn shown(m: &earendel_chat::model::ModelChoice) -> (Option<&str>, &str, Option<&str>, Vec<(String, String)>) {
        (m.label.as_deref(), m.name.as_str(), m.quant.as_deref(), m.reasoning.iter().map(|l| (l.id.clone(), l.name.clone())).collect())
    }

    /// 6a's parity pass, 2026-12-04: `GET /models` names each slot's model as the app does (Arc's level,
    /// the model it holds now and its quantization: «Arc Heavy · Inkling 2 Mini Q8»), never the caller
    /// id, and offers each model's own reasoning levels from the engine's table, not low/medium/high.
    #[test]
    fn each_slot_shows_the_model_it_holds_and_that_models_own_levels() {
        let tags = serde_json::json!({"models": [{"name": "qwen3.5:9b"}, {"name": "qwen3.8:27b"}, {"name": "qwen3.6:35b-coding"}]});
        let rows = Some(serde_json::json!({"models": [
            download("qwen3.5:9b", "Arc Light", "light", "Gemma 4 E4B"),
            download("qwen3.8:27b", "Arc Medium", "medium", "Qwen3.8 27B"),
            download("qwen3.6:35b-coding", "Arc Heavy", "heavy", "Inkling 2 Mini"),
        ]}));
        let table = Some(serde_json::json!({"models": {
            "qwen3.5:9b": reasoning_row("gemma4", "Gemma 4 E4B"),
            "qwen3.8:27b": reasoning_row("qwen3.8", "Qwen3.8 27B"),
            "qwen3.6:35b-coding": reasoning_row("inkling2", "Inkling 2 Mini"),
        }}));
        let list = super::model_list(&tags, &rows, &table);
        let by = |id: &str| list.models.iter().find(|m| m.id == id).map(shown).expect("listed");
        assert_eq!(by("qwen3.5:9b"), (Some("Arc Light"), "Gemma 4 E4B", Some("Q8_0"), levels_of("gemma4")));
        assert_eq!(by("qwen3.8:27b"), (Some("Arc Medium"), "Qwen3.8 27B", Some("Q8_0"), levels_of("qwen3.8")));
        assert_eq!(by("qwen3.6:35b-coding"), (Some("Arc Heavy"), "Inkling 2 Mini", Some("Q8_0"), levels_of("inkling2")));
        let medium: Vec<String> = by("qwen3.8:27b").3.into_iter().map(|l| l.0).collect();
        assert_eq!(medium, ["spento", "low", "medium", "xhigh"], "Medium's own efforts");
        let heavy: Vec<String> = by("qwen3.6:35b-coding").3.into_iter().map(|l| l.0).collect();
        assert_eq!(heavy, ["spento", "low", "medium", "high", "max"], "Heavy's own efforts, its lowest «none»");

        // The slot's model, whatever it is: Heavy holding Gemma 4 E4B (DownloadsCheck.swift) has its levels.
        let rows = Some(serde_json::json!({"models": [download("qwen3.6:35b-coding", "Arc Heavy", "heavy", "Gemma 4 E4B")]}));
        let table = Some(serde_json::json!({"models": {"qwen3.6:35b-coding": reasoning_row("gemma4", "Gemma 4 E4B")}}));
        let list = super::model_list(&tags, &rows, &table);
        let heavy = list.models.iter().find(|m| m.id == "qwen3.6:35b-coding").map(shown).expect("listed");
        assert_eq!(heavy, (Some("Arc Heavy"), "Gemma 4 E4B", Some("Q8_0"), levels_of("gemma4")));
    }

    #[test]
    fn native_auto_honors_only_an_admitted_local_resident_and_keeps_explicit_picks() {
        let heavy = "qwen3.6:35b-coding";
        let medium = "qwen3.8:27b";
        let light = "qwen3.5:9b";
        let mut rows = serde_json::json!({
            "working":heavy,
            "models":[{"name":heavy,"state":"downloaded","usable":true},
                      {"name":medium,"state":"loaded","usable":true}],
            "auto_stand_in":{"asked":heavy,"model":medium,"reason":"memory"}
        });
        let pressure = Some(rows.clone());
        assert_eq!(super::auto_model_in(&pressure), medium);
        assert_eq!(super::job_model(false, medium, &pressure, false), (medium.into(), None));
        for explicit in [heavy, light, medium] {
            assert_eq!(super::job_model(true, explicit, &pressure, false), (explicit.into(), None));
        }
        for (field, invalid) in [
            ("asked", light), ("model", heavy), ("model", "cloud/demo"),
            ("model", "qwen3-embedding:4b"), ("model", light),
        ] {
            let mut bad = rows.clone();
            bad["auto_stand_in"][field] = serde_json::json!(invalid);
            assert_eq!(super::auto_model_in(&Some(bad)), heavy);
        }
        rows["models"][1]["state"] = serde_json::json!("downloaded");
        assert_eq!(super::auto_model_in(&Some(rows.clone())), heavy);
        rows["models"][1]["state"] = serde_json::json!("loaded");
        rows["models"][0]["state"] = serde_json::json!("loaded");
        assert_eq!(super::auto_model_in(&Some(rows.clone())), heavy);
        rows["models"][0]["state"] = serde_json::json!("downloaded");
        rows["auto_stand_in"] = serde_json::Value::Null;
        assert_eq!(super::auto_model_in(&Some(rows)), heavy, "loaded is not a recommendation");
    }

    /// Auto is the engine's working level (`GET /earendel/downloads` «working»), as 0.5.0's chat had it for
    /// its default (setup pinned Open WebUI's DEFAULT_MODELS to it). 6a, trunk build 9b9198f22: Auto sent
    /// Light's name, which the 64 GB Mac's engine (one model) takes for the person's pick, and Qwen4 left
    /// for Gemma 4 E4B (11 s) and came back for the job. Unknown: Light's name, as before.
    #[test]
    fn auto_is_the_engines_working_level() {
        let tags = serde_json::json!({"models": [{"name": "qwen3.5:9b"}, {"name": "qwen3.6:35b-coding"}]});
        let working = |w: serde_json::Value| Some(serde_json::json!({"working": w, "models": []}));
        assert_eq!(super::model_list(&tags, &working(serde_json::json!("qwen3.6:35b-coding")), &None).default.as_deref(), Some("qwen3.6:35b-coding"));
        assert_eq!(super::auto_model_in(&working(serde_json::json!("qwen3.6:35b-coding"))), "qwen3.6:35b-coding");
        assert_eq!(super::auto_model_in(&working(serde_json::json!("qwen3.5:9b"))), "qwen3.5:9b", "a small Mac works with Light");
        assert_eq!(super::auto_model_in(&working(serde_json::json!("qwen3-vl:8b"))), "qwen3.5:9b", "not a chat level");
        assert_eq!(super::auto_model_in(&working(serde_json::Value::Null)), "qwen3.5:9b", "no plan");
        assert_eq!(super::auto_model_in(&None), "qwen3.5:9b", "no engine");
        assert_eq!(super::model_list(&tags, &None, &None).default.as_deref(), Some("qwen3.5:9b"));
    }

    /// rc.6 from zero (2026-12-07, the engine's rows then): Auto asked Arc Heavy at 4 %, the engine
    /// answered as Arc Light, and the first message failed `local_model_invalid`. A level not here yet
    /// is asked by its stand-in's name, with the engine's opening line; a level here is asked as is.
    #[test]
    fn a_level_still_downloading_is_asked_by_its_stand_ins_name() {
        let rows = |heavy: serde_json::Value| Some(serde_json::json!({"working": "qwen3.6:35b-coding", "models": [
            {"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "loaded", "usable": true},
            {"name": "qwen3.8:27b", "label": "Arc Medium", "role": "medium", "state": "on_request", "usable": false},
            heavy,
        ]}));
        let downloading = rows(serde_json::json!({"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "state": "downloading", "usable": false, "percent": 4.5, "eta_s": 5280.0}));
        let (name, line) = super::chat_stand_in(&downloading, "qwen3.6:35b-coding").expect("Light stands in");
        assert_eq!(name, "qwen3.5:9b");
        assert!(line.contains("Arc Heavy") && line.contains("Arc Light") && line.contains("4"), "{line}");
        assert_eq!(super::chat_stand_in(&downloading, "qwen3.8:27b").map(|s| s.0).as_deref(), Some("qwen3.5:9b"), "Medium on request");
        assert_eq!(super::chat_stand_in(&downloading, "qwen3.5:9b"), None, "Light is here");
        let failed = rows(serde_json::json!({"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "state": "failed", "usable": false, "percent": 10.8}));
        assert_eq!(super::chat_stand_in(&failed, "qwen3.6:35b-coding").map(|s| s.0).as_deref(), Some("qwen3.5:9b"), "a failed try waits for its retry");
        let ready = rows(serde_json::json!({"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "state": "loaded", "usable": true}));
        assert_eq!(super::chat_stand_in(&ready, "qwen3.6:35b-coding"), None, "Heavy here");
        let skipped = rows(serde_json::json!({"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "state": "skipped", "usable": false}));
        assert_eq!(super::chat_stand_in(&skipped, "qwen3.6:35b-coding"), None, "skipped for memory says so itself");
        assert_eq!(super::chat_stand_in(&None, "qwen3.6:35b-coding"), None, "no engine: as asked");
    }

    /// Medium kept for a download on request is not offered as a choice on this Mac: its download is.
    #[test]
    fn a_level_on_request_offers_its_download() {
        let tags = serde_json::json!({"models": [{"name": "qwen3.5:9b"}, {"name": "qwen3.8:27b"}, {"name": "qwen3.6:35b-coding"}]});
        let rows = Some(serde_json::json!({"models": [
            {"name": "qwen3.5:9b", "role": "light", "state": "loaded", "usable": true},
            {"name": "qwen3.8:27b", "role": "medium", "state": "on_request", "usable": false},
            {"name": "qwen3.6:35b-coding", "role": "heavy", "state": "downloaded", "usable": true},
        ]}));
        let list = super::model_list(&tags, &rows, &None);
        let available = |id: &str| list.models.iter().find(|m| m.id == id).map(|m| m.available);
        assert_eq!(available("qwen3.8:27b"), Some(false));
        assert_eq!(available("qwen3.5:9b"), Some(true));
        assert_eq!(available("qwen3.6:35b-coding"), Some(true));
    }

    #[test]
    fn auto_projects_respect_the_working_level_even_with_heavy_on_disk() {
        let heavy = crate::heavy_model::MODEL;
        for working in ["qwen3.5:9b", "qwen3.8:27b"] {
            let rows = Some(serde_json::json!({"working":working, "models":[
                {"name":working,"state":"loaded","usable":true},
                {"name":heavy,"state":"downloaded","usable":true}
            ]}));
            let selected = super::auto_model_in(&rows);
            assert_eq!(selected, working);
            assert_eq!(super::job_model(false, &selected, &rows, false), (working.into(), None));
            assert_eq!(super::job_model(true, heavy, &rows, false), (heavy.into(), None));
        }
    }

    /// A project runs on the person's pick (founder, 2026-12-08: Gemma 4 E4B chosen, the job ran on Qwen4);
    /// on Auto without a plan, Heavy or its stand-in while Heavy downloads, its line said once.
    #[test]
    fn a_project_runs_on_the_model_the_person_chose() {
        let heavy = crate::heavy_model::MODEL;
        let here = Some(serde_json::json!({"models": [
            {"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "loaded", "usable": true},
            {"name": heavy, "label": "Arc Heavy", "role": "heavy", "state": "loaded", "usable": true},
        ]}));
        assert_eq!(super::job_model(true, "qwen3.5:9b", &here, false), ("qwen3.5:9b".to_string(), None), "Light chosen");
        assert_eq!(super::job_model(false, "qwen3.5:9b", &here, false), (heavy.to_string(), None), "Auto: Heavy");
        let downloading = Some(serde_json::json!({"models": [
            {"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "loaded", "usable": true},
            {"name": heavy, "label": "Arc Heavy", "role": "heavy", "state": "downloading", "usable": false, "percent": 12.0},
        ]}));
        let (name, line) = super::job_model(false, heavy, &downloading, false);
        assert_eq!(name, "qwen3.5:9b", "Auto while Heavy downloads: its stand-in");
        assert!(line.is_some_and(|l| l.contains("Arc Heavy")));
        assert_eq!(super::job_model(false, heavy, &downloading, true).1, None, "the answer already said it");
        assert_eq!(super::job_model(false, heavy, &None, false), (heavy.to_string(), None), "no engine: as before");
        let skipped = Some(serde_json::json!({"models": [
            {"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "loaded", "usable": true},
            {"name": heavy, "label": "Arc Heavy", "role": "heavy", "state": "skipped", "usable": false},
        ]}));
        assert_eq!(super::job_model(false, "qwen3.5:9b", &skipped, false), ("qwen3.5:9b".to_string(), None), "Auto, Heavy skipped for memory: the answer's model");
    }

    /// «Enter now» before Light arrived: nothing stands in, and the answer says when instead of failing.
    #[test]
    fn the_first_chat_level_still_downloading_says_when() {
        let rows = Some(serde_json::json!({"working": "qwen3.6:35b-coding", "models": [
            {"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "downloading", "usable": false, "percent": 40.2, "eta_s": 170.0},
            {"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "state": "queued", "usable": false},
        ]}));
        assert_eq!(super::chat_stand_in(&rows, "qwen3.6:35b-coding"), None);
        let text = super::chat_waiting(&rows, "qwen3.5:9b").expect("Light says when");
        assert!(text.starts_with("Arc Light") && text.contains("40") && text.contains('3'), "{text}");
        let auto = super::chat_waiting(&rows, "qwen3.6:35b-coding").expect("Auto's Heavy, queued");
        assert!(auto.starts_with("Arc Light") && auto.contains("40"), "the level that arrives first: {auto}");
        let here = Some(serde_json::json!({"models": [{"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "loaded", "usable": true}]}));
        assert_eq!(super::chat_waiting(&here, "qwen3.5:9b"), None);
        assert_eq!(super::chat_waiting(&None, "qwen3.5:9b"), None);
    }

    /// Without the engine's rows: the slot's words for the name (never the caller id) and on/off only,
    /// as the page does when the table is not known.
    #[test]
    fn without_the_engines_rows_a_slot_has_its_words_and_on_off_only() {
        let english = earendel_i18n::english();
        let on_off: Vec<(String, String)> = earendel_core::thinking::levels(earendel_core::thinking::Control::Unknown)
            .iter().map(|l| (l.id.to_string(), (if english { l.en } else { l.it }).to_string())).collect();
        let list = super::model_list(&serde_json::Value::Null, &None, &None);
        let shown: Vec<_> = list.models.iter().map(shown).collect();
        assert_eq!(shown, vec![
            (None, "Arc Light", None, on_off.clone()),
            (None, "Arc Medium", None, on_off.clone()),
            (None, "Arc Heavy", None, on_off.clone()),
        ]);
    }

    /// Every level id the list offers is one the engine applies as that same level: the send carries it
    /// as `think` (runner `think`, a string) and `thinking::apply` reads it back.
    #[test]
    fn every_listed_level_is_applied_as_itself() {
        for family in earendel_core::thinking::FAMILIES.iter() {
            for level in earendel_core::thinking::levels(family.control) {
                let applied = earendel_core::thinking::apply(family.control, &serde_json::json!(level.id), None);
                let expected = if matches!(family.control, earendel_core::thinking::Control::Fixed) { "acceso" } else { level.id };
                assert_eq!(applied.level, expected, "{} {}", family.id, level.id);
            }
        }
    }

    /// 6d's G9: while `earendel-setup setup-runner` runs, `<support>/setup-running` names its pid and
    /// `/system` says `setup_running`; a file left by a runner killed outright names no live process.
    #[test]
    fn a_setup_runs_while_its_file_names_a_live_process() {
        let dir = std::env::temp_dir().join(format!("earendel-setup-running-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!super::setup_running(&dir), "no file");
        std::fs::write(dir.join("setup-running"), format!("{}\n", std::process::id())).unwrap();
        assert!(super::setup_running(&dir), "this process is alive");
        let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        let pid = gone.id();
        gone.wait().unwrap();
        std::fs::write(dir.join("setup-running"), format!("{pid}\n")).unwrap();
        assert!(!super::setup_running(&dir), "a runner that is gone");
        std::fs::write(dir.join("setup-running"), "not a pid").unwrap();
        assert!(!super::setup_running(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_conversations_end_reads_as_the_routines_words() {
        assert_eq!(end_word("complete", Some("delivered")), "delivered");
        assert_eq!(end_word("complete", None), "answered");
        assert_eq!(end_word("complete", Some("failed")), "failed");
        assert_eq!(end_word("complete", Some("stopped")), "cancelled");
        assert_eq!(end_word("stopped", None), "cancelled");
        assert_eq!(end_word("failed", None), "failed");
        assert_eq!(end_word("empty", None), "failed");
    }
}
