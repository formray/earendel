//! What the app's workspace panels draw: the status bar, the sessions sidebar and the status stack above the composer.
//!
//! The host computes every state and every word that says what Arc is doing; the app only draws.
//! Sessions come from Open
//! WebUI's chat list, the live turns and the job receipts; the stack from the running job.
//!
//! - `GET /earendel/status` → [`status_payload`]
//! - `GET /earendel/sessions` → `{"sessions": [row]}`, row from [`session_state`]
//! - `POST /earendel/sessions/{chat_id}/seen` → marks the chat read now
//! - `GET /earendel/sessions/{chat_id}/stack` → [`stack_payload`] while that chat works, else
//!   `{"active": false}`
//!
//! - `GET /earendel/agents` → [`agents_payload`]: the account's running job and its subagents,
//!   and the session's finished ones (`earendel_job::agent_board`)
//! - `POST /earendel/agents/{id}/stop` → stops one subagent (Arc goes on) or, for a job's own
//!   id, the job as the chat's Stop does
//!
//! All need the local account's bearer token, as `/earendel/projects*` do. The Python host
//! (rollback) has none of these routes: the app hides the panels' data when they answer 404.

use super::handle::{progress_of, status_line};
use super::http::reply_json;
use super::services::{projects_dir, Writer};
use super::state::{lock, Host, TurnRef};
use super::view::{self, auth_from, dumps, Headers};
use super::{monotonic, Res};
use crate::language::{english, pick};
use earendel_core::py::{get, truthy};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const STATUS: &str = "/earendel/status";
pub const SESSIONS: &str = "/earendel/sessions";
/// `POST`: pause or resume the embedded engine's background model downloads.
pub const DOWNLOADS_PAUSE: &str = "/earendel/downloads/pause";
pub const DOWNLOADS_RESUME: &str = "/earendel/downloads/resume";
pub const AGENTS: &str = "/earendel/agents";
/// `GET`: the repositories under the person's folders (the new chat's `GET /workspace/repositories`),
/// for the page's host client (Settings › Workspace).
pub const REPOSITORIES: &str = "/earendel/workspace/repositories";

/// Receipts read per listing, newest first (an account had 58 after a month of daily use).
const RECEIPTS_READ: usize = 400;
const RECEIPT_BYTES: u64 = 1024 * 1024;
const SEEN_FILE: &str = ".earendel-sessions.json";

pub fn is_workspace_route(route: &str) -> bool {
    route == STATUS || route == SESSIONS || route.starts_with("/earendel/sessions/") || route == DOWNLOADS_PAUSE || route == DOWNLOADS_RESUME
        || route == AGENTS || route.starts_with("/earendel/agents/") || route == REPOSITORIES
}

/// The new chat's repository list (contract 1.27.0), or 503 when the chat service did not open.
pub fn repositories_reply(chat: Option<&earendel_chat::ChatService>) -> (i64, Value) {
    match chat.map(|c| c.repositories()) {
        Some(Ok(list)) => (200, serde_json::to_value(list).unwrap_or(Value::Null)),
        Some(Err(e)) => (500, json!({"reason": e.code, "message": e.message})),
        None => (503, json!({"reason": "chat_unavailable"})),
    }
}

// ---------------------------------------------------------------------------------------------
// Status bar

/// The name a person reads for a model tag, and whether it answers chats (a chat model).
pub fn model_role(model: &str) -> (&str, bool) {
    match model {
        "qwen3.6:35b-coding" => ("Heavy", true),
        "qwen3.8:27b" => ("Medium", true),
        "qwen3.5:9b" => ("Light", true),
        "qwen3-vl:8b" => ("Vista", false),
        "qwen3-embedding:4b" => ("Ricerca", false),
        other => (other, !other.contains("embed")),
    }
}

/// The status bar, from Ollama's resident models (`None`: Ollama did not answer), the Heavy
/// download state and the live turns (`[{chat_id, model, elapsed_ms}]`).
///
/// `line` is the left text («Arc al lavoro» while a turn or a job runs), `tone` the dot (`ready`, `loading`, `idle`, `down`); `activity` says
/// what is being loaded or downloaded and is empty otherwise (S4 defect 3: text only while
/// something happens).
pub fn status_payload(resident: Option<&[String]>, heavy: &Value, turns: &[Value]) -> Value {
    let roles: Vec<Value> = resident
        .unwrap_or(&[])
        .iter()
        .map(|model| {
            let (role, chat) = model_role(model);
            json!({"model": model, "role": role, "chat": chat})
        })
        .collect();
    let loading: Vec<&str> = match resident {
        None => Vec::new(),
        Some(names) => turns
            .iter()
            .filter_map(|t| get(t, "model").as_str())
            .filter(|m| !m.is_empty() && !names.iter().any(|n| n == m))
            .collect(),
    };
    let mut activity = Vec::new();
    if let Some(model) = loading.first() {
        let role = model_role(model).0;
        activity.push(if english() { format!("Loading {role} into memory\u{2026}") } else { format!("Carico {role} in memoria\u{2026}") });
    }
    match get(heavy, "state").as_str() {
        Some("downloading") => activity.push(match get(heavy, "percent").as_f64() {
            Some(p) => format!("{} Heavy \u{b7} {}%", pick("Scarico", "Downloading"), p.round() as i64),
            None => pick("Scarico Heavy\u{2026}", "Downloading Heavy\u{2026}").to_string(),
        }),
        Some("interrupted") => activity.push(pick("Download di Heavy interrotto", "Heavy download interrupted").to_string()),
        Some("error") => activity.push(pick("Download di Heavy non riuscito", "Heavy download failed").to_string()),
        _ => {}
    }
    let chat: Vec<&str> = roles.iter().filter(|r| r["chat"] == json!(true)).filter_map(|r| r["role"].as_str()).collect();
    let (tone, line) = match resident {
        None => ("down", pick("Motore non raggiungibile", "Engine not reachable").to_string()),
        Some(_) if !loading.is_empty() => ("loading", pick("Arc \u{b7} carico il modello", "Arc \u{b7} loading the model").to_string()),
        Some(_) if chat.is_empty() => ("idle", pick("Arc \u{b7} modello non caricato", "Arc \u{b7} no model loaded").to_string()),
        // A turn or a job running on a resident model: Arc is working, not waiting (final26 live).
        Some(_) if !turns.is_empty() => ("ready", format!("{} \u{b7} {}", pick("Arc al lavoro", "Arc is working"), chat.join(" + "))),
        Some(_) => ("ready", format!("{} \u{b7} {}", pick("Arc pronto", "Arc ready"), chat.join(" + "))),
    };
    let busy: Vec<Value> = turns
        .iter()
        .map(|t| json!({"chat_id": get(t, "chat_id"), "model": get(t, "model"), "elapsed_ms": get(t, "elapsed_ms")}))
        .collect();
    json!({
        "ollama": {"reachable": resident.is_some()},
        "resident": roles,
        "tone": tone,
        "line": line,
        "activity": activity.join(" \u{b7} "),
        "busy": busy,
    })
}

/// Adds the embedded engine's downloads (`GET /earendel/downloads` on the model port; `None`
/// with Ollama) to the bar: `downloads` as the engine gives it, and in `activity` the model
/// being downloaded, its percentage, the time left and who answers meanwhile.
pub fn with_downloads(mut payload: Value, downloads: Option<&Value>) -> Value {
    let Some(d) = downloads.filter(|d| d.get("models").is_some_and(Value::is_array)) else { return payload };
    let models = d["models"].as_array().cloned().unwrap_or_default();
    let row = |name: &str| models.iter().find(|m| m["name"] == name).cloned();
    // «Arc pronto · Qwen4 35B-A3B»: the bar names the model a level holds, the slot's word only when the
    // engine gives no title (Giuseppe on 0.6.0-rc.5, 2026-12-07: it said «Arc pronto · Heavy»).
    if payload["tone"] == "ready" {
        let names: Vec<String> = payload["resident"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["chat"] == json!(true))
            .map(|r| {
                let title = r["model"].as_str().and_then(row).and_then(|m| m["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(String::from));
                title.unwrap_or_else(|| r["role"].as_str().unwrap_or("").to_string())
            })
            .collect();
        if let Some((state, _)) = payload["line"].as_str().and_then(|l| l.split_once(" \u{b7} ")).map(|(a, b)| (a.to_string(), b.to_string())) {
            payload["line"] = json!(format!("{state} \u{b7} {}", names.join(" + ")));
        }
    }
    if let Some(active) = d["active"].as_str().and_then(row) {
        let mut text = format!("{} {}", pick("Scarico", "Downloading"), active["label"].as_str().unwrap_or(""));
        if let Some(p) = active["percent"].as_f64() {
            text.push_str(&format!(" \u{b7} {}%", p.floor() as i64));
        }
        if let Some(eta) = active["eta_s"].as_f64() {
            text.push_str(&format!(" \u{b7} {} {} min", pick("circa", "about"), ((eta / 60.0).ceil() as i64).max(1)));
        }
        let heavy_usable = models.iter().any(|m| m["role"] == "heavy" && m["usable"] == json!(true));
        if !heavy_usable {
            let stand_in = ["medium", "light"].iter().find_map(|r| models.iter().find(|m| m["role"] == *r && m["usable"] == json!(true)));
            if let Some(m) = stand_in {
                let label = m["label"].as_str().unwrap_or("");
                text.push_str(&if english() { format!(" \u{b7} {label} answers meanwhile") } else { format!(" \u{b7} intanto risponde {label}") });
            }
        }
        let activity = payload["activity"].as_str().unwrap_or("").to_string();
        payload["activity"] = json!(if activity.is_empty() { text } else { format!("{activity} \u{b7} {text}") });
    }
    payload["downloads"] = d.clone();
    payload
}

/// Adds the cloud gate (`GET /earendel/cloud` on the model port, with the chats' choices) to the
/// bar: `cloud` as the engine gives it, and while a request is out, "Dati in uscita dal Mac" first
/// in `activity` (design docs/design/cloud-models.md §5 rule 2: a visible notice whenever data
/// leaves the Mac).
pub fn with_cloud(mut payload: Value, cloud: Option<&Value>) -> Value {
    let Some(c) = cloud.filter(|c| c.get("providers").is_some()) else { return payload };
    if c["active"].as_u64().unwrap_or(0) > 0 {
        let activity = payload["activity"].as_str().unwrap_or("").to_string();
        let text = pick("Dati in uscita dal Mac verso il cloud", "Data leaving the Mac for the cloud");
        payload["activity"] = json!(if activity.is_empty() { text.to_string() } else { format!("{text} \u{b7} {activity}") });
    }
    payload["cloud"] = c.clone();
    payload
}

// ---------------------------------------------------------------------------------------------
// Sessions

/// The latest job receipt of a chat: its state and when it was written (seconds since the epoch).
#[derive(Debug, Clone, PartialEq)]
pub struct Receipt {
    pub state: String,
    pub project: Option<String>,
    pub at: f64,
}

/// A chat's dot. `working`: a live turn; `needs_input`: a project waits for an answer to its
/// questions; `failed`: the last job failed or was interrupted (a `running` receipt with no live
/// turn); `unread`: something finished after the chat was last looked at; `done`: the last job
/// delivered; `idle`: everything else.
pub fn session_state(working: bool, receipt: Option<&Receipt>, updated_at: f64, seen_at: f64) -> &'static str {
    if working {
        return "working";
    }
    let state = receipt.map(|r| r.state.as_str());
    if state == Some("needs_clarification") {
        return "needs_input";
    }
    if matches!(state, Some("failed" | "running")) {
        return "failed";
    }
    let finished = receipt.map(|r| r.at).unwrap_or(0.0).max(updated_at);
    if finished > seen_at {
        return "unread";
    }
    match state {
        None | Some("cancelled") => "idle",
        Some(_) => "done",
    }
}

pub fn state_text(state: &str) -> &'static str {
    match state {
        "working" => pick("Arc sta lavorando", "Arc is working"),
        "needs_input" => pick("Aspetta una tua risposta", "Waiting for your answer"),
        "failed" => pick("Il lavoro non è riuscito o si è interrotto", "The work failed or was interrupted"),
        "unread" => pick("Novità da leggere", "New to read"),
        "done" => pick("Lavoro consegnato", "Work delivered"),
        _ => "",
    }
}

