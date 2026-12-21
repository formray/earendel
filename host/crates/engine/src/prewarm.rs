//! Reading an attached document while the person types the question (2026-11-02).
//!
//! Live final27o/p: the first question on a 118.5 KB text read 28,840 tokens at 383 tok/s, 75 s
//! before the first word; the follow-ups reused the slot. The person usually attaches, then types for
//! 10-30 s. As soon as the upload is processed the host sends Open WebUI the request the question
//! will become, with [`MARK`] for the question: Open WebUI's own pipeline (the context filter, the
//! document in the system message, the tools) builds it, so its start is the start the question will
//! have, by construction. The facade reads that start into the slot and writes nothing ([`request`]):
//! llama-server keeps a checkpoint at the first user message's start, which is where the two prompts
//! part, so the question reuses everything before it.
//!
//! A prewarm never delays other work: it starts only while its model has no request and no job
//! ([`crate::facade`] waits), and a request that does not share its start cancels it ([`yield_for`]);
//! a request sharing it waits for it, since it would read the same tokens anyway. The host cancels it
//! when the file is removed or the window closed (`POST /earendel/prewarm/cancel`).

use serde_json::{json, Value};
use std::net::{Shutdown, TcpStream};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// The question of a prewarm request (the host's, which sends it).
pub const MARK: &str = earendel_host::task_loop::prewarm::MARK;

/// Whether an Ollama or OpenAI request is a prewarm: its last message is the user's [`MARK`].
pub fn is_prewarm(body: &Value) -> bool {
    body["messages"].as_array().and_then(|m| m.last()).is_some_and(|m| m["role"] == "user" && m["content"] == MARK)
}

/// The llama-server request that reads `translated`'s prompt into the slot and writes nothing
/// (`n_predict` 0, cached). Messages and tools stay exactly as translated. Streamed with llama-server's
/// progress, so a question waiting for it shows how far the reading is.
pub fn request(translated: &Value) -> Value {
    let mut out = translated.clone();
    if let Some(m) = out.as_object_mut() {
        for k in ["max_tokens", "max_completion_tokens", "stream_options"] {
            m.remove(k);
        }
        m.insert("n_predict".into(), json!(0));
        m.insert("stream".into(), json!(true));
        m.insert("return_progress".into(), json!(true));
        m.insert("cache_prompt".into(), json!(true));
    }
    out
}

/// A live request waits only for an identical prefix, including the reasoning
/// variables. Once a prewarm has finished the cache can use its model-specific
/// template probe to recognize more matches. No probe on the cancellation path.
pub fn prefix(model: &str, request: &Value) -> Vec<String> {
    let count = request["messages"].as_array().into_iter().flatten().take_while(|m| m["role"] != "user").count();
    crate::slots::marks_through(model, request, true, count)
}

/// What a request does about a running prewarm of `warming` (its model and start marks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Yield {
    /// Another model, or none running: go.
    Go,
    /// Same model, and the request starts with the prewarmed start: wait, then reuse it.
    Wait,
    /// Same model, another start: the prewarm stops.
    Cancel,
    /// Same model and start, but the prewarm had not started reading (still waiting for the
    /// engine): it stops, and the request reads its own start at once.
    Ahead,
}

pub fn yield_for(warming: Option<(&str, &[String])>, model: &str, marks: &[String]) -> Yield {
    match warming {
        Some((m, start)) if m == model => {
            if !start.is_empty() && crate::slots::shared(start, marks) == start.len() {
                Yield::Wait
            } else {
                Yield::Cancel
            }
        }
        _ => Yield::Go,
    }
}

struct Running {
    ticket: u64,
    model: String,
    start: Vec<String>,
    cancelled: bool,
    upstream: Option<TcpStream>,
}

/// The prewarm running now (at most one).
#[derive(Default)]
pub struct Warming {
    now: Mutex<(u64, Option<Running>)>,
    changed: Condvar,
}

