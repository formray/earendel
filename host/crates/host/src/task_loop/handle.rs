//! One client connection (`handle`), the listener (`serve`) and the health payload.

use super::completion::handle_completion;
use super::http::{forward_response, read_body, read_head, reply_json, tunnel};
use super::services::{ControlIo, Reader, Sink, Writer};
use super::state::{lock, turn_busy, Host};
use super::turns::{cancel_turns, stop_provider, stop_window_of};
use super::view::{self, auth_from, dumps, header, header_map, is_upgrade, request_target, step_line, Headers};
use super::{monotonic, web, Fail, Res, HEALTH_TIMEOUT, MODULE_PATH, MODULE_VERSION, WINDOW_HEADER};
use crate::literal_input;
use earendel_core::py::{get, truthy};
use earendel_core::reasoning::{CANCELLED, EXPIRED, FAILED};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::net::tcp::OwnedReadHalf;
use tokio::net::{TcpListener, TcpStream};

/// `reasoning.PHASE_LABEL`, in Earendel's language (crate::language).

/// The engine's read-only routes the host passes on for the person signed in, the query as it came.
pub const ENGINE_READS: [&str; 7] = ["/earendel/machine", "/earendel/models/catalog", "/earendel/models/search", "/earendel/models/files",
    "/earendel/models/found", "/earendel/reasoning", "/earendel/reasoning/applied"];

pub fn phase_label(phase: &str) -> &'static str {
    match phase {
        "inoltro" => crate::language::pick("Invio la richiesta.", "Sending the request."),
        "attesa" => crate::language::pick("In attesa della risposta.", "Waiting for the answer."),
        "scrittura" => crate::language::pick("Scrivo la risposta.", "Writing the answer."),
        "calcolo" => crate::language::pick("Verifico il calcolo.", "Checking the calculation."),
        "strumento" => crate::language::pick("Eseguo l'azione.", "Running the action."),
        "pensiero" => crate::language::pick("Sto ragionando.", "Thinking."),
        "risposta" => "",
        "scaduta" => crate::language::pick(EXPIRED, "This request stopped: nothing was arriving any more and the model engine was not working on it. I am not using a partial answer. Send the message again; if it stops again, restart Earendel."),
        "annullata" => crate::language::pick(CANCELLED, "Request cancelled."),
        "fallita" => crate::language::pick(FAILED, "The request failed."),
        "instradamento" => crate::language::pick("Arc legge la richiesta e sceglie cosa fare.", "Arc reads the request and chooses what to do."),
        _ => "",
    }
}

/// `reasoning.FILE_PHASE_LABEL`
pub fn file_phase_label(phase: &str) -> Option<&'static str> {
    Some(match phase {
        "inoltro" => crate::language::pick("File: invio la richiesta al modello.", "File: sending the request to the model."),
        "attesa" => crate::language::pick("File: il modello scrive il contenuto dell'allegato.", "File: the model is writing the attachment’s content."),
        "pensiero" => crate::language::pick("File: il modello sta ragionando sul contenuto.", "File: the model is thinking about the content."),
        "strumento" => crate::language::pick("File: creo e verifico l'allegato.", "File: creating and checking the attachment."),
        _ => return None,
    })
}

fn or_empty(v: &Value) -> Value {
    if truthy(v) {
        v.clone()
    } else {
        json!("")
    }
}

/// `reasoning.progress_of(turn, now)`
pub fn progress_of(turn: &Value, now: f64, developer_progress: Option<Value>) -> Value {
    // The turn carries its request’s language, including when a chat tool runs.
    match get(turn, "english").as_bool() {
        Some(english) => earendel_i18n::in_language(english, || progress_now(turn, now, developer_progress)),
        None => progress_now(turn, now, developer_progress),
    }
}

fn progress_now(turn: &Value, now: f64, developer_progress: Option<Value>) -> Value {
    let started = get(turn, "started_at");
    let started = if truthy(started) { started.as_f64().unwrap_or(now) } else { now };
    let phase = or_empty(get(turn, "phase"));
    let notice = or_empty(get(turn, "notice"));
    let phase_text = phase.as_str().unwrap_or("");
    let label = if truthy(&notice) {
        ""
    } else {
        let file = if truthy(get(turn, "file_contract")) { file_phase_label(phase_text) } else { None };
        match (phase_text, get(turn, "pending_chat_tool").as_str()) {
            ("instradamento", _) if turn["message_id"].is_string() =>
                crate::language::pick("Decido come gestire la richiesta…", "Deciding how to handle this…"),
            ("strumento", Some("fetch_url")) => crate::language::pick("Leggo la pagina…", "Reading the page…"),
            ("strumento", Some("search_web")) => crate::language::pick("Cerco in rete…", "Searching the web…"),
            ("strumento", Some("write_file")) => crate::language::pick("Scrivo il file…", "Writing the file…"),
            ("strumento", Some("search_document" | "view_file")) => crate::language::pick("Leggo l’allegato…", "Reading the attachment…"),
            ("strumento", Some("query_table")) => crate::language::pick("Interrogo la tabella…", "Querying the table…"),
            _ => file.unwrap_or_else(|| phase_label(phase_text)),
        }
    };
    let limit = get(turn, "limit_s");
    let limit_s = if truthy(limit) { limit.as_f64().map(|l| l.trunc() as i64).or_else(|| limit.as_str().and_then(|s| web::py_int(s, 10)).map(|v| v as i64)).unwrap_or(0) } else { 0 };
    let mut out = serde_json::Map::new();
    if let Some(progress) = developer_progress.filter(truthy) {
        out.insert("developer_progress".into(), progress);
    }
    out.insert("kind".into(), or_empty(get(turn, "kind")));
    out.insert("phase".into(), phase.clone());
    out.insert("outcome".into(), or_empty(get(turn, "outcome")));
    out.insert("label".into(), json!(label));
    out.insert("route".into(), or_empty(get(turn, "route")));
    out.insert("route_source".into(), or_empty(get(turn, "route_source")));
    out.insert("notice".into(), notice);
    out.insert("elapsed_ms".into(), json!((((now - started) * 1000.0).trunc() as i64).max(0)));
    out.insert("limit_s".into(), json!(limit_s));
    if let Some(id) = get(turn, "message_id").as_str() {
        out.insert("message_id".into(), json!(id));
    }
    if let Some(english) = get(turn, "english").as_bool() {
        out.insert("english".into(), json!(english));
    }
    Value::Object(out)
}

fn count(value: &Value, limit: i64) -> Option<i64> {
    // Python `type(v) is int`: a JSON integer (never a bool or a float).
    value.as_i64().filter(|v| (value.is_i64() || value.is_u64()) && (0..=limit).contains(v))
}

fn clock(ms: i64) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// `reasoning.status_line(live)`: one line saying what a turn is doing, from `progress_of`'s
/// values, shown inside the answer (S4, 2026-10-28: it was a floating box over the sidebar).
/// Clocks alone never imply finished work; job counts appear only when they are consistent; no
/// model text, path or id is read, except the short subject of the tool call in flight ([`tool_text`]:
/// the package, command or file the person asked about).
pub fn status_line(live: &Value) -> String {
    // A job's turn uses its request's language (progress_of's `english`).
    let en = get(live, "english").as_bool().unwrap_or_else(crate::language::english);
    let say = |italian: &'static str, english: &'static str| if en { english } else { italian };
    let mut detail = Vec::new();
    if let Some(elapsed) = count(get(live, "elapsed_ms"), 3600000) {
        detail.push(format!("{} {}", say("Tempo trascorso", "Time elapsed"), clock(elapsed)));
    }
    // The route the host chose (and how) is the host's own wording, not the person's: it stays in the
    // traces (`route`, `route_source`), never in the line (founder, 2026-11-29: «Path: chat (the model
    // did not choose in time)» under the answer).
    let notice = get(live, "notice");
    let label = get(live, "label");
    let fallback = if truthy(notice) { notice } else { label };
    let mut text = if truthy(fallback) { fallback.as_str().map(str::to_string).unwrap_or_else(|| earendel_core::py::py_str(fallback)) } else { String::new() };
    let progress = get(live, "developer_progress");
    let job_phase = get(progress, "phase").as_str();
    let phase_label = match job_phase {
        Some("preparing") => Some(say("Progetto: preparo gli strumenti", "Project: preparing the tools")),
        Some("generation") => Some(say("Progetto: genero le modifiche", "Project: generating the changes")),
        Some("generating_content") => Some(say("Genero il contenuto…", "Generating content…")),
        Some("check") => Some(say("Progetto: eseguo build e test", "Project: running build and tests")),
        Some("review") => Some(say("Progetto: eseguo la review statica", "Project: running the static review")),
        Some("export") => Some(say("Progetto: verifico gli artefatti", "Project: checking the artifacts")),
        _ => None,
    };
    let terminal = truthy(get(live, "outcome"))
        || matches!(get(live, "phase").as_str(), Some("annullata" | "fallita" | "scaduta" | "risposta"));
    if let (false, true, Some(label)) = (terminal, progress.is_object(), phase_label) {
        let mut parts = vec![label.to_string()];
        let (round, limit) = (count(get(progress, "round"), 1000), count(get(progress, "round_limit"), 1000));
        if let (Some(round), Some(limit)) = (round, limit) {
            if round != 0 && limit != 0 && round <= limit {
                // A turn of the job, not a retry: «attempt 29 of 80» read as 29 failures (coordinator, 2026-11-30).
                parts.push(format!("{} {round} {} {limit}", say("passo", "step"), say("di", "of")));
            }
        }
        let checks = |key: &str| count(get(progress, key), 1000000);
        if let (Some(started), Some(completed), Some(passed), Some(failed)) =
            (checks("checks_started"), checks("checks_completed"), checks("checks_passed"), checks("checks_failed"))
        {
            if started != 0 && completed <= started && passed + failed == completed {
                parts.push(if en {
                    format!("checks finished {completed}/{started} ({passed} passed, {failed} failed)")
                } else {
                    format!("verifiche totali concluse {completed}/{started} ({passed} riuscite, {failed} fallite)")
                });
            }
        }
        text = parts.join(" \u{b7} ");
        if let Some(ms) = count(get(progress, "phase_elapsed_ms"), 3600000) {
            detail.push(format!("{} {}", say("Fase", "Phase"), clock(ms)));
        }
        if let (Some(output), Some(thinking)) = (count(get(progress, "output_bytes"), 67108864), count(get(progress, "thinking_bytes"), 67108864)) {
            if output + thinking > 0 {
                let digits = (output + thinking).to_string();
                let mut grouped = String::new();
                for (i, c) in digits.chars().enumerate() {
                    if i > 0 && (digits.len() - i) % 3 == 0 {
                        grouped.push(if en { ',' } else { '.' });
                    }
                    grouped.push(c);
                }
                detail.push(format!("{} {grouped} B", say("Dati ricevuti", "Data received")));
            }
        }
        if matches!(job_phase, Some("generation" | "generating_content" | "review")) && !get(live, "tool").is_object() {
            let raw = progress.get("last_fragment_age_ms");
            if raw.is_some_and(Value::is_null) {
                detail.push(say("Attendo i primi dati dal modello", "Waiting for the model’s first data").into());
            } else if let Some(age) = count(get(progress, "last_fragment_age_ms"), 3600000) {
                detail.push(if en { format!("Last data from the model {} s ago", age / 1000) } else { format!("Ultimo dato dal modello {} s fa", age / 1000) });
            }
        }
    }
    // A tool call running now (the job's `tool_in_flight`): what runs and for how long, while the model
    // waits for it (live 2026-11-29: 14 minutes of an npm install showed nothing).
    if let (false, Some(tool)) = (terminal_phase(live), tool_text(get(live, "tool"), en)) {
        text = tool;
    }
    // A long prompt being read (the engine's `/earendel/reading`): how far, in tokens.
    if let (Some(done), Some(total)) = (count(get(get(live, "reading"), "processed"), 10_000_000), count(get(get(live, "reading"), "total"), 10_000_000)) {
        text = if en {
            format!("Arc is reading the document: {} of {} tokens", grouped(done, ','), grouped(total, ','))
        } else {
            format!("Arc legge il documento: {} di {} token", grouped(done, '.'), grouped(total, '.'))
        };
    }
    // Waiting for a model busy with another request (a job's turn writing, another chat).
    if let Some(chat) = get(live, "queued_job_chat").as_str() {
        text = if live["queued_in_this_chat"] == true {
            format!("{} · {chat}", say("Attendo che Arc finisca un passo in questa chat…", "Waiting for Arc to finish a step in this chat…"))
        } else if live["kind"] == "routing" {
            format!("{} · {chat}", say("Attendo che Arc finisca un passo in un’altra chat…", "Waiting for Arc to finish a step in another chat…"))
        } else if en {
            format!("Arc is finishing a job step in chat {chat}, then it will answer here")
        } else {
            format!("Arc sta finendo un passo del lavoro nella chat {chat}, poi risponde qui")
        };
    } else if truthy(get(live, "queued")) && get(live, "reading").is_null() {
        text = say(
            "Arc sta finendo un passo di un altro lavoro (un progetto o un'altra chat): la risposta parte appena finisce",
            "Arc is finishing a step of other work (a project or another chat): this answer starts as soon as it ends",
        )
        .into();
    }
    if text.is_empty() {
        return String::new();
    }
    std::iter::once(text).chain(detail).collect::<Vec<_>>().join(" \u{b7} ")
}

