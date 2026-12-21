//! A chat's cache on disk, so a follow-up question does not reread a long document after the
//! engine restarted or after another chat used the model.
//!
//! A chat model has one slot (`parallel = 1`) unless the engine gives it more (builder subagents
//! working at the same time, 2026-10-30): each request then takes a free slot ([`pick`], preferring
//! the one that already holds its chat) and is sent with that `id_slot`. A chat is named by the start of its prompt
//! ([`prefix_key`]: the tools, the system message, where Open WebUI puts attachments, and the first
//! question), which every later turn of that chat repeats. A slot holding a long chat is saved
//! (llama-server `POST /slots/0?action=save`, which also writes the context checkpoints Qwen's
//! hybrid layers need) as `<model>-<key>.bin` under `--slot-save-path` only when that is needed:
//! before another chat takes the slot, before the model is unloaded, and once the chat has been
//! idle for a while (2026-11-01: saving after every answer wrote 2.9 GB of Heavy's slot each time,
//! 15 GB in the folder). Before a request whose key is not what the slot holds (another chat, or
//! nothing since the engine started) the saved file is restored. llama-server still compares the
//! restored tokens with the new prompt, so a stale file costs time, never a wrong answer. Short
//! prompts are not saved, and the folder is kept under a byte limit, oldest chat first.
//!
//! From ds4's disk KV cache (2026-11-02, output/dwarfstar-studio/RAPPORTO.md §2 and §4):
//! - every saved file has a `.marks` file beside it: hashes of the request at each message boundary
//!   ([`marks`]), never its text;
//! - with no file of its own chat, a request takes the file sharing the longest start with it, at
//!   least its system messages ([`Shape::stable`]). This works for Qwen's hybrid layers because
//!   llama-server (b11960, server-context.cpp) checkpoints the recurrent state at each user message's
//!   start and near the prompt's end, appends those checkpoints to the slot file, and on a shorter
//!   common prefix rolls back to the last checkpoint inside it;
//! - a prompt of [`ANCHOR_TOKENS`] or more whose start no file holds is saved as that start's
//!   anchor (`<model>-anchor-<mark>.bin`): the router's system and tools, a short chat's system;
//! - a long request cut before its answer ([`CUT_AFTER`]) keeps what it read, saved when needed;
//! - after each answer that read again more than [`MISS_TOKENS`] beyond its new tail, one log line
//!   says what the slot held and where the prompt parted from it ([`miss_line`]);
//! - the byte limit drops chats before anchors.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// The start every turn of a chat repeats: the tools, the system message and the first user
/// message of an OpenAI request. `None` without a user message.
pub fn prefix_key(router_id: &str, request: &Value) -> Option<String> {
    prefix_key_with(router_id, request, false)
}

/// [`prefix_key`], with the request's template variables (`chat_template_kwargs`) part of the
/// start when `variables` is true: for a model whose template renders them before the messages
/// ([`variables_change_start`]), reasoning on and off are two prompts that share nothing.
pub fn prefix_key_with(router_id: &str, request: &Value, variables: bool) -> Option<String> {
    let messages = request["messages"].as_array()?;
    let first_user = messages.iter().find(|m| m["role"] == "user")?;
    let system = messages.iter().take_while(|m| m["role"] == "system").collect::<Vec<_>>();
    let mut h = Sha256::new();
    for part in [json!(router_id), request["tools"].clone(), json!(system), first_user["content"].clone()] {
        h.update(part.to_string().as_bytes());
        h.update([0]);
    }
    if variables {
        h.update(request["chat_template_kwargs"].to_string().as_bytes());
    }
    Some(hex(h))
}

