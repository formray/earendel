//! Waiting for the saved reply, judging it, and writing the outcome into it: `fetch_message`,
//! `declare_message`, `apply_decision`, `wait_message`, `verify_file_message`, `finish_file`,
//! `recall`.

use crate::language::{tr, trf};
use super::http::within;
use super::state::{lock, Ended, Host, Task, TurnRef};
use super::turns::stop_provider;
use super::view::{self, assess, continuation_body, dumps, dumps_utf8, empty_view, is_dict, items, loads_bytes, loads_utf8, messages_of, prose_of, shown_of, snapshot, thought_only, Headers};
use super::{monotonic, web, Fail, Res, CHAT_TIMEOUT, COMPLETION_TIMEOUT, STEP_WAIT};
use earendel_core::file_contract::{self as fc, FILE_FAILURE};
use earendel_core::frontend_prototype::FRONTEND_ID;
use earendel_core::py::{get, truthy};
use earendel_core::reasoning::{self, CANCELLED, FAILED};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::sync::Arc;

fn attr_error(v: &Value, name: &str) -> Fail {
    Fail::new("AttributeError", format!("'{}' object has no attribute '{name}'", earendel_core::developer_context::pyobj::type_name(v)))
}

/// `value.get(key)` that raises AttributeError on a non-dict (Python calls `.get` on it).
fn dget(v: &Value, key: &str) -> Res<Value> {
    if is_dict(v) {
        Ok(get(v, key).clone())
    } else {
        Err(attr_error(v, "get"))
    }
}

pub async fn fetch_message(host: &Host, chat_id: &str, message_id: &str, headers: &Headers) -> Res<Option<Value>> {
    let ex = host.exchange("GET", &format!("/api/v1/chats/{chat_id}"), headers, None, CHAT_TIMEOUT).await?;
    if ex.status != 200 {
        return Ok(None);
    }
    let parsed = match loads_utf8(&ex.payload) {
        Ok(v) => v,
        Err(e) if e.is_any(&["UnicodeDecodeError", "JSONDecodeError"]) => return Ok(None),
        Err(e) => return Err(e),
    };
    let message = view::messages_get(&messages_of(&parsed), message_id)?;
    Ok(if is_dict(&message) { Some(message) } else { None })
}

/// Options of `declare_message`.
#[derive(Default, Clone)]
pub struct Declare<'a> {
    pub stopped_before_answer: bool,
    pub files: Option<Vec<Value>>,
    pub preserve_output: bool,
    pub guard: Option<&'a TurnRef>,
    pub file_event: bool,
    /// Persist the bound terminal notice even when the person cancelled this job.
    pub terminal: bool,
}

fn quoted_event_path(chat_id: &str, message_id: &str) -> String {
    format!("/api/v1/chats/{}/messages/{}/event", web::quote(chat_id), web::quote(message_id))
}

fn cancelled(guard: Option<&TurnRef>) -> bool {
    guard.is_some_and(|t| t.truthy("cancelled"))
}

/// Admission saved the identity of the exact user/reply pair before the job started.
fn missing_project_reply(turn: Option<&TurnRef>, chat_id: &str, message_id: &str) -> Option<Value> {
    let turn = turn?;
    let receipt = turn.get("developer_receipt");
    if turn.get("chat_id") != chat_id || turn.get("message_id") != message_id
        || receipt["assistant_message_id"] != message_id {
        return None;
    }
    let parent = receipt["user_message_id"].as_str().filter(|id| !id.is_empty() && *id != message_id)?;
    let sha = receipt["user_message_sha256"].as_str()?;
    let live = turn.get("developer_last_live_sha256");
    let live = live.as_str().or_else(|| receipt["last_live_sha256"].as_str());
    Some(json!({"last_live_sha256":live,"user_message_id":parent,"user_parent_id":receipt["user_parent_id"],"user_message_sha256":sha,
                "placeholder":receipt["placeholder"].as_str().unwrap_or(tr("Preparo il progetto locale."))}))
}

fn still_project_status(message: &Value, binding: &Value) -> bool {
    message["content"].as_str().is_some_and(|text| {
        text.is_empty() || text == binding["placeholder"].as_str().unwrap_or(tr("Preparo il progetto locale.")) || binding["last_live_sha256"].as_str() == Some(&pycompat::text::sha256_hex(text.as_bytes()))
    })
}

