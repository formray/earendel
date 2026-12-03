//! Turn ownership: one forward per message (`begin_turn`, `single_forward`), the watcher
//! (`schedule`), and every way a turn stops (`stop_provider`, `stop_window`, `cancel_turns`).

use super::http::Exchanged;
use super::recall::{declare_message, recall, Declare};
use super::state::{begin_data, lock, turn_busy, Host, Task, TraceRef, Turn, TurnRef};
use super::view::{auth_from, dumps, ids_of, is_dict, items, loads_bytes, loads_utf8, step_line, window_of, Headers};
use super::{monotonic, web, Fail, Res, WINDOW_HEADER};
use earendel_core::file_contract as fc;
use earendel_core::py::{get, truthy};
use earendel_core::reasoning::{self, CANCELLED};
use serde_json::{json, Value};
use std::future::Future;
use std::sync::Arc;

/// Claim a message before any generation is forwarded. One owner, no await.
pub fn begin_turn(host: &Host, message_id: &str, chat_id: &str, headers: Option<&Headers>) -> (bool, Option<TurnRef>) {
    if message_id.is_empty() {
        return (true, None);
    }
    let current = host.active_get(message_id);
    if turn_busy(current.as_ref()) {
        return (false, current);
    }
    let empty = Headers::new();
    let headers = headers.unwrap_or(&empty);
    // A routed message keeps the time it was sent: "Tempo trascorso" counts from the send.
    let started = host.sent_take(message_id).unwrap_or_else(monotonic);
    let turn = Turn::new(begin_data(message_id, chat_id, auth_from(headers), &window_of(headers), started), true);
    host.active_set(message_id, turn.clone());
    (true, Some(turn))
}

pub fn publish_forward(host: &Host, message_id: &str, turn: &TurnRef, result: Exchanged, keep: bool) {
    *lock(&turn.forward_result) = Some(result);
    turn.set("pending_forward", json!(false));
    turn.forward_event.set();
    if !keep && turn.task().is_none() {
        host.active_pop_if(message_id, turn);
    }
}

/// Start the watcher of a forwarded generation (once per message).
pub fn schedule(host: &Arc<Host>, body: &Value, headers: &Headers, chat_id: &str, message_id: &str, task_ids: &[Value]) {
    if message_id.is_empty() {
        return;
    }
    let incoming: Vec<String> = task_ids.iter().filter_map(|t| t.as_str().map(str::to_string)).collect();
    let current = host.active_get(message_id);
    if let Some(current) = &current {
        if current.task().is_some_and(|t| !t.done()) {
            current.add_provider_tasks(incoming);
            if !chat_id.is_empty() {
                current.set("chat_id", json!(chat_id));
            }
            host.record(&step_line(0, "gia"));
            return;
        }
    }
    let turn = current.unwrap_or_else(|| {
        let mut data = serde_json::Map::new();
        data.insert("cancelled".into(), json!(false));
        data.insert("pending_forward".into(), json!(false));
        data.insert("chat_id".into(), json!(chat_id));
        Turn::new(Value::Object(data), false)
    });
    turn.set("pending_forward", json!(false));
    turn.add_provider_tasks(incoming);
    if !chat_id.is_empty() {
        turn.set("chat_id", json!(chat_id));
    }
    turn.set("message_id", json!(message_id));
    let auth = auth_from(headers);
    if !auth.is_empty() {
        turn.set("auth", Value::Object(auth));
    } else if !turn.truthy("auth") {
        turn.set("auth", json!({}));
    }
    let window = match headers.get(WINDOW_HEADER) {
        Some(w) => w.clone(),
        None => {
            let w = turn.get("window_id");
            if turn.has("window_id") { w } else { json!("") }
        }
    };
    turn.set("window_id", window);
    if is_dict(body) && !turn.truthy("deadline") {
        let routes = host.routes();
        reasoning::attach_decision(&mut lock(&turn.data), body, monotonic(), &routes);
    }
    let task = Task::new();
    turn.set_task(Some(task.clone()));
    host.active_set(message_id, turn.clone());
    let (host2, body, headers, chat_id, message_id, turn2) =
        (host.clone(), body.clone(), headers.clone(), chat_id.to_string(), message_id.to_string(), turn.clone());
    tokio::task::spawn_local(async move {
        let result = recall(host2.clone(), body, headers, chat_id, message_id.clone(), turn2.clone(), task.clone()).await;
        let cancelled = matches!(result, Ok(true));
        task.finish(cancelled);
        // The adopted project has its own running task on this turn.
        if turn2.truthy("workspace_adopted") { return; }
        // finished(done)
        host2.trace_finish(&turn2);
        turn2.set("pending_forward", json!(false));
        host2.active_pop_if(&message_id, &turn2);
        if cancelled {
            return;
        }
        if let Err(error) = result {
            host2.record(&step_line(0, error.name()));
        }
    });
}