fn hex(h: Sha256) -> String {
    h.finalize().iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// A request's start at every message boundary: `[0]` hashes the model and the tools, `[i]` those and
/// the first `i` messages. Two requests share their first `k` messages exactly when their first
/// `k + 1` marks are equal. Hashes only: no text of the chat is kept or logged.
pub fn marks(router_id: &str, request: &Value) -> Vec<String> {
    marks_with(router_id, request, false)
}

/// [`marks`], with the template variables in the first mark when `variables` is true (see
/// [`prefix_key_with`]).
pub fn marks_with(router_id: &str, request: &Value, variables: bool) -> Vec<String> {
    marks_through(router_id, request, variables, usize::MAX)
}

pub(crate) fn marks_through(router_id: &str, request: &Value, variables: bool, messages: usize) -> Vec<String> {
    let mut h = Sha256::new();
    for part in [json!(router_id), request["tools"].clone()] {
        h.update(part.to_string().as_bytes());
        h.update([0]);
    }
    if variables {
        h.update(request["chat_template_kwargs"].to_string().as_bytes());
    }
    let mut out = vec![hex(h.clone())];
    for m in request["messages"].as_array().into_iter().flatten().take(messages) {
        h.update(m.to_string().as_bytes());
        h.update([0]);
        out.push(hex(h.clone()));
    }
    out
}

/// Number of leading marks two requests share (0: other tools or another model).
pub fn shared(a: &[String], b: &[String]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

/// What the slot cache needs to know of a request, without its text.
#[derive(Debug, Clone, Default)]
pub struct Shape {
    pub marks: Vec<String>,
    /// The first user message's hash: the same question with another system or tools is the same
    /// chat whose start changed, not another chat.
    pub topic: String,
    pub roles: Vec<String>,
    /// Tokens the messages would take, from their size (≈3 bytes per token; LEARNINGS 2026-10-29
    /// measured 2.8): a request cut before llama-server counted them is judged by this.
    pub estimate: i64,
    /// Messages before the first question (the system's): with the tools, the start every request
    /// of this kind repeats, and where llama-server keeps a checkpoint (the first user message).
    pub stable: usize,
    classifier: bool,
    /// The tools' hash and the template variables (switches and efforts, no chat text) when they are part
    /// of the start: what changed when the start itself did ([`miss_line`]).
    pub tools: String,
    pub vars: String,
}

impl Shape {
    pub fn of(router_id: &str, request: &Value) -> Shape {
        Shape::of_with(router_id, request, false)
    }

    /// [`Shape::of`], with the template variables in its start when `variables` is true.
    pub fn of_with(router_id: &str, request: &Value, variables: bool) -> Shape {
        let messages = request["messages"].as_array().cloned().unwrap_or_default();
        let topic = messages.iter().find(|m| m["role"] == "user").map(|m| {
            let mut h = Sha256::new();
            h.update(m["content"].to_string().as_bytes());
            hex(h)
        });
        Shape {
            marks: marks_with(router_id, request, variables),
            topic: topic.unwrap_or_default(),
            roles: messages.iter().map(|m| m["role"].as_str().unwrap_or("?").to_string()).collect(),
            estimate: (json!(messages).to_string().len() / 3) as i64,
            classifier: request["response_format"]["json_schema"]["name"] == crate::translate::ROUTE_SCHEMA,
            stable: messages.iter().position(|m| m["role"] == "user").unwrap_or(messages.len()),
            tools: {
                let mut h = Sha256::new();
                h.update(request["tools"].to_string().as_bytes());
                hex(h)
            },
            vars: if variables && request["chat_template_kwargs"].is_object() { request["chat_template_kwargs"].to_string() } else { String::new() },
        }
    }
}

/// Two renderings of the same probe chat, reasoning on and off, part before its last user message
/// (`last_user`, the text of that message): the template variables are rendered early, so switching
/// them reads the whole prompt again (Inkling 2 Mini writes its effort level before the first user
/// message, Qwen3.8 27B drops a system line; defect 5, 2026-11-24). `false` when the marker is in
/// neither, so an unknown template keeps the behaviour of before.
pub fn variables_change_start(on: &str, off: &str, last_user: &str) -> bool {
    match (on.rfind(last_user), off.rfind(last_user)) {
        (Some(a), Some(b)) => on[..a] != off[..b],
        _ => false,
    }
}

/// The probe chat for [`variables_change_start`]: a system, a question, an answer, a question.
const PROBE_LAST: &str = "earendel-probe-question-2";

/// The efforts the «off» probe tries, in order, for a model whose family the engine has not told
/// ([`SlotCache::set_thinking_off`]): «none» (Inkling 2 Mini and the families that read it), then «off», for
/// a template that raises on «none» (Qwen4-35B-A3B takes only off, low, high, xhigh: 2026-12-05).
const OFF_EFFORTS: [&str; 2] = ["none", "off"];

fn probe_body(router_id: &str, kwargs: &Value, off_effort: Option<&str>) -> Value {
    let mut vars = kwargs.as_object().cloned().unwrap_or_default();
    vars.insert("enable_thinking".into(), json!(off_effort.is_none()));
    match off_effort {
        None => {
            vars.remove("reasoning_effort");
        }
        Some(effort) => {
            vars.insert("reasoning_effort".into(), json!(effort));
        }
    }
    json!({
        "model": router_id,
        "messages": [
            {"role": "system", "content": "earendel-probe-system"},
            {"role": "user", "content": "earendel-probe-question-1"},
            {"role": "assistant", "content": "earendel-probe-answer"},
            {"role": "user", "content": PROBE_LAST},
        ],
        "chat_template_kwargs": vars,
    })
}

/// llama-server's `/apply-template` for `body`: the prompt it would read.
fn render(router_port: u16, body: &Value) -> Result<String, String> {
    let r = crate::http::call(router_port, "POST", "/apply-template", Some(body.to_string().as_bytes()), Some(Duration::from_secs(10)))
        .map_err(|e| format!("llama-server: {e}"))?;
    let status = r.status;
    let text = r.read_all().map_err(|e| e.to_string())?;
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    let v: Value = serde_json::from_slice(&text).map_err(|e| e.to_string())?;
    v["prompt"].as_str().map(str::to_string).ok_or_else(|| "no prompt".to_string())
}

/// llama-server's environment for `EARENDEL_SLOTS_DEBUG=1`: on a cache miss it logs the tokens
/// around the divergence, old and new (`LLAMA_SERVER_SLOTS_DEBUG`). Off by default: they are the
/// chat's text.
pub fn debug_env(get: &dyn Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    match get("EARENDEL_SLOTS_DEBUG").as_deref() {
        Some(v) if !v.is_empty() && v != "0" => vec![("LLAMA_SERVER_SLOTS_DEBUG".into(), "1".into())],
        _ => vec![],
    }
}

/// What a slot holds, as far as this process knows: the marks of its last request and its tokens.
#[derive(Debug, Clone, Default)]
pub struct Held {
    pub marks: Vec<String>,
    pub topic: String,
    pub tokens: i64,
    /// Read ahead by a prewarm (`crate::prewarm`): only the start, for the question to come.
    pub warm: bool,
    /// [`Shape::tools`] and [`Shape::vars`] of that request; empty when not known (a file from disk).
    pub tools: String,
    pub vars: String,
}

impl Held {
    /// What a slot holds after `shape`'s request read `tokens`.
    pub fn of(shape: &Shape, tokens: i64) -> Held {
        Held { marks: shape.marks.clone(), topic: shape.topic.clone(), tokens, warm: false, tools: shape.tools.clone(), vars: shape.vars.clone() }
    }
}

/// An answer's prompt as llama-server reports it: all its tokens, and those taken from the slot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub prompt: i64,
    pub cached: Option<i64>,
}

impl Usage {
    /// From a reply or a stream frame (`timings` on llama-server's last frame, `usage` otherwise).
    pub fn of(v: &Value) -> Usage {
        let t = &v["timings"];
        match (t["prompt_n"].as_i64(), t["cache_n"].as_i64()) {
            (None, None) => Usage {
                prompt: v["usage"]["prompt_tokens"].as_i64().unwrap_or(0),
                cached: v["usage"]["prompt_tokens_details"]["cached_tokens"].as_i64(),
            },
            (p, c) => Usage { prompt: p.unwrap_or(0) + c.unwrap_or(0), cached: c },
        }
    }

    /// The fuller of two frames' counts.
    pub fn merge(self, other: Usage) -> Usage {
        if other.prompt >= self.prompt {
            Usage { prompt: other.prompt, cached: other.cached.or(self.cached) }
        } else {
            self
        }
    }
}

/// Tokens read again below which a reply is not reported as a miss; also the room llama-server may
/// roll back to its checkpoint near the end of the last prompt (4 + one 512-token batch).
pub const MISS_TOKENS: i64 = 1024;

/// The miss line of an answer that read again more of its prompt than the slot's content explains
/// (ds4's diagnostics, 2026-11-02): tokens reused and read, what the slot held, the messages shared
/// and where the prompt parted from it. Counts and roles only, never the chat's text: the tokens
/// around the divergence go to llama-server's own log only with `EARENDEL_SLOTS_DEBUG=1`.
pub fn miss_line(router_id: &str, slot: usize, shape: &Shape, held: Option<&Held>, usage: Usage) -> Option<String> {
    let cached = usage.cached?;
    let recomputed = usage.prompt - cached;
    if recomputed < MISS_TOKENS || shape.marks.is_empty() {
        return None;
    }
    let head = format!("cache miss {router_id} slot {slot}: {cached} of {} prompt tokens reused ({recomputed} read again)", usage.prompt);
    let Some(h) = held else { return Some(format!("{head}; cold: the slot held nothing known")) };
    if h.marks.is_empty() {
        return Some(format!("{head}; the slot held {} tokens of unknown messages", h.tokens));
    }
    let depth = shared(&h.marks, &shape.marks);
    let held_messages = h.marks.len() - 1;
    let common = depth.saturating_sub(1);
    let reason = if depth == 0 {
        if !h.tools.is_empty() && h.tools != shape.tools {
            "tools changed".to_string()
        } else if !h.tools.is_empty() && h.vars != shape.vars {
            format!("template variables changed: {} → {}", if h.vars.is_empty() { "none" } else { &h.vars }, if shape.vars.is_empty() { "none" } else { &shape.vars })
        } else if h.topic == shape.topic {
            "tools changed".to_string()
        } else {
            "other chat".to_string()
        }
    } else if common >= held_messages {
        if cached + MISS_TOKENS >= h.tokens {
            return None;
        }
        "same messages, fewer tokens: the template rendered earlier text differently, or llama-server went back to a checkpoint".to_string()
    } else {
        // Before the first question another question means another chat; at or after it the two
        // cannot be told apart (LEARNINGS 2026-10-30: the document moved out of the first question).
        let first_user = shape.roles.iter().position(|r| r == "user").unwrap_or(0);
        let role = shape.roles.get(common).map_or("?", String::as_str);
        match (h.topic == shape.topic, common < first_user) {
            (true, _) => format!("message {common} ({role}) changed"),
            (false, true) => "other chat".to_string(),
            (false, false) => format!("message {common} ({role}) changed: another chat on the same start, or its first question rewritten"),
        }
    };
    Some(format!("{head}; the slot held {} tokens, {held_messages} messages, {common} shared; {reason}", h.tokens))
}

/// After an answer whose slot a prewarm filled: how much of its prompt it reused (the cache line).
pub fn reuse_line(router_id: &str, lease: &Lease, usage: Usage) -> Option<String> {
    let held = lease.held.as_ref().filter(|h| h.warm)?;
    let cached = usage.cached?;
    Some(format!(
        "cache {router_id} slot {}: reused {cached} of {} prompt tokens from the prewarm ({} held), read {}",
        lease.slot.unwrap_or(0),
        usage.prompt,
        held.tokens,
        usage.prompt - cached
    ))
}

/// The slot a request takes, and whether it already holds the request's chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pick {
    pub slot: usize,
    pub holds_key: bool,
}