/// Write the outcome into the saved reply. A wrong or partial text does not stay.
pub async fn declare_message(host: &Host, chat_id: &str, message_id: &str, headers: &Headers, text: &str, opts: Declare<'_>) -> Res<bool> {
    if chat_id.is_empty() || message_id.is_empty() || text.is_empty() {
        return Ok(false);
    }
    let path = format!("/api/v1/chats/{}", web::quote(chat_id));
    let ex = host.exchange("GET", &path, headers, None, CHAT_TIMEOUT).await?;
    if ex.status != 200 || ex.payload.is_empty() {
        return Ok(false);
    }
    let mut parsed = match loads_utf8(&ex.payload) {
        Ok(v) => v,
        Err(e) if e.is_any(&["UnicodeDecodeError", "JSONDecodeError"]) => return Ok(false),
        Err(e) => return Err(e),
    };
    let chat_ok = is_dict(&parsed) && is_dict(get(&parsed, "chat"));
    if !chat_ok {
        return Ok(false);
    }
    let chat = &mut parsed["chat"];
    let history = get(chat, "history").clone();
    let history = if truthy(&history) { history } else { json!({}) };
    let messages = dget(&history, "messages")?;
    let messages = if truthy(&messages) { messages } else { json!({}) };
    let message = dget(&messages, message_id)?;
    let mut opts = opts;
    if opts.terminal {
        if let (Some(files), Some(saved)) = (opts.files.as_mut(), message["files"].as_array()) {
            for file in saved {
                if !files.contains(file) { files.push(file.clone()); }
            }
        }
    }
    let binding = missing_project_reply(opts.guard, chat_id, message_id);
    if opts.terminal && opts.guard.is_some_and(|t| t.truthy("developer_receipt")) && binding.is_none() {
        return Ok(false);
    }
    let actor = opts.guard.filter(|_| binding.is_some()).and_then(|turn| {
        let live = turn.get("developer_job_model");
        let saved = turn.get("developer_receipt");
        // A cloud project stopped in the queue has a selection and an admission decision,
        // but no answer from either model. Preserve its pending identity in that case.
        saved["applied_model"].as_str().or_else(|| saved["requested_model"].as_str())
            .or_else(|| live.as_str()).or_else(|| saved["answer_model"].as_str()).filter(|id| !id.is_empty()).map(str::to_owned)
    });
    let mut repair = None;
    if opts.terminal && binding.is_some() && is_dict(&message) {
        if message["done"] != false && !still_project_status(&message, binding.as_ref().unwrap()) {
            return Ok(false);
        }
        let mut form = binding.unwrap();
        form["unfinished_content"] = message["content"].clone();
        repair = Some(form);
    } else if !is_dict(&message) {
        if !message.is_null() || (!opts.file_event && !opts.terminal) || opts.files.is_none() {
            return Ok(false);
        }
        let Some(binding) = binding else { return Ok(false) };
        let parent = binding["user_message_id"].as_str().unwrap();
        let model = chat["models"].get(0).cloned().unwrap_or(Value::Null);
        chat["history"]["messages"][message_id] = json!({"id":message_id,"parentId":parent,
            "childrenIds":[],"role":"assistant","model":model});
        repair = Some(binding);
    }
    let target = &mut chat["history"]["messages"][message_id];
    if let Some(actor) = actor {
        target["model"] = json!(actor);
    }
    if opts.stopped_before_answer || target.get(super::completion::STOP_BEFORE_ANSWER).is_some() {
        target[super::completion::STOP_BEFORE_ANSWER] = json!(opts.stopped_before_answer);
    }
    target["content"] = json!(text);
    target["done"] = json!(true);
    target["error"] = Value::Null;
    let mut output = vec![json!({"id": message_id, "type": "message", "role": "assistant",
                                 "status": "completed", "content": [{"type": "output_text", "text": text}]})];
    if opts.preserve_output && truthy(get(target, "output")) {
        // Open WebUI 0.11.4 in WKWebView can retain an empty streamed block even after its
        // final text arrives. A distinct, deterministic final identity remounts that block.
        // Keep reasoning, tool IDs/receipts and every content part intact.
        output = Vec::new();
        for (index, item) in items(get(target, "output"))?.into_iter().enumerate() {
            if dget(&item, "type")?.as_str() == Some("message") {
                let mut copy = item.as_object().cloned().unwrap_or_default();
                copy.insert("id".into(), json!(format!("{message_id}:final:{index}")));
                output.push(Value::Object(copy));
            } else {
                output.push(item);
            }
        }
    }
    if let Some(files) = &opts.files {
        // Keep proof in history. Replacing a conclusion must not erase tool receipts.
        let mut kept = Vec::new();
        for item in items(get(target, "output"))? {
            if matches!(dget(&item, "type")?.as_str(), Some("function_call" | "function_call_output")) {
                kept.push(item);
            }
        }
        kept.extend(output);
        output = kept;
        target["files"] = Value::Array(files.clone());
    }
    target["output"] = Value::Array(output.clone());
    // A missing project reply must be filled transactionally, against the current database
    // branch. Sending the earlier GET back here could overwrite concurrent turns.
    let restoring = repair.is_some();
    let (save_path, body) = if let Some(mut binding) = repair {
        binding["reply"] = target.clone();
        if opts.terminal {
            binding["closing_project"] = json!(true);
            binding["reopening"] = json!(!opts.file_event);
        }
        (format!("{path}/messages/{}/restore-project-reply", web::quote(message_id)), dumps_utf8(&binding)?)
    } else {
        (path, dumps_utf8(&json!({"chat": parsed["chat"]}))?)
    };
    if !opts.terminal && cancelled(opts.guard) {
        return Ok(false);
    }
    let mut json_headers = headers.clone();
    json_headers.insert("content-type".into(), json!("application/json"));
    let ex = host.exchange("POST", &save_path, &json_headers, Some(&body), CHAT_TIMEOUT).await?;
    if ex.status != 200 || (restoring && strip_ascii(&ex.payload) != b"true") {
        return Ok(false);
    }
    // On reopen the caller fetches the committed chat for the page. No live event is needed.
    if opts.terminal && !opts.file_event {
        return Ok(true);
    }
    if opts.file_event {
        if let Some(files) = &opts.files {
            if !opts.terminal && cancelled(opts.guard) {
                return Ok(false);
            }
            let event = dumps(&json!({"type": "chat:message:files", "data": {"files": files}}));
            let ex = host.exchange("POST", &quoted_event_path(chat_id, message_id), &json_headers, Some(&event), CHAT_TIMEOUT).await?;
            if ex.status != 200 || strip_ascii(&ex.payload) != b"true" {
                return Ok(false);
            }
        }
    }
    // A database update alone never reaches the open WKWebView. Publish the authoritative
    // result through Open WebUI's authenticated event endpoint.
    let mut data = serde_json::Map::new();
    data.insert("content".into(), json!(text));
    data.insert("output".into(), Value::Array(output));
    data.insert("done".into(), json!(true));
    if let Some(files) = &opts.files {
        data.insert("files".into(), Value::Array(files.clone()));
    }
    let event = json!({"type": "chat:completion", "data": Value::Object(data)});
    if !opts.terminal && cancelled(opts.guard) {
        return Ok(false);
    }
    let ex = host.exchange("POST", &quoted_event_path(chat_id, message_id), &json_headers, Some(&dumps_utf8(&event)?), CHAT_TIMEOUT).await?;
    Ok(ex.status == 200 && strip_ascii(&ex.payload) == b"true")
}

/// `bytes.strip()`
pub fn strip_ascii(data: &[u8]) -> &[u8] {
    let ws = |b: &u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0b' | b'\x0c');
    let start = data.iter().position(|b| !ws(b)).unwrap_or(data.len());
    let end = data.iter().rposition(|b| !ws(b)).map(|i| i + 1).unwrap_or(start);
    &data[start..end.max(start)]
}

/// Settle the turn with `decided`; replace the saved text when it must not stay.
/// The reasoning of failed or expired turns kept: the newest this many files.
pub const FAILED_REASONING_FILES: usize = 30;

/// Writes a failed turn's reasoning to `<dir>/<epoch ms>-<message id>.txt` (0600) and keeps the
/// newest [`FAILED_REASONING_FILES`]. Live final7: a date question thought 6,024 tokens and timed
/// out, and its reasoning was gone with the reply, so the cause could not be read.
pub fn keep_failed_reasoning(dir: &std::path::Path, message_id: &str, outcome: &str, reasoning: &str) -> std::io::Result<std::path::PathBuf> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    // Under test isolation never the founder's folder (2026-12-09: tests run with the real HOME kept
    // their reasoning there, and pruning could remove real files).
    pycompat::isolation::guard(dir, cfg!(test))?;
    std::fs::create_dir_all(dir)?;
    let safe: String = message_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(64).collect();
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let path = dir.join(format!("{millis}-{safe}.txt"));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
    file.write_all(format!("outcome: {outcome}\nreasoning characters: {}\n\n{reasoning}\n", reasoning.chars().count()).as_bytes())?;
    let mut kept: Vec<std::path::PathBuf> = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    kept.sort();
    while kept.len() > FAILED_REASONING_FILES {
        let _ = std::fs::remove_file(kept.remove(0));
    }
    Ok(path)
}

/// Where [`keep_failed_reasoning`] writes on this Mac.
pub fn failed_reasoning_dir() -> std::path::PathBuf {
    crate::runtime_diagnostics::default_directory().join("failed-reasoning")
}

/// The text an accepted answer is published with: as the model wrote it (`shown`, line breaks and
/// tables kept), not the prose the decision compares, whose whitespace is collapsed. Live final28j:
/// every saved answer had lost its newlines, so a markdown table reopened as one line of pipes.
pub fn published_text(prose: &str, shown: &str, decided: &str) -> String {
    let shown = shown.trim();
    let collapsed = pycompat::pyre!(r"\s+").sub(" ", shown, 0);
    if !shown.is_empty() && pycompat::text::strip(&collapsed) == prose && prose == decided {
        shown.to_string()
    } else {
        decided.to_string()
    }
}