/// Stop only the upstream tasks claimed by this turn; never the user's other work.
pub async fn stop_provider(host: &Arc<Host>, turn: &TurnRef) -> Res<bool> {
    if turn.truthy("developer_contract") {
        return host.services.runtime.stop_owned(host, turn).await;
    }
    if turn.truthy("chat_command") {
        return host.services.commands.stop(host, turn).await;
    }
    let auth = turn.auth();
    let tasks = turn.provider_tasks();
    let chat_id = turn.str("chat_id");
    let paths: Vec<String> = if !turn.truthy("stop_response_only") && !chat_id.is_empty() {
        vec![format!("/api/tasks/chat/{}/stop", web::quote(&chat_id))]
    } else {
        tasks.iter().map(|t| format!("/api/tasks/stop/{}", web::quote(t))).collect()
    };
    if paths.is_empty() || auth.is_empty() {
        return Ok(false);
    }
    let stop = |path: String| {
        let auth = auth.clone();
        let host = host.clone();
        async move {
            let attempt = async {
                let ex = host.exchange("POST", &path, &auth, Some(b"{}"), 5.0).await?;
                let payload = if ex.payload.is_empty() { json!({}) } else { loads_bytes(&ex.payload)? };
                let status = if is_dict(&payload) {
                    get(&payload, "status").clone()
                } else {
                    return Err(Fail::new("AttributeError", "object has no attribute 'get'"));
                };
                Ok(ex.status == 200 && status == json!(true))
            };
            match attempt.await {
                Ok(v) => Ok(v),
                Err(e) if e.is_any(&["OSError", "ValueError", "TimeoutError"]) => Ok(false),
                Err(e) => Err(e),
            }
        }
    };
    let results = gather(paths.into_iter().map(stop).collect()).await?;
    let result = results.iter().all(|r| *r);
    if let Some(trace) = turn.trace() {
        trace.emit("stop", &[("stop_acknowledged", json!(result))]);
    }
    turn.set("stop_ok", json!(result));
    if let Some(event) = &turn.stopped_event {
        event.set();
    }
    Ok(result)
}

/// `asyncio.gather(*futures)`: all run concurrently; the first exception wins.
pub async fn gather<T, F: Future<Output = Res<T>>>(futures: Vec<F>) -> Res<Vec<T>> {
    let results = futures_join_all(futures).await;
    results.into_iter().collect()
}

async fn futures_join_all<F: Future>(futures: Vec<F>) -> Vec<F::Output> {
    let mut set = Vec::new();
    for f in futures {
        set.push(Box::pin(f));
    }
    let mut outputs: Vec<Option<F::Output>> = (0..set.len()).map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut pending = false;
        for (i, f) in set.iter_mut().enumerate() {
            if outputs[i].is_some() {
                continue;
            }
            match f.as_mut().poll(cx) {
                std::task::Poll::Ready(v) => outputs[i] = Some(v),
                std::task::Poll::Pending => pending = true,
            }
        }
        if pending {
            std::task::Poll::Pending
        } else {
            std::task::Poll::Ready(())
        }
    })
    .await;
    outputs.into_iter().map(|o| o.expect("joined")).collect()
}