/// A free slot for `key` among `n`: the one holding that chat, else an empty one, else the lowest
/// free one (its chat is saved on disk). `None` when every slot is busy: llama-server queues it.
pub fn pick(n: usize, holds: &HashMap<usize, String>, busy: &[usize], key: &str) -> Option<Pick> {
    let free: Vec<usize> = (0..n.max(1)).filter(|s| !busy.contains(s)).collect();
    if let Some(&slot) = free.iter().find(|s| holds.get(s).map(String::as_str) == Some(key)) {
        return Some(Pick { slot, holds_key: true });
    }
    let slot = free.iter().find(|s| !holds.contains_key(s)).or(free.first())?;
    Some(Pick { slot: *slot, holds_key: false })
}

/// A request's hold on a slot, from [`SlotCache::acquire`] to [`SlotCache::release`].
#[derive(Debug, Clone)]
pub struct Lease {
    /// `None`: every slot was busy; the request goes without `id_slot` and nothing is saved.
    pub slot: Option<usize>,
    pub key: String,
    /// What was restored, for the log.
    pub note: Option<String>,
    pub shape: Shape,
    /// What the slot held when the request was sent (after any restore).
    pub held: Option<Held>,
    pub started: std::time::Instant,
    /// A prewarm's lease: its slot will hold the start only ([`SlotCache::acquire_start`]).
    pub warm: bool,
}

struct Unsaved {
    /// A compact classifier primer is the only speculative prefix worth
    /// persisting at the first free maintenance tick.
    save_when_free: bool,
    /// The file's key: the chat's, or `anchor-<mark>` for a stable start.
    key: String,
    at: std::time::Instant,
    tokens: i64,
    marks: Vec<String>,
    topic: String,
    tools: String,
    vars: String,
}

impl Unsaved {
    fn of(key: &str, tokens: i64, shape: &Shape) -> Unsaved {
        Unsaved { save_when_free: false, key: key.into(), at: std::time::Instant::now(), tokens, marks: shape.marks.clone(), topic: shape.topic.clone(),
            tools: shape.tools.clone(), vars: shape.vars.clone() }
    }
}

/// A saved file's start, from the marks file beside it.
struct Saved {
    name: String,
    held: Held,
    bytes: u64,
    /// The slot count of the load that saved it; `None` from an engine before 2026-11-02.
    slots: Option<usize>,
    /// The load that saved it ([`SlotCache::set_load`]); `None` from an engine before 2026-11-24.
    load: Option<String>,
}

/// Attribution kept inside the engine while it arbitrates a slot.
#[derive(Default, Clone)]
pub(crate) struct Turn {
    pub job: bool,
    pub chat: Option<String>,
    pub message: Option<String>,
}

struct Active {
    turn: Turn,
    invalidated: bool,
}

struct Waiter {
    ticket: u64,
    since: std::time::Instant,
    turn: Turn,
}

struct Wait<'a> {
    connected: &'a dyn Fn() -> bool,
    cap: Duration,
    turn: Turn,
}

#[derive(Clone, Copy, Default)]
struct Snapshot {
    tokens: i64,
    /// Successful restores for this key, excluding fallback matches on another chat.
    returns: u8,
}

#[derive(Default)]
struct State {
    /// What each model's slots hold now, as far as this process knows.
    holds: HashMap<String, HashMap<usize, String>>,
    slots: HashMap<String, usize>,
    /// Slots holding a long chat (or an anchor) not saved since its last answer.
    unsaved: HashMap<String, HashMap<usize, Unsaved>>,
    on_disk: HashMap<String, Snapshot>,
    /// Reserve before I/O, at most one extra write per idle interval across all slots.
    early_refresh: Option<std::time::Instant>,
    /// Bytes this process has written to the folder.
    written: u64,
    held: HashMap<String, HashMap<usize, Held>>,
    /// The model each router id loads now ([`SlotCache::set_load`]).
    loads: HashMap<String, String>,
    /// Whether each model's template renders its variables before the messages
    /// ([`variables_change_start`]), probed once per load.
    early_variables: HashMap<String, bool>,
    /// The template variables each model's family reads for «no reasoning» ([`SlotCache::set_thinking_off`]).
    thinking_off: HashMap<String, serde_json::Map<String, Value>>,
    /// Requests waiting for a slot of each model ([`SlotCache::acquire_request_waiting`]), by
    /// ticket. Personal requests precede queued job steps on a single slot, FIFO within each group.
    queue: HashMap<String, std::collections::VecDeque<Waiter>>,
    active: HashMap<String, HashMap<usize, Active>>,
    next_ticket: u64,
}

/// A chat's file is written again only with at least this many new tokens, or a tenth more: fewer
/// are cheaper to reread after a restore than 1.5-2.9 GB of Heavy's slot to write (final25's day:
/// 790 saves in engine.log).
pub const RESAVE_TOKENS: i64 = 2048;

/// A request this long that ended without its prompt counted (cut by the time limit, the caller
/// gone) has read some of it into the slot: that is kept like an answered chat (2026-11-02, a 212 KB
/// attachment read up to 52K tokens and lost at the 120 s limit).
pub const CUT_AFTER: Duration = Duration::from_secs(15);

/// The tokens of a slot cut while reading: unknown until llama-server saves it (`n_saved`).
const UNKNOWN_TOKENS: i64 = i64::MAX / 4;

/// A prompt at least this long whose stable start no saved file holds is kept as that start's
/// anchor (ds4 anchors prompts of 512-30000 tokens).
pub const ANCHOR_TOKENS: i64 = 512;

pub fn worth_saving(tokens: i64, on_disk: Option<i64>) -> bool {
    match on_disk {
        None => true,
        Some(saved) => tokens >= saved + RESAVE_TOKENS.max(saved / 10),
    }
}

pub struct SlotCache {
    dir: PathBuf,
    max_bytes: u64,
    /// Prompts shorter than this are cheap to reread and are not saved.
    min_tokens: i64,
    /// A chat idle this long is saved (so a restart finds it).
    idle: Duration,
    state: Mutex<State>,
    /// Signalled whenever a slot becomes free, for the requests waiting for one.
    freed: Condvar,
}