/// What Arc is doing now, in plain words and without a clock (founder, 2026-11-30: «Project: preparing
/// the tools · Phase 1:16 · Data received 5,779 B» said nothing to a person): the tool call in flight,
/// else what the job's phase means to the person, else the turn's own label; never empty while a turn
/// runs, so the message's live line and the side panel say «Thinking…» from the first second. The
/// request's clock is added by whoever shows it (the page, the panel card).
pub fn now_text(live: &Value) -> String {
    let en = get(live, "english").as_bool().unwrap_or_else(crate::language::english);
    let say = |italian: &str, english: &str| if en { english.to_string() } else { italian.to_string() };
    let thinking = || say("Sto pensando…", "Thinking…");
    if terminal_phase(live) {
        return status_line(live).split(" \u{b7} ").next().unwrap_or("").to_string();
    }
    // The engine's own waits (a long prompt being read, a model busy elsewhere) as status_line says them.
    if get(live, "reading").is_object() || get(live, "queued_job_chat").is_string() || truthy(get(live, "queued")) {
        let line = status_line(live);
        if let Some(head) = line.split(" \u{b7} ").next().filter(|h| !h.is_empty()) {
            return head.to_string();
        }
    }
    if let Some(tool) = tool_text(get(live, "tool"), en) {
        // «Installing express… 2 min»: the words, not the tool's own clock.
        return match tool.rfind('\u{2026}') {
            Some(at) => tool[..at + '\u{2026}'.len_utf8()].to_string(),
            None => tool,
        };
    }
    let progress = get(live, "developer_progress");
    if progress.is_object() {
        // A model turn («generation») is Arc thinking and choosing its next action: its byte counters
        // add up across turns, so they cannot tell reasoning from writing.
        return match get(progress, "phase").as_str() {
            Some("preparing") => say("Leggo la richiesta…", "Reading the request…"),
            Some("brief") => say("Preparo il piano…", "Writing the plan…"),
            Some("checking_brief") => say("Confronto il piano con la richiesta…", "Comparing the plan with the request…"),
            Some("first_action") => say("Preparo il primo passo…", "Preparing the first step…"),
            Some("generating_content") => say("Genero il contenuto…", "Generating content…"),
            Some("check") => say("Eseguo build e test…", "Running the build and tests…"),
            Some("review") => say("Rivedo le modifiche…", "Reviewing the changes…"),
            Some("export") => say("Controllo i file prodotti…", "Checking the files it made…"),
            _ => thinking(),
        };
    }
    let notice = get(live, "notice");
    let label = if truthy(notice) { notice } else { get(live, "label") };
    match label.as_str().map(str::trim).filter(|l| !l.is_empty()) {
        // «Waiting for the answer.» reads as a running action: «Waiting for the answer…».
        Some(text) => match text.strip_suffix('.') {
            Some(words) if !words.ends_with('.') => format!("{words}\u{2026}"),
            _ => text.to_string(),
        },
        None => thinking(),
    }
}

fn terminal_phase(live: &Value) -> bool {
    truthy(get(live, "outcome")) || matches!(get(live, "phase").as_str(), Some("annullata" | "fallita" | "scaduta" | "risposta"))
}

/// The status of a tool call in flight (`{"name", "subject", "elapsed_ms", "waiting"}`), as the person
/// reads it: «Installing express… 2 min», «Writing index.html… 12 s». None when no call runs.
pub fn tool_text(tool: &Value, en: bool) -> Option<String> {
    let name = get(tool, "name").as_str().filter(|n| !n.is_empty())?;
    let subject = get(tool, "subject").as_str().unwrap_or("").trim();
    let say = |italian: &str, english: &str| if en { english.to_string() } else { italian.to_string() };
    // Each text is said in both languages where it is written (`say(italian, english)`).
    let with = |phrase: String, alone: String| if subject.is_empty() { alone } else { format!("{phrase} {subject}") };
    let what = if get(tool, "preparing").as_bool() == Some(true) {
        match name {
            "write_file" | "apply_edit" | "notebook_edit" => with(say("Preparo il contenuto di", "Preparing content for"), say("Preparo il contenuto", "Preparing content")),
            _ => say("Preparo la prossima azione", "Preparing the next action"),
        }
    } else if get(tool, "waiting") == &json!(true) {
        with(say("Attendo la tua conferma per", "Waiting for your approval of"), say("Attendo la tua conferma", "Waiting for your approval"))
    } else {
        match name {
            "install_package" => with(say("Installo", "Installing"), say("Installo un pacchetto", "Installing a package")),
            "run_command" | "try_input_variants" => with(say("Eseguo", "Running"), say("Eseguo un comando", "Running a command")),
            "run_check" => with(say("Eseguo la verifica", "Running the check"), say("Eseguo una verifica", "Running a check")),
            "write_file" | "apply_edit" | "notebook_edit" => with(say("Scrivo", "Writing"), say("Scrivo il file", "Writing the file")),
            "delete_file" => with(say("Elimino", "Deleting"), say("Elimino un file", "Deleting a file")),
            "read_file" | "list_files" | "search_files" | "read_skill" => with(say("Leggo", "Reading"), say("Leggo i file", "Reading the files")),
            "read_web_page" => with(say("Leggo la pagina", "Reading the page"), say("Leggo la pagina", "Reading the page")),
            "web_search" => with(say("Cerco in rete:", "Searching the web:"), say("Cerco in rete", "Searching the web")),
            "check_web" => with(say("Provo la pagina", "Trying the page"), say("Provo la pagina", "Trying the page")),
            "observe_app" => say("Osservo l'app", "Watching the app"),
            "use_app" => with(say("Uso l'app:", "Using the app:"), say("Uso l'app", "Using the app")),
            "view_image" => with(say("Guardo", "Looking at"), say("Guardo un'immagine", "Looking at an image")),
            "delegate" => with(say("Un aiuto lavora a:", "A helper works on:"), say("Un aiuto lavora", "A helper is working")),
            "ask_person" => say("Attendo la tua risposta", "Waiting for your answer"),
            other => format!("{} {other}", say("Uso", "Using")),
        }
    };
    let seconds = count(get(tool, "elapsed_ms"), 86_400_000).unwrap_or(0) / 1000;
    let took = if seconds < 60 { format!("{seconds} s") } else { format!("{} min", seconds / 60) };
    Some(format!("{what}… {took}"))
}

/// `n` with its thousands marked by `mark`: 12.000.
fn grouped(n: i64, mark: char) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(mark);
        }
        out.push(c);
    }
    out
}

/// Prompts shorter than this are read in a few seconds: no reading line.
pub const READING_MIN_TOKENS: i64 = 4096;

/// The reading a waiting answer of `auth` may see, or `{}`. The engine's reading names no chat, so
/// another account's never reaches it: a prewarm's goes only to the login that started it, a
/// question's only when it is the one answer waiting (a request of another start stops a prewarm).
pub fn reading_for(reading: &Value, auth: &Value, waiting: usize, started_by: impl Fn(&Value) -> bool) -> Value {
    let mine = if get(reading, "prewarm") == &json!(true) { started_by(auth) } else { waiting == 1 };
    if mine {
        reading.clone()
    } else {
        json!({})
    }
}