pub(super) fn cancel_turn(host: &Host, turn: &TurnRef) {
    turn.set("cancelled", json!(true));
    if turn.get("outcome").as_str() != Some("risposta") {
        turn.update(&[("outcome", json!("annullata")), ("phase", json!("annullata")), ("notice", json!(crate::language::tr(CANCELLED)))]);
        host.remember(turn);
    }
    if let Some(task) = turn.task() {
        if !task.done() && !task.cancelling() && !turn.truthy("developer_cleanup") {
            task.cancel();
        }
    }
}

/// Cancel this window, including a completion still waiting for its task IDs.
pub async fn stop_window(host: &Arc<Host>, window_id: &str) -> Res<Value> {
    stop_window_of(host, window_id, None).await
}

/// `stop_window`, with the window's previews limited to those of `user` when given.
pub async fn stop_window_of(host: &Arc<Host>, window_id: &str, user: Option<&str>) -> Res<Value> {
    let turns: Vec<TurnRef> = host.active_values().into_iter().filter(|t| t.get("window_id") == json!(window_id)).collect();
    for turn in &turns {
        // The window's work ends because Earendel quits: a project job's closing says so.
        if turn.truthy("developer_contract") && !turn.truthy("developer_failure_reason") {
            turn.set("developer_failure_reason", json!("window_closed"));
        }
        cancel_turn(host, turn);
    }
    // Which turns still wait for their provider's acknowledgement, as Stop found them. Python
    // reads this after the thread hop below; that hop normally returns before the late
    // acknowledgement is processed, so the state at the Stop is what it sees (test_stability).
    let pending: Vec<bool> = turns.iter().map(|t| t.truthy("pending_forward")).collect();
    // Mark cancellation before yielding: a late provider acknowledgement must not become
    // successful while a preview is shutting down.
    {
        let host = host.clone();
        let window = window_id.to_string();
        let user = user.map(str::to_string);
        tokio::task::spawn_blocking(move || host.services.sessions.stop_window_of(&window, user.as_deref())).await.map_err(|e| Fail::new("RuntimeError", e.to_string()))??;
    }
    let finish = |(turn, waiting): (TurnRef, bool)| {
        let host = host.clone();
        async move {
            if waiting || turn.truthy("pending_forward") {
                // single_forward will stop the provider after its late acknowledgement.
                let Some(event) = &turn.stopped_event else {
                    return Err(Fail::new("KeyError", "'stopped_event'"));
                };
                if super::http::within(7.0, async {
                    event.wait().await;
                    Ok(())
                })
                .await
                .is_err()
                {
                    return Ok(false);
                }
                return Ok(truthy(&turn.get("stop_ok")));
            }
            let stopped = stop_provider(&host, &turn).await?;
            if turn.get("outcome").as_str() == Some("annullata") && !closed_by_its_job(&turn) {
                let skill = turn.skill();
                declare_message(
                    &host,
                    &turn.str("chat_id"),
                    &turn.str("message_id"),
                    &turn.auth(),
                    crate::language::tr(CANCELLED),
                    Declare { files: if skill { Some(Vec::new()) } else { None }, file_event: skill, ..Default::default() },
                )
                .await?;
            }
            Ok(stopped)
        }
    };
    let results = gather(turns.iter().cloned().zip(pending).map(finish).collect()).await?;
    let ok = results.iter().all(|r| *r);
    host.record(&step_line(0, if ok { "stop" } else { "stop-failed" }));
    Ok(json!({"stopped": ok, "turns": turns.len()}))
}

/// A project job wrote its own closing after the cancel (why it ended, the folder, what next: the developer
/// runtime's terminal message, which stop_provider waits for); the bare «Request cancelled.» must not
/// replace it (tester 2026-11-30: after quitting mid-job the chat showed only that).
pub(crate) fn closed_by_its_job(turn: &TurnRef) -> bool {
    turn.truthy("developer_contract") && turn.truthy("developer_terminal_ack")
}