impl Warming {
    fn state(&self) -> std::sync::MutexGuard<'_, (u64, Option<Running>)> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A new prewarm of `start` on `model`; an older one still running is cancelled.
    pub fn begin(&self, model: &str, start: Vec<String>) -> u64 {
        self.cancel_all();
        let mut st = self.state();
        while st.1.is_some() {
            st = self.changed.wait_timeout(st, Duration::from_millis(200)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
        }
        Self::reserve(&mut st, model, start)
    }

    /// A background primer may never evict a person's document prewarm.
    pub fn begin_if_free(&self, model: &str, start: Vec<String>) -> Option<u64> {
        let mut st = self.state();
        if st.1.is_some() {
            return None;
        }
        Some(Self::reserve(&mut st, model, start))
    }

    fn reserve(st: &mut (u64, Option<Running>), model: &str, start: Vec<String>) -> u64 {
        st.0 += 1;
        let ticket = st.0;
        st.1 = Some(Running { ticket, model: model.into(), start, cancelled: false, upstream: None });
        ticket
    }

    /// The upstream request of `ticket`: shut down if it is cancelled.
    pub fn attach(&self, ticket: u64, upstream: TcpStream) {
        let mut st = self.state();
        match st.1.as_mut().filter(|r| r.ticket == ticket) {
            Some(r) if r.cancelled => {
                let _ = upstream.shutdown(Shutdown::Both);
            }
            Some(r) => r.upstream = Some(upstream),
            None => {}
        }
    }

    pub fn cancelled(&self, ticket: u64) -> bool {
        self.state().1.as_ref().is_none_or(|r| r.ticket != ticket || r.cancelled)
    }

    pub fn end(&self, ticket: u64) {
        let mut st = self.state();
        if st.1.as_ref().is_some_and(|r| r.ticket == ticket) {
            st.1 = None;
        }
        self.changed.notify_all();
    }

    /// Stops every prewarm; whether one was running.
    pub fn cancel_all(&self) -> bool {
        let mut st = self.state();
        let Some(r) = st.1.as_mut() else { return false };
        r.cancelled = true;
        if let Some(u) = r.upstream.take() {
            let _ = u.shutdown(Shutdown::Both);
        }
        self.changed.notify_all();
        true
    }

    /// The start a prewarm of `model` is reading now, if one is.
    pub fn running_start(&self, model: &str) -> Option<Vec<String>> {
        self.state().1.as_ref().filter(|r| r.model == model).map(|r| r.start.clone())
    }

    /// Before a request of `model` starting with `marks`: waits for a prewarm of its start, cancels
    /// one of another start, at most `limit`. What it did, for the log.
    pub fn make_way(&self, model: &str, marks: &[String], limit: Duration) -> Yield {
        let until = Instant::now() + limit;
        let decided = {
            let st = self.state();
            match yield_for(st.1.as_ref().map(|r| (r.model.as_str(), r.start.as_slice())), model, marks) {
                // Nothing read yet: waiting would only wait for the engine the prewarm waits for.
                Yield::Wait if st.1.as_ref().is_some_and(|r| r.upstream.is_none()) => Yield::Ahead,
                y => y,
            }
        };
        if matches!(decided, Yield::Cancel | Yield::Ahead) {
            self.cancel_all();
        }
        if decided != Yield::Go {
            let mut st = self.state();
            while st.1.as_ref().is_some_and(|r| r.model == model) && Instant::now() < until {
                st = self.changed.wait_timeout(st, Duration::from_millis(200)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
            }
        }
        decided
    }
}

/// A long prompt being read now: llama-server's `prompt_progress` of a streamed request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    pub total: i64,
    pub cache: i64,
    pub processed: i64,
}

/// `prompt_progress` of one stream chunk (`return_progress`), if it carries one.
pub fn progress_of(chunk: &Value) -> Option<Progress> {
    let p = &chunk["prompt_progress"];
    Some(Progress { total: p["total"].as_i64()?, cache: p["cache"].as_i64().unwrap_or(0), processed: p["processed"].as_i64()? })
}

/// The answer of `GET /earendel/reading`: the model reading a long prompt now, how far it is, and
/// whether it is a prewarm (the host shows that one only to the login that started it).
#[derive(Default)]
pub struct Reading(Mutex<Option<(String, Progress, bool)>>);

impl Reading {
    pub fn set(&self, model: &str, p: Progress, prewarm: bool) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some((model.into(), p, prewarm));
    }