/// The newest receipt per chat in an account's `.earendel-jobs` (evidence files have a `-` in
/// their name and are skipped; links and oversized files too).
pub fn latest_receipts(records: &Path) -> Map<String, Value> {
    let mut files: Vec<(f64, PathBuf)> = std::fs::read_dir(records)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".json") || name.contains('-') {
                return None;
            }
            let meta = std::fs::symlink_metadata(entry.path()).ok()?;
            if !meta.is_file() || meta.len() > RECEIPT_BYTES {
                return None;
            }
            let at = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64();
            Some((at, entry.path()))
        })
        .collect();
    files.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut latest = Map::new();
    for (at, path) in files.into_iter().take(RECEIPTS_READ) {
        let Some(receipt) = std::fs::read(&path).ok().and_then(|raw| view::loads_bytes(&raw).ok()) else { continue };
        let (Some(chat), Some(state)) = (get(&receipt, "chat_id").as_str(), get(&receipt, "state").as_str()) else { continue };
        if !latest.contains_key(chat) {
            latest.insert(chat.to_string(), json!({"state": state, "project": get(&receipt, "workspace_slug"), "at": at}));
        }
    }
    latest
}

/// `{"baseline": t, "seen": {chat_id: t}}`; a missing file starts a baseline now, so chats
/// that finished before the sidebar existed are not all unread.
pub fn read_seen(path: &Path, now: f64) -> Value {
    match std::fs::read(path).ok().and_then(|raw| view::loads_bytes(&raw).ok()) {
        Some(v) if get(&v, "baseline").is_number() && get(&v, "seen").is_object() => v,
        _ => {
            let fresh = json!({"baseline": now, "seen": {}});
            let _ = write_seen(path, &fresh);
            fresh
        }
    }
}

fn write_seen(path: &Path, value: &Value) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, dumps(value))?;
    std::fs::rename(&temporary, path)
}

pub fn mark_seen(path: &Path, chat_id: &str, now: f64) -> std::io::Result<()> {
    let mut value = read_seen(path, now);
    if let Some(seen) = value.get_mut("seen").and_then(Value::as_object_mut) {
        seen.insert(chat_id.to_string(), json!(now));
        // Bounded: a chat deleted in Open WebUI leaves its mark behind.
        if seen.len() > 2000 {
            let mut marks: Vec<(String, f64)> = seen.iter().map(|(k, v)| (k.clone(), v.as_f64().unwrap_or(0.0))).collect();
            marks.sort_by(|a, b| b.1.total_cmp(&a.1));
            *seen = marks.into_iter().take(1000).map(|(k, v)| (k, json!(v))).collect();
        }
    }
    write_seen(path, &value)
}

/// The sidebar rows: Open WebUI's chats (`id`, `title`, `updated_at`, `pinned`) with the
/// host's state.
pub fn session_rows(chats: &[Value], working: &[String], receipts: &Map<String, Value>, seen: &Value) -> Vec<Value> {
    session_rows_with(chats, working, receipts, seen, &Map::new())
}

/// [`session_rows`] with the projects of chats routines ran in, for chats no receipt names.
pub fn session_rows_with(chats: &[Value], working: &[String], receipts: &Map<String, Value>, seen: &Value, routine_projects: &Map<String, Value>) -> Vec<Value> {
    let baseline = get(seen, "baseline").as_f64().unwrap_or(0.0);
    chats
        .iter()
        .filter_map(|chat| {
            let id = get(chat, "id").as_str()?;
            let receipt = receipts.get(id).map(|r| Receipt {
                state: get(r, "state").as_str().unwrap_or("").to_string(),
                project: get(r, "project").as_str().map(str::to_string),
                at: get(r, "at").as_f64().unwrap_or(0.0),
            });
            let updated = get(chat, "updated_at").as_f64().unwrap_or(0.0);
            let seen_at = get(get(seen, "seen"), id).as_f64().unwrap_or(baseline);
            let state = session_state(working.iter().any(|w| w == id), receipt.as_ref(), updated, seen_at);
            Some(json!({
                "chat_id": id,
                "title": get(chat, "title"),
                "updated_at": updated,
                "pinned": truthy(get(chat, "pinned")),
                "project": receipt.and_then(|r| r.project).or_else(|| routine_projects.get(id).and_then(Value::as_str).map(str::to_string)),
                "state": state,
                "state_text": state_text(state),
            }))
        })
        .collect()
}

/// Chats with a live turn or a request being routed.
fn working_chats(host: &Host) -> Vec<String> {
    let routing = host.routing_values();
    let active: Vec<Value> = host.active_values().into_iter().map(|t| lock(&t.data).clone()).collect();
    routing
        .iter()
        .chain(active.iter())
        .filter(|t| !truthy(get(t, "settled")))
        .filter_map(|t| get(t, "chat_id").as_str().map(str::to_string))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Status stack

/// The requirement rows from the acceptance contract ("Lo considero riuscito se", one per check)
/// ticked by the checker's last verdict, or the brief's requirements without ticks when there is
/// no contract and the person can read them: the brief guides the model in English, so on an
/// Italian request nothing shows until the contract (final7). `state`: `pending`, `ok`, `failed`,
/// or `none` (nothing will check it).
pub fn requirements(brief: &Value, contract: &Value, verdict: &Value, request: &Value) -> Vec<Value> {
    let checks = get(contract, "checks").as_array().cloned().unwrap_or_default();
    if checks.is_empty() {
        if !earendel_job::developer_brief::readable_by_person(request) {
            return Vec::new();
        }
        return get(brief, "requirements")
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .enumerate()
            .map(|(i, text)| json!({"n": i + 1, "text": text, "state": "none"}))
            .fold(Vec::new(), one_per_sentence);
    }
    let verdict_state = get(verdict, "state").as_str();
    let problems: Vec<String> = get(verdict, "problems")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.get(1).and_then(Value::as_str).map(str::to_string))
        .collect();
    let numbered = |n: usize| problems.iter().any(|p| p.starts_with(&format!("prova {n}:")) || *p == format!("prova {n}"));
    let any_numbered = (1..=checks.len()).any(numbered);
    checks
        .iter()
        .enumerate()
        .map(|(i, check)| {
            let n = i + 1;
            let state = match verdict_state {
                Some("observed_pass") => "ok",
                Some("reserved") if !problems.is_empty() => {
                    if numbered(n) || !any_numbered {
                        "failed"
                    } else {
                        "ok"
                    }
                }
                _ => "pending",
            };
            json!({"n": n, "text": get(check, "sees"), "state": state})
        })
        .fold(Vec::new(), one_per_sentence)
}

/// Checks of one behaviour on different data often share their sentence (live 2026-11-01: the card
/// listed "Il programma mostra chi ha la quota scaduta…" twice). Rows whose text differs only in case
/// and spacing are one row at the first one's place: failed if any failed, ok only if all passed.
fn one_per_sentence(mut rows: Vec<Value>, row: Value) -> Vec<Value> {
    let key = |r: &Value| get(r, "text").as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let Some(seen) = rows.iter_mut().find(|r| key(r) == key(&row)) else {
        rows.push(row);
        return rows;
    };
    let state = match (get(seen, "state").as_str(), get(&row, "state").as_str()) {
        (Some("failed"), _) | (_, Some("failed")) => "failed",
        (Some(a), Some(b)) if a == b => a,
        _ => "pending",
    };
    seen["state"] = json!(state);
    rows
}

/// The stack while a chat's turn runs. `job` is the running job's view (`brief`, `plan`,
/// `acceptance_contract`, `checker_verdict`), absent for a turn without a project job; `live` is
/// `progress_of` for the turn.
pub fn stack_payload(job: Option<&Value>, live: &Value) -> Value {
    let empty = json!({});
    let job = job.unwrap_or(&empty);
    let brief = get(job, "brief");
    // The brief's goal is the model's (English on an Italian request); its summary is the person's.
    let readable = earendel_job::developer_brief::readable_by_person(get(job, "request"));
    let goal = [get(brief, "summary"), if readable { get(brief, "goal") } else { &Value::Null }]
        .into_iter()
        .find_map(|v| v.as_str().filter(|s| !s.trim().is_empty()))
        .unwrap_or("");
    let plan: Vec<Value> = get(job, "plan")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| Some(json!({"step": row.get("step")?.as_str()?, "status": get(row, "status").as_str().unwrap_or("todo")})))
        .collect();
    let line = status_line(live);
    // What happens now in plain words, the same in the message's live line, the line above the composer
    // and the side panel (founder, 2026-11-30): the tool call in flight, else what the phase means; the
    // plan's steps are the plan's own list.
    let step = crate::task_loop::handle::now_text(live);
    let progress = get(live, "developer_progress");
    let checks = match (get(progress, "checks_passed").as_i64(), get(progress, "checks_failed").as_i64()) {
        (Some(passed), Some(failed)) if passed + failed > 0 => json!({"passed": passed, "failed": failed}),
        _ => Value::Null,
    };
    json!({
        "active": true,
        "goal": goal,
        "requirements": requirements(brief, get(job, "acceptance_contract"), get(job, "checker_verdict"), get(job, "request")),
        "plan": plan,
        "step": step,
        "detail": line,
        "checks": checks,
        "elapsed_ms": get(live, "elapsed_ms"),
        "message_id": get(live, "message_id"),
        // The turn's language (its request's), for the words the page writes itself.
        "english": get(live, "english").as_bool().unwrap_or_else(crate::language::english),
    })
}

/// One status-stack line per connector call of the running turn: the chat's own calls, then the
/// job's (`connector_calls`, whose service is a connector id `title` names). The newest eight.
pub fn connector_lines(job_calls: &[Value], chat_calls: &[Value], title: impl Fn(&str) -> String) -> Vec<Value> {
    let chat = chat_calls.iter().map(|c| (get(c, "service").as_str().unwrap_or("").to_string(), c));
    let job = job_calls.iter().map(|c| (title(get(c, "service").as_str().unwrap_or("")), c));
    let lines: Vec<Value> = chat
        .chain(job)
        .map(|(service, call)| {
            let state = match get(call, "state").as_str() {
                Some("ok") => "ok",
                Some("pending") => "pending",
                _ => "failed",
            };
            let outcome = match state {
                "ok" => crate::language::tr("riuscito"),
                "pending" => crate::language::tr("in attesa della tua conferma"),
                _ => crate::language::tr("non riuscito"),
            };
            let action = get(call, "action").as_str().unwrap_or("");
            json!({"text": format!("{service} · {action} · {outcome}"), "state": state})
        })
        .collect();
    let skip = lines.len().saturating_sub(8);
    lines.into_iter().skip(skip).collect()
}

// ---------------------------------------------------------------------------------------------
// Agenti panel

/// The model a level serves now as a person reads it, from the engine's `GET /earendel/downloads`
/// («Arc Heavy · Inkling 2 Mini Q8_0»); without the engine's answer, the level («Heavy»).
pub fn model_text(model: &str, downloads: Option<&Value>) -> String {
    let row = downloads.and_then(|d| d["models"].as_array()).and_then(|rows| rows.iter().find(|m| m["name"] == model));
    match row.and_then(|m| Some((m["label"].as_str()?, m["title"].as_str().filter(|t| !t.is_empty())?, m["quant"].as_str().unwrap_or("")))) {
        Some((label, title, quant)) => format!("{label} \u{b7} {title}{}", if quant.is_empty() { String::new() } else { format!(" {quant}") }),
        None => model_role(model).0.to_string(),
    }
}

/// The trees the panel draws, newest job first: each row with the model's name a person reads.
pub fn agents_payload(trees: Vec<Value>, downloads: Option<&Value>) -> Value {
    let named = |row: &mut Value| {
        let model = row["model"].as_str().unwrap_or("").to_string();
        row["model_text"] = json!(model_text(&model, downloads));
    };
    let trees: Vec<Value> = trees
        .into_iter()
        .map(|mut tree| {
            named(&mut tree);
            if let Some(rows) = tree["agents"].as_array_mut() {
                rows.iter_mut().for_each(named);
            }
            tree
        })
        .collect();
    let active = trees.iter().any(|t| t["status"] == json!("working"));
    json!({"active": active, "jobs": trees, "empty_text": crate::language::tr("Nessun agente al lavoro")})
}

// ---------------------------------------------------------------------------------------------
// Routes

fn text(value: &Value) -> String {
    String::from_utf8(dumps(value)).unwrap_or_default()
}