pub fn cancel_turns(host: &Host, kind: &str, value: &str) -> Vec<String> {
    let mut stopped = Vec::new();
    for (key, turn) in host.active_items() {
        let matched = (kind == "chat" && turn.get("chat_id") == json!(value)) || (kind == "task" && turn.provider_tasks().iter().any(|t| t == value));
        if !matched {
            continue;
        }
        cancel_turn(host, &turn);
        stopped.push(key);
    }
    stopped
}

/// Remember the chat model the person uses (`earendel-host resident note MODEL`).
pub fn pin_chat_model(host: &Host, raw: &[u8]) {
    let Ok(body) = loads_utf8(raw) else { return };
    let model = if is_dict(&body) { get(&body, "model").clone() } else { json!("") };
    let Some(model) = model.as_str().filter(|m| !m.is_empty()) else { return };
    if host.services.resident.note(model).is_err() {
        host.record(&step_line(0, "errore"));
    }
}

/// What `single_forward` reports when its turn is dropped before the forward answered (Python's
/// CancelledError branch): the waiters get a 502, the trace ends cancelled.
struct ForwardGuard<'a> {
    host: &'a Host,
    message_id: &'a str,
    turn: Option<TurnRef>,
    trace: TraceRef,
    armed: bool,
}

impl Drop for ForwardGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.trace.finish("cancelled");
        if let Some(turn) = &self.turn {
            publish_forward(self.host, self.message_id, turn, Exchanged::bare(502), false);
        }
    }
}