impl SlotCache {
    pub fn new(dir: PathBuf, max_bytes: u64, min_tokens: i64) -> SlotCache {
        let _ = std::fs::create_dir_all(&dir);
        let cache = SlotCache { dir, max_bytes, min_tokens, idle: Duration::from_secs(600), state: Mutex::new(State::default()), freed: Condvar::new() };
        // A folder left over the budget (a smaller budget, files of an older engine) is pruned now.
        cache.prune();
        cache
    }

    /// The same cache saving chats idle for `idle` instead of ten minutes.
    pub fn with_idle(mut self, idle: Duration) -> SlotCache {
        self.idle = idle;
        self
    }

    /// Saves `slot` of `router_id` when it holds an unsaved chat; the log line, if any.
    fn save_unsaved(&self, router_port: u16, router_id: &str, slot: usize, switching: bool) -> Option<String> {
        let Unsaved { key, tokens, marks, topic, tools, vars, .. } = self.state().unsaved.get_mut(router_id)?.remove(&slot)?;
        let name = Self::file_name(router_id, &key);
        let path = self.dir.join(&name);
        let known = path.is_file().then(|| self.state().on_disk.get(&name).copied()).flatten();
        let on_disk = known.map(|s| s.tokens);
        // Restoring touches the bin file but leaves the age of the marks intact.
        let age = switching.then(|| std::fs::metadata(self.dir.join(marks_name(&name))).ok()?.modified().ok()?.elapsed().ok()).flatten();
        if !worth_saving(tokens, on_disk) || age.is_some_and(|a| a < self.idle) {
            // A compacted job can keep the same key but lose most of its prefix. Restoring the
            // pre-compaction file then forces another prefill after every tool that takes the slot.
            // Compare only this file, and only on a substantial drop: n_saved includes the reply,
            // while tokens counts the prompt alone. Ordinary edits to a short tail must stay cheap.
            let shrank = on_disk.is_some_and(|saved| saved - tokens >= RESAVE_TOKENS);
            if shrank {
                if self.same_prefix(&name, &marks) != Some(false) {
                    return None;
                }
            } else if !known.is_some_and(|snapshot| self.reserve_refresh(&name, snapshot, tokens, &marks, age)) {
                return None;
            }
        }
        let outcome = slot_action(router_port, router_id, slot, "save", &name);
        let total = {
            let mut st = self.state();
            if let Ok(text) = &outcome {
                let reply: Value = serde_json::from_str(text).unwrap_or(Value::Null);
                st.written += reply["n_written"].as_u64().unwrap_or(0);
                let saved = reply["n_saved"].as_i64().unwrap_or(if tokens == UNKNOWN_TOKENS { 0 } else { tokens });
                st.on_disk.insert(name.clone(), Snapshot { tokens: saved, returns: 0 });
                // Beside the file, its start: hashes only, for the longest-start lookup after a restart.
                // and the slot count: llama-server keeps one KV stream per slot and refuses a file of
                // another count («n_stream mismatch»).
                let mut start = json!({"model": router_id, "marks": marks, "topic": topic, "tools": tools, "vars": vars, "tokens": saved, "slots": st.slots.get(router_id).copied().unwrap_or(1)});
                if let Some(load) = st.loads.get(router_id) {
                    start["load"] = json!(load);
                }
                let _ = std::fs::write(self.dir.join(marks_name(&name)), start.to_string());
            }
            st.written as f64 / 1e9
        };
        self.prune();
        Some(format!("save {name} from slot {slot}: {} ({total:.1} GB written this session)", outcome.unwrap_or_else(|e| e)))
    }

    /// Before `router_id` is unloaded: every slot holding an unsaved chat is saved.
    pub fn save_all(&self, router_port: u16, router_id: &str) -> Vec<String> {
        let slots: Vec<usize> = self.state().unsaved.get(router_id).map(|m| m.keys().copied().collect()).unwrap_or_default();
        slots.into_iter().filter_map(|s| self.save_unsaved(router_port, router_id, s, false)).collect()
    }