/// `reading` (the engine's `/earendel/reading`) on a chat answer still waiting for its first text:
/// the status line says how far the model read. Only one prompt is read at a time per model.
pub fn with_reading(live: &mut Value, reading: &Value) {
    let waiting = matches!(get(live, "phase").as_str(), Some("inoltro" | "attesa")) && get(live, "developer_progress").is_null();
    let (Some(total), Some(done)) = (get(reading, "total").as_i64(), get(reading, "processed").as_i64()) else { return };
    if waiting && total >= READING_MIN_TOKENS && done < total {
        live["reading"] = json!({"processed": done, "total": total});
    }
}

/// An answer queued for a busy model has waited this long at most before the engine queued it
/// (routing and sending; the classifier gives up at once when the model is busy).
pub const QUEUED_AFTER_MS: i64 = 15_000;

/// `reading`'s `queued_ms` (how long each request has waited for a busy slot of the engine) on a chat
/// answer still waiting for its first text: the status line says Arc is finishing other work. The
/// engine identifies a waiting message and the job holding its slot. For older engines,
/// the answer is taken as queued when one wait began within
/// [`QUEUED_AFTER_MS`] of the answer's own start. A job's next turn queued behind a question that
/// is being answered began much later than that question, so the question's line stays as it was.
pub fn with_queue(live: &mut Value, reading: &Value, current_chat: Option<&str>) {
    let waiting = matches!(get(live, "phase").as_str(), Some("instradamento" | "inoltro" | "attesa")) && get(live, "developer_progress").is_null();
    if !waiting {
        return;
    }
    if let (Some(id), Some(rows)) = (live["message_id"].as_str(), reading["waiting"].as_array()) {
        if let Some(row) = rows.iter().find(|r| r["turn"].as_str() == Some(id)) {
            live["queued"] = json!(true);
            if row["reason"] == "job_step" {
                live["queued_job_chat"] = row["chat"].clone();
                if current_chat.is_some_and(|chat| !chat.is_empty() && row["chat"] == chat) {
                    live["queued_in_this_chat"] = json!(true);
                }
            }
        }
        return;
    }
    let Some(elapsed) = get(live, "elapsed_ms").as_i64() else { return };
    let mine = get(reading, "queued_ms").as_array().into_iter().flatten().filter_map(Value::as_i64).any(|age| (-2_000..=QUEUED_AFTER_MS).contains(&(elapsed - age)));
    if mine {
        live["queued"] = json!(true);
    }
}

/// What the engine is reading now; `{}` when nothing (or the engine does not answer in time).
/// Never asked from the unit tests: they must not reach a running engine.
pub(super) async fn engine_reading() -> Value {
    if cfg!(test) {
        return json!({});
    }
    let url = format!("{}/earendel/reading", crate::resident_model::Config::from_env().map(|c| c.ollama_url).unwrap_or_else(|_| earendel_address::url()));
    tokio::task::spawn_blocking(move || {
        let request = crate::resident_model::io::HttpRequest::get(url, 0.5);
        crate::resident_model::io::urlopen(&crate::resident_model::io::Overrides::none(), &request).ok().and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
    })
    .await
    .ok()
    .flatten()
    .unwrap_or_else(|| json!({}))
}

/// `status_targets(now)`: every answer that should show a status line now, or `None` when its line
/// must go (text has arrived, the turn settled, or a project's live view took over the answer).
pub fn status_targets(host: &Host, now: f64) -> Vec<(String, Option<(String, Value, String)>)> {
    status_targets_reading(host, now, &json!({}))
}

/// An answer's status line: its message id, then (chat id, login, line) or `None` to hide it.
type Target = (String, Option<(String, Value, String)>);

/// [`status_targets`] with what the engine is reading now ([`with_reading`]).
pub fn status_targets_reading(host: &Host, now: f64, reading: &Value) -> Vec<Target> {
    let mut targets: Vec<Target> = Vec::new();
    let waiting = host.active_values().iter().filter(|t| matches!(t.get("phase").as_str(), Some("inoltro" | "attesa")) && !t.truthy("shown_chars")).count();
    let mut put = |key: String, target| match targets.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 = target,
        None => targets.push((key, target)),
    };
    let routing = host.routing_items().into_iter().filter_map(|(key, value)| match key {
        super::state::RouteKey::Message(id) => Some((id, value, None)),
        super::state::RouteKey::Object(_) => None,
    });
    let active = host.active_items().into_iter().map(|(id, turn)| {
        let progress = host.services.runtime.progress(&turn, now);
        let data = lock(&turn.data).clone();
        (id, data, progress)
    });
    for (key, turn, progress) in routing.chain(active) {
        let chat_id = get(&turn, "chat_id").as_str().unwrap_or("").to_string();
        let auth = get(&turn, "auth").clone();
        if key.is_empty() || chat_id.is_empty() || !truthy(&auth) {
            continue;
        }
        if truthy(get(&turn, "settled")) || truthy(get(&turn, "shown_chars")) || !get(&turn, "developer_live").is_null() {
            put(key, None);
            continue;
        }
        let mut live = progress_of(&turn, now, progress);
        with_reading(&mut live, &reading_for(reading, &auth, waiting, super::prewarm::started_by));
        live["message_id"] = json!(key);
        with_queue(&mut live, reading, Some(&chat_id));
        let line = status_line(&live);
        put(key, if line.is_empty() { None } else { Some((chat_id, auth, line)) });
    }
    targets
}

/// A turn the engine still holds is not silent (founder, 2026-11-29: a slow model is never cut, only a
/// dead engine is): each active answer the engine reports in progress under its message id (`working`:
/// waiting for a slot or a load, reading or generating) gets its limit again ([`reasoning::engine_holds`]),
/// before and after its first text; one still waiting for its first text also when the engine queues it
/// or reads its prompt, with the attribution of the status line ([`reading_for`], [`with_queue`]), so
/// another chat's reading keeps no unrelated answer alive. `{}` (a dead engine) moves nothing.
pub fn keep_engine_waits(host: &Host, now: f64, reading: &Value) {
    if !truthy(reading) {
        return;
    }
    let working: Vec<&str> = get(reading, "working").as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let waiting = host.active_values().iter().filter(|t| matches!(t.get("phase").as_str(), Some("inoltro" | "attesa")) && !t.truthy("shown_chars")).count();
    for (id, turn) in host.active_items() {
        let progress = host.services.runtime.progress(&turn, now);
        let mut data = lock(&turn.data);
        if truthy(get(&data, "settled")) {
            continue;
        }
        let mut live = progress_of(&data, now, progress);
        if !get(&live, "developer_progress").is_null() {
            continue;
        }
        let held = working.contains(&id.as_str());
        let waits = matches!(get(&live, "phase").as_str(), Some("inoltro" | "attesa"));
        if !held && !waits {
            continue;
        }
        live["message_id"] = json!(id);
        with_queue(&mut live, reading, get(&data, "chat_id").as_str());
        let mine = if waits { reading_for(reading, get(&data, "auth"), waiting, super::prewarm::started_by) } else { json!({}) };
        earendel_core::reasoning::engine_holds(&mut data, &mine, get(&live, "queued") == &json!(true), held, now);
    }
}

async fn post_status(host: &Host, chat_id: &str, message_id: &str, auth: &Value, data: Value) {
    let mut headers = auth.as_object().cloned().unwrap_or_default();
    headers.insert("content-type".into(), json!("application/json"));
    let path = format!("/api/v1/chats/{}/messages/{}/event", web::quote(chat_id), web::quote(message_id));
    let body = dumps(&json!({"type": "status", "data": data}));
    let _ = host.exchange("POST", &path, &headers, Some(&body), 3.0).await;
}

/// `status_tick(now)`: once a second, post a line only when it changed and hide it once it is
/// no longer wanted. A status event sits above the answer's text, so a late one never replaces it.
pub async fn status_tick(host: &Host, shown: &mut Vec<(String, (String, Value, String))>, now: f64) {
    // Asked while some chat answer is open: its status line, and whether the engine still works on it.
    let open = host.active_values().iter().any(|t| !t.truthy("settled") && t.get("kind").as_str() != Some("developer"));
    let reading = if open || !host.routing_values().is_empty() { engine_reading().await } else { json!({}) };
    keep_engine_waits(host, now, &reading);
    let targets = status_targets_reading(host, now, &reading);
    let wanted = |id: &str| targets.iter().find(|(k, _)| k == id).and_then(|(_, t)| t.clone());
    let gone: Vec<(String, (String, Value, String))> = shown.iter().filter(|(id, _)| wanted(id).is_none()).cloned().collect();
    for (id, (chat_id, auth, _)) in gone {
        shown.retain(|(k, _)| *k != id);
        post_status(host, &chat_id, &id, &auth, json!({"description": "", "done": true, "hidden": true})).await;
    }
    for (id, target) in &targets {
        let Some(target) = target else { continue };
        let previous = shown.iter().find(|(k, _)| k == id).map(|(_, t)| t.2.clone());
        if previous.as_deref() != Some(target.2.as_str()) {
            match shown.iter_mut().find(|(k, _)| k == id) {
                Some(slot) => slot.1 = target.clone(),
                None => shown.push((id.clone(), target.clone())),
            }
            post_status(host, &target.0, id, &target.1, json!({"description": target.2, "done": false})).await;
        }
    }
}

pub fn health_payload(host: &Host, upstream_ok: bool) -> (i64, Value) {
    let now = monotonic();
    let notice = {
        let last = lock(&host.last);
        if !last.notice.is_empty() && now - last.at < 45.0 {
            last.notice.clone()
        } else {
            String::new()
        }
    };
    let mut turns: Vec<Value> = host.routing_values().iter().map(|r| progress_of(r, now, None)).collect();
    for turn in host.active_values() {
        let progress = host.services.runtime.progress(&turn, now);
        let data = lock(&turn.data).clone();
        turns.push(progress_of(&data, now, progress));
    }
    (
        if upstream_ok { 200 } else { 503 },
        json!({
            "steps": host.step_ceiling,
            "upstream": upstream_ok,
            "version": MODULE_VERSION,
            "revision": host.revision,
            "diagnostics_storage_errors": host.diagnostics.errors(),
            "turns": turns,
            "notice": notice,
        }),
    )
}

/// `GET /earendel/jobs`: developer jobs that ended since the module started, oldest first.
pub fn finished_jobs(host: &Host) -> Value {
    let last = lock(&host.last);
    let jobs: Vec<Value> = last.jobs.iter().map(|j| json!({"seq": j.seq, "chat_id": j.chat_id, "result": j.result})).collect();
    json!({"finished": jobs})
}