pub async fn apply_decision(host: &Arc<Host>, turn: &TurnRef, headers: &Headers, chat_id: &str, message_id: &str, message: Option<&Value>, decided: &Value) -> Res<bool> {
    let (mut prose, mut shown) = (String::new(), String::new());
    if let Some(m) = message.filter(|m| truthy(m)) {
        let (p, _, s) = view::visible_of(m)?;
        (prose, shown) = (p, s);
    }
    let mut text = if truthy(get(decided, "text")) { view::py_str(get(decided, "text")) } else { String::new() };
    let mut outcome = if truthy(get(decided, "outcome")) { view::py_str(get(decided, "outcome")) } else { String::new() };
    let calculation = turn.get("kind").as_str() == Some("calculation");
    let mut replace = calculation || truthy(get(decided, "replaced")) || matches!(outcome.as_str(), "scaduta" | "fallita" | "annullata");
    if matches!(outcome.as_str(), "scaduta" | "fallita") {
        let reasoning = message.map(view::reasoning_text).unwrap_or_default();
        if !reasoning.is_empty() {
            match keep_failed_reasoning(&failed_reasoning_dir(), message_id, &outcome, &reasoning) {
                Ok(path) => eprintln!("[earendel-host] {outcome} turn: reasoning kept in {}", path.display()),
                Err(e) => eprintln!("[earendel-host] {outcome} turn: reasoning not kept ({e})"),
            }
        }
    }
    let accepted = !calculation && outcome == "risposta" && truthy(get(decided, "accept")) && prose == text;
    if accepted {
        replace = true;
        text = published_text(&prose, &shown, &text);
    }
    if replace || (!text.is_empty() && prose != text && !truthy(get(decided, "accept"))) {
        let stopped = stop_provider(host, turn).await?;
        if turn.truthy("cancelled") && outcome == "risposta" {
            return Ok(false);
        }
        let skill_failure = turn.skill() && outcome != "risposta";
        let published = stopped
            && declare_message(
                host,
                chat_id,
                message_id,
                headers,
                &text,
                Declare {
                    preserve_output: accepted,
                    files: if skill_failure { Some(Vec::new()) } else { None },
                    file_event: skill_failure,
                    guard: None,
                    ..Default::default()
                },
            )
            .await?;
        if !published {
            outcome = "fallita".into();
            text = tr("Non sono riuscito ad aggiornare la risposta. Riprova in una nuova chat.").into();
        }
        if outcome != "risposta" {
            turn.set("cancelled", json!(true));
        }
    }
    turn.set("outcome", json!(outcome));
    let phase = if !outcome.is_empty() { json!(outcome) } else if turn.truthy("phase") { turn.get("phase") } else { json!("") };
    turn.set("phase", phase);
    let notice = if outcome == "risposta" {
        String::new()
    } else if truthy(get(decided, "notice")) {
        view::py_str(get(decided, "notice"))
    } else {
        text.clone()
    };
    turn.set("notice", json!(notice));
    turn.set("settled", json!(true));
    host.remember(turn);
    let decided_outcome = get(decided, "outcome");
    Ok(match decided_outcome {
        Value::String(s) => *s == outcome,
        _ => false,
    })
}

pub fn note_phase(turn: &TurnRef, message: Option<&Value>, prose: &str) -> Res<Value> {
    let view = match message.filter(|m| truthy(m)) {
        Some(m) => assess(m)?,
        None => empty_view(),
    };
    let pending = get(&view, "pending").as_array().and_then(|calls| calls.first());
    let phase = {
        let mut data = lock(&turn.data);
        if truthy(get(&data, "settled")) || truthy(get(&data, "outcome"))
            || matches!(get(&data, "phase").as_str(), Some("scaduta" | "annullata" | "fallita" | "risposta")) {
            return Ok(view);
        }
        let phase = if pending.is_some() {
            "strumento"
        } else if thought_only(message.unwrap_or(&Value::Null), prose)? {
            "pensiero"
        } else if get(&data, "kind").as_str() == Some("calculation") {
            "calcolo"
        } else if !prose.is_empty() {
            "scrittura"
        } else {
            "attesa"
        };
        data["pending_chat_tool"] = pending.cloned().unwrap_or(Value::Null);
        data["phase"] = json!(phase);
        phase
    };
    if let Some(trace) = turn.trace() {
        trace.observe(phase, message.unwrap_or(&json!({})), prose);
    }
    Ok(view)
}

/// A persisted reply is terminal only after this attempt's tasks finish.
pub async fn file_attempt_finished(host: &Host, chat_id: &str, headers: &Headers, turn: &TurnRef) -> Res<bool> {
    let tasks = lock(&turn.file_attempt_tasks).clone();
    let now = monotonic();
    let remaining = turn.deadline().unwrap_or(now) - monotonic();
    let Some(tasks) = tasks.filter(|t| !t.is_empty()) else { return Ok(false) };
    if remaining <= 0.0 {
        return Ok(false);
    }
    let attempt = async {
        let ex = host.exchange("GET", &format!("/api/tasks/chat/{}", web::quote(chat_id)), headers, None, remaining.min(3.0)).await?;
        let value = loads_bytes(&ex.payload)?;
        let active = if is_dict(&value) { get(&value, "task_ids").clone() } else { Value::Null };
        let Value::Array(active) = active else { return Ok::<_, Fail>(false) };
        if ex.status != 200 || active.iter().any(|t| !t.as_str().is_some_and(|s| !s.is_empty())) {
            return Ok(false);
        }
        Ok(tasks.iter().all(|t| !active.iter().any(|a| a.as_str() == Some(t))))
    };
    match attempt.await {
        Ok(v) => Ok(v),
        Err(e) if e.is_any(&["OSError", "ValueError", "TypeError", "TimeoutError"]) => Ok(false),
        Err(e) => Err(e),
    }
}

async fn sleep_for(seconds: f64) {
    if seconds <= 0.0 {
        tokio::task::yield_now().await;
    } else {
        tokio::time::sleep(std::time::Duration::from_secs_f64(seconds)).await;
    }
}

/// The turn is due: its deadline passed, or, for a turn without one, `budget` seconds since `started`.
/// The deadline moves while the turn makes progress or the engine works on it (reasoning::extend,
/// engine_holds), so no budget cuts a turn that has one (founder, 2026-11-29: a slow model is never
/// cut, only a dead engine is; until then the budget cut every turn ≈ 9 h after it started).
pub fn turn_due(deadline: Option<f64>, started: f64, now: f64, budget: f64) -> bool {
    now >= deadline.unwrap_or(started + budget)
}

/// Open WebUI still runs a task for this chat (its authenticated per-chat task API): the reply's
/// generation, a tool call included, is alive there. Unreachable or no task: false.
async fn reply_task_runs(host: &Host, chat_id: &str, headers: &Headers) -> bool {
    let path = format!("/api/tasks/chat/{}", web::quote(chat_id));
    let Ok(ex) = host.exchange("GET", &path, headers, None, 3.0).await else { return false };
    if ex.status != 200 {
        return false;
    }
    let Ok(tasks) = loads_utf8(&ex.payload) else { return false };
    get(&tasks, "task_ids").as_array().is_some_and(|ids| ids.iter().any(|id| id.as_str().is_some_and(|s| !s.is_empty())))
}