    pub fn clear(&self, model: &str) {
        let mut now = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if now.as_ref().is_some_and(|(m, _, _)| m == model) {
            *now = None;
        }
    }

    pub fn value(&self) -> Value {
        match &*self.0.lock().unwrap_or_else(|e| e.into_inner()) {
            Some((model, p, prewarm)) => json!({"model": model, "total": p.total, "cache": p.cache, "processed": p.processed, "prewarm": prewarm}),
            None => json!({}),
        }
    }
}

/// The chat answers this engine is working on now, by the answer's message id (`options.earendel_turn`,
/// set by the chat filter): from the moment the request arrives (waiting for a slot or a model load,
/// reading the prompt, generating) until it ends, however it ends: the answer is done, the caller went
/// away, or the model's server died and its stream broke. `GET /earendel/reading` lists them as
/// `working`, so the host cuts a silent answer only when the engine does not hold it (founder,
/// 2026-11-29: a slow model is never cut, only a dead engine is).
#[derive(Default, Clone)]
pub struct Working(std::sync::Arc<Mutex<(u64, Vec<(u64, String)>)>>);

impl Working {
    /// Held while the answer `turn` is in the engine; the returned guard ends it on drop.
    pub fn enter(&self, turn: &str) -> WorkGuard {
        let mut st = self.0.lock().unwrap_or_else(|e| e.into_inner());
        st.0 += 1;
        let id = st.0;
        st.1.push((id, turn.to_string()));
        WorkGuard(self.clone(), id)
    }

    /// The message ids of the answers in progress, each once.
    pub fn turns(&self) -> Vec<String> {
        let st = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut out: Vec<String> = Vec::new();
        for (_, turn) in &st.1 {
            if !out.contains(turn) {
                out.push(turn.clone());
            }
        }
        out
    }
}

/// One answer in progress ([`Working::enter`]); dropping it ends it.
pub struct WorkGuard(Working, u64);

impl Drop for WorkGuard {
    fn drop(&mut self) {
        let mut st = (self.0).0.lock().unwrap_or_else(|e| e.into_inner());
        st.1.retain(|(id, _)| *id != self.1);
    }
}

/// The answer's message id a chat request carries (`options.earendel_turn`), not for a prewarm.
pub fn turn_of(body: &Value) -> Option<&str> {
    if is_prewarm(body) {
        return None;
    }
    // A classifier belongs to the same pending message, but has its own marker so its
    // reasoning level is never recorded as the level of the eventual answer.
    body["options"]["earendel_turn"].as_str().or_else(|| body["options"]["earendel_wait_turn"].as_str()).filter(|t| !t.is_empty() && t.len() <= 80)
}

/// Where a request starting with `marks` parts from a prewarm's `start`, for the log: mark 0 is the
/// model and tools, then one per message ([`crate::slots::marks`]).
pub fn parting(start: &[String], marks: &[String]) -> String {
    match crate::slots::shared(start, marks) {
        0 => "its tools differ".into(),
        n => format!("its message {} differs (of {} before the question)", n, start.len() - 1),
    }
}

/// The tool names of a request, for the log: a prewarm and its question must offer the same tools
/// (live final28a: the question shared nothing with the prewarm, its tools differed).
pub fn tool_names(request: &Value) -> String {
    let names: Vec<&str> = request["tools"].as_array().into_iter().flatten().filter_map(|t| t["function"]["name"].as_str()).collect();
    if names.is_empty() { "none".into() } else { names.join(", ") }
}