fn epoch() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// Open WebUI chat ids are UUIDs; anything else never reaches a path or a file.
pub(super) fn chat_id_ok(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The caller's account folder under Projects (`sha256(user id)[:24]`), as the job records use: the
/// local person with the chat's session in `headers` (identity.rs), else the Open WebUI login `auth`.
pub(super) async fn account(host: &Host, headers: &Headers, auth: &Headers, projects: &Path) -> Res<Option<PathBuf>> {
    let id = if super::identity::chat_session(headers) {
        Some(super::identity::local_id())
    } else {
        super::identity::open_webui_login(host, auth).await?.map(|p| p.id)
    };
    Ok(id.map(|id| projects.join(&pycompat::text::sha256_hex(id.as_bytes())[..24])))
}

/// The titles of the caller's chats by id: the chat's own conversations for the local person,
/// Open WebUI's chats for its login.
pub(super) async fn chat_titles(host: &Host, headers: &Headers, auth: &Headers) -> Res<Map<String, Value>> {
    let rows = chats_of(host, headers, auth).await?;
    Ok(rows.iter().filter_map(|c| Some((get(c, "id").as_str()?.to_string(), get(c, "title").clone()))).collect())
}

/// The caller's chats, as Open WebUI lists them (`id`, `title`, `updated_at` in seconds, `pinned`):
/// with the chat's session the new chat's own conversations (Open WebUI is not asked), else Open
/// WebUI's for that login.
pub(super) async fn chats_of(host: &Host, headers: &Headers, auth: &Headers) -> Res<Vec<Value>> {
    if super::identity::chat_session(headers) {
        return Ok(v1_conversations(None));
    }
    chats(host, auth).await
}

/// The new chat's conversations not archived (one: `only`), in Open WebUI's row shape.
fn v1_conversations(only: Option<&str>) -> Vec<Value> {
    let Some(chat) = crate::chat_v1::service() else { return Vec::new() };
    chat.store()
        .read(|c| {
            let mut stmt = c.prepare("SELECT id, title, updated_at, pinned FROM conversations WHERE archived = 0 AND (?1 IS NULL OR id = ?1)")?;
            let rows = stmt.query_map([only], |r| {
                Ok(json!({"id": r.get::<_, String>(0)?, "title": r.get::<_, String>(1)?, "updated_at": r.get::<_, i64>(2)? / 1000, "pinned": r.get::<_, i64>(3)? != 0}))
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .unwrap_or_default()
}

pub(super) async fn chats(host: &Host, auth: &Headers) -> Res<Vec<Value>> {
    let list = |raw: &[u8]| view::loads_bytes(raw).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let ex = host.exchange("GET", "/api/v1/chats/?page=1&include_folders=true", auth, None, 5.0).await?;
    let mut rows = if ex.status == 200 { list(&ex.payload) } else { Vec::new() };
    let pinned = host.exchange("GET", "/api/v1/chats/pinned", auth, None, 5.0).await?;
    if pinned.status == 200 {
        let pinned = list(&pinned.payload);
        for row in rows.iter_mut() {
            let id = get(row, "id").clone();
            if pinned.iter().any(|p| get(p, "id") == &id) {
                row["pinned"] = json!(true);
            }
        }
        for chat in pinned {
            if !rows.iter().any(|r| get(r, "id") == get(&chat, "id")) {
                let mut chat = chat;
                chat["pinned"] = json!(true);
                rows.push(chat);
            }
        }
    }
    Ok(rows)
}

/// The caller's live turns with their data (a turn keeps the auth headers it came with): what the
/// bar counts as «Arc al lavoro» and the panel lists in «IN CORSO».
fn caller_turns(host: &Host, auth: &Headers) -> Vec<(TurnRef, Value)> {
    let caller = auth.get("authorization").filter(|v| truthy(v)).cloned();
    host.active_values()
        .into_iter()
        .map(|t| {
            let data = lock(&t.data).clone();
            (t, data)
        })
        .filter(|(_, t)| !truthy(get(t, "settled")) && caller.is_some() && get(get(t, "auth"), "authorization") == caller.as_ref().unwrap())
        .collect()
}

fn status_turns(host: &Host, auth: &Headers, now: f64) -> Vec<Value> {
    caller_turns(host, auth)
        .into_iter()
        .map(|(_, t)| {
            let live = progress_of(&t, now, None);
            json!({"chat_id": get(&t, "chat_id"), "model": get(&t, "model"), "elapsed_ms": get(&live, "elapsed_ms")})
        })
        .collect()
}

/// The caller's live turns without a job board (a job's turn is its tree), as rows the panel
/// draws in «IN CORSO»: the same turns the bar counts, so the two never disagree.
fn chat_rows(host: &Host, auth: &Headers, now: f64, downloads: Option<&Value>) -> Vec<Value> {
    caller_turns(host, auth)
        .into_iter()
        .filter(|(turn, _)| host.services.runtime.board(turn).is_none())
        .map(|(turn, t)| {
            let live = progress_of(&t, now, host.services.runtime.progress(&turn, now));
            let model = get(&t, "model").as_str().unwrap_or("").to_string();
            json!({
                "id": format!("chat:{}", get(&t, "message_id").as_str().unwrap_or("")),
                "chat_id": get(&t, "chat_id"),
                "role_text": "Arc",
                "goal": pick("Risponde in chat", "Answering in chat"),
                "model": model,
                "model_text": model_text(&model, downloads),
                "status": "working",
                "status_text": pick("Al lavoro", "Working"),
                "elapsed_ms": get(&live, "elapsed_ms"),
                "last_step": {"text": crate::task_loop::handle::now_text(&live)},
                // Its Ferma sends the chat Stop (`POST /api/tasks/chat/{chat_id}/stop`), the only
                // way a chat answer stops: no board, so `/earendel/agents/{id}/stop` cannot.
                "stoppable": true,
            })
        })
        .chain(route_rows(&host.routing_items(), &host.active_values().iter().map(|t| get(&lock(&t.data), "message_id").as_str().unwrap_or("").to_string()).collect::<Vec<_>>(),
                          auth.get("authorization").filter(|v| truthy(v)), now))
        .collect()
}

/// A request still being routed, before its turn exists, as a running row (live 2026-11-30: at second 1
/// Background activity said «Running 0 · Open a chat…»): from the moment it is sent the person sees Arc
/// at work. A new chat's request has no chat yet; its row names none.
pub fn route_rows(routing: &[(super::state::RouteKey, Value)], active: &[String], caller: Option<&Value>, now: f64) -> Vec<Value> {
    let Some(caller) = caller else { return Vec::new() };
    routing
        .iter()
        .filter_map(|(key, v)| match key {
            super::state::RouteKey::Message(id) if !active.contains(id) && !truthy(get(v, "settled")) && get(get(v, "auth"), "authorization") == caller => Some((id, v)),
            _ => None,
        })
        .map(|(id, v)| {
            let live = progress_of(v, now, None);
            let chat = get(v, "chat_id").as_str().filter(|c| !c.is_empty());
            json!({
                "id": format!("chat:{id}"),
                "chat_id": chat,
                "role_text": "Arc",
                "goal": pick("Legge la richiesta", "Reading the request"),
                "model": "",
                "model_text": "",
                "status": "working",
                "status_text": pick("Al lavoro", "Working"),
                "elapsed_ms": get(&live, "elapsed_ms"),
                "last_step": {"text": crate::task_loop::handle::now_text(&live)},
                // Stop goes by chat: a request with none yet has nothing to stop by.
                "stoppable": chat.is_some(),
            })
        })
        .collect()
}

pub async fn handle(host: &Arc<Host>, method: &str, route: &str, headers: &Headers, writer: &Writer) -> Res<()> {
    handle_in(host, &projects_dir(), method, route, headers, writer).await
}

/// `handle` with the Projects folder given (tests pass a scratch one).
pub async fn handle_in(host: &Arc<Host>, projects: &Path, method: &str, route: &str, headers: &Headers, writer: &Writer) -> Res<()> {
    let auth = auth_from(headers);
    let Some(account) = account(host, headers, &auth, projects).await? else {
        return writer.write(&reply_json(403, &text(&json!({"reason": "authentication_required"})))).await;
    };
    let reply = |code: i64, value: Value| reply_json(code, &text(&value));
    if method == "GET" && route == STATUS {
        let h = host.clone();
        // The account folder's name is the account key (`account` above): each person sees only
        // their own chats' cloud choices.
        let key = account.file_name().and_then(|n| n.to_str()).map(str::to_string);
        let (resident, heavy, downloads, cloud) = tokio::task::spawn_blocking(move || {
            (h.services.heavy.resident(), h.services.heavy.status(false).unwrap_or(Value::Null), h.services.heavy.downloads(), h.services.heavy.cloud(key.as_deref()))
        })
        .await
        .map_err(|e| super::Fail::new("RuntimeError", e.to_string()))?;
        let mut turns = status_turns(host, &auth, monotonic());
        // The local person's new chat works too (an answer, a job): «Arc is working» and keep-awake.
        // Who the local person is is asked only when the open chat has work (it may write its file).
        let chat = crate::chat_v1::working_turns();
        if !chat.is_empty() && account.file_name().and_then(|n| n.to_str()) == Some(crate::routines::service::owner_of(&super::identity::local_id()).as_str()) {
            turns.extend(chat);
        }
        // With the embedded engine its downloads say what Heavy is doing (no second line).
        let heavy = if downloads.is_some() { json!({}) } else { heavy };
        let payload = with_downloads(status_payload(resident.as_deref(), &heavy, &turns), downloads.as_ref());
        // The selector follows the cloud models as they change, also those that arrive without a
        // config change (the ChatGPT plan's, read after the sign-in).
        // Open WebUI's model selector: only for an Open WebUI login (the new chat reads the models itself).
        if let Some(c) = cloud.as_ref().filter(|c| !super::identity::chat_session(headers) && crate::cloud_gate::selector_due(c)) {
            if !super::handle::sync_selector(host, &auth, c).await {
                crate::cloud_gate::selector_forget();
            }
        }
        return writer.write(&reply(200, with_cloud(payload, cloud.as_ref()))).await;
    }
    if method == "GET" && route == REPOSITORIES {
        let (code, value) = tokio::task::spawn_blocking(|| repositories_reply(crate::chat_v1::service()))
            .await
            .map_err(|e| super::Fail::new("RuntimeError", e.to_string()))?;
        return writer.write(&reply(code, value)).await;
    }
    if route == AGENTS || route.starts_with("/earendel/agents/") {
        return agents_route(host, &account, &auth, super::identity::chat_session(headers), method, route, writer).await;
    }
    if method == "POST" && (route == DOWNLOADS_PAUSE || route == DOWNLOADS_RESUME) {
        let h = host.clone();
        let pause = route == DOWNLOADS_PAUSE;
        let answer = tokio::task::spawn_blocking(move || h.services.heavy.pause_downloads(pause)).await.map_err(|e| super::Fail::new("RuntimeError", e.to_string()))?;
        return writer.write(&match answer {
            Some(v) => reply(200, v),
            None => reply(404, json!({"reason": "engine_unavailable"})),
        })
        .await;
    }
    if method == "GET" && route == SESSIONS {
        let rows = chats_of(host, headers, &auth).await?;
        let working = working_chats(host);
        let now = epoch();
        let (receipts, seen, routine_projects) = tokio::task::spawn_blocking(move || {
            (latest_receipts(&account.join(".earendel-jobs")), read_seen(&account.join(SEEN_FILE), now), crate::routines::service::chat_projects(&account))
        })
        .await
        .map_err(|e| super::Fail::new("RuntimeError", e.to_string()))?;
        let mut sessions = session_rows_with(&rows, &working, &receipts, &seen, &routine_projects);
        let routing = host.routing_values();
        for row in &mut sessions {
            if let Some(turn) = routing.iter().find(|t| t["chat_id"] == row["chat_id"] &&
                ["authorization", "cookie"].iter().any(|key| auth.get(*key).is_some_and(|v| t["auth"].get(*key) == Some(v)))) {
                row["routing_message_id"] = turn["message_id"].clone();
            }
        }
        return writer.write(&reply(200, json!({"sessions": sessions}))).await;
    }
    let rest = route.strip_prefix("/earendel/sessions/").unwrap_or("");
    let (chat_id, action) = rest.split_once('/').unwrap_or((rest, ""));
    if !chat_id_ok(chat_id) {
        return writer.write(&reply(404, json!({}))).await;
    }
    if method == "POST" && action == "seen" {
        let (path, chat, now) = (account.join(SEEN_FILE), chat_id.to_string(), epoch());
        let saved = tokio::task::spawn_blocking(move || mark_seen(&path, &chat, now).is_ok()).await.unwrap_or(false);
        return writer.write(&reply(if saved { 200 } else { 500 }, json!({"seen": saved}))).await;
    }
    if method == "GET" && action == "stack" {
        // Only a chat Open WebUI shows to this caller: turns of another account stay private. The
        // page asks every second; Open WebUI's yes is kept a minute (audit 2026-11-29: the whole
        // chat was fetched on every poll, with a 3 s limit). A slow or unreachable Open WebUI is a
        // 503, not «not your chat».
        let key = stack_owner_key(&account, &auth, chat_id);
        if super::identity::chat_session(headers) {
            // The new chat's own conversation: the local person's, no Open WebUI to ask.
            if v1_conversations(Some(chat_id)).is_empty() {
                return writer.write(&reply(404, json!({}))).await;
            }
        } else if !stack_owner_known(&key) {
            match host.exchange("GET", &format!("/api/v1/chats/{chat_id}"), &auth, None, 3.0).await {
                Ok(own) if own.status == 200 => stack_owner_remember(key),
                Ok(_) => return writer.write(&reply(404, json!({}))).await,
                Err(_) => return writer.write(&reply(503, json!({"reason": "open_webui_unavailable"}))).await,
            }
        }
        let now = monotonic();
        let turn = host.active_values().into_iter().find(|t| {
            let data = lock(&t.data);
            get(&data, "chat_id").as_str() == Some(chat_id) && !truthy(get(&data, "settled"))
        });
        let Some(turn) = turn else {
            let routing = host.routing_values().into_iter().find(|t| t["chat_id"] == chat_id);
            let payload = if let Some(route) = routing {
                let mut live = progress_of(&route, now, None);
                super::handle::with_queue(&mut live, &super::handle::engine_reading().await, Some(chat_id));
                stack_payload(None, &live)
            } else { json!({"active": false}) };
            return writer.write(&reply(200, payload)).await;
        };
        let job = host.services.runtime.job_view(&turn);
        let live = turn_live(host, &turn, job.as_ref(), now);
        let mut payload = stack_payload(job.as_ref(), &live);
        // The turn's connector calls (connectors.rs): the chat's, by this chat's id, and the job's.
        let service = crate::connectors::shared();
        let turn_time = std::time::Duration::from_millis(get(&live, "elapsed_ms").as_f64().unwrap_or(0.0).max(0.0) as u64 + 2000);
        let job_calls = job.as_ref().and_then(|j| j.get("connector_calls")).and_then(Value::as_array).cloned().unwrap_or_default();
        let title = |id: &str| service.connector(id).map(|c| c.shown_title()).unwrap_or_else(|| id.to_string());
        let lines = connector_lines(&job_calls, &service.activity_within(chat_id, turn_time), title);
        if !lines.is_empty() {
            payload["connectors"] = json!(lines);
        }
        return writer.write(&reply(200, payload)).await;
    }
    writer.write(&reply(404, json!({}))).await
}

/// How long Open WebUI's answer «this chat is the caller's» holds for the status stack's polls.
const STACK_OWNER_TTL: std::time::Duration = std::time::Duration::from_secs(60);

fn stack_owners() -> &'static std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>> {
    static OWNERS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>>> = std::sync::OnceLock::new();
    OWNERS.get_or_init(Default::default)
}

/// The account, the caller's credentials and the chat: another token or account asks Open WebUI again.
fn stack_owner_key(account: &Path, auth: &Headers, chat_id: &str) -> String {
    let token = ["authorization", "cookie"].map(|name| auth.get(name).and_then(Value::as_str).unwrap_or("")).join("\n");
    format!("{}\n{}\n{}", account.display(), pycompat::text::sha256_hex(token.as_bytes()), chat_id)
}

fn stack_owner_known(key: &str) -> bool {
    let mut owners = lock(stack_owners());
    owners.retain(|_, at| at.elapsed() < STACK_OWNER_TTL);
    owners.contains_key(key)
}

fn stack_owner_remember(key: String) {
    lock(stack_owners()).insert(key, std::time::Instant::now());
}

/// A live turn's `progress_of` values with the job's tool call in flight: what the status stack and
/// the running job's row say happens now.
fn turn_live(host: &Host, turn: &TurnRef, job: Option<&Value>, now: f64) -> Value {
    let data = lock(&turn.data).clone();
    let mut live = progress_of(&data, now, host.services.runtime.progress(turn, now));
    if let Some(tool) = job.map(|j| get(j, "tool")).filter(|t| t.is_object()) {
        live["tool"] = tool.clone();
    }
    live
}

/// The running job's row says what happens now, in the plain words the stack shows («Thinking…»,
/// «Running npm test…»; its card adds the time). The board steps only on
/// tool calls, so live on de314b63 a job generating its first turn (1 min 45 s) showed no step at all
/// in Background activity while the chat's job line counted.
pub fn running_step(tree: &mut Value, live: &Value) {
    if !status_line(live).is_empty() {
        tree["last_step"] = json!({"text": crate::task_loop::handle::now_text(live)});
    }
}

/// The boards the caller sees, newest first: its account's, and for the local person (`chat`: the
/// new chat's conversations) the new chat's jobs, whose folders lie outside the account (6d's G5).
fn caller_boards(account: &Path, chat: Option<&std::collections::HashSet<String>>) -> Vec<Arc<earendel_job::agent_board::Board>> {
    earendel_job::agent_board::boards_where(|b| {
        b.root().is_some_and(|r| r.starts_with(account)) || chat.is_some_and(|ids| b.chat_id().is_some_and(|id| ids.contains(&id)))
    })
}

/// The new chat's conversations (archived ones too: a job's row stays with its conversation).
fn v1_conversation_ids() -> std::collections::HashSet<String> {
    let Some(chat) = crate::chat_v1::service() else { return Default::default() };
    chat.store()
        .read(|c| {
            let mut stmt = c.prepare("SELECT id FROM conversations")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<Result<std::collections::HashSet<_>, _>>()?)
        })
        .unwrap_or_default()
}

/// The account's boards; a running one names its chat and, once briefed, its goal.
async fn agents_route(host: &Arc<Host>, account: &Path, auth: &Headers, chat_session: bool, method: &str, route: &str, writer: &Writer) -> Res<()> {
    use earendel_job::agent_board::Stop;
    let reply = |code: i64, value: Value| reply_json(code, &text(&value));
    let conversations = chat_session.then(v1_conversation_ids);
    let boards = caller_boards(account, conversations.as_ref());
    let turn_of = |board: &Arc<earendel_job::agent_board::Board>| {
        host.active_values().into_iter().find(|t| host.services.runtime.board(t).is_some_and(|b| Arc::ptr_eq(&b, board)))
    };
    if method == "GET" && route == AGENTS {
        let now = earendel_job::jobs_host::monotonic();
        let trees = boards
            .iter()
            .map(|board| {
                let mut tree = board.snapshot(now);
                if let Some(turn) = turn_of(board) {
                    tree["chat_id"] = get(&lock(&turn.data), "chat_id").clone();
                    let view = host.services.runtime.job_view(&turn).unwrap_or(Value::Null);
                    let brief = get(&view, "brief");
                    let goal = [get(brief, "summary"), get(brief, "goal")].into_iter().find_map(|v| v.as_str().filter(|s| !s.trim().is_empty())).map(str::to_string);
                    if let Some(goal) = goal {
                        tree["goal"] = json!(goal);
                    }
                    if board.running() {
                        // The turn's clock, as the stack route reads it (the board has its own).
                        running_step(&mut tree, &turn_live(host, &turn, Some(&view), monotonic()));
                    }
                }
                tree
            })
            .collect();
        let h = host.clone();
        let downloads = tokio::task::spawn_blocking(move || h.services.heavy.downloads()).await.unwrap_or(None);
        let mut payload = agents_payload(trees, downloads.as_ref());
        payload["chat"] = json!(chat_rows(host, auth, monotonic(), downloads.as_ref()));
        return writer.write(&reply(200, payload)).await;
    }
    if method == "GET" {
        let id = route.strip_prefix("/earendel/agents/").and_then(|r| r.strip_suffix("/output")).unwrap_or("");
        if id.starts_with("cmd-") && chat_id_ok(id) {
            let id = id.to_owned();
            let found = tokio::task::spawn_blocking(move || boards.iter().find_map(|board| board.command_output(&id))).await;
            if let Ok(Some(value)) = found {
                let body = text(&value);
                let response = format!("HTTP/1.1 200\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                return writer.write(response.as_bytes()).await;
            }
        }
        return writer.write(&reply(404, json!({}))).await;
    }
    let id = route.strip_prefix("/earendel/agents/").and_then(|r| r.strip_suffix("/stop")).unwrap_or("");
    if method != "POST" || !chat_id_ok(id) {
        return writer.write(&reply(404, json!({}))).await;
    }
    if let Some(board) = boards.iter().find(|b| b.has_agent(id)) {
        return writer.write(&match board.stop(id) {
            Stop::Asked => reply(200, json!({"stopped": true})),
            Stop::RestartNotRevoked => reply(503, json!({"stopped":true,"restart_revoked":false,"reason":"restart_revocation_failed"})),
            _ => reply(409, json!({"reason": "already_ended"})),
        })
        .await;
    }
    // A process may have exited after the panel refreshed. Its Stop must
    // never fall through to a conversation or an entire job.
    if id.starts_with("cmd-") {
        return writer.write(&reply(404, json!({}))).await;
    }
    let Some(board) = boards.iter().find(|b| b.job_id() == id) else { return writer.write(&reply(404, json!({}))).await };
    // A new chat's job stops as its conversation's Stop does (`POST /conversations/{id}/stop`).
    if let Some(conversation) = board.chat_id().filter(|c| conversations.as_ref().is_some_and(|ids| ids.contains(c))) {
        if !board.running() {
            return writer.write(&reply(409, json!({"reason": "not_running"}))).await;
        }
        let stopped = crate::chat_v1::service().is_some_and(|chat| chat.stop(&conversation).is_ok());
        return writer.write(&reply(if stopped { 200 } else { 502 }, json!({"stopped": stopped}))).await;
    }
    // The whole job: only the account whose turn it is, through the chat Stop's own path.
    let caller = auth.get("authorization").filter(|v| truthy(v)).cloned();
    let turn = turn_of(board).filter(|t| caller.is_some() && get(get(&lock(&t.data), "auth"), "authorization") == caller.as_ref().unwrap());
    let Some(turn) = turn.filter(|_| board.running()) else { return writer.write(&reply(409, json!({"reason": "not_running"}))).await };
    let stopped = host.services.runtime.stop_owned(host, &turn).await?;
    writer.write(&reply(if stopped { 200 } else { 502 }, json!({"stopped": stopped}))).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(chat: &str, model: &str) -> Value {
        json!({"chat_id": chat, "model": model, "elapsed_ms": 1200})
    }

    #[test]
    fn the_bar_carries_the_cloud_gate_and_says_when_data_leaves() {
        let names = vec!["qwen3.5:9b".to_string()];
        let base = status_payload(Some(names.as_slice()), &json!({}), &[]);
        assert!(with_cloud(base.clone(), None).get("cloud").is_none(), "no gate: nothing about the cloud");
        let idle = json!({"enabled": true, "active": 0, "providers": {}, "today": {"spent_usd": 0.12}, "daily_budget_usd": 2.0});
        let got = with_cloud(base.clone(), Some(&idle));
        assert_eq!(got["cloud"]["today"]["spent_usd"], 0.12);
        assert_eq!(got["activity"], "", "quiet while nothing leaves");
        let mut out = idle.clone();
        out["active"] = json!(1);
        let got = with_cloud(base, Some(&out));
        assert!(got["activity"].as_str().unwrap().starts_with("Dati in uscita dal Mac"));
    }

    /// Founder, 2026-11-29: a level names the model it serves now, never its caller's name. The
    /// Agenti panel's rows read the engine's title and quantisation (`GET /earendel/downloads`).
    #[test]
    fn the_agents_rows_name_the_model_the_engine_serves() {
        let downloads = json!({"models": [
            {"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "title": "Inkling 2 Mini", "quant": "Q8_0"},
            {"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "title": "Gemma 4 E4B", "quant": "Q8_0"}]});
        let tree = json!({"model": "qwen3.6:35b-coding", "status": "working", "agents": [{"model": "qwen3.5:9b"}]});
        let got = agents_payload(vec![tree.clone()], Some(&downloads));
        assert_eq!(got["jobs"][0]["model_text"], "Arc Heavy \u{b7} Inkling 2 Mini Q8_0");
        assert_eq!(got["jobs"][0]["agents"][0]["model_text"], "Arc Light \u{b7} Gemma 4 E4B Q8_0");
        // The engine does not answer: the level, never the caller's name.
        assert_eq!(agents_payload(vec![tree], None)["jobs"][0]["model_text"], "Heavy");
    }

    #[test]
    fn the_bar_carries_the_engines_downloads_and_says_who_answers_meanwhile() {
        // The embedded engine's GET /earendel/downloads, passed through for the bar.
        let downloads = json!({"downloads_on": true, "active": "qwen3.6:35b-coding", "models": [
            {"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "state": "loaded", "usable": true, "done_bytes": 6550000000u64, "total_bytes": 6550000000u64, "percent": 100.0, "speed_bps": 0, "eta_s": null, "error": null},
            {"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "state": "downloading", "usable": false, "done_bytes": 10180000000u64, "total_bytes": 22620000000u64, "percent": 45.0, "speed_bps": 41000000, "eta_s": 303, "error": null},
            {"name": "qwen3-vl:8b", "label": "Immagini", "role": "vision", "state": "queued", "usable": false, "done_bytes": 0, "total_bytes": null, "percent": null, "speed_bps": 0, "eta_s": null, "error": null}]});
        let names = vec!["qwen3.5:9b".to_string()];
        let got = with_downloads(status_payload(Some(&names), &json!({}), &[]), Some(&downloads));
        assert_eq!(got["downloads"], downloads);
        assert_eq!(got["activity"], "Scarico Arc Heavy \u{b7} 45% \u{b7} circa 6 min \u{b7} intanto risponde Arc Light");
        // Ollama, or an engine that does not answer: no downloads field, the bar as before.
        let plain = status_payload(Some(&names), &json!({}), &[]);
        assert_eq!(with_downloads(plain.clone(), None), plain);
    }

    /// Giuseppe on 0.6.0-rc.5 (2026-12-07): the bar said «Arc pronto · Heavy», the slot alone. With the
    /// engine's downloads it names the model each level holds, as every other screen does.
    #[test]
    fn the_bar_names_the_model_a_level_holds() {
        let downloads = json!({"models": [
            {"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy", "title": "Qwen4 35B-A3B", "quant": "Q8_0"},
            {"name": "qwen3.5:9b", "label": "Arc Light", "role": "light", "title": "Gemma 4 E4B", "quant": "Q8_0"}]});
        let heavy = vec!["qwen3.6:35b-coding".to_string(), "qwen3-embedding:4b".to_string()];
        assert_eq!(with_downloads(status_payload(Some(&heavy), &json!({}), &[]), Some(&downloads))["line"], json!("Arc pronto · Qwen4 35B-A3B"));
        let both = vec!["qwen3.5:9b".to_string(), "qwen3.6:35b-coding".to_string()];
        let working = with_downloads(status_payload(Some(&both), &json!({}), &[turn("c", "qwen3.5:9b")]), Some(&downloads));
        assert_eq!(working["line"], json!("Arc al lavoro · Gemma 4 E4B + Qwen4 35B-A3B"));
        // A level the engine gives no title for keeps its slot's word.
        let bare = json!({"models": [{"name": "qwen3.6:35b-coding", "label": "Arc Heavy", "role": "heavy"}]});
        assert_eq!(with_downloads(status_payload(Some(&heavy), &json!({}), &[]), Some(&bare))["line"], json!("Arc pronto · Heavy"));
        // Not ready: the line is not about a model.
        let idle = vec!["qwen3-embedding:4b".to_string()];
        assert_eq!(with_downloads(status_payload(Some(&idle), &json!({}), &[]), Some(&downloads))["line"], json!("Arc · modello non caricato"));
    }

    #[test]
    fn the_bar_names_the_resident_chat_model_and_stays_quiet_otherwise() {
        let heavy = json!({"state": "ready"});
        let names = vec!["qwen3.6:35b-coding".to_string(), "qwen3-embedding:4b".to_string()];
        let got = status_payload(Some(&names), &heavy, &[]);
        assert_eq!(got["line"], json!("Arc pronto · Heavy"));
        assert_eq!(got["tone"], json!("ready"));
        assert_eq!(got["activity"], json!(""), "no text when nothing is loading or downloading");
        assert_eq!(got["resident"][1]["role"], json!("Ricerca"));
        assert_eq!(got["resident"][1]["chat"], json!(false));
    }

    #[test]
    fn the_bar_says_when_nothing_is_loaded_or_ollama_is_down() {
        let got = status_payload(Some(&["qwen3-embedding:4b".to_string()]), &json!({}), &[]);
        assert_eq!((got["tone"].clone(), got["line"].clone()), (json!("idle"), json!("Arc · modello non caricato")));
        let got = status_payload(None, &json!({}), &[turn("c", "qwen3.6:35b-coding")]);
        assert_eq!((got["tone"].clone(), got["line"].clone()), (json!("down"), json!("Motore non raggiungibile")));
        assert_eq!(got["ollama"]["reachable"], json!(false));
        assert_eq!(got["activity"], json!(""), "an unreachable engine is not 'loading'");
    }

    #[test]
    fn a_turn_on_a_model_not_in_memory_is_loading_and_a_download_shows_its_percent() {
        let got = status_payload(Some(&[]), &json!({"state": "downloading", "percent": 41.6}), &[turn("c1", "qwen3.6:35b-coding")]);
        assert_eq!(got["tone"], json!("loading"));
        assert_eq!(got["activity"], json!("Carico Heavy in memoria… · Scarico Heavy · 42%"));
        assert_eq!(got["busy"][0]["chat_id"], json!("c1"));
        let got = status_payload(Some(&["qwen3.6:35b-coding".to_string()]), &json!({"state": "installed"}), &[turn("c1", "qwen3.6:35b-coding")]);
        assert_eq!((got["tone"].clone(), got["activity"].clone()), (json!("ready"), json!("")));
        // final26 live: with a job running the bar still said «Arc pronto · Heavy».
        assert_eq!(got["line"], json!("Arc al lavoro · Heavy"));
    }

    #[test]
    fn the_bar_and_the_sidebar_states_follow_the_language() {
        // final27: with the app in English the bar read «Arc pronto · Light + Heavy» and VoiceOver
        // read the sidebar rows as «Lavoro consegnato».
        crate::language::FORCED.with(|f| f.set(Some(true)));
        let names = vec!["qwen3.5:9b".to_string(), "qwen3.6:35b-coding".to_string()];
        assert_eq!(status_payload(Some(&names), &json!({}), &[])["line"], json!("Arc ready · Light + Heavy"));
        assert_eq!(status_payload(Some(&names), &json!({}), &[turn("c", "qwen3.5:9b")])["line"], json!("Arc is working · Light + Heavy"));
        assert_eq!(status_payload(None, &json!({}), &[])["line"], json!("Engine not reachable"));
        assert_eq!(status_payload(Some(&[]), &json!({"state": "downloading", "percent": 41.6}), &[turn("c", "qwen3.6:35b-coding")])["activity"],
                   json!("Loading Heavy into memory… · Downloading Heavy · 42%"));
        assert_eq!(state_text("done"), "Work delivered");
        assert_eq!(state_text("failed"), "The work failed or was interrupted");
        crate::language::FORCED.with(|f| f.set(Some(false)));
        assert_eq!(status_payload(Some(&names), &json!({}), &[])["line"], json!("Arc pronto · Light + Heavy"));
        assert_eq!(state_text("done"), "Lavoro consegnato");
        crate::language::FORCED.with(|f| f.set(None));
    }

    fn receipt(state: &str, at: f64) -> Receipt {
        Receipt { state: state.into(), project: Some("progetto-1".into()), at }
    }

    #[test]
    fn session_states_follow_turns_receipts_and_the_last_look() {
        assert_eq!(session_state(true, Some(&receipt("failed", 9.0)), 9.0, 0.0), "working");
        assert_eq!(session_state(false, Some(&receipt("needs_clarification", 5.0)), 5.0, 9.0), "needs_input");
        assert_eq!(session_state(false, Some(&receipt("failed", 5.0)), 5.0, 9.0), "failed");
        assert_eq!(session_state(false, Some(&receipt("running", 5.0)), 5.0, 9.0), "failed", "running with no live turn = interrupted");
        assert_eq!(session_state(false, Some(&receipt("verified_build", 10.0)), 5.0, 9.0), "unread");
        assert_eq!(session_state(false, Some(&receipt("verified_build", 8.0)), 5.0, 9.0), "done");
        assert_eq!(session_state(false, None, 10.0, 9.0), "unread", "a chat answer after the last look");
        assert_eq!(session_state(false, None, 8.0, 9.0), "idle");
        assert_eq!(session_state(false, Some(&receipt("cancelled", 8.0)), 8.0, 9.0), "idle");
    }

    #[test]
    fn rows_take_the_baseline_for_chats_never_looked_at() {
        let chats = vec![
            json!({"id": "a", "title": "Spese", "updated_at": 100}),
            json!({"id": "b", "title": "Media", "updated_at": 300, "pinned": true}),
            json!({"id": "c", "title": "Nuovo", "updated_at": 50}),
        ];
        let mut receipts = Map::new();
        receipts.insert("b".into(), json!({"state": "verified_build", "project": "progetto-b", "at": 290.0}));
        let seen = json!({"baseline": 200.0, "seen": {"b": 250.0}});
        let rows = session_rows(&chats, &["c".to_string()], &receipts, &seen);
        let states: Vec<&str> = rows.iter().map(|r| r["state"].as_str().unwrap()).collect();
        assert_eq!(states, ["idle", "unread", "working"]);
        assert_eq!(rows[1]["project"], json!("progetto-b"));
        assert_eq!(rows[1]["pinned"], json!(true));
        assert_eq!(rows[1]["state_text"], json!("Novità da leggere"));
        // A routine's chat without a receipt takes its project from the routine (final20).
        let routines: Map<String, Value> = [("a".to_string(), json!("progetto-r"))].into_iter().collect();
        let with = session_rows_with(&chats, &["c".to_string()], &receipts, &seen, &routines);
        assert_eq!(with.iter().find(|r| r["chat_id"] == "a").unwrap()["project"], json!("progetto-r"));
        assert_eq!(with[1]["project"], json!("progetto-b"), "a receipt's project comes first");
    }

    #[test]
    fn receipts_keep_the_newest_per_chat_and_skip_evidence_links_and_junk() {
        let dir = super::super::testing::scratch("receipts");
        let write = |name: &str, body: &str, age: u64| {
            let path = dir.join(name);
            std::fs::write(&path, body).unwrap();
            let when = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(when).unwrap();
        };
        write("old.json", r#"{"chat_id": "c1", "state": "failed", "workspace_slug": "p1"}"#, 100);
        write("new.json", r#"{"chat_id": "c1", "state": "verified_build", "workspace_slug": "p2"}"#, 10);
        write("new-evidence.json", r#"{"chat_id": "c1", "state": "failed"}"#, 1);
        write("broken.json", "{", 1);
        std::os::unix::fs::symlink(dir.join("old.json"), dir.join("link.json")).unwrap();
        let latest = latest_receipts(&dir);
        assert_eq!(latest.len(), 1);
        assert_eq!(latest["c1"]["state"], json!("verified_build"));
        assert_eq!(latest["c1"]["project"], json!("p2"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn seen_marks_start_from_a_baseline_and_survive_a_rewrite() {
        let dir = super::super::testing::scratch("seen");
        let path = dir.join("acct").join(SEEN_FILE);
        let first = read_seen(&path, 100.0);
        assert_eq!(first, json!({"baseline": 100.0, "seen": {}}));
        mark_seen(&path, "chat-1", 150.0).unwrap();
        let again = read_seen(&path, 999.0);
        assert_eq!(again, json!({"baseline": 100.0, "seen": {"chat-1": 150.0}}));
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(read_seen(&path, 7.0)["baseline"], json!(7.0), "a damaged file starts over");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn requirements_tick_from_the_checker_verdict() {
        let contract = json!({"checks": [{"sees": "Il totale è 457,15"}, {"sees": "Casa è la categoria più alta"}]});
        let brief = json!({"goal": "Totale spese", "requirements": ["Legge il CSV"]});
        let pending = requirements(&brief, &contract, &Value::Null, &Value::Null);
        assert_eq!(pending.iter().map(|r| r["state"].as_str().unwrap()).collect::<Vec<_>>(), ["pending", "pending"]);
        let passed = requirements(&brief, &contract, &json!({"state": "observed_pass"}), &Value::Null);
        assert!(passed.iter().all(|r| r["state"] == json!("ok")));
        let one = json!({"state": "reserved", "problems": [["missing_text", "prova 2: manca «Casa»"]]});
        let rows = requirements(&brief, &contract, &one, &Value::Null);
        assert_eq!((rows[0]["state"].clone(), rows[1]["state"].clone()), (json!("ok"), json!("failed")));
        let sanity = json!({"state": "reserved", "problems": [["same_output", "stesso risultato per input diversi"]]});
        assert!(requirements(&brief, &contract, &sanity, &Value::Null).iter().all(|r| r["state"] == json!("failed")));
        let unchecked = json!({"state": "reserved", "reason": "not_executed"});
        assert!(requirements(&brief, &contract, &unchecked, &Value::Null).iter().all(|r| r["state"] == json!("pending")));
        let english = json!("I want a script that reads the CSV file and sums each expense for the month");
        let no_contract = requirements(&brief, &Value::Null, &Value::Null, &english);
        assert_eq!(no_contract, vec![json!({"n": 1, "text": "Legge il CSV", "state": "none"})]);
    }

    /// Live 2026-11-01 (screenshot 32): two checks of one behaviour on different data share their
    /// `sees`, and the card listed the same requirement twice. One row per requirement; it is ticked
    /// only when every check behind it passed, and failed when any of them failed.
    #[test]
    fn checks_with_the_same_sentence_are_one_requirement() {
        let same = "Il programma mostra chi ha la quota scaduta rispetto alla data fornita.";
        let contract = json!({"checks": [{"sees": same}, {"sees": format!(" {} ", same.to_uppercase())}, {"sees": "La classifica è per media"}]});
        let rows = requirements(&Value::Null, &contract, &Value::Null, &Value::Null);
        assert_eq!(rows, vec![
            json!({"n": 1, "text": same, "state": "pending"}),
            json!({"n": 3, "text": "La classifica è per media", "state": "pending"}),
        ]);
        let second = json!({"state": "reserved", "problems": [["missing_text", "prova 2: manca «2026»"]]});
        let rows = requirements(&Value::Null, &contract, &second, &Value::Null);
        assert_eq!((rows[0]["state"].clone(), rows[1]["state"].clone()), (json!("failed"), json!("ok")));
        let passed = requirements(&Value::Null, &contract, &json!({"state": "observed_pass"}), &Value::Null);
        assert!(passed.len() == 2 && passed.iter().all(|r| r["state"] == json!("ok")));
        let brief = json!({"requirements": ["Legge il CSV", "legge il  csv", "Scrive il totale"]});
        let english = json!("I want a script that reads the CSV file and sums each expense for the month");
        let plain = requirements(&brief, &Value::Null, &Value::Null, &english);
        assert_eq!(plain.iter().map(|r| r["text"].as_str().unwrap()).collect::<Vec<_>>(), ["Legge il CSV", "Scrive il totale"]);
    }

    /// final7: on an Italian request the panel listed the brief's English requirements ("The script
    /// must accept…") until the Italian acceptance contract arrived. The brief guides the model in
    /// English; only its summary is the person's.
    #[test]
    fn each_connector_call_is_one_line_with_service_action_and_result() {
        let chat = vec![
            json!({"service": "Linear", "action": "get_issue", "state": "ok"}),
            json!({"service": "Linear", "action": "create_issue", "state": "pending"}),
        ];
        let job = vec![json!({"service": "sentry", "action": "search_issues", "state": "failed"})];
        let lines = connector_lines(&job, &chat, |id| if id == "sentry" { "Sentry".into() } else { id.into() });
        assert_eq!(lines, vec![
            json!({"text": "Linear · get_issue · riuscito", "state": "ok"}),
            json!({"text": "Linear · create_issue · in attesa della tua conferma", "state": "pending"}),
            json!({"text": "Sentry · search_issues · non riuscito", "state": "failed"}),
        ]);
        let many: Vec<Value> = (0..12).map(|i| json!({"service": "S", "action": format!("a{i}"), "state": "ok"})).collect();
        let kept = connector_lines(&[], &many, |id| id.into());
        assert_eq!(kept.len(), 8);
        assert_eq!(kept[0]["text"], json!("S · a4 · riuscito"), "the newest eight");
    }

    #[test]
    fn an_italian_request_never_shows_the_english_brief() {
        let request = json!("vorrei uno script python che esamina una cartella di file: trova quelli duplicati e scrive tutto in rapporto.csv");
        let brief = json!({"goal": "A Python script that finds duplicate files", "summary": "",
            "requirements": ["The script must accept a folder path as an argument."]});
        assert!(requirements(&brief, &Value::Null, &Value::Null, &request).is_empty());
        let job = json!({"request": request, "brief": brief, "plan": [], "acceptance_contract": Value::Null, "checker_verdict": Value::Null});
        let got = stack_payload(Some(&job), &json!({"phase": "progetto", "elapsed_ms": 1000}));
        assert_eq!((got["goal"].clone(), got["requirements"].clone()), (json!(""), json!([])));
        let contract = json!({"checks": [{"sees": "rapporto.csv elenca i due file uguali"}]});
        let rows = requirements(&brief, &contract, &Value::Null, &request);
        assert_eq!(rows, vec![json!({"n": 1, "text": "rapporto.csv elenca i due file uguali", "state": "pending"})]);
    }

    #[test]
    fn the_stack_shows_goal_current_step_and_check_counts() {
        let job = json!({
            "brief": {"goal": "Uno strumento", "summary": "Sommo le spese del CSV."},
            "plan": [{"step": "Leggere il CSV", "status": "done"}, {"step": "Scrivere i test", "status": "doing"}],
            "acceptance_contract": Value::Null, "checker_verdict": Value::Null,
        });
        let live = json!({"phase": "progetto", "elapsed_ms": 5000,
            "developer_progress": {"phase": "check", "checks_started": 3, "checks_completed": 3, "checks_passed": 2, "checks_failed": 1}});
        let got = stack_payload(Some(&job), &live);
        assert_eq!(got["goal"], json!("Sommo le spese del CSV."));
        assert_eq!(got["step"], json!("Eseguo build e test…"), "what happens now, not the plan's step");
        assert_eq!(got["checks"], json!({"passed": 2, "failed": 1}));
        assert!(got["detail"].as_str().unwrap().starts_with("Progetto: eseguo build e test"));
        // A tool call in flight is what happens now, over the plan's step (live 2026-11-29).
        let mut busy = live.clone();
        busy["tool"] = json!({"name": "install_package", "subject": "express", "elapsed_ms": 61000, "waiting": false});
        crate::language::FORCED.with(|f| f.set(Some(false)));
        let got = stack_payload(Some(&job), &busy);
        crate::language::FORCED.with(|f| f.set(None));
        assert_eq!(got["step"], json!("Installo express…"), "the request's clock is the one clock");
        // A write_file the engine named while the model still writes it (acceptance 2026-11-30).
        busy["tool"] = json!({"name": "write_file", "subject": "md2html.py", "elapsed_ms": 95000, "waiting": false});
        crate::language::FORCED.with(|f| f.set(Some(true)));
        let got = stack_payload(Some(&job), &busy);
        crate::language::FORCED.with(|f| f.set(None));
        assert_eq!(got["step"], json!("Writing md2html.py…"));
        let plain = stack_payload(None, &progress_of(&json!({"phase": "attesa", "started_at": 1.0}), 2.0, None));
        assert_eq!(plain["goal"], json!(""));
        assert_eq!(plain["step"], json!("In attesa della risposta…"));
        assert_eq!(plain["checks"], Value::Null);
    }

    #[test]
    fn generation_tool_arguments_and_executing_writes_have_distinct_status() {
        use crate::task_loop::handle::now_text;
        for (en, expected) in [(true, ["Generating content…", "Preparing content for summary.csv…", "Writing summary.csv…"]),
                               (false, ["Genero il contenuto…", "Preparo il contenuto di summary.csv…", "Scrivo summary.csv…"])] {
            let progress = earendel_job::developer_jobs::clean_job_progress(&json!({"phase":"generating_content"}));
            let mut live = json!({"english":en, "phase":"progetto", "developer_progress":progress});
            assert_eq!(now_text(&live), expected[0]);
            assert_eq!(stack_payload(None, &live)["step"], expected[0]);
            live["tool"] = json!({"name":"write_file","subject":"summary.csv","preparing":true});
            assert_eq!(now_text(&live), expected[1]);
            live["tool"].as_object_mut().unwrap().remove("preparing");
            assert_eq!(now_text(&live), expected[2]);
        }
    }

    /// The founder's run of 2026-11-30: 1 min 16 s into a job's brief, the stack and the panel said
    /// «Project: preparing the tools · Time elapsed 1:17 · Phase 1:16 · Data received 5,779 B». Now
    /// plain words in the request's language, never empty from the first second.
    #[test]
    fn what_happens_now_is_said_in_plain_words_in_both_languages() {
        use crate::task_loop::handle::now_text;
        let brief = json!({"phase": "progetto", "elapsed_ms": 76000,
            "developer_progress": {"phase": "preparing", "round": 0, "round_limit": 80, "phase_elapsed_ms": 76000, "output_bytes": 5090, "thinking_bytes": 689}});
        let first = progress_of(&json!({"kind": "chat", "started_at": 1.0}), 1.5, None);
        let generating = json!({"phase": "progetto", "elapsed_ms": 9000, "developer_progress": {"phase": "generation", "round": 2, "round_limit": 80}});
        for (english, said) in [(true, ["Reading the request…", "Thinking…", "Thinking…"]), (false, ["Leggo la richiesta…", "Sto pensando…", "Sto pensando…"])] {
            crate::language::FORCED.with(|f| f.set(Some(english)));
            let got = [now_text(&brief), now_text(&first), now_text(&generating)];
            let step = stack_payload(None, &brief)["step"].clone();
            crate::language::FORCED.with(|f| f.set(None));
            assert_eq!(got, said);
            assert_eq!(step, json!(said[0]));
            for text in got {
                assert!(!text.contains("Phase") && !text.contains("Fase") && !text.contains(" B") && !text.contains(':'), "{text}");
            }
        }
    }

    /// Live 2026-11-30 (A-it-light): an Italian request's job in the English app said «Thinking…» on the
    /// live line, above the composer and on the Background activity card. What happens now follows the
    /// request's language (the turn's `english`, set by run_owned), like the answer.
    #[test]
    fn what_happens_now_follows_the_request_language() {
        use crate::task_loop::handle::now_text;
        for (english, request, said) in [(true, false, "Sto pensando…"), (false, true, "Thinking…")] {
            crate::language::FORCED.with(|f| f.set(Some(english)));
            let progress = json!({"phase": "generation", "round": 1, "round_limit": 80});
            let live = progress_of(&json!({"kind": "developer", "phase": "progetto", "route": "develop", "started_at": 1.0, "english": request}), 3.0, Some(progress));
            let stack = stack_payload(None, &live);
            let mut tree = json!({});
            running_step(&mut tree, &live);
            crate::language::FORCED.with(|f| f.set(None));
            assert_eq!(now_text(&live), said);
            assert_eq!(stack["step"], json!(said));
            assert_eq!(stack["english"], json!(request), "the page reads the turn's language from the host");
            assert_eq!(tree["last_step"]["text"], json!(said), "the Background activity card too");
        }
    }

    /// Second 1 of a new chat's request: the routing entry is already a running row, with no chat yet.
    #[test]
    fn a_request_being_routed_is_already_a_running_row() {
        use super::super::state::RouteKey;
        let caller = json!("Bearer t");
        let entry = |chat: Value, auth: &str| json!({"kind": "routing", "phase": "instradamento", "started_at": 10.0, "limit_s": 30, "chat_id": chat, "auth": {"authorization": auth}});
        let routing = vec![
            (RouteKey::Message("m-new".into()), entry(Value::Null, "Bearer t")),
            (RouteKey::Message("m-old".into()), entry(json!("c1"), "Bearer t")),
            (RouteKey::Message("m-other".into()), entry(json!("c2"), "Bearer other")),
            (RouteKey::Object(3), entry(json!("c3"), "Bearer t")),
        ];
        crate::language::FORCED.with(|f| f.set(Some(true)));
        let rows = route_rows(&routing, &["m-old".to_string()], Some(&caller), 11.0);
        crate::language::FORCED.with(|f| f.set(None));
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0]["id"], json!("chat:m-new"));
        assert_eq!(rows[0]["chat_id"], Value::Null);
        assert_eq!(rows[0]["status"], json!("working"));
        assert_eq!(rows[0]["elapsed_ms"], json!(1000));
        assert!(!rows[0]["last_step"]["text"].as_str().unwrap().is_empty(), "{rows:?}");
        assert_eq!(rows[0]["stoppable"], json!(false));
        assert_eq!(rows[0]["goal"], json!("Reading the request"), "its card has a title");
        assert!(route_rows(&routing, &[], None, 11.0).is_empty());
    }

    /// The job's own start phases (codex/job-start) are said as what they are, not as «Thinking…».
    #[test]
    fn the_start_phases_of_a_job_are_named_in_both_languages() {
        use crate::task_loop::handle::now_text;
        let live = |phase: &str| json!({"phase": "progetto", "elapsed_ms": 4000, "developer_progress": {"phase": phase, "round": 0, "round_limit": 80}});
        for (english, said) in [
            (true, ["Writing the plan…", "Comparing the plan with the request…", "Preparing the first step…"]),
            (false, ["Preparo il piano…", "Confronto il piano con la richiesta…", "Preparo il primo passo…"]),
        ] {
            crate::language::FORCED.with(|f| f.set(Some(english)));
            let got = [now_text(&live("brief")), now_text(&live("checking_brief")), now_text(&live("first_action"))];
            crate::language::FORCED.with(|f| f.set(None));
            assert_eq!(got, said);
        }
    }

    /// The real run of de314b63 (shot d3-job-line-1): a job generating its first turn, no tool yet.
    #[test]
    fn a_running_job_s_row_says_what_happens_now_before_any_tool() {
        let live = json!({"phase": "progetto", "elapsed_ms": 23000, "route": "develop",
            "developer_progress": {"phase": "generation", "round": 1, "round_limit": 80, "phase_elapsed_ms": 21000,
                                   "output_bytes": 1970, "thinking_bytes": 0, "last_fragment_age_ms": 0}});
        let mut tree = json!({"id": "20261130T023920852Z-61e80b11", "status": "working", "last_step": Value::Null});
        crate::language::FORCED.with(|f| f.set(Some(true)));
        running_step(&mut tree, &live);
        crate::language::FORCED.with(|f| f.set(None));
        assert_eq!(tree["last_step"]["text"], json!("Thinking…"), "plain words, no phase clock or byte count");
        // A tool call in flight leads; the card shows the time.
        let mut busy = live.clone();
        busy["tool"] = json!({"name": "run_command", "subject": "npm test", "elapsed_ms": 12000, "waiting": false});
        crate::language::FORCED.with(|f| f.set(Some(true)));
        running_step(&mut tree, &busy);
        crate::language::FORCED.with(|f| f.set(None));
        assert_eq!(tree["last_step"]["text"], json!("Running npm test…"));
        // Nothing to say: the board's own step stays.
        let mut quiet = json!({"last_step": {"text": "read_file · main.py"}});
        running_step(&mut quiet, &json!({}));
        assert_eq!(quiet["last_step"]["text"], "read_file · main.py");
    }

    fn ask(host: &Arc<Host>, projects: &Path, method: &str, route: &str) -> (i64, Value) {
        use super::super::services::Sink;
        let headers: Headers = [("authorization".to_string(), json!("Bearer t"))].into_iter().collect();
        let writer = Writer::buffer();
        super::super::testing::run(host, handle_in(host, projects, method, route, &headers, &writer)).unwrap();
        let raw = match &*writer.inner().try_lock().unwrap() {
            Sink::Buffer(bytes) => bytes.clone(),
            _ => unreachable!(),
        };
        let text = String::from_utf8(raw).unwrap();
        let code = text[9..12].parse().unwrap();
        let body = text.split("\r\n\r\n").nth(1).unwrap_or("");
        (code, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    /// `GET /earendel/workspace/repositories` (the page's host client, 6b's Settings › Workspace): the
    /// new chat's repository list, the repositories under the saved folders; no chat service: 503.
    #[test]
    fn the_repositories_route_answers_with_the_chats_list() {
        let dir = super::super::testing::scratch("workspace-repositories");
        let found = dir.join("Code/alpha");
        std::fs::create_dir_all(found.join(".git")).unwrap();
        let runner = crate::chat_v1::runner::ArcRunner { projects: dir.join("Projects"), engine_port: None, web: None };
        let chat = earendel_chat::ChatService::open(&dir.join("chat"), earendel_chat::Config::default(), Arc::new(runner)).unwrap();
        let roots = earendel_chat::model::PatchPreferences { repo_roots: Some(vec![dir.join("Code").to_string_lossy().into_owned()]), ..Default::default() };
        chat.patch_preferences(roots).unwrap();
        let (code, body) = repositories_reply(Some(&chat));
        assert_eq!(code, 200, "{body}");
        assert_eq!(body["repositories"], json!([{"name": "alpha", "path": found.to_string_lossy()}]));
        assert_eq!(body["truncated"], json!(false));
        assert_eq!(repositories_reply(None), (503, json!({"reason": "chat_unavailable"})));
        assert!(is_workspace_route(REPOSITORIES));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_routes_answer_with_the_hosts_states_for_the_signed_in_account() {
        use super::super::state::Turn;
        use super::super::testing::{host_with, ok, quiet_services, scratch};
        let dir = scratch("workspace-routes");
        let signed_in = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let flag = signed_in.clone();
        let (host, _calls) = host_with(&dir, quiet_services(), Box::new(move |call| match call.path.as_str() {
            "/api/v1/auths/" if flag.load(std::sync::atomic::Ordering::SeqCst) => ok(200, br#"{"id": "user-1"}"#),
            "/api/v1/auths/" => ok(401, b"{}"),
            "/api/v1/chats/?page=1&include_folders=true" => ok(200, br#"[{"id": "c1", "title": "Spese", "updated_at": 100}, {"id": "c2", "title": "Media", "updated_at": 50}]"#),
            "/api/v1/chats/pinned" => ok(200, br#"[{"id": "c9", "title": "Fissata", "updated_at": 10}]"#),
            "/api/v1/chats/c1" | "/api/v1/chats/c2" => ok(200, b"{}"),
            _ => ok(404, b"{}"),
        }));
        let projects = dir.join("Projects");
        let account = projects.join(&pycompat::text::sha256_hex(b"user-1")[..24]);
        std::fs::create_dir_all(account.join(".earendel-jobs")).unwrap();
        std::fs::write(account.join(".earendel-jobs/r.json"), r#"{"chat_id": "c2", "state": "needs_clarification", "workspace_slug": "progetto-2"}"#).unwrap();
        host.active_set("m1", Turn::new(json!({"chat_id": "c1", "started_at": 1.0, "phase": "attesa", "model": "qwen3.5:9b", "auth": {"authorization": "Bearer t", "cookie": "token=t"}}), true));

        let (code, body) = ask(&host, &projects, "GET", SESSIONS);
        assert_eq!(code, 200);
        let rows: Vec<(String, String, bool)> = body["sessions"].as_array().unwrap().iter()
            .map(|r| (r["chat_id"].as_str().unwrap().into(), r["state"].as_str().unwrap().into(), r["pinned"].as_bool().unwrap())).collect();
        assert_eq!(rows, vec![("c1".into(), "working".into(), false), ("c2".into(), "needs_input".into(), false), ("c9".into(), "idle".into(), true)]);
        assert_eq!(body["sessions"][1]["project"], json!("progetto-2"));

        assert_eq!(ask(&host, &projects, "POST", "/earendel/sessions/c9/seen"), (200, json!({"seen": true})));
        assert!(get(&read_seen(&account.join(SEEN_FILE), 0.0)["seen"], "c9").is_number());
        let (code, stack) = ask(&host, &projects, "GET", "/earendel/sessions/c1/stack");
        assert_eq!((code, stack["active"].clone(), stack["step"].clone()), (200, json!(true), json!("In attesa della risposta…")));
        assert_eq!(ask(&host, &projects, "GET", "/earendel/sessions/c2/stack"), (200, json!({"active": false})));
        assert_eq!(ask(&host, &projects, "GET", "/earendel/sessions/..%2Fx/stack").0, 404);
        assert_eq!(ask(&host, &projects, "GET", "/earendel/sessions/c9/stack").0, 404, "a chat Open WebUI does not show the caller");
        // Open WebUI's yes is kept for the next polls: the page asks every second.
        let asked = |calls: &std::sync::Arc<std::sync::Mutex<Vec<super::super::testing::Call>>>| calls.lock().unwrap().iter().filter(|c| c.path == "/api/v1/chats/c1").count();
        let before = asked(&_calls);
        for _ in 0..5 {
            assert_eq!(ask(&host, &projects, "GET", "/earendel/sessions/c1/stack").0, 200);
        }
        assert_eq!(asked(&_calls) - before, 0, "no full chat fetched on every poll");
        let (code, status) = ask(&host, &projects, "GET", STATUS);
        assert_eq!((code, status["line"].clone()), (200, json!("Motore non raggiungibile")), "quiet services: no engine");
        assert_eq!(status["busy"][0]["chat_id"], json!("c1"));

        assert_ne!(ask(&host, &projects, "GET", REPOSITORIES).0, 404, "the repositories are a route of this module");
        signed_in.store(false, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(ask(&host, &projects, "GET", SESSIONS).0, 403, "only the local account sees its chats");
        assert_eq!(ask(&host, &projects, "GET", REPOSITORIES).0, 403, "the repositories need the same sign-in");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Open WebUI slow or down while the stack is asked: a 503 the page counts as a failed poll,
    /// never «not your chat» (audit 2026-11-29).
    #[test]
    fn the_stack_answers_503_when_open_webui_does_not_answer() {
        use super::super::testing::{host_with, ok, quiet_services, scratch};
        let dir = scratch("workspace-stack-503");
        let (host, _calls) = host_with(&dir, quiet_services(), Box::new(move |call| match call.path.as_str() {
            "/api/v1/auths/" => ok(200, br#"{"id": "user-1"}"#),
            "/api/v1/chats/c5" => Err(super::super::Fail::new("TimeoutError", "timed out")),
            _ => ok(404, b"{}"),
        }));
        let projects = dir.join("Projects");
        std::fs::create_dir_all(projects.join(&pycompat::text::sha256_hex(b"user-1")[..24])).unwrap();
        let (code, body) = ask(&host, &projects, "GET", "/earendel/sessions/c5/stack");
        assert_eq!((code, body["reason"].clone()), (503, json!("open_webui_unavailable")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Agenti panel: only the signed-in account's jobs, a stop per subagent, and the words
    /// the app draws (no subagent model, no real job: boards as the native host registers them).
    #[test]
    fn agents_route_stops_one_live_command_without_stopping_the_job_or_the_other_process() {
        use super::super::testing::{host_with, ok, quiet_services, scratch};
        use earendel_job::{agent_board::{remember, Board, Status}, job_runner::RustWs, jobs_host::{monotonic, Workspace}};
        use std::time::{Duration, Instant};
        let dir = scratch("command-route");
        let (host, _) = host_with(&dir, quiet_services(), Box::new(|call| match call.path.as_str() {
            "/api/v1/auths/" => ok(200, br#"{"id": "test-command-owner"}"#),
            _ => ok(404, b"{}"),
        }));
        let projects = dir.join("Projects");
        let folder = projects.join(&pycompat::text::sha256_hex(b"test-command-owner")[..24]).join("test");
        let board = Arc::new(Board::default());
        board.begin(Some(&folder), None, None, "qwen3.6:35b-coding", "Controllo dei processi nel progetto di prova");
        remember(&board);
        let config = earendel_sandbox::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
        let ws = RustWs::open_at(&folder, &config, None, Default::default(), "open").unwrap();
        let launch = |n| {
            let cmd = format!("exec /usr/bin/python3 -u service.py {n}");
            let handle = ws.start_shell(&cmd, 40.0, None).unwrap().unwrap();
            board.command(n, monotonic(), Arc::downgrade(&handle));
            handle
        };
        // Release the two test workers even on a failed assertion.
        struct Release(std::path::PathBuf);
        impl Drop for Release {
            fn drop(&mut self) { let _ = std::fs::write(&self.0, "1"); }
        }
        let _release = Release(folder.join("go"));
        std::fs::write(folder.join("service.py"), r#"import http.server, sys, time, threading
from pathlib import Path
n = sys.argv[1]
with http.server.ThreadingHTTPServer(('127.0.0.1', 0), http.server.SimpleHTTPRequestHandler) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    print('servizio-' + n, 'http://127.0.0.1:%s/' % server.server_port)
    print('API_KEY=synthetic-private-value')
    print('READY-' + n)
    Path('ready-' + n).write_text(str(server.server_port))
    until = time.monotonic() + 35
    while not Path('go').exists() and time.monotonic() < until:
        time.sleep(0.05)
    if Path('go').exists():
        Path('result-' + n).write_text('ok\n')
"#).unwrap();
        let first = launch(1);
        let second = launch(2);
        let wait = |ready: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !ready() {
                assert!(start.elapsed() < Duration::from_secs(8), "missing process signal");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        wait(&|| folder.join("ready-1").exists() && folder.join("ready-2").exists());
        let get = || ask(&host, &projects, "GET", AGENTS).1;
        let initial = get();
        let rows = initial["jobs"][0]["commands"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        let id = rows[0]["id"].as_str().unwrap();
        assert!(!initial.to_string().contains("READY-"));
        let output = format!("{AGENTS}/{id}/output");
        let (code, snapshot) = ask(&host, &projects, "GET", &output);
        assert_eq!(code, 200);
        assert_eq!(snapshot["id"], id);
        assert_eq!(snapshot["running"], true);
        assert_eq!(snapshot["redacted"], true);
        assert!(!snapshot.to_string().contains("synthetic-private-value"));
        assert!(snapshot["output"].as_str().unwrap().contains("READY-1"));
        assert!(!snapshot.to_string().contains("READY-2"));
        assert_eq!(ask(&host, &projects, "GET", &output).1, snapshot);
        assert_eq!(ask(&host, &projects, "POST", &output).0, 404);
        let other = dir.join("other-projects");
        assert_eq!(ask(&host, &other, "GET", &output).0, 404);
        let port = |n| std::fs::read_to_string(folder.join(format!("ready-{n}"))).unwrap().parse::<u16>().unwrap();
        assert_eq!(snapshot["ports"], json!([port(1)]));
        assert_eq!(ask(&host, &projects, "GET", &format!("{AGENTS}/{}/output", rows[1]["id"].as_str().unwrap())).1["ports"], json!([port(2)]));
        eprintln!("Two local servers, separate ports {} and {}. Re-reading is stable, credentials masked, outside access refused.", port(1), port(2));
        let route = format!("{AGENTS}/{id}/stop");
        assert_eq!(ask(&host, &projects, "POST", &route).0, 200);
        wait(&|| first.finished().is_some());
        assert_eq!(first.finished().unwrap()["cancelled"], true);
        let live = get();
        assert!(board.running() && second.finished().is_none());
        assert_eq!(live["jobs"][0]["commands"].as_array().unwrap().len(), 1);
        assert_eq!(live["jobs"][0]["commands"][0]["id"], rows[1]["id"]);
        assert_eq!(ask(&host, &projects, "POST", &route).0, 404);
        assert_eq!(ask(&host, &projects, "GET", &output).0, 404);
        std::fs::write(folder.join("go"), "1").unwrap();
        wait(&|| second.finished().is_some());
        assert_eq!(std::fs::read_to_string(folder.join("result-2")).unwrap(), "ok\n");
        assert!(!folder.join("result-1").exists());
        assert!(board.running());
        eprintln!("Two processes started. First cancelled, stale Stop rejected, job still running, only second wrote its output.");
        board.end(Status::Done, "");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_agents_routes_list_the_accounts_trees_and_stop_one_subagent() {
        use super::super::testing::{host_with, ok, quiet_services, scratch};
        use earendel_job::agent_board::{remember, Board, Status};
        let dir = scratch("agents-routes");
        let (host, _calls) = host_with(&dir, quiet_services(), Box::new(|call| match call.path.as_str() {
            "/api/v1/auths/" => ok(200, br#"{"id": "user-1"}"#),
            _ => ok(404, b"{}"),
        }));
        let projects = dir.join("Projects");
        let account = projects.join(&pycompat::text::sha256_hex(b"user-1")[..24]);
        let other = projects.join(&pycompat::text::sha256_hex(b"user-2")[..24]);
        let mine = Arc::new(Board::default());
        mine.begin(Some(&account.join("progetto-1")), None, None, "qwen3.6:35b-coding", "Somma le spese del CSV");
        let done = mine.open("explore", "Trova dove si legge il CSV", "qwen3.6:35b-coding");
        done.working();
        done.close(Ok(&json!({"ok": true, "result": "In main.py, riga 3."})));
        let busy = mine.open("diagnose", "Perché il test fallisce?", "qwen3.6:35b-coding");
        busy.working();
        let theirs = Arc::new(Board::default());
        theirs.begin(Some(&other.join("progetto-9")), None, None, "qwen3.5:9b", "Altro account");
        let foreign = theirs.open("explore", "Non mio", "qwen3.5:9b");
        remember(&mine);
        remember(&theirs);

        let (code, body) = ask(&host, &projects, "GET", AGENTS);
        assert_eq!(code, 200);
        assert_eq!(body["jobs"].as_array().unwrap().len(), 1, "another account's job is not listed");
        let job = &body["jobs"][0];
        assert_eq!((job["role_text"].clone(), job["model_text"].clone(), job["status"].clone()), (json!("Arc"), json!("Heavy"), json!("working")));
        let rows: Vec<(&str, &str, &str)> = job["agents"].as_array().unwrap().iter()
            .map(|r| (r["role_text"].as_str().unwrap(), r["status"].as_str().unwrap(), r["status_text"].as_str().unwrap())).collect();
        assert_eq!(rows, [("Esplorazione", "done", "Fatto"), ("Controllo", "working", "Al lavoro")]);
        assert_eq!(job["agents"][0]["summary"], "In main.py, riga 3.");
        assert_eq!(body["active"], json!(true));
        assert_eq!(body["empty_text"], json!("Nessun agente al lavoro"));

        let stop = |id: &str| ask(&host, &projects, "POST", &format!("{AGENTS}/{id}/stop"));
        assert_eq!(stop(&busy.id), (200, json!({"stopped": true})));
        assert!(busy.stop_asked() && !foreign.stop_asked());
        assert_eq!(stop(&busy.id).0, 409, "asked once");
        assert_eq!(stop(&done.id), (409, json!({"reason": "already_ended"})));
        assert_eq!(stop(&foreign.id).0, 404, "another account's subagent cannot be stopped");
        assert_eq!(stop("../x").0, 404);
        assert_eq!(stop(&mine.job_id()), (409, json!({"reason": "not_running"})), "no live turn holds this job");
        assert_eq!(ask(&host, &projects, "GET", &format!("{AGENTS}/{}/stop", busy.id)).0, 404);

        busy.close(Ok(&json!({"ok": false, "reason": "stopped_by_person"})));
        mine.end(Status::Done, "Consegnato");
        let (_, body) = ask(&host, &projects, "GET", AGENTS);
        assert_eq!(body["active"], json!(false));
        assert_eq!(body["jobs"][0]["agents"][1]["status_text"], "Fermato", "finished agents stay listed with their outcome");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 6d's G5: a job of the new chat (v1) lives in `Projects/chat/…`, outside the account folder,
    /// and names its conversation on its board. The local person sees it; an Open WebUI login does
    /// not, and neither does a board of a conversation the chat does not have.
    #[test]
    fn the_local_person_sees_the_new_chats_job_boards() {
        use earendel_job::agent_board::{remember, Board};
        let projects = std::path::PathBuf::from("/P-g5");
        let account = projects.join(&pycompat::text::sha256_hex(b"local")[..24]);
        let v1 = Arc::new(Board::default());
        v1.begin(Some(&projects.join("chat/hello-abc123")), Some("conv-g5"), Some("job-g5"), "qwen3.6:35b-coding", "Write hello.py");
        let stranger = Arc::new(Board::default());
        stranger.begin(Some(&projects.join("chat/other-def456")), Some("conv-unknown"), Some("job-x"), "m", "not this chat's");
        let legacy = Arc::new(Board::default());
        legacy.begin(Some(&account.join("progetto-1")), None, None, "m", "the account's own");
        remember(&v1);
        remember(&stranger);
        remember(&legacy);
        let ids = |boards: Vec<Arc<Board>>| boards.iter().map(|b| b.job_id()).filter(|id| ["job-g5", "job-x"].contains(&id.as_str()) || id == &legacy.job_id()).collect::<Vec<_>>();
        let conversations: std::collections::HashSet<String> = ["conv-g5".to_string()].into();
        assert_eq!(ids(caller_boards(&account, Some(&conversations))), [legacy.job_id(), "job-g5".to_string()], "newest first");
        assert_eq!(ids(caller_boards(&account, None)), [legacy.job_id()], "an Open WebUI login: the account's boards only");
        assert_eq!(v1.snapshot(earendel_job::jobs_host::monotonic())["chat_id"], json!("conv-g5"));
    }

    /// final27j live: after a chat answer the bar read «Arc al lavoro · Heavy» while «IN CORSO»
    /// read «Arc non sta lavorando.»: the bar counts the caller's live chat turns, the panel only
    /// job boards. Both now read the same turns, and a settled turn leaves both.
    #[test]
    fn the_bar_and_the_agents_route_agree_on_a_chat_turn() {
        use super::super::state::Turn;
        use super::super::testing::{host_with, ok, quiet_services, scratch};
        let dir = scratch("bar-agrees");
        let (host, _calls) = host_with(&dir, quiet_services(), Box::new(|call| match call.path.as_str() {
            "/api/v1/auths/" => ok(200, br#"{"id": "user-1"}"#),
            _ => ok(404, b"{}"),
        }));
        let projects = dir.join("Projects");
        let auth = json!({"authorization": "Bearer t", "cookie": "token=t"});
        let turn = Turn::new(json!({"chat_id": "c1", "message_id": "m1", "started_at": 1.0, "phase": "attesa", "model": "qwen3.6:35b-coding", "auth": auth}), true);
        host.active_set("m1", turn.clone());
        host.active_set("m2", Turn::new(json!({"chat_id": "c2", "started_at": 1.0, "model": "qwen3.5:9b", "auth": {"authorization": "Bearer other"}}), true));

        let (_, status) = ask(&host, &projects, "GET", STATUS);
        let (_, agents) = ask(&host, &projects, "GET", AGENTS);
        assert_eq!(status["busy"].as_array().unwrap().len(), 1, "another account's turn is not the caller's");
        let rows = agents["chat"].as_array().cloned().unwrap_or_default();
        assert_eq!(rows.len(), 1, "the panel lists the turn the bar counts: {agents}");
        let row = &rows[0];
        assert_eq!((row["chat_id"].clone(), row["status"].clone(), row["role_text"].clone(), row["model_text"].clone()),
                   (json!("c1"), json!("working"), json!("Arc"), json!("Heavy")));
        assert_eq!(row["last_step"]["text"], json!("In attesa della risposta…"), "plain words, as the stack says them");
        assert_eq!(row["stoppable"], json!(true), "a chat answer has its Ferma (the chat Stop)");
        assert_eq!(agents["active"], json!(false), "a chat turn is not a subagent: the Agenti panel stays as it was");

        // The answer ends; the engine may keep working (a slot save, a primer): neither view counts it.
        turn.set("settled", json!(true));
        let (_, status) = ask(&host, &projects, "GET", STATUS);
        let (_, agents) = ask(&host, &projects, "GET", AGENTS);
        assert_eq!(status["busy"], json!([]));
        assert_eq!(agents["chat"], json!([]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_plain_chat_ids_reach_a_path() {
        assert!(chat_id_ok("66a59064-19a7-4411-b572-e989310189ed"));
        for bad in ["", "../x", "a/b", "a b", &"x".repeat(65)] {
            assert!(!chat_id_ok(bad), "{bad}");
        }
        assert!(is_workspace_route("/earendel/status"));
        assert!(is_workspace_route("/earendel/sessions/abc/stack"));
        assert!(!is_workspace_route("/earendel/statusx"));
        assert!(is_workspace_route("/earendel/downloads/pause") && is_workspace_route("/earendel/downloads/resume"));
        assert!(is_workspace_route("/earendel/agents") && is_workspace_route("/earendel/agents/a1-2/stop"));
    }
}