/// Poll the saved reply until it is settled, the limit passes, or the turn is cancelled.
pub async fn wait_message(host: &Host, chat_id: &str, message_id: &str, headers: &Headers, previous: Option<&str>, turn: &TurnRef) -> Res<Option<Value>> {
    let mut saw_change = previous.is_none();
    let fallback = monotonic() + STEP_WAIT;
    let deadline = || turn.deadline().unwrap_or(fallback);
    let (poll_first, poll_max) = *lock(&host.polls);
    let mut pause = poll_first;
    let mut closed_empty: Option<String> = None;
    loop {
        if turn.truthy("cancelled") {
            return Ok(None);
        }
        // Read once more after the limit: the reply is judged on what streamed until then.
        let mut late = monotonic() >= deadline();
        let message = fetch_message(host, chat_id, message_id, headers).await?;
        if let Some(mut message) = message.filter(truthy) {
            if truthy(get(&message, "error")) {
                turn.set("error", json!(true));
                return Ok(Some(message));
            }
            let (prose, _closed) = prose_of(&message)?;
            let view = note_phase(turn, Some(&message), &prose)?;
            turn.set("shown", json!(shown_of(&message)?));
            if let Some(tools) = get(&view, "tools").as_array().filter(|t| !t.is_empty()) {
                turn.set("tools_seen", json!(tools.len()));
            }
            if thought_only(&message, &prose)? {
                turn.set("thought_seen", json!(true));
            }
            // The reasoning streamed so far (Open WebUI's reasoning items and blocks): a turn that
            // reasons is not silent.
            turn.set("streamed_chars", json!(view::reasoning_text(&message).chars().count()));
            reasoning::extend(&mut lock(&turn.data), &prose, monotonic());
            // A tool call not returned while Open WebUI still runs the reply: the tool works, the turn waits.
            if truthy(get(&view, "pending")) && reply_task_runs(host, chat_id, headers).await {
                reasoning::tool_holds(&mut lock(&turn.data), monotonic());
            }
            late = late && monotonic() >= deadline();
            #[allow(clippy::collapsible_if)] // the await stays a separate step, as in Python
            if turn.truthy("file_contract") && get(&message, "done") == &json!(true) && !truthy(get(&view, "pending")) {
                if file_attempt_finished(host, chat_id, headers, turn).await? {
                    // Fetch after the task-status observation: the earlier read may predate
                    // this attempt's final persisted output.
                    let fin = fetch_message(host, chat_id, message_id, headers).await?;
                    if let Some(fin) = fin.filter(truthy) {
                        if get(&fin, "done") == &json!(true) && !truthy(get(&assess(&fin)?, "pending")) {
                            return Ok(Some(fin));
                        }
                    }
                }
            }
            let ready = truthy(get(&view, "finished")) && get(&message, "done") == &json!(true);
            let decided = reasoning::resolution(&lock(&turn.data), &prose, ready, monotonic());
            if truthy(&decided) && !truthy(get(&decided, "wait")) {
                message["_earendel"] = decided;
                return Ok(Some(message));
            }
            let current = snapshot(&message)?;
            if let Some(previous) = previous {
                if current != previous {
                    saw_change = true;
                    pause = poll_first;
                }
            }
            if saw_change && get(&message, "done") == &json!(true) && truthy(&decided) && truthy(get(&decided, "accept")) {
                message["_earendel"] = decided;
                return Ok(Some(message));
            }
            // Closed with nothing visible and no tool running: no more text will come. Seen twice
            // unchanged, so a save caught between `done` and its text is not judged.
            let closed = (saw_change || settled_after_asking(turn))
                && get(&message, "done") == &json!(true)
                && prose.is_empty()
                && !truthy(get(&view, "pending"))
                && !turn.truthy("file_contract")
                && turn.get("kind").as_str() != Some("developer");
            if !closed {
                closed_empty = None;
            } else if closed_empty.as_deref() == Some(current.as_str()) {
                if ask_again(turn, deadline()) {
                    message[ASK_AGAIN] = json!(true);
                } else {
                    message["_earendel"] = reasoning::ended_empty(&lock(&turn.data), monotonic());
                }
                return Ok(Some(message));
            } else {
                closed_empty = Some(current);
            }
        }
        if late {
            return Ok(None);
        }
        sleep_for(pause.min(deadline() - monotonic()).max(0.0)).await;
        pause = poll_max.min(pause * 1.5);
    }
}

/// Marks a reply closed empty that the turn sends once more.
const ASK_AGAIN: &str = "_earendel_ask_again";
/// Time the second attempt needs at least (a short answer at the slowest measured chat speed), on top
/// of reading the attachments again (`read_s`).
const ASK_AGAIN_S: f64 = 10.0;

fn read_s(data: &Value) -> f64 {
    get(data, "read_s").as_f64().unwrap_or(0.0).max(0.0)
}

/// Asked once more and that long ago: an empty close counts even unchanged (two empty replies save
/// the same snapshot).
fn settled_after_asking(turn: &TurnRef) -> bool {
    let data = lock(&turn.data);
    get(&data, "asked_again_at").as_f64().is_some_and(|at| monotonic() - at >= ASK_AGAIN_S + read_s(&data))
}

/// Live final27w (2026-11-03): Heavy wrote 4 tokens and stopped before any tool, and the turn failed
/// 2 s after the reply opened. Such a close is asked once more in the same message, with time left;
/// after a tool ran, or a second time, the empty close is the answer's failure. A calculation keeps
/// its own end (its verified number).
fn ask_again(turn: &TurnRef, deadline: f64) -> bool {
    let data = lock(&turn.data);
    let again = !truthy(get(&data, "asked_again"))
        && get(&data, "tools_seen").as_f64().unwrap_or(0.0) == 0.0
        && get(&data, "kind").as_str() != Some(reasoning::CALCULATION)
        && deadline - monotonic() >= 2.0 * ASK_AGAIN_S + read_s(&data);
    drop(data);
    if again {
        turn.update(&[("asked_again", json!(true)), ("asked_again_at", json!(monotonic()))]);
    }
    again
}

/// Receipt + authorized bytes + metadata. Old attachments and prose are not proof.
pub async fn verify_file_message(host: &Host, message: &Value, contract: &Value, headers: &Headers) -> Res<Option<Vec<Value>>> {
    Ok(file_proof(host, message, contract, headers).await?.ok())
}

/// [`verify_file_message`] with the reason a file is not proven, a `file_reason` of the diagnostics.
/// Verifica Earendel final27 (case `extraction`): the file path ended `failed` with no reason at all.
pub async fn file_proof(host: &Host, message: &Value, contract: &Value, headers: &Headers) -> Res<Result<Vec<Value>, &'static str>> {
    if fc::write_refusal(message).is_some() {
        return Ok(Err("write_refused"));
    }
    verify_written_cards(host, message, contract, headers).await
}