/// Forward one generation for a message. A second caller waits and does not send.
pub async fn single_forward<F, Fut>(host: &Arc<Host>, raw: &[u8], sender: F, headers: Option<&Headers>, watch: bool, trace: Option<TraceRef>) -> Res<(Exchanged, bool)>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Res<Exchanged>>,
{
    let (message_id, chat_id, body) = ids_of(raw);
    let (owned, turn) = begin_turn(host, &message_id, &chat_id, headers);
    let trace = trace.unwrap_or_else(|| host.new_trace(body.as_ref()));
    if let (true, Some(turn)) = (owned, &turn) {
        *lock(&turn.diagnostics) = Some(trace.clone());
    }
    if let (true, Some(turn), Some(body)) = (owned, &turn, &body) {
        let request = earendel_core::developer_intent::current(body);
        let english = crate::developer_runtime::answer::request_english(&request).or_else(|| {
            // Short chat requests often contain only an imperative and the tool's subject.
            let first = request.split(|c: char| !c.is_alphabetic()).find(|w| !w.is_empty())?.to_lowercase();
            match first.as_str() {
                "please" | "search" | "read" | "write" | "query" | "find" | "what" | "how" | "when" => Some(true),
                "cerca" | "leggi" | "scrivi" | "interroga" | "trova" | "cosa" | "come" | "quando" => Some(false),
                _ => None,
            }
        });
        if let Some(english) = english {
            turn.set("english", json!(english));
        }
        if !turn.truthy("deadline") {
            let routes = host.routes();
            reasoning::attach_decision(&mut lock(&turn.data), body, monotonic(), &routes);
        }
    }
    if !owned {
        let turn = turn.expect("a busy turn exists");
        let routes = host.routes();
        let incoming = fc::requested_file(body.as_ref().unwrap_or(&json!({})), &routes);
        let current_contract = turn.get("file_contract");
        if incoming.as_ref().is_some_and(|c| truthy(get(c, "skill_id"))) || truthy(get(&current_contract, "skill_id")) {
            let incoming_value = incoming.clone().unwrap_or(Value::Null);
            let empty = Headers::new();
            if incoming_value != current_contract || Value::Object(auth_from(headers.unwrap_or(&empty))) != turn.get("auth") {
                trace.emit("error", &[("skill_reason", json!("input_mismatch"))]);
                trace.finish("failed");
                let detail = dumps(&json!({"detail": crate::language::tr("Questa richiesta è già in corso con altri dati.")}));
                return Ok((Exchanged { status: 409, headers: Headers::new(), payload: detail }, false));
            }
        }
        trace.emit("duplicate", &[]);
        trace.finish("replayed");
        turn.forward_event.wait().await;
        let result = lock(&turn.forward_result).clone().unwrap_or_else(|| Exchanged::bare(502));
        return Ok((result, false));
    }
    let operation = match &turn {
        Some(t) if t.truthy("file_contract") => json!("file"),
        Some(t) => {
            if t.has("kind") {
                t.get("kind")
            } else {
                json!("unknown")
            }
        }
        None => json!("unknown"),
    };
    trace.emit("phase", &[("phase", json!("forwarding")), ("operation", operation)]);
    let mut guard = ForwardGuard { host, message_id: &message_id, turn: turn.clone(), trace: trace.clone(), armed: true };
    let sent = sender().await;
    guard.armed = false;
    drop(guard);
    let Exchanged { status, headers: response_headers, payload } = match sent {
        Ok(ex) => {
            trace.emit("forward", &[("http_status", json!(ex.status as i64))]);
            ex
        }
        Err(error) => {
            let timeout = error.kind == "TimeoutError";
            trace.emit("error", &[("error", json!(if timeout { "timeout" } else { "upstream" }))]);
            trace.finish(if timeout { "timed_out" } else { "failed" });
            if let Some(turn) = &turn {
                publish_forward(host, &message_id, turn, Exchanged::bare(502), false);
            }
            return Err(error);
        }
    };
    let mut decoded = true;
    let parsed = if payload.is_empty() {
        json!({})
    } else {
        match loads_utf8(&payload) {
            Ok(v) => v,
            Err(e) if e.is_any(&["UnicodeDecodeError", "JSONDecodeError"]) => {
                decoded = false;
                json!({})
            }
            Err(e) => return Err(e),
        }
    };
    let parsed = if is_dict(&parsed) { parsed } else { json!({}) };
    let mut response_chat = get(&parsed, "chat_id").clone();
    if !truthy(&response_chat) {
        response_chat = match &body {
            Some(b) if truthy(get(b, "chat_id")) => get(b, "chat_id").clone(),
            _ => json!(""),
        };
    }
    let task_ids = match get(&parsed, "task_ids") {
        v if !truthy(v) => Vec::new(),
        Value::Array(list) => list.clone(),
        _ => Vec::new(),
    };
    let keep = watch && status < 400 && !message_id.is_empty() && truthy(&response_chat) && !task_ids.is_empty() && !turn.as_ref().is_some_and(|t| t.truthy("cancelled"));
    if let Some(turn) = &turn {
        if truthy(&response_chat) {
            turn.set("chat_id", response_chat.clone());
        }
        turn.add_provider_tasks(task_ids.iter().filter_map(|t| t.as_str().map(str::to_string)));
        if turn.truthy("cancelled") {
            if status < 400 {
                stop_provider(host, turn).await?;
            } else {
                turn.set("stop_ok", json!(true));
                if let Some(e) = &turn.stopped_event {
                    e.set();
                }
            }
        }
        publish_forward(host, &message_id, turn, Exchanged { status, headers: response_headers.clone(), payload: payload.clone() }, keep);
    }
    if keep {
        if let Some(body) = &body {
            let response_chat = super::view::py_str(&response_chat);
            schedule(host, body, headers.unwrap_or(&Headers::new()), &response_chat, &message_id, &task_ids);
        }
    } else if status < 400 && !decoded {
        host.record(&step_line(0, "diretto"));
    }
    if !keep {
        if turn.as_ref().is_some_and(|t| t.truthy("cancelled")) {
            trace.finish("cancelled");
        } else {
            trace.finish(if status >= 400 { "failed" } else { "unobservable" });
        }
    }
    Ok((Exchanged { status, headers: response_headers, payload }, true))
}

/// Iterate a JSON list field like Python's `for x in value or []`.
pub fn list_of(value: &Value) -> Res<Vec<Value>> {
    items(value)
}