    /// Save a fresh classifier anchor before the next switch, when possible.
    /// Chats and other long prompts retain their usual idle interval.
    pub fn save_idle(&self, router_port: u16) -> Vec<String> {
        let ready = |u: &Unsaved| u.save_when_free || u.at.elapsed() >= self.idle;
        let due: Vec<(String, usize)> = self.state().unsaved.iter()
            .flat_map(|(id, slots)| slots.iter().filter(|(_, u)| ready(u)).map(move |(slot, _)| (id.clone(), *slot)))
            .collect();
        due.into_iter().filter_map(|(id, slot)| {
            {
                let mut st = self.state();
                let still_due = st.unsaved.get(&id).and_then(|slots| slots.get(&slot)).is_some_and(ready);
                if !still_due || st.active.get(&id).is_some_and(|m| m.contains_key(&slot)) || st.queue.get(&id).is_some_and(|q| !q.is_empty()) {
                    return None;
                }
                // Reserve only the slot being saved. Other models may start immediately.
                st.active.entry(id.clone()).or_default().insert(slot, Active { turn: Turn::default(), invalidated: false });
            }
            let line = self.save_unsaved(router_port, &id, slot, false);
            self.finished(&mut self.state(), &id, slot);
            line
        }).collect()
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn file_name(router_id: &str, key: &str) -> String {
        format!("{router_id}-{key}.bin")
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The model was loaded with `n` slots (`parallel = n`).
    pub fn set_slots(&self, router_id: &str, n: usize) {
        self.state().slots.insert(router_id.into(), n.max(1));
    }

    /// The model `router_id` loads now: its file, context and KV cache type ([`load_of`]). Recorded
    /// beside each file it saves; a file of another load is never restored into this one.
    pub fn set_load(&self, router_id: &str, load: &str) {
        let mut st = self.state();
        if st.loads.get(router_id).map(String::as_str) != Some(load) {
            st.early_variables.remove(router_id);
        }
        st.loads.insert(router_id.into(), load.into());
    }

    /// What `router_id`'s family reads for «no reasoning» (`earendel_core::thinking::apply` with false):
    /// the template probe renders its «off» with these, never with an effort the family does not take.
    /// A change forgets the probe's answer.
    pub fn set_thinking_off(&self, router_id: &str, vars: serde_json::Map<String, Value>) {
        let mut st = self.state();
        if st.thinking_off.get(router_id) != Some(&vars) {
            st.early_variables.remove(router_id);
            st.thinking_off.insert(router_id.into(), vars);
        }
    }

    /// Whether `request`'s template variables belong to its chat's start: the model's template
    /// renders them before the messages. Probed with `/apply-template` the first time a request of
    /// this model carries variables; a failed probe counts as no (the behaviour of before).
    pub fn variables_in_start(&self, router_port: u16, router_id: &str, request: &Value) -> bool {
        if !request["chat_template_kwargs"].is_object() {
            return false;
        }
        if let Some(known) = self.state().early_variables.get(router_id) {
            return *known;
        }
        let kwargs = &request["chat_template_kwargs"];
        let family_off = self.state().thinking_off.get(router_id).cloned();
        let off = || {
            // The family's own «off» when the engine told it: Qwen4-35B-A3B refuses «none» (rc.3).
            if let Some(vars) = &family_off {
                let mut body = probe_body(router_id, kwargs, None);
                let merged = body["chat_template_kwargs"].as_object_mut().expect("probe variables");
                merged.remove("enable_thinking");
                merged.remove("reasoning_effort");
                merged.extend(vars.clone());
                return render(router_port, &body);
            }
            let mut last = Err("no probe".to_string());
            for effort in OFF_EFFORTS {
                last = render(router_port, &probe_body(router_id, kwargs, Some(effort)));
                if last.is_ok() {
                    break;
                }
            }
            last
        };
        let early = match (render(router_port, &probe_body(router_id, kwargs, None)), off()) {
            (Ok(on), Ok(off)) => variables_change_start(&on, &off, PROBE_LAST),
            (Err(e), _) | (_, Err(e)) => {
                eprintln!("[earendel-engine] {router_id}: the template could not be probed ({e}); reasoning on and off share one chat cache");
                false
            }
        };
        if early {
            eprintln!("[earendel-engine] {router_id}: its template renders the reasoning switch before the messages; a turn without reasoning keeps its own slot cache");
        }
        self.state().early_variables.insert(router_id.into(), early);
        early
    }

    pub fn slots(&self, router_id: &str) -> usize {
        self.state().slots.get(router_id).copied().unwrap_or(1)
    }

    /// Before a request: take a free slot and restore this chat's saved slot into it when it holds
    /// something else.
    pub fn acquire(&self, router_port: u16, router_id: &str, key: &str) -> Lease {
        self.take(router_port, router_id, key, Shape::default())
    }

    /// [`acquire`](Self::acquire) for an OpenAI request: its chat's key and its shape. `None`
    /// without a user message.
    pub fn acquire_request(&self, router_port: u16, router_id: &str, request: &Value) -> Option<Lease> {
        request["messages"].as_array()?.iter().find(|m| m["role"] == "user")?;
        let variables = self.variables_in_start(router_port, router_id, request);
        let key = prefix_key_with(router_id, request, variables)?;
        Some(self.take(router_port, router_id, &key, Shape::of_with(router_id, request, variables)))
    }

    /// [`acquire_request`](Self::acquire_request) that waits, while `keep_waiting` holds and for at
    /// most `cap`, when every slot is busy, instead of going with no slot. Collaudo 2026-11-25: a
    /// question from another chat went to llama-server with no slot during a job's 199 s turn, waited
    /// in its queue, then replaced the job's prompt unseen (nothing saved), and the job's next turn
    /// read 17,656 tokens again. Waiting here, the chat the slot holds is saved before the question
    /// takes it. Waiting requests take a slot in the order they came: the job's next turn, a few
    /// milliseconds after its answer, does not pass a question that waited the whole turn. A lease
    /// without a slot indicates that the caller left or this caller-supplied cap expired.
    pub fn acquire_request_waiting(&self, router_port: u16, router_id: &str, request: &Value, keep_waiting: &dyn Fn() -> bool, cap: Duration) -> Option<Lease> {
        self.acquire_turn(router_port, router_id, request, keep_waiting, cap, Turn::default())
    }

    /// Wait before changing the slot, including requests with no user message (a system-only
    /// classifier, for example). Their full prompt identifies their snapshot.
    pub(crate) fn acquire_turn(&self, router_port: u16, router_id: &str, request: &Value, connected: &dyn Fn() -> bool, cap: Duration, turn: Turn) -> Option<Lease> {
        let variables = self.variables_in_start(router_port, router_id, request);
        let shape = Shape::of_with(router_id, request, variables);
        let key = prefix_key_with(router_id, request, variables).or_else(|| shape.marks.last().cloned())?;
        Some(self.take_with(router_port, router_id, &key, shape, Some(Wait { connected, cap, turn })))
    }

    /// The holder of the single slot and the message waiting for it, without prompt text.
    pub fn waiting(&self) -> Vec<Value> {
        let st = self.state();
        let mut rows = vec![];
        for (model, queue) in &st.queue {
            if st.slots.get(model).copied().unwrap_or(1) != 1 {
                continue;
            }
            let Some(holder) = st.active.get(model).and_then(|m| m.get(&0)) else { continue };
            for waiter in queue {
                rows.push(json!({"model":model, "turn":waiter.turn.message, "reason":if holder.turn.job { "job_step" } else { "chat_turn" },
                    "chat":holder.turn.chat, "elapsed_ms":waiter.since.elapsed().as_millis() as u64}));
            }
        }
        rows
    }

    /// Requests of `router_id` waiting for a free slot now.
    pub fn queued(&self, router_id: &str) -> usize {
        self.state().queue.get(router_id).map_or(0, |q| q.len())
    }

    /// How long each request of every model has waited for a free slot, in ms (`/earendel/reading`'s
    /// `queued_ms`): the host matches an answer's own wait with one of them.
    pub fn queued_ms(&self) -> Vec<u64> {
        self.state().queue.values().flatten().map(|w| w.since.elapsed().as_millis() as u64).collect()
    }

    /// A free slot for `key`, marked busy; with `wait`, the request queues for one (see
    /// [`acquire_request_waiting`](Self::acquire_request_waiting)).
    fn choose(&self, router_id: &str, key: &str, wait: Option<Wait<'_>>) -> Option<Pick> {
        let free = |st: &mut State, turn: &Turn| {
            let n = st.slots.get(router_id).copied().unwrap_or(1);
            let holds = st.holds.get(router_id).cloned().unwrap_or_default();
            let busy: Vec<usize> = st.active.get(router_id).into_iter().flat_map(|slots| slots.keys().copied()).collect();
            let chosen = pick(n, &holds, &busy, key);
            if let Some(p) = chosen {
                st.active.entry(router_id.into()).or_default().insert(p.slot, Active { turn: turn.clone(), invalidated: false });
            }
            chosen
        };
        let mut st = self.state();
        let Some(wait) = wait else { return free(&mut st, &Turn::default()) };
        if st.queue.get(router_id).is_none_or(|q| q.is_empty()) {
            if let Some(p) = free(&mut st, &wait.turn) {
                return Some(p);
            }
        }
        let ticket = st.next_ticket;
        st.next_ticket += 1;
        let since = std::time::Instant::now();
        let single = st.slots.get(router_id).copied().unwrap_or(1) == 1;
        let queue = st.queue.entry(router_id.into()).or_default();
        let position = if single && !wait.turn.job { queue.iter().position(|w| w.turn.job) } else { None };
        queue.insert(position.unwrap_or(queue.len()), Waiter { ticket, since, turn: wait.turn.clone() });
        loop {
            // A caller that left takes no slot: nothing saved for a request never sent.
            if since.elapsed() >= wait.cap || !(wait.connected)() {
                if let Some(q) = st.queue.get_mut(router_id) {
                    q.retain(|w| w.ticket != ticket);
                }
                self.freed.notify_all();
                return None;
            }
            if st.queue.get(router_id).and_then(|q| q.front()).map(|w| w.ticket) == Some(ticket) {
                if let Some(p) = free(&mut st, &wait.turn) {
                    st.queue.get_mut(router_id).map(|q| q.pop_front());
                    // The next in line may find another free slot.
                    self.freed.notify_all();
                    return Some(p);
                }
            }
            st = self.freed.wait_timeout(st, Duration::from_millis(250)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
        }
    }

    fn take(&self, router_port: u16, router_id: &str, key: &str, shape: Shape) -> Lease {
        self.take_with(router_port, router_id, key, shape, None)
    }

    fn take_with(&self, router_port: u16, router_id: &str, key: &str, shape: Shape, wait: Option<Wait<'_>>) -> Lease {
        let started = std::time::Instant::now();
        let chosen = self.choose(router_id, key, wait);
        let Some(chosen) = chosen else { return Lease { slot: None, key: key.into(), note: None, shape, held: None, started, warm: false } };
        let mut note = None;
        // The slot still holds this chat when it is the one not saved since its last answer, though a
        // request ended without an answer made it unknown (final22: every question on a long document
        // saved 65,000 tokens and restored the very file it had just written, 2.5-3.3 s each).
        let unsaved_here = {
            let mut st = self.state();
            let same = st.unsaved.get(router_id).and_then(|m| m.get(&chosen.slot)).is_some_and(|u| u.key == key);
            if same && !chosen.holds_key {
                st.holds.entry(router_id.into()).or_default().insert(chosen.slot, key.into());
            }
            same
        };
        // A prewarm read this request's start into the slot (no other chat is in it): the request
        // continues it as it is, nothing saved or restored; its own answer is saved when needed.
        let warm_start = {
            let mut st = self.state();
            let held = st.held.get(router_id).and_then(|m| m.get(&chosen.slot)).cloned();
            let starts_here = !chosen.holds_key && held.as_ref().is_some_and(|h| h.warm && h.marks.len() > 1 && shared(&h.marks, &shape.marks) == h.marks.len());
            if let (true, Some(h)) = (starts_here, held) {
                st.holds.entry(router_id.into()).or_default().insert(chosen.slot, key.into());
                if let Some(m) = st.unsaved.get_mut(router_id) {
                    m.remove(&chosen.slot);
                }
                note = Some(format!("slot {} holds this request's start (prewarmed, {} tokens, {} messages): kept as it is", chosen.slot, h.tokens, h.marks.len() - 1));
            }
            starts_here
        };
        if !chosen.holds_key && !unsaved_here && !warm_start {
            // Refresh the incoming file's LRU position before saving the outgoing chat. At
            // the folder limit, pruning must not evict the very file we are about to restore.
            let name = Self::file_name(router_id, key);
            touch(&self.dir.join(&name));
            note = self.save_unsaved(router_port, router_id, chosen.slot, true);
            let fits = self.saved(router_id).iter().find(|f| f.name == name).is_none_or(|f| self.fits(router_id, f));
            if !fits {
                // A previous load's snapshot cannot spare a write of this load's first prefix.
                self.state().on_disk.remove(&name);
            }
            if self.dir.join(&name).is_file() && fits {
                let outcome = self.restore(router_port, router_id, chosen.slot, &name);
                if let Ok(text) = &outcome {
                    let restored = serde_json::from_str::<Value>(text).ok().and_then(|v| v["n_restored"].as_i64());
                    let mut st = self.state();
                    st.holds.entry(router_id.into()).or_default().insert(chosen.slot, key.into());
                    if let Some(n) = restored {
                        let record = st.on_disk.entry(name.clone()).or_default();
                        record.returns = if record.tokens == n { record.returns.saturating_add(1) } else { 1 };
                        record.tokens = n;
                    }
                    drop(st);
                    let start = self.saved(router_id).into_iter().find(|f| f.name == name).map(|f| f.held).unwrap_or_default();
                    self.state().held.entry(router_id.into()).or_default().insert(chosen.slot, Held { tokens: restored.unwrap_or(0), ..start });
                    touch(&self.dir.join(&name));
                }
                let line = format!("restore {name} into slot {}: {}", chosen.slot, outcome.unwrap_or_else(|e| e));
                note = Some(note.map_or(line.clone(), |saved| format!("{saved}; {line}")));
            } else if let Some(best) = self.longest_start(router_id, chosen.slot, &shape) {
                // No file of this chat: the one sharing the longest start (an anchor, or another chat
                // on the same system and tools), when it shares more than the slot holds now.
                let outcome = self.restore(router_port, router_id, chosen.slot, &best.name);
                let common = shared(&best.held.marks, &shape.marks) - 1;
                if let Ok(text) = &outcome {
                    let restored = serde_json::from_str::<Value>(text).ok().and_then(|v| v["n_restored"].as_i64());
                    let file_key = best.name.trim_start_matches(&format!("{router_id}-")).trim_end_matches(".bin").to_string();
                    let mut st = self.state();
                    st.holds.entry(router_id.into()).or_default().insert(chosen.slot, file_key);
                    st.held.entry(router_id.into()).or_default().insert(chosen.slot, Held { tokens: restored.unwrap_or(best.held.tokens), ..best.held.clone() });
                    drop(st);
                    touch(&self.dir.join(&best.name));
                }
                let line = format!("restore {} into slot {} ({common} of {} messages shared): {}", best.name, chosen.slot, shape.roles.len(), outcome.unwrap_or_else(|e| e));
                note = Some(note.map_or(line.clone(), |saved| format!("{saved}; {line}")));
            }
        }
        let held = self.state().held.get(router_id).and_then(|m| m.get(&chosen.slot)).cloned();
        Lease { slot: Some(chosen.slot), key: key.into(), note, shape, held, started, warm: false }
    }

    /// Before a prewarm (`crate::prewarm`): a slot for `request`'s start only, the messages before
    /// its first question, kept as that start's anchor. `None` without a user message.
    pub fn acquire_start(&self, router_port: u16, router_id: &str, request: &Value) -> Option<Lease> {
        let variables = self.variables_in_start(router_port, router_id, request);
        let mut shape = Shape::of_with(router_id, request, variables);
        if shape.stable >= shape.roles.len() {
            return None;
        }
        shape.marks.truncate(shape.stable + 1);
        shape.roles.truncate(shape.stable);
        shape.topic = String::new();
        let key = format!("anchor-{}", shape.marks[shape.stable]);
        let mut lease = self.take(router_port, router_id, &key, shape);
        lease.warm = true;
        Some(lease)
    }

    /// Free the reservation even when a concurrent load discarded this turn's KV contents.
    fn finished(&self, st: &mut State, id: &str, slot: usize) -> bool {
        let active = st.active.get_mut(id).and_then(|m| m.remove(&slot));
        self.freed.notify_all();
        active.is_some_and(|a| !a.invalidated)
    }

    /// After an answer: the slot holds this chat and is free again. A long chat is marked unsaved:
    /// it is written only when needed (see the module docs), never here.
    pub fn release(&self, router_port: u16, router_id: &str, lease: &Lease, prompt_tokens: i64) -> Option<String> {
        self.release_with(router_port, router_id, lease, Usage { prompt: prompt_tokens, cached: None })
    }

    /// [`release`](Self::release) with llama-server's counts; the miss line, if the answer read
    /// again more of its prompt than the slot's content explains ([`miss_line`]).
    pub fn release_with(&self, _router_port: u16, router_id: &str, lease: &Lease, usage: Usage) -> Option<String> {
        let Some(slot) = lease.slot else {
            self.slotless_ran(router_id);
            return None;
        };
        let line = miss_line(router_id, slot, &lease.shape, lease.held.as_ref(), usage);
        if usage.prompt <= 0 && self.was_cut(lease) {
            self.keep_cut(router_id, slot, lease);
            return line;
        }
        let prompt_tokens = usage.prompt;
        // A deliberately primed classifier has only about 110 tokens. Keep its anchor
        // through a job taking the only slot, including when a turn reused it first.
        let classifier = lease.shape.classifier && prompt_tokens > 0;
        // An unused short chat prewarm is speculative. Keep it in memory only:
        // a different first question should not wait for a disk write. Once
        // used, the actual chat below can supply its normal persistent anchor.
        let anchor = prompt_tokens < self.min_tokens
            && (classifier || !lease.warm && prompt_tokens >= ANCHOR_TOKENS)
            && self.needs_anchor(router_id, &lease.shape);
        let mut st = self.state();
        if !self.finished(&mut st, router_id, slot) {
            return line;
        }
        st.holds.entry(router_id.into()).or_default().insert(slot, lease.key.clone());
        let held = Held { warm: lease.warm, ..Held::of(&lease.shape, prompt_tokens) };
        st.held.entry(router_id.into()).or_default().insert(slot, held);

        let unsaved = st.unsaved.entry(router_id.into()).or_default();
        if prompt_tokens >= self.min_tokens {
            unsaved.insert(slot, Unsaved::of(&lease.key, prompt_tokens, &lease.shape));
        } else if anchor {
            // Short, but its stable start is on no file yet: kept as that start's anchor.
            let key = format!("anchor-{}", lease.shape.marks[lease.shape.stable]);
            let mut entry = Unsaved::of(&key, prompt_tokens, &lease.shape);
            entry.save_when_free = classifier && lease.warm;
            unsaved.insert(slot, entry);
        } else {
            unsaved.remove(&slot);
        }
        line
    }

    /// A long request that ended before its prompt was counted ([`CUT_AFTER`]).
    fn was_cut(&self, lease: &Lease) -> bool {
        lease.started.elapsed() >= CUT_AFTER && lease.shape.estimate >= self.min_tokens
    }

    /// The slot holds what the cut request read of its prompt: kept as that chat, unsaved, to be
    /// written when needed like an answered one.
    fn keep_cut(&self, router_id: &str, slot: usize, lease: &Lease) {
        let mut st = self.state();
        if !self.finished(&mut st, router_id, slot) {
            return;
        }
        st.holds.entry(router_id.into()).or_default().insert(slot, lease.key.clone());
        let held = Held { warm: lease.warm, ..Held::of(&lease.shape, 0) };
        st.held.entry(router_id.into()).or_default().insert(slot, held);
        st.unsaved.entry(router_id.into()).or_default().insert(slot, Unsaved::of(&lease.key, UNKNOWN_TOKENS, &lease.shape));
    }

    /// A request that failed before an answer: its slot is free again, holding nothing known,
    /// unless it was long enough to have read part of its prompt ([`CUT_AFTER`]).
    pub fn abandon(&self, router_id: &str, lease: &Lease) {
        let Some(slot) = lease.slot else {
            // It may have run in a slot before it failed (a stream cut midway).
            return self.slotless_ran(router_id);
        };
        if self.was_cut(lease) {
            return self.keep_cut(router_id, slot, lease);
        }
        let mut st = self.state();
        if !self.finished(&mut st, router_id, slot) {
            return;
        }
        if let Some(holds) = st.holds.get_mut(router_id) {
            holds.remove(&slot);
        }
        if let Some(held) = st.held.get_mut(router_id) {
            held.remove(&slot);
        }
    }

    /// The model was loaded or unloaded: its slots are empty.
    pub fn forget(&self, router_id: &str) {
        let mut st = self.state();
        st.holds.remove(router_id);
        st.held.remove(router_id);
        // A preload may be requested while a turn is answering. Losing the cached state
        // does not release that request's hold on the upstream slot.
        for active in st.active.get_mut(router_id).into_iter().flat_map(|m| m.values_mut()) {
            active.invalidated = true;
        }
        st.unsaved.remove(router_id);
        self.freed.notify_all();
    }

    /// A request sent with no slot ran in one llama-server chose: whatever a free slot held may be
    /// gone, and saving it now would write the other request's tokens under that chat's name. No free
    /// slot is trusted to hold a chat any more; the next turn of each restores its file, if any.
    fn slotless_ran(&self, router_id: &str) {
        let mut st = self.state();
        let busy: Vec<usize> = st.active.get(router_id).into_iter().flat_map(|slots| slots.keys().copied()).collect();
        if let Some(m) = st.holds.get_mut(router_id) {
            m.retain(|s, _| busy.contains(s));
        }
        if let Some(m) = st.held.get_mut(router_id) {
            m.retain(|s, _| busy.contains(s));
        }
        if let Some(m) = st.unsaved.get_mut(router_id) {
            m.retain(|s, _| busy.contains(s));
        }
    }

    /// Unknown metadata must never be treated as evidence of growth or compaction.
    fn same_prefix(&self, name: &str, marks: &[String]) -> Option<bool> {
        if marks.is_empty() {
            return None;
        }
        let bytes = std::fs::read(self.dir.join(marks_name(name))).ok()?;
        let saved: Value = serde_json::from_slice(&bytes).ok()?;
        let old = saved["marks"].as_array()?;
        (!old.is_empty() && old.iter().all(Value::is_string)).then(||
            old.len() <= marks.len() && old.iter().zip(marks).all(|(a, b)| a.as_str() == Some(b.as_str())))
    }

    /// After repeated returns (for example after image tools), reading a growing tail can
    /// take much longer than saving it. A switch may refresh a known, unchanged prefix once
    /// halfway through the usual interval. Estimate bytes from the real file with room for
    /// a reply. This is an admission estimate, not a hard bound on llama-server's output.
    fn reserve_refresh(&self, name: &str, saved: Snapshot, tokens: i64, marks: &[String], age: Option<Duration>) -> bool {
        if saved.returns < 2 || saved.tokens <= 0 || tokens == UNKNOWN_TOKENS
            || !age.is_some_and(|a| a >= self.idle / 2 && a < self.idle)
            || !worth_saving(tokens, Some(saved.tokens)) || self.same_prefix(name, marks) != Some(true)
        {
            return false;
        }
        let Ok(file) = self.dir.join(name).metadata() else { return false };
        let estimate = (file.len() as u128 * (tokens as u128 + RESAVE_TOKENS as u128)).div_ceil(saved.tokens as u128);
        if estimate == 0 || estimate > self.max_bytes.min(2_000_000_000) as u128 {
            return false;
        }
        let mut st = self.state();
        if st.early_refresh.is_some_and(|at| at.elapsed() < self.idle) {
            return false;
        }
        st.early_refresh = Some(std::time::Instant::now());
        true
    }

    /// The saved files of `router_id` with their start (the marks file beside each).
    fn saved(&self, router_id: &str) -> Vec<Saved> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return vec![] };
        entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let file = e.file_name().to_string_lossy().to_string();
                let name = format!("{}.bin", file.strip_suffix(".marks")?);
                let v: Value = serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()?;
                if v["model"] != router_id {
                    return None;
                }
                let bytes = std::fs::metadata(self.dir.join(&name)).ok()?.len();
                let marks = v["marks"].as_array()?.iter().filter_map(|m| m.as_str().map(str::to_string)).collect();
                let held = Held { marks, topic: v["topic"].as_str().unwrap_or("").into(), tokens: v["tokens"].as_i64().unwrap_or(0),
                    tools: v["tools"].as_str().unwrap_or("").into(), vars: v["vars"].as_str().unwrap_or("").into(), ..Held::default() };
                Some(Saved { name, held, bytes, slots: v["slots"].as_u64().map(|n| n as usize), load: v["load"].as_str().map(str::to_string) })
            })
            .collect()
    }

    /// `file` can be restored into the current load of `router_id`: saved with its slot count, or
    /// with no count known (tried once, see [`restore`](Self::restore)), and, once the load is known
    /// ([`set_load`](Self::set_load)), by that same load. 2026-11-24: the router id stays when «Usa per»
    /// changes Heavy's file, and files of the old one were refused («Unable to restore slot»).
    fn fits(&self, router_id: &str, file: &Saved) -> bool {
        let same_load = match self.state().loads.get(router_id) {
            Some(now) => file.load.as_deref() == Some(now.as_str()),
            None => true,
        };
        same_load && file.slots.is_none_or(|n| n == self.slots(router_id))
    }

    /// Restores `name` into `slot`; a file llama-server refuses to load («Unable to restore slot»)
    /// is removed with its marks, so it is not tried again on every request.
    fn restore(&self, router_port: u16, router_id: &str, slot: usize, name: &str) -> Result<String, String> {
        let outcome = slot_action(router_port, router_id, slot, "restore", name);
        if let Err(e) = &outcome {
            if e.contains("Unable to restore slot") && std::fs::remove_file(self.dir.join(name)).is_ok() {
                let _ = std::fs::remove_file(self.dir.join(marks_name(name)));
                self.state().on_disk.remove(name);
                return Err(format!("{e} (file removed)"));
            }
        }
        outcome
    }

    /// The saved file sharing the most messages with `shape`, at least its whole stable start and
    /// more than `slot` holds now; the smaller file on a tie. llama-server reuses a hybrid model's
    /// state only at a checkpoint (the start of a user message, or near the prompt's end), so a
    /// shorter shared start is no use.
    fn longest_start(&self, router_id: &str, slot: usize, shape: &Shape) -> Option<Saved> {
        if shape.stable == 0 || shape.marks.len() <= shape.stable {
            return None;
        }
        let in_slot = self.state().held.get(router_id).and_then(|m| m.get(&slot)).map_or(0, |h| shared(&h.marks, &shape.marks).saturating_sub(1));
        self.saved(router_id)
            .into_iter()
            .filter(|f| self.fits(router_id, f))
            .map(|f| (shared(&f.held.marks, &shape.marks).saturating_sub(1), f))
            .filter(|(common, _)| *common >= shape.stable && *common > in_slot)
            .max_by(|(a, f), (b, g)| a.cmp(b).then(g.bytes.cmp(&f.bytes)))
            .map(|(_, f)| f)
    }

    /// No saved file of the current slot count holds this stable start yet (one of another count is
    /// replaced: the anchor's name is the same).
    fn needs_anchor(&self, router_id: &str, shape: &Shape) -> bool {
        shape.stable > 0
            && shape.marks.len() > shape.stable
            && !self.saved(router_id).iter().any(|f| self.fits(router_id, f) && f.held.marks.get(shape.stable) == shape.marks.get(shape.stable))
    }

    /// Keeps the folder under `max_bytes`, each file's marks with it, and marks left without their
    /// file. Anchors keep at most half of it, the oldest going first; past that the least recently
    /// used file goes, an anchor counting half its age (it serves every chat on its start; ds4 weighs
    /// them double). Anchors before chats outright let twenty of them push out every chat (final27).
    pub fn prune(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        let paths: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        let now = std::time::SystemTime::now();
        // (age weighted, anchor, size, path), the first to go first.
        let mut files: Vec<(Duration, bool, u64, PathBuf)> = paths
            .iter()
            .filter(|p| p.extension().is_some_and(|x| x == "bin"))
            .filter_map(|p| {
                let m = p.metadata().ok()?;
                let anchor = p.file_name()?.to_string_lossy().contains("-anchor-");
                let age = now.duration_since(m.modified().ok()?).unwrap_or_default();
                Some((if anchor { age / 2 } else { age }, anchor, m.len(), p.clone()))
            })
            .collect();
        files.sort_by_key(|f| std::cmp::Reverse(f.0));
        let mut total: u64 = files.iter().map(|f| f.2).sum();
        let mut anchors: u64 = files.iter().filter(|f| f.1).map(|f| f.2).sum();
        let remove = |f: &(Duration, bool, u64, PathBuf), total: &mut u64, anchors: &mut u64| {
            if std::fs::remove_file(&f.3).is_ok() {
                *total -= f.2;
                if f.1 {
                    *anchors -= f.2;
                }
            }
        };
        for f in files.iter().filter(|f| f.1) {
            if anchors <= self.max_bytes / 2 {
                break;
            }
            remove(f, &mut total, &mut anchors);
        }
        for f in &files {
            if total <= self.max_bytes {
                break;
            }
            if f.3.is_file() {
                remove(f, &mut total, &mut anchors);
            }
        }
        for marks in paths.iter().filter(|p| p.extension().is_some_and(|x| x == "marks")) {
            if !marks.with_extension("bin").is_file() {
                let _ = std::fs::remove_file(marks);
            }
        }
    }
}