async fn verify_written_cards(host: &Host, message: &Value, contract: &Value, headers: &Headers) -> Res<Result<Vec<Value>, &'static str>> {
    let proofs = fc::receipts(message);
    if proofs.is_empty() {
        return Ok(Err("no_receipt"));
    }
    let mut cards = Vec::new();
    for proof in &proofs {
        let card = get(proof, "file").clone();
        let name = if truthy(get(&card, "name")) { view::py_str(get(&card, "name")) } else { String::new() };
        if truthy(get(contract, "skill_id")) {
            let expected_type = if get(contract, "skill_id").as_str() == Some(FRONTEND_ID) { "text/html" } else { "text/plain" };
            let contract_name = contract.get("name").ok_or_else(|| Fail::new("KeyError", "'name'"))?;
            if truthy(get(contract, "skill_error"))
                || json!(name) != *contract_name
                || get(proof, "skill_id") != get(contract, "skill_id")
                || get(proof, "skill_version") != get(contract, "skill_version")
                || get(&card, "content_type").as_str() != Some(expected_type)
            {
                return Ok(Err("skill_mismatch"));
            }
        }
        // The suffix is the one of the name the tool wrote, not the contract's guess from the wording
        // (live test 2026-11-30, defect 12: «a LaTeX file» and «an SQL file» got `.txt`, so the written
        // `.tex` and `.sql` were refused as `wrong_suffix` and the chat said no file was made).
        contract.get("suffix").ok_or_else(|| Fail::new("KeyError", "'suffix'"))?;
        let lowered = pycompat::text::lower(&name);
        let suffix = lowered.rfind('.').map(|at| lowered[at..].to_string()).unwrap_or_default();
        let file_id = web::quote(&view::py_str(get(&card, "id")));
        let ex = host.exchange("GET", &format!("/api/v1/files/{file_id}"), headers, None, CHAT_TIMEOUT).await?;
        if ex.status != 200 {
            return Ok(Err("metadata_unavailable"));
        }
        let metadata = match loads_bytes(&ex.payload) {
            Ok(v) => v,
            Err(e) if e.is("ValueError") => return Ok(Err("metadata_unavailable")),
            Err(e) => return Err(e),
        };
        let meta = dget(&metadata, "meta")?;
        let meta = if truthy(&meta) { meta } else { json!({}) };
        if dget(&metadata, "filename")? != json!(name) || !crate::resident_model::py_eq(&dget(&meta, "size")?, get(&card, "size")) {
            return Ok(Err("metadata_mismatch"));
        }
        if dget(&meta, "content_type")? != *get(&card, "content_type") {
            return Ok(Err("metadata_mismatch"));
        }
        let ex = host.exchange("GET", &format!("/api/v1/files/{file_id}/content"), headers, None, CHAT_TIMEOUT).await?;
        if ex.status != 200
            || !crate::resident_model::py_eq(&json!(ex.payload.len()), get(&card, "size"))
            || json!(pycompat::text::sha256_hex(&ex.payload)) != *proof.get("sha256").unwrap_or(&Value::Null)
        {
            return Ok(Err("content_mismatch"));
        }
        let payload = &ex.payload;
        if suffix == ".pdf" && !(payload.starts_with(b"%PDF-") && rstrip_ascii(payload).ends_with(b"%%EOF")) {
            return Ok(Err("not_a_pdf"));
        }
        if truthy(get(contract, "skill_id")) {
            match fc::skill_payload_matches(Some(payload), contract) {
                Ok(true) => {}
                Ok(false) => return Ok(Err("content_mismatch")),
                Err(e) => return Err(Fail::new(if e.starts_with("KeyError") { "KeyError" } else { "ValueError" }, e)),
            }
        }
        cards.push(card);
    }
    // This action contract is one artifact; a retry may not add another.
    Ok(if cards.len() == 1 { Ok(cards) } else { Err("more_than_one") })
}