/// `finished_jobs` without the jobs of chats this caller cannot open (another account's chats).
pub async fn visible_jobs(host: &Host, auth: &Headers) -> Res<Value> {
    let listed = finished_jobs(host);
    let mut seen: Vec<(String, bool)> = Vec::new();
    let mut visible = Vec::new();
    for job in listed["finished"].as_array().cloned().unwrap_or_default() {
        let chat = job["chat_id"].as_str().unwrap_or("").to_string();
        let shown = match seen.iter().find(|(c, _)| *c == chat) {
            Some((_, shown)) => *shown,
            None => {
                let path = format!("/api/v1/chats/{}", web::quote(&chat));
                let shown = !chat.is_empty() && host.exchange("GET", &path, auth, None, 3.0).await?.status == 200;
                seen.push((chat, shown));
                shown
            }
        };
        if shown {
            visible.push(job);
        }
    }
    Ok(json!({"finished": visible}))
}

fn text(v: &Value) -> String {
    String::from_utf8(dumps(v)).unwrap_or_default()
}

/// The chat's session search (session_search.rs): Open WebUI on this Mac, with its local key; the
/// connection's headers name who asks and from which chat.
async fn session_search_mcp(method: &str, headers: &Headers, reader: &mut OwnedReadHalf, rest: Vec<u8>, writer: &Writer) -> Res<()> {
    use crate::session_search as ss;
    let caller = native_caller(headers);
    let given = caller.authorization.strip_prefix("Bearer ").unwrap_or("").trim().to_string();
    let key_ok = ss::local_key().is_some_and(|k| k.len() == given.len() && k.bytes().zip(given.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0);
    if crate::web_search::refusal(&caller).is_some() || !key_ok {
        return writer.write(&reply_json(401, "{}")).await;
    }
    let body = if method == "POST" { read_body(reader, headers, rest).await? } else { Vec::new() };
    let (method, user, chat) = (
        method.to_string(),
        ss::id_of(header(headers, "x-earendel-user")).map(str::to_string),
        ss::id_of(header(headers, "x-earendel-chat")).map(str::to_string),
    );
    let (code, body) = tokio::task::spawn_blocking(move || ss::mcp(&ss::Sources::from_env(), &method, &body, user.as_deref(), chat.as_deref()))
        .await
        .map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
    writer.write(&super::http::reply(i64::from(code), body.as_bytes(), "application/json")).await
}

/// The connectors' routes (connectors/routes.rs). Each caller has its own door:
/// - the OAuth callback: the person's browser, recognised only by the `state` the host issued;
/// - the chat's MCP endpoint: Open WebUI on this Mac, with the local connectors key;
/// - everything else: the native app (local Host, no browser origin, a valid Bearer login).
#[allow(clippy::too_many_arguments)]
async fn connectors(host: &Arc<Host>, method: &str, route: &str, path: &str, headers: &Headers, reader: &mut OwnedReadHalf, rest: Vec<u8>, writer: &Writer) -> Res<()> {
    use crate::connectors::{self as c, routes};
    let caller = native_caller(headers);
    let blocking = |f: Box<dyn FnOnce() -> routes::Reply + Send>| async move {
        tokio::task::spawn_blocking(f).await.map_err(|e| Fail::new("RuntimeError", e.to_string()))
    };
    let answer = if route == c::CALLBACK_PATH {
        if method != "GET" {
            routes::Reply { code: 405, content_type: "application/json", body: "{}".into() }
        } else {
            let query = web::urlparse(path)?.query;
            let pairs: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes()).into_owned().collect();
            blocking(Box::new(move || routes::callback(c::shared(), &pairs))).await?
        }
    } else if route == c::MCP_PATH {
        let given = caller.authorization.strip_prefix("Bearer ").unwrap_or("").trim().to_string();
        let key_ok = c::local_key().is_some_and(|k| k.len() == given.len() && k.bytes().zip(given.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0);
        if crate::web_search::refusal(&caller).is_some() || !key_ok {
            routes::Reply { code: 401, content_type: "application/json", body: "{}".into() }
        } else {
            let body = if method == "POST" { read_body(reader, headers, rest).await? } else { Vec::new() };
            let method = method.to_string();
            let chat = routes::chat_of(header(headers, "x-earendel-chat")).map(str::to_string);
            blocking(Box::new(move || routes::mcp(c::shared(), &method, &body, chat.as_deref()))).await?
        }
    } else if let Err(refused) = super::identity::person(host, headers).await? {
        routes::Reply { code: 403, content_type: "application/json", body: refused.body() }
    } else {
        let body = if method == "POST" { read_body(reader, headers, rest).await? } else { Vec::new() };
        let (method, route) = (method.to_string(), route.to_string());
        blocking(Box::new(move || routes::app(c::shared(), &method, &route, &body))).await?
    };
    writer.write(&super::http::reply(i64::from(answer.code), answer.body.as_bytes(), answer.content_type)).await
}

/// `re.fullmatch(r"[0-9a-fA-F-]{36}", value)`
fn window_ok(value: &str) -> bool {
    value.chars().count() == 36 && value.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// A valid caller (identity.rs): the chat's session or an Open WebUI login; no page refusal here.
async fn authenticated(host: &Host, headers: &Headers) -> Res<bool> {
    Ok(super::identity::caller(host, headers).await?.is_some())
}

/// The caller of a native route (identity.rs), or `None` with the refusal already written: a web
/// page without the chat's session, or no valid login.
async fn who(host: &Host, headers: &Headers, writer: &Writer) -> Res<Option<super::identity::Person>> {
    match super::identity::person(host, headers).await? {
        Ok(person) => Ok(Some(person)),
        Err(refused) => {
            writer.write(&reply_json(403, &refused.body())).await?;
            Ok(None)
        }
    }
}

/// The Open WebUI user id of this login (an Open WebUI chat's own turn); `None` when not valid.
async fn caller(host: &Host, auth: &Headers) -> Res<Option<String>> {
    Ok(super::identity::open_webui_login(host, auth).await?.map(|p| p.id))
}

/// The chats of `window` where a project job of `user` is running, in the order they started.
async fn running_jobs(host: &Host, window: &str, user: &str) -> Res<Value> {
    let mut known: Vec<(Value, bool)> = Vec::new();
    let mut chats: Vec<String> = Vec::new();
    let mut jobs = Vec::new();
    for turn in host.active_values().into_iter().filter(|t| t.get("window_id") == json!(window) && t.truthy("developer_contract")) {
        let chat = turn.str("chat_id");
        if chat.is_empty() {
            continue;
        }
        let auth = turn.get("auth");
        let mine = match known.iter().find(|(a, _)| *a == auth) {
            Some((_, mine)) => *mine,
            None => {
                let mine = caller(host, &turn.auth()).await?.as_deref() == Some(user);
                known.push((auth, mine));
                mine
            }
        };
        if mine {
            if let Some(task) = turn.provider_tasks().into_iter().find(|task| task.starts_with("earendel-project-")) {
                jobs.push(json!({"chat": chat, "message": turn.str("message_id"), "task": task}));
            }
            if !chats.contains(&chat) { chats.push(chat); }
        }
    }
    Ok(json!({"chats": chats, "jobs": jobs}))
}

/// Whether every running turn of `window` belongs to `user`: a window's work is stopped only by
/// the account that started it.
async fn window_belongs_to(host: &Host, window: &str, user: &str) -> Res<bool> {
    let mut known: Vec<(Value, bool)> = Vec::new();
    for turn in host.active_values().into_iter().filter(|t| t.get("window_id") == json!(window)) {
        let auth = turn.get("auth");
        let mine = match known.iter().find(|(a, _)| *a == auth) {
            Some((_, mine)) => *mine,
            None => {
                let mine = caller(host, &turn.auth()).await?.as_deref() == Some(user);
                known.push((auth, mine));
                mine
            }
        };
        if !mine {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The local person and the chat's session headers, for the gateway (N12.25): only on a host the
/// shell started with its key. A host with no key (the 0.5.x Swift app) keeps waiting for the app's
/// Open WebUI login, as before.
fn local_person() -> Option<(String, serde_json::Map<String, Value>)> {
    crate::shell_key::key()?;
    let chat = crate::chat_v1::service()?;
    let mut session = serde_json::Map::new();
    session.insert("authorization".into(), json!(format!("Bearer {}", chat.token())));
    Some((super::identity::local_id(), session))
}

/// The answer to an allowed origin's preflight on the host's own routes: the headers a page sets,
/// never the shell's confirmation key (only the shell itself sends it, with no origin).
fn preflight(origin: &str) -> String {
    format!(
        "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: {origin}\r\nVary: Origin\r\n\
         Access-Control-Allow-Methods: GET, POST, PUT, PATCH, DELETE, OPTIONS\r\n\
         Access-Control-Allow-Headers: Authorization, Content-Type, Last-Event-ID, X-Earendel-Window, X-Earendel-Chat, X-Earendel-Project, X-Earendel-Thinking, X-Earendel-Stop-Response\r\n\
         Access-Control-Max-Age: 600\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

/// One request on one connection (always closed afterwards).
pub async fn handle(host: &Arc<Host>, reader: &Reader, writer: &Writer) {
    if let Err(error) = route(host, reader, writer).await {
        host.record(&step_line(0, error.name()));
        let _ = writer.write(&reply_json(502, &text(&json!({"detail": crate::language::tr("Il modulo non ha raggiunto la chat.")})))).await;
    }
}

async fn route(host: &Arc<Host>, shared: &Reader, writer: &Writer) -> Res<()> {
    let mut guard = shared.lock().await;
    let reader: &mut OwnedReadHalf = &mut guard;
    let (head, rest) = read_head(reader).await?;
    if head.is_empty() {
        return Ok(());
    }
    let head_text = head.text()?.to_string();
    let (method, path) = request_target(&head_text)?;
    let headers = header_map(&head_text);
    let route = web::path_of(&path)?;
    if earendel_chat::api::is_chat(&route) {
        // Earendel's own chat: its session token is the only gate (chat protocol §2).
        return crate::chat_v1::serve(&method, &path, &headers, reader, rest, writer).await;
    }
    // The shell's web view (`tauri://localhost`) calls the host's own routes across origins with
    // the chat's bearer: its preflight is answered here, and every reply names its origin.
    let chat_origin = if route.starts_with("/earendel/") { super::identity::chat_origin(&headers) } else { None };
    if let Some(origin) = &chat_origin {
        if method == "OPTIONS" {
            writer.write(preflight(origin).as_bytes()).await?;
            return Ok(());
        }
        writer.allow_origin(origin);
    }
    if route.starts_with("/earendel/diagnostics/") || route == "/earendel/preview/pdf" || route == crate::cloud_gate::HISTORY {
        // Only the native chat session, never an Open WebUI login or an external client.
        if !super::identity::chat_session(&headers) {
            writer.write(&reply_json(403, "{}")).await?;
            return Ok(());
        }
        let body = if method == "POST" { read_body(reader, &headers, rest).await? } else { Vec::new() };
        let (code, value) = tokio::task::spawn_blocking(move || {
            if route == crate::cloud_gate::HISTORY {
                crate::cloud_gate::history(&crate::cloud_gate::support_dir(), &method)
            } else if route == "/earendel/preview/pdf" {
                crate::chat_v1::pdf_preview::answer(&method, &body)
            } else {
                crate::chat_v1::diagnostics::answer(&method, &route, &body)
            }
        })
            .await.map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
        writer.write(&reply_json(code, &text(&value))).await?;
        return Ok(());
    }
    if route == "/earendel/clients" || route.starts_with("/earendel/clients/") {
        // External clients (MCP, ACP): their tokens, approved by the signed-in person.
        use crate::external::{clients, epoch, registry};
        let body = if method == "POST" { read_body(reader, &headers, rest).await? } else { Vec::new() };
        let origin = headers.get("origin").and_then(Value::as_str);
        // Approving or revoking is the native app's alone: no page, not even one of this Mac
        // (a project preview carries the chat's cookie), may do it.
        let from_page = origin.is_some() || !header(&headers, "sec-fetch-site").is_empty();
        // Pairing too: only a native client asks for a token, never a web page.
        let managing = matches!(route.as_str(), "/earendel/clients/approve" | "/earendel/clients/revoke" | "/earendel/clients/request");
        let (code, value) = if !(crate::external::mcp_http::origin_ok(origin) || chat_origin.is_some()) || (managing && from_page) {
            (403, json!({"reason": "origin"}))
        } else if route == "/earendel/clients/self" {
            match clients::client_token(header(&headers, "authorization")) {
                Some(token) => clients::self_state(registry(), token, local_person().as_ref().map(|(id, _)| id.as_str()), epoch()),
                None => (401, json!({"state": "unknown"})),
            }
        } else if let Some(key) = crate::shell_key::key().filter(|_| !header(&headers, crate::shell_key::HEADER).is_empty()) {
            // N12.25: the Tauri shell, with its key and never from a page, approves and revokes
            // the local person's clients with no Open WebUI login.
            if crate::shell_key::from_shell(&key, Some(header(&headers, crate::shell_key::HEADER)), origin, Some(header(&headers, "sec-fetch-site"))) {
                clients::answer_local(registry(), &method, &route, &body, &super::identity::local_id(), epoch())
            } else {
                (403, json!({"reason": "shell_key"}))
            }
        } else if method == "GET" && route == "/earendel/clients" && super::identity::chat_session(&headers) {
            // The new chat's Settings list the local person's clients; approving and revoking are
            // the native app's (its Open WebUI login, or the shell's key), never a page's.
            (200, registry().list(&super::identity::local_id()))
        } else {
            let auth = auth_from(&headers);
            let user = if route == "/earendel/clients/request" { None } else { super::identity::open_webui_login(host, &auth).await?.map(|p| p.id) };
            clients::answer(registry(), &method, &route, &body, user.as_deref().map(|u| (u, &auth)), epoch())
        };
        writer.write(&reply_json(code as i64, &text(&value))).await?;
        return Ok(());
    }
    // A client token never reaches Open WebUI: the gateway swaps it for the app's login of the
    // person who approved the client, on the routes clients may use, or refuses the request. A
    // client the shell approved for the local person reaches the host's own routes with the chat's
    // session (in this process only).
    let headers = match crate::external::clients::client_token(header(&headers, "authorization")).map(str::to_string) {
        None => headers,
        // A tunnel forwards the raw head, token included: clients get no upgrades.
        Some(_) if is_upgrade(&headers) => {
            writer.write(&reply_json(403, &text(&json!({"reason": "route_not_allowed"})))).await?;
            return Ok(());
        }
        Some(token) => match crate::external::clients::gate(crate::external::registry(), &token, &method, &route, &headers, local_person().as_ref().map(|(id, h)| (id.as_str(), h)), crate::external::epoch()) {
            crate::external::clients::Gate::Forward(forwarded) => forwarded,
            crate::external::clients::Gate::Refuse(code, value) => {
                writer.write(&reply_json(code as i64, &text(&value))).await?;
                return Ok(());
            }
        },
    };
    if route.starts_with("/earendel/projects") {
        drop(guard);
        let io = ControlIo { reader: shared.clone(), writer: writer.clone(), method, route, headers, rest };
        return host.services.sessions.handle_control(host, io).await;
    }
    let request = RoutedRequest { host, reader, writer, method, route, path, headers, rest };
    request.dispatch(&head_text).await
}

/// A request whose client credentials have already been checked. The selected handler
/// owns the buffered body prefix and reads the remainder at most once.
struct RoutedRequest<'a> {
    host: &'a Arc<Host>,
    reader: &'a mut OwnedReadHalf,
    writer: &'a Writer,
    method: String,
    route: String,
    path: String,
    headers: Headers,
    rest: Vec<u8>,
}

use super::identity::native_caller;

impl RoutedRequest<'_> {
    async fn dispatch(self, head_text: &str) -> Res<()> {
        match (self.method.as_str(), self.route.as_str()) {
            (_, super::project_turn::ROUTE) => self.project_turn().await,
            (_, crate::cloud_projects::ROUTE) => self.project_cloud().await,
            (_, route) if route.starts_with("/earendel/routines") => self.routines().await,
            (_, crate::tables_route::ROUTE) => self.attachment(crate::tables_route::answer).await,
            (_, crate::media_route::ROUTE) => self.attachment(crate::media_route::answer).await,
            (_, route) if route.starts_with("/earendel/web/") => self.web_search().await,
            ("GET", "/earendel/chat-files") => self.chat_files().await,
            (_, crate::session_search::MCP_PATH) => self.session_search().await,
            (_, crate::connectors::ROUTE | crate::connectors::MCP_PATH) => self.connectors().await,
            (_, route) if route.starts_with("/earendel/connectors/") => self.connectors().await,
            (_, route) if route == crate::person_questions::ROUTE || route.starts_with("/earendel/questions/") => self.questions().await,
            (_, route) if route == crate::command_approval::ROUTE || route.starts_with("/earendel/commands/") => self.commands().await,
            (_, route) if route == "/earendel/capabilities" || route.starts_with("/earendel/capabilities/") => self.capabilities().await,
            (_, route) if crate::cloud_gate::is_route(route) => self.cloud_settings().await,
            ("GET" | "POST", route) if crate::learned_skills::is_route(route) => self.learned_skills().await,
            ("GET" | "DELETE", route) if crate::lessons::is_route(route) => self.lessons().await,
            ("GET", "/earendel/memory/chat-capability") => self.chat_memory_capability().await,
            (_, route) if route == crate::personal_memory::ROUTE || route.starts_with("/earendel/memory/") => self.memory().await,
            ("GET", route) if ENGINE_READS.contains(&route) => self.engine_read().await,
            ("GET", "/earendel/models/heavy") => self.heavy_model().await,
            ("GET", "/earendel/jobs") => self.jobs().await,
            (_, route) if super::artifacts::is_route(route) => self.artifacts().await,
            ("GET", crate::session_search::SIDEBAR_PATH) => self.sidebar().await,
            (_, route) if super::workspace::is_workspace_route(route) => self.workspace().await,
            ("GET", "/earendel/running") => self.running().await,
            (_, route) if route.starts_with("/earendel/verification") => self.verification().await,
            ("POST", "/earendel/stop") => self.stop().await,
            ("GET", MODULE_PATH) => self.health().await,
            _ => self.upstream(head_text).await,
        }
    }

    async fn project_turn(self) -> Res<()> {
        let Self { host, reader, writer, method, headers, rest, .. } = self;
        let body = if method == "POST" { read_body(reader, &headers, rest).await? } else { Vec::new() };
        let (code, value) = super::project_turn::answer(host, &method, &headers, &body).await?;
        writer.write(&reply_json(code, &text(&value))).await
    }

    async fn project_cloud(self) -> Res<()> {
        let Self { host, reader, writer, method, headers, rest, .. } = self;
        // Progetti › «Consenti il cloud»: the signed-in owner, from the app only (as the routines).
        let body = if method == "POST" { read_body(reader, &headers, rest).await? } else { Vec::new() };
        let answer = crate::routines::http::project_cloud(host, &method, &headers, &body).await?;
        writer.write(&answer).await?;
        Ok(())
    }

    async fn routines(self) -> Res<()> {
        let Self { host, reader, writer, method, route, headers, rest, .. } = self;
        let body = if method == "POST" { read_body(reader, &headers, rest).await? } else { Vec::new() };
        let answer = crate::routines::http::answer(host, &method, &route, &headers, &body).await?;
        writer.write(&answer).await?;
        Ok(())
    }

    async fn attachment(self, answer: fn(&str, &[u8], &crate::web_search::Caller, Option<&str>, &std::path::Path) -> (i64, String)) -> Res<()> {
        let Self { reader, writer, method, headers, rest, .. } = self;
        let caller = native_caller(&headers);
        let body = if method == "POST" { read_body(reader, &headers, rest).await? } else { Vec::new() };
        let (code, payload) = tokio::task::spawn_blocking(move || {
            answer(&method, &body, &caller, crate::web_search::local_key(), &crate::tables_route::uploads())
        }).await.map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
        writer.write(&reply_json(code, &payload)).await
    }

    async fn web_search(self) -> Res<()> {
        let Self { reader, writer, method, route, path, headers, rest, .. } = self;
        let query = web::urlparse(&path)?.query;
        let caller = native_caller(&headers);
        let body = if method == "POST" { read_body(reader, &headers, rest).await? } else { Vec::new() };
        let (method, route) = (method.to_string(), route.to_string());
        let answer = tokio::task::spawn_blocking(move || {
            crate::web_search::answer(crate::web_search::shared(), &method, &route, &query, &body, &caller, crate::web_search::local_key())
        })
        .await
        .map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
        if let Some(line) = answer.log {
            // The host's log (stderr), not the diagnostics store, which keeps no free text.
            eprintln!("[earendel-host] {line}");
        }
        writer.write(&reply_json(answer.code, &answer.body)).await?;
        Ok(())
    }

    async fn chat_memory_capability(self) -> Res<()> {
        let Self { host, writer, path, headers, .. } = self;
        let query = web::urlparse(&path)?.query;
        if query.is_empty() {
            return writer.write(&reply_json(200, r#"{"per_chat":true}"#)).await;
        }
        let chat = web::parse_qs_get(&query, "chat").and_then(|values| values.into_iter().next()).unwrap_or_default();
        if !super::workspace::chat_id_ok(&chat) {
            return writer.write(&reply_json(400, r#"{"reason":"invalid_chat"}"#)).await;
        }
        let Some(user) = caller(host, &auth_from(&headers)).await? else {
            return writer.write(&reply_json(401, "{}")).await;
        };
        let profile = crate::personal_memory::path_for_user(&user);
        let enabled = crate::personal_memory::chat_enabled(&profile, &chat);
        writer.write(&reply_json(200, &text(&json!({"per_chat": true, "enabled": enabled})))).await
    }

    async fn chat_files(self) -> Res<()> {
        let Self { host, writer, path, headers, .. } = self;
        // The composer's "@" picker (at_references): the files of the project the host reads for
        // this chat, by the rule the turn uses (completion::delivered_root). The native app only.
        let request = native_caller(&headers);
        if let Some(reason) = crate::capabilities::refusal(&request) {
            writer.write(&reply_json(403, &text(&json!({"reason": reason})))).await?;
            return Ok(());
        }
        let query = web::urlparse(&path)?.query;
        let chat = web::parse_qs_get(&query, "chat").and_then(|v| v.into_iter().next()).unwrap_or_default();
        if !window_ok(&chat) {
            writer.write(&reply_json(400, &text(&json!({"reason": "chat_required"})))).await?;
            return Ok(());
        }
        if !authenticated(host, &headers).await? {
            writer.write(&reply_json(403, "{}")).await?;
            return Ok(());
        }
        let value = super::completion::chat_files(host, &chat, &auth_from(&headers)).await?;
        writer.write(&reply_json(200, &text(&value))).await?;
        Ok(())
    }

    async fn session_search(self) -> Res<()> {
        let Self { reader, writer, method, headers, rest, .. } = self;
        session_search_mcp(&method, &headers, reader, rest, writer).await
    }

    async fn connectors(self) -> Res<()> {
        let Self { host, reader, writer, method, route, path, headers, rest } = self;
        connectors(host, &method, &route, &path, &headers, reader, rest, writer).await
    }

    async fn questions(self) -> Res<()> {
        let Self { host, reader, writer, method, route, headers, rest, .. } = self;
        // A job's question to the person (ask_person): the same guard as the command approvals.
        let body = if method == "POST" { read_body(reader, &headers, rest).await? } else { Vec::new() };
        if who(host, &headers, writer).await?.is_none() {
            return Ok(());
        }
        let (code, value) = crate::person_questions::shared().answer_route(&method, &route, &body);
        writer.write(&reply_json(code, &text(&value))).await?;
        Ok(())
    }

    async fn commands(self) -> Res<()> {
        let Self { host, reader, writer, method, route, headers, rest, .. } = self;
        // Impostazioni › Sicurezza: the app lists and answers Arc's commands waiting for a yes,
        // with Capacità's refusal (no web page) and the signed-in person only.
        let body = if method == "POST" { read_body(reader, &headers, rest).await? } else { Vec::new() };
        if who(host, &headers, writer).await?.is_none() {
            return Ok(());
        }
        let (code, value) = crate::command_approval::shared().answer(&method, &route, &body);
        writer.write(&reply_json(code, &text(&value))).await?;
        Ok(())
    }

    async fn capabilities(self) -> Res<()> {
        let Self { host, reader, writer, method, route, headers, rest, .. } = self;
        // The native app's Capacità page (capabilities.rs): the signed-in person only.
        let body = if method == "POST" { read_body(reader, &headers, rest).await? } else { Vec::new() };
        if who(host, &headers, writer).await?.is_none() {
            return Ok(());
        }
        let (method, route) = (method.to_string(), route.to_string());
        let (code, value) = tokio::task::spawn_blocking(move || crate::capabilities::answer(&crate::capabilities::this_mac(), &method, &route, &body))
            .await
            .map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
        writer.write(&reply_json(code, &text(&value))).await?;
        Ok(())
    }

    async fn cloud_settings(self) -> Res<()> {
        let Self { host, reader, writer, method, route, headers, rest, .. } = self;
        // Impostazioni → Modelli cloud and the status bar's model choice: the signed-in person,
        // from the app (no web page: the same refusal as Capacità).
        let body = if method == "POST" { read_body(reader, &headers, rest).await? } else { Vec::new() };
        let auth = auth_from(&headers);
        let Some(person) = who(host, &headers, writer).await? else { return Ok(()) };
        let user = person.id.clone();
        // A chat's choice is saved only for a chat Open WebUI shows this caller.
        if method == "POST" && route == crate::cloud_gate::CHAT {
            let id = view::loads_bytes(&body).ok().and_then(|v| v.get("chat_id").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
            if id != crate::cloud_gate::NEW_CHAT {
                // The chat's own conversation for the local person, Open WebUI's chat for its login.
                let visible = crate::cloud_gate::chat_id_ok(&id)
                    && if person.chat {
                        crate::chat_v1::service().is_some_and(|chat| chat.store().read(|c| earendel_chat::store::get_conversation(c, &id)).is_ok())
                    } else {
                        host.exchange("GET", &format!("/api/v1/chats/{}", web::quote(&id)), &auth, None, 3.0).await?.status == 200
                    };
                if !visible {
                    writer.write(&reply_json(404, &text(&json!({"reason": "chat_not_found"})))).await?;
                    return Ok(());
                }
            }
        }
        // Keys, models, downloads and removals change the engine for everyone: Open WebUI's admin only.
        if crate::cloud_gate::admin_only(&method, &route) && !person.admin {
            writer.write(&reply_json(403, &text(&json!({"reason": "admin_required"})))).await?;
            return Ok(());
        }
        let account = crate::cloud_gate::account_key(&user);
        let (method, route) = (method.to_string(), route.to_string());
        let changed = method == "POST" && (route == crate::cloud_gate::CONFIG || route == crate::cloud_gate::KEY);
        let (code, value) = tokio::task::spawn_blocking(move || crate::cloud_gate::answer(&account, &method, &route, &body))
            .await
            .map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
        // After a change the chat's selector follows at once, with the person's own login (final26:
        // the models chosen after «Collega» appear without a restart). A failure leaves the change saved.
        if changed && code == 200 {
            sync_selector(host, &auth, &value).await;
        }
        writer.write(&reply_json(code, &text(&value))).await?;
        Ok(())
    }

    async fn learned_skills(self) -> Res<()> {
        let Self { host, writer, method, route, headers, .. } = self;
        // Memoria › Cosa ho imparato: the skills Arc learned on this Mac (learned_skills.rs).
        let Some(person) = who(host, &headers, writer).await? else { return Ok(()) };
        if !person.chat && crate::learned_skills::requires_chat(&route) {
            writer.write(&reply_json(403, "{}")).await?;
            return Ok(());
        }
        let (method, route, scripts) = (method.to_string(), route.to_string(), host.scripts.clone());
        let (code, value) = tokio::task::spawn_blocking(move || crate::learned_skills::answer(&crate::developer_runtime::learn::native::ctx(&scripts), &method, &route))
            .await
            .map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
        writer.write(&reply_json(code, &text(&value))).await?;
        Ok(())
    }

    async fn lessons(self) -> Res<()> {
        let Self { host, writer, method, route, headers, .. } = self;
        // Memoria › Cosa ho imparato (lessons.rs): the signed-in person's own lessons and recipes.
        let Some(person) = who(host, &headers, writer).await? else { return Ok(()) };
        let user = person.id;
        let (method, route) = (method.to_string(), route.to_string());
        let (code, value) = tokio::task::spawn_blocking(move || crate::lessons::page_answer(&crate::lessons::path_for_user(&user), &method, &route))
            .await
            .map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
        writer.write(&reply_json(code, &text(&value))).await?;
        Ok(())
    }

    async fn memory(self) -> Res<()> {
        let Self { host, reader, writer, method, route, headers, rest, .. } = self;
        // The native app's Memoria page (personal_memory.rs): the signed-in person only, as Capacità.
        let body = if method == "POST" { read_body(reader, &headers, rest).await? } else { Vec::new() };
        // Each person's own profile: the user Open WebUI says this login is.
        let Some(person) = who(host, &headers, writer).await? else { return Ok(()) };
        let user = person.id;
        let (method, route) = (method.to_string(), route.to_string());
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        if route == crate::personal_memory::INSTRUCTIONS_ROUTE {
            let _ = user;
            let file = crate::cloud_gate::support_dir().join("ARC.md");
            let (code, value) = tokio::task::spawn_blocking(move || crate::personal_memory::instructions_answer(&file, &method, &body))
                .await
                .map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
            writer.write(&reply_json(code.into(), &text(&value))).await?;
            return Ok(());
        }
        let (code, value) = tokio::task::spawn_blocking(move || crate::personal_memory::answer(&crate::personal_memory::path_for_user(&user), &method, &route, &body, now))
            .await
            .map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
        writer.write(&reply_json(code, &text(&value))).await?;
        Ok(())
    }

    async fn engine_read(self) -> Res<()> {
        let Self { host, writer, path, headers, .. } = self;
        // Impostazioni › Fornitori › Arc: the engine's «Questo Mac» and its catalog, for the person signed in.
        // The chat page: each model's levels of reasoning and the level each answer ran at (2026-11-29).
        if !authenticated(host, &headers).await? {
            writer.write(&reply_json(403, "{}")).await?;
            return Ok(());
        }
        // The query goes as it came (search words, a repository), only for these read-only routes.
        let url = format!("{}{}", crate::resident_model::Config::from_env().map(|c| c.ollama_url).unwrap_or_else(|_| earendel_address::url()), path);
        let value = tokio::task::spawn_blocking(move || {
            let request = crate::resident_model::io::HttpRequest::get(url, 25.0);
            crate::resident_model::io::urlopen(&crate::resident_model::io::Overrides::none(), &request).ok()
                .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
        }).await.map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
        match value {
            Some(v) => writer.write(&reply_json(200, &text(&v))).await?,
            None => writer.write(&reply_json(502, &text(&json!({"reason": "engine_unavailable"})))).await?,
        }
        Ok(())
    }

    async fn heavy_model(self) -> Res<()> {
        let Self { host, writer, path, headers, .. } = self;
        if !authenticated(host, &headers).await? {
            writer.write(&reply_json(403, "{}")).await?;
        } else {
            let query = web::urlparse(&path)?.query;
            let details = web::parse_qs_get(&query, "details") == Some(vec!["1".to_string()]);
            let host2 = host.clone();
            let value = tokio::task::spawn_blocking(move || host2.services.heavy.status(details)).await.map_err(|e| Fail::new("RuntimeError", e.to_string()))??;
            writer.write(&reply_json(200, &text(&value))).await?;
        }
        Ok(())
    }

    async fn jobs(self) -> Res<()> {
        let Self { host, writer, headers, .. } = self;
        // The native app's notification: only jobs whose chat Open WebUI shows this caller. Its
        // poll also keeps the login of approved external clients bound after a host restart.
        // A valid login lists, as before; only a login with a known user id rebinds clients.
        let ex = host.exchange("GET", "/api/v1/auths/", &auth_from(&headers), None, 3.0).await?;
        let user = view::loads_bytes(&ex.payload).ok().and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_string));
        if let Some(user) = user.filter(|id| ex.status == 200 && !id.is_empty()) {
            crate::external::registry().refresh(&user, auth_from(&headers));
        }
        if ex.status != 200 {
            writer.write(&reply_json(403, "{}")).await?;
        } else {
            let listed = visible_jobs(host, &auth_from(&headers)).await?;
            writer.write(&reply_json(200, &text(&listed))).await?;
        }
        Ok(())
    }

    async fn artifacts(self) -> Res<()> {
        let Self { host, writer, method, route, headers, .. } = self;
        super::artifacts::handle(host, &method, &route, &headers, writer).await
    }

    async fn sidebar(self) -> Res<()> {
        let Self { host, writer, path, headers, .. } = self;
        // The sidebar's search (session_search.rs): the native app, for the signed-in person.
        let user = match super::identity::person(host, &headers).await? {
            Ok(person) => person.id,
            Err(super::identity::Refused::Page(reason)) => {
                writer.write(&reply_json(403, &text(&json!({"reason": reason})))).await?;
                return Ok(());
            }
            Err(super::identity::Refused::Login) => {
                writer.write(&reply_json(403, &text(&json!({"reason": "authentication_required"})))).await?;
                return Ok(());
            }
        };
        let query = web::urlparse(&path)?.query;
        let q = web::parse_qs_get(&query, "q").and_then(|v| v.into_iter().next()).unwrap_or_default();
        let found = tokio::task::spawn_blocking(move || crate::session_search::sidebar(&crate::session_search::Sources::from_env(), &user, &q))
            .await
            .map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
        match found {
            Ok(value) => writer.write(&reply_json(200, &text(&value))).await?,
            Err(error) => {
                eprintln!("[earendel-host] session search: {error}");
                writer.write(&reply_json(500, &text(&json!({"reason": "search_failed"})))).await?;
            }
        }
        Ok(())
    }

    async fn workspace(self) -> Res<()> {
        let Self { host, writer, method, route, headers, .. } = self;
        super::workspace::handle(host, &method, &route, &headers, writer).await
    }

    async fn running(self) -> Res<()> {
        let Self { host, writer, headers, .. } = self;
        // The window's own Stop: the chats where this window and account have a project job running.
        let window = header(&headers, WINDOW_HEADER).to_string();
        let user = if window_ok(&window) { super::identity::caller(host, &headers).await?.map(|p| p.id) } else { None };
        match user {
            None => writer.write(&reply_json(403, &text(&json!({"reason": "authentication_required"})))).await?,
            Some(user) => {
                let running = running_jobs(host, &window, &user).await?;
                writer.write(&reply_json(200, &text(&running))).await?;
            }
        }
        Ok(())
    }

    async fn verification(self) -> Res<()> {
        let Self { host, reader, writer, method, route, headers, rest, .. } = self;
        // Native controls use the authenticated local account; no CORS mutation.
        let auth = auth_from(&headers);
        if let Some(person) = super::identity::caller(host, &headers).await? {
            let (user, admin) = (person.id, person.admin);
            let runner = &host.services.verification;
            let window = header(&headers, WINDOW_HEADER).to_string();
            // A run and its report belong to the account that started it; others only learn
            // that the runner is busy, and cannot stop it.
            let owner = lock(&host.last).verification_user.clone();
            let mine = owner.as_deref() == Some(user.as_str()) || (owner.is_none() && !runner.busy());
            if method == "GET" && route == "/earendel/verification" {
                let status = if mine {
                    // The latest saved report after a restart (V.2) holds the Mac's diagnostics:
                    // the Mac's admin (the local person always is) reads it, another account idle.
                    let status = runner.status();
                    if status.get("restored") == Some(&json!(true)) && !admin { json!({"state": "idle"}) } else { status }
                } else if runner.busy() {
                    json!({"state": "busy"})
                } else {
                    json!({"state": "idle"})
                };
                writer.write(&reply_json(200, &text(&status))).await?;
            } else if method == "POST" && route == "/earendel/verification/start" && window_ok(&window) {
                let body = read_body(reader, &headers, rest).await?;
                let body = if body.is_empty() { b"{}".to_vec() } else { body };
                let profile = match view::loads_bytes(&body) {
                    Ok(v) if view::is_dict(&v) => v.get("profile").cloned().unwrap_or(json!("quick")),
                    Ok(_) => json!("invalid"),
                    Err(e) if e.is("ValueError") => json!("invalid"),
                    Err(e) => return Err(e),
                };
                let (code, result) = runner.start(host, &auth, &window, &profile).await;
                if code == 202 {
                    lock(&host.last).verification_user = Some(user.clone());
                }
                writer.write(&reply_json(code, &text(&result))).await?;
            } else if method == "POST" && (route == "/earendel/verification/stop" || route == "/earendel/verification/activity") {
                let permitted = !runner.busy() || (mine && (route.ends_with("/activity") || json!(window) == runner.owner()));
                if permitted {
                    let ok = runner.try_stop(if route.ends_with("/activity") { "user_activity" } else { "stop" }).await?;
                    writer.write(&reply_json(if ok { 200 } else { 503 }, &text(&json!({"stopped": ok})))).await?;
                } else {
                    writer.write(&reply_json(403, &text(&json!({"reason": "other_window"})))).await?;
                }
            } else {
                writer.write(&reply_json(404, "{}")).await?;
            }
        } else {
            writer.write(&reply_json(403, &text(&json!({"reason": "authentication_required"})))).await?;
        }
        Ok(())
    }

    async fn stop(self) -> Res<()> {
        let Self { host, writer, headers, .. } = self;
        // Keyed by the window, but only for the account that owns that window's work.
        let window_id = header(&headers, WINDOW_HEADER).to_string();
        let user = if window_ok(&window_id) { super::identity::caller(host, &headers).await?.map(|p| p.id) } else { None };
        if !window_ok(&window_id) {
            writer.write(&reply_json(403, &text(&json!({"detail": "Missing window identity"})))).await?;
        } else if user.is_none() {
            writer.write(&reply_json(403, &text(&json!({"reason": "authentication_required"})))).await?;
        } else if !window_belongs_to(host, &window_id, user.as_deref().unwrap_or_default()).await? {
            writer.write(&reply_json(403, &text(&json!({"reason": "other_account"})))).await?;
        } else {
            let user = user.unwrap_or_default();
            super::prewarm::window_closed(&window_id);
            let runner = &host.services.verification;
            let owner = lock(&host.last).verification_user.clone();
            if runner.busy() && runner.owner() == json!(window_id) && owner.as_deref() == Some(user.as_str()) {
                runner.try_stop("window_closed").await?;
            }
            let result = stop_window_of(host, &window_id, Some(&user)).await?;
            let ok = truthy(get(&result, "stopped"));
            writer.write(&reply_json(if ok { 200 } else { 502 }, &text(&result))).await?;
        }
        Ok(())
    }

    async fn health(self) -> Res<()> {
        let Self { host, writer, .. } = self;
        let up = host.exchange("GET", "/api/version", &Headers::new(), None, HEALTH_TIMEOUT).await?;
        let (code, payload) = health_payload(host, up.status == 200);
        writer.write(&reply_json(code, &text(&payload))).await?;
        Ok(())
    }

    async fn upstream(self, head_text: &str) -> Res<()> {
        let Self { host, reader, writer, method, route, path, headers, rest } = self;
        if is_upgrade(&headers) {
            let mut inner = writer.inner().lock().await;
            let Sink::Tcp(half) = &mut *inner else { return Err(Fail::new("OSError", "not a socket")) };
            let mut both = Joined { read: reader, write: half };
            return tunnel(&mut both, head_text, &rest).await;
        }
        let body = read_body(reader, &headers, rest).await?;
        if let Some((kind, value)) = view::stop_target(&method, &path)? {
            let response = header(&headers, "x-earendel-stop-response");
            let scoped = kind == "chat" && !response.is_empty() && response != "*";
            if scoped {
                let auth = Value::Object(auth_from(&headers));
                let window = json!(header(&headers, WINDOW_HEADER));
                let mut fill = false;
                let status = if let Some(turn) = host.active_get(response).filter(|t| t.str("chat_id") == value) {
                    if turn.get("auth") != auth || turn.get("window_id") != window {
                        403
                    } else {
                        turn.set("stop_response_only", json!(true));
                        super::turns::cancel_turn(host, &turn);
                        let ordinary = !turn.truthy("developer_contract") && !turn.truthy("chat_command");
                        // The forward will stop only its own task IDs as soon as its provider replies.
                        if ordinary && turn.truthy("pending_forward") {
                            fill = true;
                            202
                        } else if stop_provider(host, &turn).await? {
                            fill = ordinary;
                            200
                        } else { 503 }
                    }
                } else {
                    let status = host.cancel_routing_response(&value, response, &auth, &window);
                    fill = status == 200;
                    status
                };
                if fill { schedule_stop_notice(host, &value, &headers, Some(response.to_owned())); }
                writer.write(&reply_json(status, &text(&json!({"status": status < 300})))).await?;
                return Ok(());
            }
            let owned: Vec<_> = host
                .active_values()
                .into_iter()
                .filter(|t| {
                    t.truthy("developer_contract")
                        && ((kind == "task" && t.provider_tasks().contains(&value)) || (kind == "chat" && t.get("chat_id") == json!(value)))
                })
                .collect();
            // Every Stop is written to the host's log with what it matched (collaudo-app, build 23: a
            // development job went on for 2 min 48 s after the chat's Stop, and nothing showed why).
            eprintln!("[earendel-host] stop {kind} {value}: {} running job(s) matched", owned.len());
            if !owned.is_empty() {
                let auth = Value::Object(auth_from(&headers));
                let window = json!(header(&headers, WINDOW_HEADER));
                if owned.iter().any(|t| t.get("auth") != auth || t.get("window_id") != window) {
                    writer.write(&reply_json(403, &text(&json!({"detail": crate::language::tr("Il progetto appartiene a un\u{2019}altra finestra.")})))).await?;
                } else {
                    cancel_turns(host, kind, &value);
                    let results = super::turns::gather(owned.iter().map(|t| stop_provider(host, t)).collect()).await?;
                    let all = results.iter().all(|r| *r);
                    writer.write(&reply_json(if all { 200 } else { 503 }, &text(&json!({"status": all})))).await?;
                }
                return Ok(());
            }
            if kind == "task" && value.starts_with("earendel-project-") {
                // No job of this window owns it: still stop any turn that carries it, then say not found.
                cancel_turns(host, kind, &value);
                writer.write(&reply_json(404, &text(&json!({"status": false})))).await?;
                return Ok(());
            }
            cancel_turns(host, kind, &value);
            host.record(&step_line(0, "stop"));
            if kind == "chat" {
                // Open WebUI stops its own answer and saves it as it is: one stopped before its first
                // word was an empty bubble (prova guidata 2026-11-28). Once it has saved, say so.
                schedule_stop_notice(host, &value, &headers, None);
            }
        }
        if method == "POST" && view::completion_path(&path)? {
            if view::from_another_page(&headers) {
                // Chat turns come from the chat's own page or the app, never from a page served
                // elsewhere on this Mac.
                let detail = String::from_utf8(dumps(&json!({"detail": "forbidden: Earendel's chat only"}))).unwrap_or_default();
                return writer.write(&reply_json(403, &detail)).await;
            }
            return handle_completion(host, writer, &path, &headers, body).await;
        }
        let asset = literal_input::asset_path(&route);
        let mut headers = headers;
        if asset != route || route == literal_input::CHUNK || header(&headers, "accept").contains("text/html") {
            // Transformed resources cannot use upstream conditional/cache validators.
            headers.retain(|k, _| k != "if-none-match" && k != "if-modified-since");
        }
        let forwarded_path = web::replace_first(&path, &route, &asset);
        let mut ex = host.exchange(&method, &forwarded_path, &headers, if body.is_empty() { None } else { Some(&body) }, super::CHAT_TIMEOUT).await?;
        if method == "GET" && ex.status == 200 {
            if let Some(id) = route.strip_prefix("/api/v1/chats/").filter(|id| super::workspace::chat_id_ok(id)) {
                let auth = auth_from(&headers);
                match super::recall::recover_opened_chat(host, id, &auth, &ex.payload).await {
                    Ok(true) => ex = host.exchange("GET", &forwarded_path, &auth, None, super::CHAT_TIMEOUT).await?,
                    Ok(false) => {}
                    Err(error) => eprintln!("earendel: could not restore an interrupted project reply: {error:?}"),
                }
            }
        }
        let (status, mut response_headers, mut payload) = (ex.status, ex.headers, ex.payload);
        // An attached document is read while the person types the question (prewarm.rs).
        if method == "POST" && matches!(route.as_str(), "/api/v1/files/" | "/api/v1/files") && status == 200 {
            super::prewarm::upload_seen(host, &headers, header(&headers, WINDOW_HEADER), &payload);
        } else if method == "DELETE" && status == 200 {
            if let Some(file) = route.strip_prefix("/api/v1/files/").filter(|f| !f.is_empty() && !f.contains('/')) {
                super::prewarm::file_removed(file);
            }
        }
        if method == "GET" && asset == literal_input::CHUNK && status == 200 {
            payload = literal_input::patch_chunk(&payload).map_err(super::fail_of_exc)?;
            response_headers.retain(|k, _| k != "etag" && k != "last-modified");
            response_headers.insert("cache-control".into(), json!("no-store"));
        }
        if method == "GET" && route == "/api/config" {
            payload = view::shown_name_for(&payload, crate::chat_server::native());
        } else if header(&response_headers, "content-type").contains("text/html") {
            payload = view::shown_title(&payload, crate::chat_server::native());
            payload = literal_input::html(&payload);
            response_headers.retain(|k, _| k != "etag" && k != "last-modified");
            response_headers.insert("cache-control".into(), json!("no-store"));
        }
        let length = if method == "HEAD" { Some(response_headers.get("content-length").map(view::py_str).unwrap_or_else(|| "0".into())) } else { None };
        writer.write(&forward_response(status, &response_headers, &payload, length.as_deref())?).await
    }
}

/// `bytes.replace(old, new)`
pub fn replace_all(data: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i..].starts_with(old) {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

/// The connection's two halves as one stream for the tunnel.
struct Joined<'a> {
    read: &'a mut OwnedReadHalf,
    write: &'a mut tokio::net::tcp::OwnedWriteHalf,
}

impl tokio::io::AsyncRead for Joined<'_> {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut *self.read).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for Joined<'_> {
    fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut *self.write).poll_write(cx, buf)
    }
    fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut *self.write).poll_flush(cx)
    }
    fn poll_shutdown(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut *self.write).poll_shutdown(cx)
    }
}

fn schedule_stop_notice(host: &Arc<Host>, chat: &str, headers: &Headers, response: Option<String>) {
    let (host, chat, auth) = (host.clone(), chat.to_owned(), auth_from(headers));
    tokio::task::spawn_local(async move {
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        if let Err(e) = super::completion::fill_stopped_answer(&host, &chat, &auth, response.as_deref()).await {
            eprintln!("[earendel-host] stopped answer of chat {chat} not filled: {e:?}");
        }
    });
}

/// Serve one accepted connection, then close it as `writer.close()` does (no half-close: the
/// socket closes at once, like Python's transport).
pub async fn connection(host: Arc<Host>, stream: TcpStream) {
    let (reader, write) = stream.into_split();
    let reader: Reader = Arc::new(tokio::sync::Mutex::new(reader));
    let writer = Writer::tcp(write);
    handle(&host, &reader, &writer).await;
    let half = {
        let mut inner = writer.inner().lock().await;
        std::mem::replace(&mut *inner, Sink::Buffer(Vec::new()))
    };
    if let (Sink::Tcp(write), Ok(reader)) = (half, Arc::try_unwrap(reader)) {
        if let Ok(stream) = reader.into_inner().reunite(write) {
            if let Ok(std) = stream.into_std() {
                drop(std);
            }
        }
    }
}

/// Bind the module's address, retrying while the previous instance lets it go (50 × 0.2 s).
pub async fn bind(address: (&str, u16)) -> Result<TcpListener, String> {
    let mut last_error = String::new();
    for _ in 0..50 {
        match TcpListener::bind(address).await {
            Ok(listener) => return Ok(listener),
            Err(error) => {
                last_error = error.to_string();
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
        }
    }
    Err(crate::language::trf!("La porta {} è occupata. {}", address.1, last_error))
}

/// `serve()`: prepare the sessions, load the route memo, listen, prune diagnostics every minute.
pub async fn serve(host: Arc<Host>, address: (&str, u16)) -> Result<(), String> {
    {
        let host2 = host.clone();
        tokio::task::spawn_blocking(move || host2.services.sessions.prepare()).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    }
    let routes = super::services::projects_dir();
    if routes.is_dir() {
        let file = routes.join(".earendel-routes.json");
        let mut memo = host.routes();
        let path = crate::chat_agent::load_routes(&file.to_string_lossy(), &mut memo);
        *lock(&host.routes) = memo;
        *lock(&host.routes_file) = Some(path);
    }
    let listener = bind(address).await?;
    // Isolated callers requesting an ephemeral port need the address the kernel chose.
    if address.1 == 0 {
        let local = listener.local_addr().map_err(|error| error.to_string())?;
        println!("listening {}", local.port());
    }
    host.record(&step_line(0, "ascolto"));
    let mut runtime = vec![("event".to_string(), crate::resident_model::io::value_to_val(&json!("runtime"))), ("session_id".to_string(), crate::resident_model::io::value_to_val(&json!(host.diagnostics.session)))];
    runtime.extend(host.diagnostics.identifiers());
    let _ = host.diagnostics.emit_pairs(runtime);
    let maintenance = {
        let host = host.clone();
        tokio::task::spawn_local(async move {
            loop {
                let host2 = host.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = lock(&host2.diagnostics.store).prune(host2.diagnostics.seams.as_ref());
                })
                .await;
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            }
        })
    };
    let _maintenance = maintenance;
    let statuses = {
        let host = host.clone();
        tokio::task::spawn_local(async move {
            let mut shown = Vec::new();
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                status_tick(&host, &mut shown, monotonic()).await;
            }
        })
    };
    let _statuses = statuses;
    let _routines = crate::routines::http::spawn(host.clone());
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                tokio::task::spawn_local(connection(host.clone(), stream));
            }
            Err(_) => {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        }
    }
}

/// `turn_busy` for the developer runtime and the sessions adapter.
pub fn busy(turn: &super::state::TurnRef) -> bool {
    turn_busy(Some(turn))
}

/// Writes the chat selector's records of the cloud models in `status` (`GET /earendel/cloud`), with
/// the person's own login: created, updated, or turned off (cloud_gate::selector_updates). A failure
/// changes nothing. False only when Open WebUI did not answer (worth another try); a refusal (a
/// person who is not its admin) is an answer.
pub async fn sync_selector(host: &Host, auth: &Headers, status: &Value) -> bool {
    let Ok(listed) = host.exchange("GET", "/api/v1/models/all", auth, None, 5.0).await else { return false };
    if listed.status != 200 {
        return true;
    }
    let existing = view::loads_bytes(&listed.payload).unwrap_or(Value::Null);
    let mut json_auth = auth.clone();
    json_auth.insert("content-type".into(), json!("application/json"));
    for (path, record) in crate::cloud_gate::selector_updates(status, &existing) {
        let _ = host.exchange("POST", path, &json_auth, Some(record.to_string().as_bytes()), 5.0).await;
    }
    true
}