/// What makes a saved slot of `e` restorable: the model file (its GGUF «Usa per», else Arc's manifest),
/// the context and the KV cache type. The slot count is kept apart (`slots` in the marks).
pub fn load_of(e: &crate::catalog::Entry) -> String {
    let file = e.file.as_ref().map_or_else(|| format!("manifest {}", e.manifest_digest), |f| format!("file {}", f.gguf.display()));
    format!("{file} ctx {} kv {}", e.ctx, e.kv_cache.as_deref().unwrap_or("f16"))
}

/// The marks file beside a saved slot (`x.bin` → `x.marks`).
fn marks_name(name: &str) -> String {
    format!("{}.marks", name.strip_suffix(".bin").unwrap_or(name))
}

fn touch(path: &Path) {
    if let Ok(f) = std::fs::File::options().append(true).open(path) {
        let _ = f.set_modified(std::time::SystemTime::now());
    }
}

/// `POST /slots/<slot>?action=…` through the router (it routes by `model`).
fn slot_action(router_port: u16, router_id: &str, slot: usize, action: &str, file: &str) -> Result<String, String> {
    let body = json!({"model": router_id, "filename": file});
    let path = format!("/slots/{slot}?action={action}&model={router_id}");
    let r = crate::http::call(router_port, "POST", &path, Some(body.to_string().as_bytes()), Some(Duration::from_secs(300)))
        .map_err(|e| format!("llama-server: {e}"))?;
    let status = r.status;
    let text = String::from_utf8_lossy(&r.read_all().map_err(|e| e.to_string())?).to_string();
    if status == 200 {
        Ok(text.chars().take(200).collect())
    } else {
        Err(format!("HTTP {status}: {}", text.chars().take(200).collect::<String>()))
    }
}