fn rstrip_ascii(data: &[u8]) -> &[u8] {
    let end = data.iter().rposition(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0b' | b'\x0c')).map(|i| i + 1).unwrap_or(0);
    &data[..end]
}

pub fn created_text(card: &Value) -> String {
    trf!("Creato nella chat: {}. Usa Scarica per scegliere dove salvarlo sul Mac.", view::py_str(get(card, "name")))
}

pub async fn finish_file(host: &Arc<Host>, turn: &TurnRef, headers: &Headers, chat_id: &str, message_id: &str, message: &Value) -> Res<bool> {
    let contract = turn.get("file_contract");
    let skill = truthy(get(&contract, "skill_id"));
    let cards = if skill {
        let remaining = turn.deadline().unwrap_or(0.0) - monotonic();
        if remaining <= 0.0 {
            return Ok(false);
        }
        match within(remaining, file_proof(host, message, &contract, headers)).await {
            Ok(c) => c,
            Err(e) if e.kind == "TimeoutError" => return Ok(false),
            Err(e) => return Err(e),
        }
    } else {
        file_proof(host, message, &contract, headers).await?
    };
    if let Some(trace) = turn.trace() {
        match &cards {
            Ok(_) => trace.emit("artifact", &[("tool", json!("write_file")), ("tool_outcome", json!("verified"))]),
            Err(why) => trace.emit("artifact", &[("tool", json!("write_file")), ("tool_outcome", json!("failed")), ("file_reason", json!(why))]),
        }
    }
    let cards = cards.ok();
    let Some(cards) = cards else { return Ok(false) };
    if turn.truthy("cancelled") {
        return Ok(true);
    }
    let text = created_text(&cards[0]);
    let stopped = stop_provider(host, turn).await?;
    if turn.truthy("cancelled") {
        return Ok(true);
    }
    if skill && monotonic() >= turn.deadline().unwrap_or(f64::INFINITY) {
        return Ok(false);
    }
    let published = stopped
        && declare_message(
            host,
            chat_id,
            message_id,
            headers,
            &text,
            Declare { files: Some(cards.clone()), guard: if skill { Some(turn) } else { None }, file_event: skill, ..Default::default() },
        )
        .await?;
    if turn.truthy("cancelled") {
        return Ok(true);
    }
    if skill && !published {
        if let Some(trace) = turn.trace() {
            trace.emit("error", &[("skill_reason", json!("publication_failed"))]);
        }
        // Persist the truthful failure too, even if a disconnected client cannot receive
        // events. Keep the proof for a later same-ID revalidation.
        declare_message(host, chat_id, message_id, headers, in_turn_language(turn, || tr(FILE_FAILURE)), Declare { files: Some(Vec::new()), file_event: true, ..Default::default() }).await?;
    }
    turn.update(&[
        ("outcome", json!(if published { "risposta" } else { "fallita" })),
        ("settled", json!(true)),
        ("phase", json!(if published { "risposta" } else { "fallita" })),
        ("notice", json!(if published { "" } else { in_turn_language(turn, || tr(FILE_FAILURE)) })),
    ]);
    host.remember(turn);
    Ok(true)
}

/// A writer can request admission only from its existing authenticated local file turn.
pub(super) async fn transfer_file_turn(host: &Arc<Host>, turn: &TurnRef, body: &Value, headers: &Headers,
                            chat: &str, assistant: &str, message: &Value) -> Res<bool> {
    let Some(refusal) = fc::workspace_request(message, chat, assistant) else { return Ok(false) };
    let intent = earendel_core::developer_intent::current(body);
    if turn.skill() || !turn.truthy("file_contract") || earendel_core::developer_intent::ends_project(&intent)
        || message["model"].as_str().is_some_and(|model| body["model"] != model)
        || !host.active_is(assistant, turn) || turn.truthy("cancelled") || turn.truthy("settled")
        || !body["model"].as_str().is_some_and(|m| host.services.pins.chat_models().iter().any(|local| local == m))
        || body[crate::cloud_projects::JOB_KEY].is_string() || body["earendel_route"]["route"] != "file"
        || turn.auth().is_empty() || turn.auth() != view::auth_from(headers) || turn.str("window_id").is_empty()
        || turn.str("window_id") != view::window_of(headers) || turn.str("chat_id") != chat || turn.str("message_id") != assistant {
        return Ok(false);
    }
    if message["done"] != true || !file_attempt_finished(host, chat, &turn.auth(), turn).await? { return Ok(false); }
    let Some(trace) = turn.trace() else { return Ok(false) };
    // We fetch input and run admission asynchronously; take the sole transition first.
    {
        let mut data = lock(&turn.data);
        if data["workspace_handoff"] == true { return Ok(false); }
        data["workspace_handoff"] = json!(true);
    }
    let mut project = body.clone();
    if refusal == "file_conflict" || !fc::receipts(message).is_empty() {
        let Ok(cards) = verify_written_cards(host, message, &turn.get("file_contract"), headers).await? else { return Ok(false) };
        let mut files = project["files"].as_array().cloned().unwrap_or_default();
        files.extend(cards);
        project["files"] = Value::Array(files);
    }
    if turn.truthy("cancelled") || !host.active_is(assistant, turn) { return Ok(false); }
    project["chat_id"] = json!(chat);
    project["earendel_route"] = json!({"route":"develop","source":"model","text_sha256":
        pycompat::text::sha256_hex(intent.as_bytes())});
    let admitted = host.services.runtime.adopt_file_turn(host, turn, &project, headers, &trace).await?;
    if admitted { turn.set("workspace_adopted", json!(true)); }
    Ok(admitted)
}

fn in_turn_language<T>(turn: &TurnRef, message: impl FnOnce() -> T) -> T {
    match turn.get("english").as_bool() {
        Some(english) => earendel_i18n::in_language(english, message),
        None => message(),
    }
}

fn fallita() -> Value {
    json!({"outcome": "fallita", "text": tr(FAILED), "accept": false, "wait": false, "replaced": true})
}

fn decide(turn: &TurnRef, prose: &str, finished: bool, now: f64) -> Value {
    in_turn_language(turn, || reasoning::resolution(&lock(&turn.data), prose, finished, now))
}

/// `json.loads(raw)` of a completion answer: a dict's `task_ids`, all non-empty strings.
fn task_set(parsed: &Value) -> Vec<String> {
    let ids = if is_dict(parsed) { get(parsed, "task_ids").clone() } else { Value::Null };
    match ids {
        Value::Array(list) if list.iter().all(|t| t.as_str().is_some_and(|s| !s.is_empty())) => {
            let mut out: Vec<String> = Vec::new();
            for t in list {
                let t = t.as_str().unwrap_or("").to_string();
                if !out.contains(&t) {
                    out.push(t);
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

/// The watcher of one turn: wait, judge, continue up to `STEP_CEILING` times, settle.
/// Returns `Ok(true)` when the task ended cancelled (CancelledError re-raised).
#[allow(clippy::too_many_arguments)]
pub async fn recall(host: Arc<Host>, body: Value, headers: Headers, chat_id: String, message_id: String, turn: TurnRef, task: Arc<Task>) -> Res<bool> {
    let auth: Headers = headers
        .iter()
        .filter(|(k, _)| matches!(k.as_str(), "authorization" | "cookie" | "content-type"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let chat = RefCell::new(chat_id);
    let started = monotonic();
    if turn.truthy("file_contract") {
        *lock(&turn.file_attempt_tasks) = Some(turn.provider_tasks());
    }
    let line = |step: i64| {
        if let Some(trace) = turn.trace() {
            trace.emit("step", &[("step", json!(step))]);
        }
    };
    let body_run = async {
        let mut previous: Option<String> = None;
        for step in 1..=host.step_ceiling {
            let chat_id = chat.borrow().clone();
            if turn.truthy("cancelled") {
                line(step);
                return Ok(());
            }
            let now = monotonic();
            if turn_due(turn.deadline(), started, now, host.recall_budget as f64) {
                let decided = decide(&turn, "", false, now.max(turn.deadline().unwrap_or(now)));
                apply_decision(&host, &turn, &auth, &chat_id, &message_id, None, &decided).await?;
                line(step);
                return Ok(());
            }
            let message = wait_message(&host, &chat_id, &message_id, &auth, previous.as_deref(), &turn).await?;
            if turn.truthy("cancelled") {
                line(step);
                return Ok(());
            }
            let Some(mut message) = message.filter(truthy) else {
                let decided = decide(&turn, "", false, monotonic());
                if !truthy(get(&decided, "wait")) {
                    apply_decision(&host, &turn, &auth, &chat_id, &message_id, None, &decided).await?;
                }
                line(step);
                return Ok(());
            };
            if truthy(get(&message, "error")) {
                turn.set("error", json!(true));
                let (prose, _) = prose_of(&message)?;
                let mut decided = decide(&turn, &prose, false, monotonic());
                if truthy(get(&decided, "wait")) {
                    decided = fallita();
                }
                apply_decision(&host, &turn, &auth, &chat_id, &message_id, Some(&message), &decided).await?;
                line(step);
                return Ok(());
            }
            if turn.truthy("file_contract") {
                if transfer_file_turn(&host, &turn, &body, &headers, &chat_id, &message_id, &message).await?
                    || finish_file(&host, &turn, &auth, &chat_id, &message_id, &message).await? {
                    line(step);
                    return Ok(());
                }
                // A successful write with a broken attachment must never be written again.
                let skill = turn.skill();
                if skill && monotonic() >= turn.deadline().unwrap_or(f64::INFINITY) {
                    let decided = decide(&turn, "", false, monotonic());
                    apply_decision(&host, &turn, &auth, &chat_id, &message_id, Some(&message), &decided).await?;
                    return Ok(());
                }
                let reason = if skill { fc::skill_tool_error(&message) } else { None };
                let mut tool_result = false;
                for item in items(get(&message, "output"))? {
                    if is_dict(&item) && get(&item, "type").as_str() == Some("function_call_output") {
                        tool_result = true;
                    }
                }
                let has_receipts = !fc::receipts(&message).is_empty();
                // A format the tool does not write is said as the answer, with what it can make.
                if let Some(refusal) = (!skill).then(|| fc::write_refusal(&message)).flatten() {
                    let decided = json!({"outcome": "fallita", "text": refusal, "accept": false, "wait": false, "replaced": true});
                    apply_decision(&host, &turn, &auth, &chat_id, &message_id, Some(&message), &decided).await?;
                    line(step);
                    return Ok(());
                }
                if has_receipts || step >= 2 || (skill && tool_result) {
                    if skill {
                        if let Some(trace) = turn.trace() {
                            let why = reason.clone().unwrap_or_else(|| if has_receipts { "verification_failed".into() } else { "missing_artifact".into() });
                            trace.emit("error", &[("skill_reason", json!(why))]);
                        }
                    }
                    let decided = json!({"outcome": "fallita", "text": in_turn_language(&turn, || tr(FILE_FAILURE)), "accept": false, "wait": false, "replaced": true});
                    apply_decision(&host, &turn, &auth, &chat_id, &message_id, Some(&message), &decided).await?;
                    line(step);
                    return Ok(());
                }
                // One recovery in the same user turn, with the same message ID/idempotency key.
                previous = Some(snapshot(&message)?);
                let mut follow = continuation_body(&body, &chat_id, &message_id);
                let mut messages = items(get(&follow, "messages"))?;
                let instruction = fc::file_instruction(&turn.get("file_contract")).map_err(|e| Fail::new("KeyError", e))?;
                messages.push(json!({"role": "system", "content": instruction}));
                follow["messages"] = Value::Array(messages);
                let mut json_auth = auth.clone();
                json_auth.insert("content-type".into(), json!("application/json"));
                let remaining = (turn.deadline().unwrap_or(0.0) - monotonic()).trunc().max(1.0);
                let ex = host.exchange("POST", "/api/chat/completions", &json_auth, Some(&dumps(&follow)), remaining).await?;
                if ex.status >= 400 {
                    turn.set("error", json!(true));
                    let decided = decide(&turn, "", false, monotonic());
                    apply_decision(&host, &turn, &auth, &chat_id, &message_id, Some(&message), &decided).await?;
                    return Ok(());
                }
                let parsed = loads_bytes(&ex.payload)?;
                let correction = task_set(&parsed);
                *lock(&turn.file_attempt_tasks) = Some(correction.clone());
                turn.add_provider_tasks(correction);
                line(step);
                continue;
            }
            let decided = message.as_object_mut().and_then(|m| m.shift_remove("_earendel"));
            let again = message.as_object_mut().and_then(|m| m.shift_remove(ASK_AGAIN)).is_some();
            let view = assess(&message)?;
            if let Some(decided) = decided.filter(|d| !truthy(get(d, "wait"))) {
                apply_decision(&host, &turn, &auth, &chat_id, &message_id, Some(&message), &decided).await?;
                line(step);
                return Ok(());
            }
            if truthy(get(&view, "finished")) && !again {
                turn.update(&[("settled", json!(true)), ("outcome", json!("risposta")), ("phase", json!("risposta")), ("notice", json!(""))]);
                host.remember(&turn);
                line(step);
                return Ok(());
            }
            if step == host.step_ceiling {
                let (prose, _) = prose_of(&message)?;
                let when = turn.deadline().unwrap_or_else(monotonic);
                let decided = decide(&turn, &prose, false, when);
                apply_decision(&host, &turn, &auth, &chat_id, &message_id, Some(&message), &decided).await?;
                line(step);
                return Ok(());
            }
            line(step);
            previous = Some(snapshot(&message)?);
            let payload = dumps_utf8(&continuation_body(&body, &chat_id, &message_id))?;
            let mut json_auth = auth.clone();
            json_auth.insert("content-type".into(), json!("application/json"));
            let left = turn.deadline().unwrap_or(monotonic() + COMPLETION_TIMEOUT) - monotonic();
            let timeout = COMPLETION_TIMEOUT.min(left.trunc().max(1.0));
            let ex = host.exchange("POST", "/api/chat/completions", &json_auth, Some(&payload), timeout).await?;
            if ex.status >= 400 {
                turn.set("error", json!(true));
                let (prose, _) = prose_of(&message)?;
                let mut decided = decide(&turn, &prose, false, monotonic());
                if truthy(get(&decided, "wait")) {
                    decided = fallita();
                }
                apply_decision(&host, &turn, &auth, &chat_id, &message_id, Some(&message), &decided).await?;
                line(step);
                return Ok(());
            }
            let parsed = if ex.payload.is_empty() {
                json!({})
            } else {
                match loads_utf8(&ex.payload) {
                    Ok(v) => v,
                    Err(e) if e.is_any(&["UnicodeDecodeError", "JSONDecodeError"]) => json!({}),
                    Err(e) => return Err(e),
                }
            };
            if is_dict(&parsed) && truthy(get(&parsed, "chat_id")) {
                let new_chat = get(&parsed, "chat_id").clone();
                *chat.borrow_mut() = view::py_str(&new_chat);
                turn.set("chat_id", new_chat);
            }
            if is_dict(&parsed) {
                for task_id in items(get(&parsed, "task_ids"))? {
                    if let Some(t) = task_id.as_str() {
                        turn.add_provider_tasks([t.to_string()]);
                    }
                }
            }
        }
        Ok(())
    };
    let ended = task.race(body_run).await;
    let mut result: Res<bool> = Ok(false);
    match ended {
        Ended::Done(r) => result = r.map(|_: ()| false),
        Ended::Cancelled => {
            if turn.get("outcome").as_str() != Some("risposta") {
                turn.update(&[("outcome", json!("annullata")), ("phase", json!("annullata")), ("notice", json!(tr(CANCELLED)))]);
                host.remember(&turn);
            }
            turn.set("settled", json!(true));
            line(0);
            if turn.skill() {
                let chat_id = chat.borrow().clone();
                let cleanup = async {
                    stop_provider(&host, &turn).await?;
                    declare_message(&host, &chat_id, &message_id, &auth, tr(CANCELLED), Declare { files: Some(Vec::new()), file_event: true, ..Default::default() }).await
                };
                if let Err(e) = cleanup.await {
                    result = Err(e);
                }
            }
            if result.is_ok() {
                result = Ok(true);
            }
        }
    }
    // The admitted job now owns Stop, the trace and the final reply.
    if turn.truthy("workspace_adopted") { return result; }
    // finally:
    if !turn.truthy("settled") && !turn.truthy("cancelled") {
        // A watcher timeout must stop the provider and say so.
        turn.set("cancelled", json!(true));
        if !turn.truthy("outcome") {
            turn.set("outcome", json!("fallita"));
        }
        turn.update(&[("phase", turn.get("outcome")), ("settled", json!(true))]);
        if result.is_err() && !turn.truthy("notice") {
            turn.set("notice", json!(in_turn_language(&turn, || tr(FAILED))));
        } else if !turn.truthy("notice") {
            let decided = decide(&turn, "", false, monotonic());
            let notice = if truthy(get(&decided, "notice")) {
                get(&decided, "notice").clone()
            } else if truthy(get(&decided, "text")) {
                get(&decided, "text").clone()
            } else {
                json!("")
            };
            turn.set("notice", notice);
        }
        host.remember(&turn);
        if let Err(e) = stop_provider(&host, &turn).await {
            result = Err(e);
        }
    }
    result
}

#[cfg(test)]
mod published_text_tests {
    use super::*;

    #[test]
    fn an_accepted_answer_keeps_its_line_breaks_and_its_table() {
        let answer = "Scaduto per agente:\n\n| Agente | Residuo |\n|---|---|\n| Rossi | 347.562.911,93 EUR |\n\n_Nota._";
        let message = json!({"content": answer, "output": [{"type": "message", "content": [{"type": "output_text", "text": answer}]}]});
        let (prose, _, shown) = view::visible_of(&message).unwrap();
        assert!(!prose.contains('\n'), "the prose compares without line breaks");
        assert_eq!(published_text(&prose, &shown, &prose), answer, "published byte for byte");
        // A reasoning block is not published; a decision's own text (a replacement) is kept as decided.
        let thought = format!("<think>conto</think>{answer}");
        let (prose, _, shown) = view::visible_of(&json!({"content": thought})).unwrap();
        assert_eq!(published_text(&prose, &shown, &prose), answer);
        assert_eq!(published_text(&prose, &shown, "Testo sostituito."), "Testo sostituito.");
    }
}

/// The project entries visible on disk now, including files too large to attach to the chat.
pub(crate) fn project_entries(root: &std::path::Path) -> String {
    use crate::language::pick;
    let unknown = pick("Non ho potuto leggere la cartella del progetto.", "I could not read the project folder.");
    let Ok(dir) = crate::at_references::open_dir(root) else { return unknown.into() };
    let Ok(entries) = rustix::fs::Dir::read_from(&dir) else { return unknown.into() };
    let mut names = std::collections::BTreeSet::new();
    for entry in entries {
        let Ok(entry) = entry else { return unknown.into() };
        let name = entry.file_name().to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        names.insert(if entry.file_type() == rustix::fs::FileType::Directory { format!("{name}/") } else { name.into_owned() });
    }
    // Prefer the concrete relative file over a directory alone (for example src/main.rs).
    if let Ok((files, _)) = crate::at_references::list_files(root) {
        for name in files {
            if let Some((dir, _)) = name.split_once('/') {
                names.remove(&format!("{dir}/"));
                names.insert(name);
            }
        }
    }
    if names.is_empty() {
        return pick("La cartella del progetto non contiene file visibili.", "The project folder contains no visible files.").into();
    }
    let mut shown = names.iter().take(5).map(|n| crate::developer_runtime::live::plain(n)).collect::<Vec<_>>().join(", ");
    if names.len() > 5 {
        shown.push_str(pick(" e altri file", " and more"));
    }
    format!("{} {}.", pick("Nella cartella del progetto:", "In the project folder:"), shown)
}

pub(crate) fn project_ending(state: &str, reason: &str) -> Option<&'static str> {
    use crate::language::pick;
    Some(match (state, reason) {
        ("running", _) | ("failed", "interrupted") => pick("Il lavoro si è interrotto prima della consegna.", "The work was interrupted before delivery."),
        ("failed", "local_model_failed" | "model_failed") => pick("Il modello locale non ha completato la risposta.", "The local model could not finish its reply."),
        ("failed", reason) if matches!(reason, "local_model_unreachable" | "local_model_incomplete" | "engine_silent")
            || reason.contains("Connect call failed ('127.0.0.1',") || reason.contains("Remote end closed connection without response") =>
            pick("Il modello locale ha smesso di rispondere.", "The local model stopped responding."),
        ("failed", _) => pick("Il lavoro si è fermato per un errore.", "The work stopped because of an error."),
        // Quitting (or restarting) Earendel stops the window's work (`/earendel/stop`, turns::stop_window_of).
        ("cancelled", "window_closed") => pick("Earendel è stato chiuso mentre Arc lavorava, e il lavoro si è fermato.",
                                                "Earendel was closed while Arc was working, so the work stopped."),
        ("cancelled", _) => pick("Hai fermato il lavoro.", "You stopped the work."),
        _ => return None,
    })
}

/// A chat can lose both its user message and reply. The private pointer written at admission
/// then identifies the receipt even though the cursor moved back to the previous turn.
fn project_record(account: &std::path::Path, chat_id: &str, cursor: &Value) -> Option<(std::path::PathBuf, Value)> {
    use crate::developer_runtime::py;
    use std::path::Path;
    let records = account.join(".earendel-jobs");
    if records.ancestors().any(|p| p.is_symlink()) {
        return None;
    }
    let read = |path: &Path| -> Option<Value> {
        use std::os::unix::fs::OpenOptionsExt;
        let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).ok()?;
        let meta = f.metadata().ok()?;
        if !meta.is_file() || meta.len() > 1024 * 1024 {
            return None;
        }
        serde_json::from_reader(f).ok()
    };
    let path_for = |id: &str| records.join(format!("{}.json", pycompat::text::sha256_hex(id.as_bytes())));
    let bound = |path: &Path| {
        let receipt = read(path)?;
        let id = receipt["assistant_message_id"].as_str()?;
        if receipt["chat_id"] != chat_id || path_for(id) != path || !py::slug_ok(&receipt["workspace_slug"])
            || receipt["capability"] == "rea.static.feature" || receipt["cleanup_unconfirmed"] == true {
            return None;
        }
        if cursor.as_str() != Some(id) && cursor != &receipt["user_message_id"] && cursor != &receipt["user_parent_id"] {
            return None;
        }
        Some(receipt)
    };
    let pointer = records.join(format!("chat-{}.ref", pycompat::text::sha256_hex(chat_id.as_bytes())));
    if let Some(saved) = read(&pointer) {
        let path = path_for(saved.as_str()?);
        if let Some(receipt) = bound(&path) { return Some((path, receipt)); }
    }
    // Older versions wrote only the reply-keyed receipts. A different branch of a chat
    // can also predate the latest pointer. Look for the newest receipt on the saved branch.
    std::fs::read_dir(&records).ok()?.flatten().filter_map(|entry| {
        let path = entry.path();
        if path.extension()?.to_str()? != "json" || !py::hex64(&json!(path.file_stem()?.to_str()?)) { return None }
        let receipt = bound(&path)?;
        Some((entry.metadata().ok()?.modified().ok()?, path, receipt))
    }).max_by_key(|(time, _, _)| *time).map(|(_, path, receipt)| (path, receipt))
}

/// On opening a native chat, the owning account's job receipt can settle an orphaned turn.
pub(super) async fn recover_opened_chat(host: &Host, id: &str, headers: &Headers, raw: &[u8]) -> Res<bool> {
    let Ok(saved) = loads_bytes(raw) else { return Ok(false) };
    if saved["id"] != id || !saved["chat"]["history"].is_object() { return Ok(false) }
    let Some(account) = super::workspace::account(host, headers, headers, &super::services::projects_dir()).await? else { return Ok(false) };
    recover_project(host, &account, id, headers, &saved["chat"]).await
}

pub(super) async fn recover_project(host: &Host, account: &std::path::Path, chat_id: &str, headers: &Headers, chat: &Value) -> Res<bool> {
    use crate::developer_runtime::{private_write, py};
    if host.active_values().iter().any(|turn| turn.get("chat_id") == chat_id) {
        return Ok(false);
    }
    let cursor = &chat["history"]["currentId"];
    let lookup = (account.to_owned(), chat_id.to_owned(), cursor.clone());
    let record = tokio::task::spawn_blocking(move || project_record(&lookup.0, &lookup.1, &lookup.2)).await.map_err(|e| Fail::new("OSError", e.to_string()))?;
    let Some((record, mut receipt)) = record else { return Ok(false) };
    let id = receipt["assistant_message_id"].as_str().unwrap().to_owned();
    if host.active_get(&id).is_some() {
        return Ok(false);
    }
    let reply = &chat["history"]["messages"][&id];
    let state = receipt["state"].as_str().unwrap_or("");
    let reason = receipt["reason"].as_str().unwrap_or("");
    let Some(opening) = project_ending(state, reason) else { return Ok(false) };
    if state == "running" {
        receipt["state"] = json!("failed");
        receipt["reason"] = json!("interrupted");
        private_write(&py::path_value(&record.to_string_lossy()), &receipt).map_err(|e| Fail::new("OSError", format!("{e:?}")))?;
    }
    if reply["done"] == true && !still_project_status(reply, &receipt) {
        return Ok(false);
    }
    let root = account.join(receipt["workspace_slug"].as_str().unwrap());
    let entries = tokio::task::spawn_blocking(move || project_entries(&root)).await.map_err(|e| Fail::new("OSError", e.to_string()))?;
    let text = format!("{opening} {entries}");
    let files = receipt["partial_export"]["file"].as_object().map(|f| vec![Value::Object(f.clone())]).unwrap_or_default();
    let turn = super::state::Turn::new(json!({"chat_id":chat_id,"message_id":id,"developer_receipt":receipt}), false);
    let opts = Declare { guard: Some(&turn), terminal: true, files: Some(files), ..Default::default() };
    declare_message(host, chat_id, &id, headers, &text, opts).await
}
