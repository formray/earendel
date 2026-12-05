//! Arc as a coding agent for editors over the Agent Client Protocol (Zed, JetBrains):
//! `earendel-host acp`, launched by the editor, newline-delimited JSON-RPC 2.0 on stdio.
//!
//! Pinned: ACP protocol version 1, as in the schema of `agent-client-protocol-schema` 1.12.0
//! (Apache-2.0, 2026-10-16; https://agentclientprotocol.com). Implemented from the published
//! spec, no ACP code copied. Methods: `initialize`, `authenticate`, `session/new`,
//! `session/prompt`, the `session/cancel` notification; to the editor: `session/update`
//! (`plan`, `tool_call`, `tool_call_update`, `agent_message_chunk`), `session/request_permission`
//! and `fs/write_text_file`. `loadSession` is not offered.
//!
//! A prompt runs Earendel's developer job, the one the app and Arc Bench run (brief, tool loop,
//! acceptance by execution, mandatory checks, review), on a staging copy of the editor's folder.
//! Earendel's verification rules apply unchanged: the edits are proposed only when Earendel's own
//! checks accepted the result; the caller's opinion and the model's prose never count. Each
//! changed file goes to the editor as a diff with a permission request, and only an allowed
//! change is written, through the editor (`fs/write_text_file`) when it offers that, so unsaved
//! buffers and its undo stay right. Nothing is written into the editor's folder otherwise.
//! One job at a time on this Mac; a second prompt meanwhile is refused.

use crate::language::{tr, trf};
use crate::mcp::{Progress, Runner};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use earendel_sandbox::exec::Event;

pub const PROTOCOL_VERSION: u64 = 1;
/// Text files copied into the staging folder: every one, each at most 1 MB (a larger one is not a
/// source the job edits). They are held in memory to compare with the job's result: past
/// `MAX_TOTAL` the job is refused, never started on part of the project (0.5.0: a project of
/// thousands of files was cut at 2,000 files without a word).
pub const MAX_FILE: u64 = 1024 * 1024;
pub const MAX_TOTAL: u64 = 512 * 1024 * 1024;
/// Folders never copied (build output, dependencies, version control).
pub const SKIP_DIRS: [&str; 8] = ["target", "node_modules", "build", "dist", "__pycache__", ".git", ".venv", "venv"];
/// How long the agent waits for the editor to answer a request (a person deciding a permission).
pub const CLIENT_TIMEOUT: Duration = Duration::from_secs(30 * 60);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------------------------
// The connection: our requests to the editor, its answers, our notifications

pub struct Peer {
    out: Mutex<Box<dyn Write + Send>>,
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, Sender<Result<Value, String>>>>,
}

impl Peer {
    pub fn new(out: Box<dyn Write + Send>) -> Peer {
        Peer { out: Mutex::new(out), next: AtomicU64::new(1), waiting: Mutex::new(HashMap::new()) }
    }

    fn write(&self, message: &Value) {
        let mut out = lock(&self.out);
        let _ = serde_json::to_writer(&mut *out, message);
        let _ = out.write_all(b"\n");
        let _ = out.flush();
    }

    pub fn notify(&self, method: &str, params: Value) {
        self.write(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    pub fn respond(&self, id: &Value, result: Value) {
        self.write(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    pub fn error(&self, id: &Value, code: i64, message: &str) {
        self.write(&json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}));
    }

    /// A request to the editor; blocks until it answers (or [`CLIENT_TIMEOUT`]).
    pub fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = channel();
        lock(&self.waiting).insert(id, tx);
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let answer = rx.recv_timeout(CLIENT_TIMEOUT).map_err(|_| format!("the editor did not answer {method}"));
        lock(&self.waiting).remove(&id);
        answer?
    }

    /// An answer from the editor to one of our requests.
    fn answered(&self, message: &Value) {
        let Some(id) = message.get("id").and_then(Value::as_u64) else { return };
        let Some(tx) = lock(&self.waiting).remove(&id) else { return };
        let outcome = match message.get("error") {
            Some(e) => Err(e.get("message").and_then(Value::as_str).unwrap_or("error").to_string()),
            None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
        };
        let _ = tx.send(outcome);
    }

    fn update(&self, session: &str, update: Value) {
        self.notify("session/update", json!({"sessionId": session, "update": update}));
    }
}

// ---------------------------------------------------------------------------------------------
// Staging: the editor's folder copied for the job, and what changed

/// A project whose text files pass [`MAX_TOTAL`]: its size so far, in bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct TooLarge {
    pub bytes: u64,
}

/// Text files of `root` the job may read and change, relative path → content: all of them, or
/// [`TooLarge`].
pub fn snapshot(root: &Path) -> Result<BTreeMap<String, Vec<u8>>, TooLarge> {
    snapshot_within(root, MAX_TOTAL)
}

/// [`snapshot`] with its memory bound.
pub fn snapshot_within(root: &Path, max_total: u64) -> Result<BTreeMap<String, Vec<u8>>, TooLarge> {
    fn walk(dir: &Path, rel: &str, out: &mut BTreeMap<String, Vec<u8>>, total: &mut u64, max_total: u64) -> Result<(), TooLarge> {
        let Ok(entries) = std::fs::read_dir(dir) else { return Ok(()) };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            let relative = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                walk(&entry.path(), &relative, out, total, max_total)?;
            } else if kind.is_file() {
                let Ok(meta) = entry.metadata() else { continue };
                if meta.len() > MAX_FILE {
                    continue;
                }
                if *total + meta.len() > max_total {
                    return Err(TooLarge { bytes: *total + meta.len() });
                }
                if let Ok(bytes) = std::fs::read(entry.path()) {
                    if std::str::from_utf8(&bytes).is_ok() {
                        *total += meta.len();
                        out.insert(relative, bytes);
                    }
                }
            }
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    walk(root, "", &mut out, &mut 0, max_total)?;
    Ok(out)
}

/// Writes `files` under `dir` (a fresh staging folder).
pub fn stage(dir: &Path, files: &BTreeMap<String, Vec<u8>>) -> std::io::Result<()> {
    for (rel, bytes) in files {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, bytes)?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub rel: String,
    pub old: Option<String>,
    pub new: String,
}

/// Files the job created or changed (text only; deletions are not proposed).
pub fn changes(before: &BTreeMap<String, Vec<u8>>, after: &BTreeMap<String, Vec<u8>>) -> Vec<Change> {
    after
        .iter()
        .filter(|(rel, bytes)| before.get(*rel) != Some(*bytes))
        .filter_map(|(rel, bytes)| {
            let new = String::from_utf8(bytes.clone()).ok()?;
            let old = before.get(rel).map(|b| String::from_utf8_lossy(b).into_owned());
            Some(Change { rel: rel.clone(), old, new })
        })
        .collect()
}

/// Where `rel` lands in `cwd`, refused when it would leave the folder: no `..` or absolute parts,
/// and no existing component under `cwd` may be a symlink (the staging copy leaves links out, so a
/// folder the job made could otherwise be written through a link in the editor's folder).
pub fn target(cwd: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel_path = Path::new(rel);
    if rel.is_empty() || rel_path.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        return Err(format!("{rel}: not a path inside the project"));
    }
    let mut at = cwd.to_path_buf();
    for part in rel_path.components() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(format!("{rel}: goes through a symbolic link")),
            Ok(_) | Err(_) => {}
        }
    }
    Ok(at)
}

/// Writes `content` at `path` without following a final symlink (`O_NOFOLLOW`).
fn write_no_follow(path: &Path, content: &str) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).custom_flags(libc::O_NOFOLLOW).open(path)?;
    file.write_all(content.as_bytes())
}

/// The job's language for this folder.
pub fn language_of(files: &BTreeMap<String, Vec<u8>>) -> &'static str {
    if files.contains_key("Cargo.toml") {
        "rust"
    } else if files.contains_key("package.json") {
        "node"
    } else {
        "python"
    }
}

/// The prompt as text: its text blocks and the text of embedded resources, named by their URI.
pub fn prompt_text(blocks: &[Value]) -> String {
    let mut parts = Vec::new();
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => parts.push(block.get("text").and_then(Value::as_str).unwrap_or("").to_string()),
            Some("resource") => {
                let r = block.get("resource").cloned().unwrap_or(Value::Null);
                if let Some(text) = r.get("text").and_then(Value::as_str) {
                    let uri = r.get("uri").and_then(Value::as_str).unwrap_or("file");
                    parts.push(trf!("Contenuto di {}:\n{}", uri, text));
                }
            }
            Some("resource_link") => {
                if let Some(uri) = block.get("uri").and_then(Value::as_str) {
                    parts.push(format!("(file: {uri})"));
                }
            }
            _ => {}
        }
    }
    parts.join("\n\n").trim().to_string()
}

// ---------------------------------------------------------------------------------------------
// The agent

struct Session {
    cwd: PathBuf,
    cancelled: Arc<AtomicBool>,
    /// The running job's cancellation event (a new one per prompt).
    stop: Event,
    busy: bool,
}

pub struct Agent {
    pub runner: Arc<dyn Runner>,
    pub model: String,
    /// Where staging folders go (`<projects>/acp`).
    pub root: PathBuf,
    peer: Arc<Peer>,
    sessions: Mutex<HashMap<String, Session>>,
    writes_through_editor: AtomicBool,
    /// One job at a time (one agent per `earendel-host acp` process).
    job_running: AtomicBool,
}

fn text_update(text: &str) -> Value {
    json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}})
}

fn plan(steps: &[(&str, &str)]) -> Value {
    let entries: Vec<Value> = steps.iter().map(|(content, status)| json!({"content": content, "priority": "high", "status": status})).collect();
    json!({"sessionUpdate": "plan", "entries": entries})
}

const STEPS: [&str; 3] = ["Arc scrive e costruisce il programma", "Earendel lo verifica eseguendolo", "Proposta delle modifiche all'editor"];

fn steps(done: usize, active: Option<usize>) -> Value {
    let rows: Vec<(&str, &str)> = STEPS
        .iter()
        .enumerate()
        .map(|(i, s)| (tr(*s), if i < done { "completed" } else if Some(i) == active { "in_progress" } else { "pending" }))
        .collect();
    plan(&rows)
}

impl Agent {
    pub fn new(runner: Arc<dyn Runner>, model: &str, root: PathBuf, peer: Arc<Peer>) -> Agent {
        Agent { runner, model: model.to_string(), root, peer, sessions: Mutex::new(HashMap::new()), writes_through_editor: AtomicBool::new(false), job_running: AtomicBool::new(false) }
    }

    /// One message from the editor. Prompts run on their own thread so a cancel can arrive.
    pub fn handle(self: &Arc<Self>, message: Value) {
        let method = message.get("method").and_then(Value::as_str).map(str::to_string);
        let id = message.get("id").cloned();
        let params = message.get("params").cloned().unwrap_or(json!({}));
        match (method.as_deref(), id) {
            (None, Some(_)) => self.peer.answered(&message),
            (Some("session/cancel"), None) => {
                let session = params.get("sessionId").and_then(Value::as_str).unwrap_or("");
                // The editor's Stop stops the job itself: its cancellation event is set, as the app's
                // stop sets it for its own jobs, and the turn ends `cancelled` with nothing proposed.
                if let Some(s) = lock(&self.sessions).get(session) {
                    s.cancelled.store(true, Ordering::SeqCst);
                    s.stop.set();
                }
            }
            (Some(_), None) => {} // other notifications
            (Some("initialize"), Some(id)) => {
                let fs = params.pointer("/clientCapabilities/fs/writeTextFile").and_then(Value::as_bool).unwrap_or(false);
                self.writes_through_editor.store(fs, Ordering::SeqCst);
                self.peer.respond(&id, json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "agentCapabilities": {"loadSession": false, "promptCapabilities": {"image": false, "audio": false, "embeddedContext": true},
                                          "mcpCapabilities": {"http": false, "sse": false}},
                    "agentInfo": {"name": "earendel", "title": "Earendel (Arc)", "version": env!("CARGO_PKG_VERSION")},
                    "authMethods": []
                }));
            }
            (Some("authenticate"), Some(id)) => self.peer.respond(&id, json!({})),
            (Some("session/new"), Some(id)) => {
                let cwd = params.get("cwd").and_then(Value::as_str).map(PathBuf::from);
                match cwd.filter(|c| c.is_absolute() && c.is_dir()) {
                    Some(cwd) => {
                        let session = format!("sess_{}", crate::resident_model::io::uuid4_hex());
                        lock(&self.sessions).insert(session.clone(), Session { cwd, cancelled: Arc::new(AtomicBool::new(false)), stop: Event::new(), busy: false });
                        self.peer.respond(&id, json!({"sessionId": session}));
                    }
                    None => self.peer.error(&id, -32602, "cwd must be an absolute path of an existing folder"),
                }
            }
            (Some("session/prompt"), Some(id)) => {
                let agent = self.clone();
                std::thread::spawn(move || {
                    let session = params.get("sessionId").and_then(Value::as_str).unwrap_or("").to_string();
                    let blocks = params.get("prompt").and_then(Value::as_array).cloned().unwrap_or_default();
                    match agent.prompt(&session, &blocks) {
                        Ok(stop) => agent.peer.respond(&id, json!({"stopReason": stop})),
                        Err((code, text)) => agent.peer.error(&id, code, &text),
                    }
                });
            }
            (Some(_), Some(id)) => self.peer.error(&id, -32601, "method not found"),
            (None, None) => {}
        }
    }

    /// One prompt turn → its stop reason (`end_turn`, `cancelled`, `refusal`).
    fn prompt(&self, session: &str, blocks: &[Value]) -> Result<&'static str, (i64, String)> {
        let (cwd, cancelled, stop) = {
            let mut sessions = lock(&self.sessions);
            let s = sessions.get_mut(session).ok_or((-32602, "unknown sessionId".to_string()))?;
            if s.busy {
                return Err((-32600, "a prompt is already running in this session".into()));
            }
            s.busy = true;
            s.cancelled.store(false, Ordering::SeqCst);
            s.stop = Event::new();
            (s.cwd.clone(), s.cancelled.clone(), s.stop.clone())
        };
        let result = self.turn(session, &cwd, &cancelled, &stop, blocks);
        if let Some(s) = lock(&self.sessions).get_mut(session) {
            s.busy = false;
        }
        result
    }

    fn turn(&self, session: &str, cwd: &Path, cancelled: &AtomicBool, stop: &Event, blocks: &[Value]) -> Result<&'static str, (i64, String)> {
        let request = prompt_text(blocks);
        if request.is_empty() {
            return Err((-32602, "the prompt has no text".into()));
        }
        if self.job_running.swap(true, Ordering::SeqCst) {
            self.peer.update(session, text_update(crate::language::tr("Arc sta già lavorando a un altro progetto su questo Mac: un lavoro alla volta. Riprova quando ha finito.")));
            return Ok("refusal");
        }
        let outcome = self.job(session, cwd, cancelled, stop, &request);
        self.job_running.store(false, Ordering::SeqCst);
        outcome
    }

    fn job(&self, session: &str, cwd: &Path, cancelled: &AtomicBool, stop: &Event, request: &str) -> Result<&'static str, (i64, String)> {
        let internal = |e: std::io::Error| (-32603, format!("staging failed: {e}"));
        let before = match snapshot(cwd) {
            Ok(files) => files,
            Err(TooLarge { bytes }) => {
                self.peer.update(session, text_update(&trf!(
                    "Il progetto ha più di {} MB di file di testo: Arc non lo copia a metà, quindi non parte. Apri una cartella più piccola del progetto.",
                    bytes / (1024 * 1024)
                )));
                return Ok("refusal");
            }
        };
        let folder = cwd.file_name().map(|n| crate::mcp::slug(&n.to_string_lossy())).unwrap_or_else(|| "project".into());
        let staging = self.root.join(format!("{folder}-{}", &crate::resident_model::io::uuid4_hex()[..12]));
        if crate::resident_model::io::test_isolation() && crate::resident_model::io::in_real_support(&staging) {
            return Err((-32603, "test isolation: refusing the real Earendel support folder".into()));
        }
        std::fs::create_dir_all(&staging).map_err(internal)?;
        stage(&staging, &before).map_err(internal)?;
        self.peer.update(session, steps(0, Some(0)));
        self.peer.update(session, json!({"sessionUpdate": "tool_call", "toolCallId": "earendel-job", "title": tr("Arc lavora sul progetto (offline, su questo Mac)"),
                                         "kind": "execute", "status": "in_progress", "locations": [{"path": cwd.to_string_lossy()}]}));
        let lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let progress: Progress = {
            let (peer, lines, session) = (self.peer.clone(), lines.clone(), session.to_string());
            Arc::new(move |line: String| {
                let shown = {
                    let mut all = lock(&lines);
                    all.push(line.chars().take(300).collect());
                    let extra = all.len().saturating_sub(20);
                    all.drain(..extra);
                    all.join("\n")
                };
                peer.update(&session, json!({"sessionUpdate": "tool_call_update", "toolCallId": "earendel-job", "status": "in_progress",
                                             "content": [{"type": "content", "content": {"type": "text", "text": shown}}]}));
            })
        };
        if cancelled.load(Ordering::SeqCst) {
            return Ok("cancelled");
        }
        let result = self.runner.run_until(request, language_of(&before), &staging, &self.model, progress, stop.clone());
        let (ok, reason) = match &result {
            Ok(v) => (v.get("ok").and_then(Value::as_bool).unwrap_or(false), v.get("reason").and_then(Value::as_str).unwrap_or("").to_string()),
            Err((kind, message)) => (false, format!("{kind}: {message}")),
        };
        self.peer.update(session, json!({"sessionUpdate": "tool_call_update", "toolCallId": "earendel-job", "status": if ok { "completed" } else { "failed" }}));
        if cancelled.load(Ordering::SeqCst) {
            self.peer.update(session, text_update(tr("Fermato: Arc ha interrotto il lavoro e non propone modifiche.")));
            return Ok("cancelled");
        }
        if !ok {
            self.peer.update(session, steps(1, None));
            let why = if reason.is_empty() { "not accepted".to_string() } else { reason };
            self.peer.update(session, text_update(&trf!(
                "Earendel non ha accettato il risultato ({}), quindi non propongo modifiche: le verifiche di Earendel (build, esecuzione, test, revisione) decidono, non il testo del modello. La copia di lavoro resta in {}.",
                why,
                staging.display()
            )));
            return Ok("end_turn");
        }
        self.peer.update(session, steps(2, Some(2)));
        // The job's result has the same text files, unless it wrote past the bound itself.
        let Ok(after) = snapshot(&staging) else {
            self.peer.update(session, text_update(tr("Il lavoro ha scritto più file di testo di quanti Arc ne possa confrontare: non propongo modifiche.")));
            return Ok("end_turn");
        };
        let proposed = changes(&before, &after);
        let outcome = self.propose(session, cwd, cancelled, &proposed);
        self.peer.update(session, steps(3, None));
        outcome
    }

    /// Each change: a diff, a permission request, and the write when allowed.
    fn propose(&self, session: &str, cwd: &Path, cancelled: &AtomicBool, proposed: &[Change]) -> Result<&'static str, (i64, String)> {
        let (mut applied, mut skipped) = (Vec::new(), Vec::new());
        let (mut all_yes, mut all_no) = (false, false);
        for (n, change) in proposed.iter().enumerate() {
            if cancelled.load(Ordering::SeqCst) {
                return Ok("cancelled");
            }
            let call = format!("earendel-edit-{n}");
            let path = match target(cwd, &change.rel) {
                Ok(path) => path,
                Err(why) => {
                    skipped.push(change.rel.clone());
                    self.peer.update(session, text_update(&trf!("Non propongo {}.", why)));
                    continue;
                }
            };
            let title = if change.old.is_some() { trf!("Modifica {}", change.rel) } else { trf!("Crea {}", change.rel) };
            self.peer.update(session, json!({"sessionUpdate": "tool_call", "toolCallId": call, "title": title, "kind": "edit", "status": "pending",
                                             "locations": [{"path": path.to_string_lossy()}],
                                             "content": [{"type": "diff", "path": path.to_string_lossy(), "oldText": change.old, "newText": change.new}]}));
            let allow = if all_yes {
                true
            } else if all_no {
                false
            } else {
                let options = json!([
                    {"optionId": "allow_once", "name": tr("Applica"), "kind": "allow_once"},
                    {"optionId": "allow_always", "name": tr("Applica tutte"), "kind": "allow_always"},
                    {"optionId": "reject_once", "name": tr("Salta"), "kind": "reject_once"},
                    {"optionId": "reject_always", "name": tr("Salta tutte"), "kind": "reject_always"}
                ]);
                let answer = self.peer.request("session/request_permission", json!({"sessionId": session, "toolCall": {"toolCallId": call}, "options": options}));
                let outcome = answer.as_ref().ok().and_then(|a| a.get("outcome").cloned()).unwrap_or(Value::Null);
                if outcome.get("outcome").and_then(Value::as_str) != Some("selected") {
                    self.peer.update(session, json!({"sessionUpdate": "tool_call_update", "toolCallId": call, "status": "failed"}));
                    return Ok("cancelled");
                }
                match outcome.get("optionId").and_then(Value::as_str) {
                    Some("allow_always") => {
                        all_yes = true;
                        true
                    }
                    Some("allow_once") => true,
                    Some("reject_always") => {
                        all_no = true;
                        false
                    }
                    _ => false,
                }
            };
            if !allow {
                skipped.push(change.rel.clone());
                self.peer.update(session, json!({"sessionUpdate": "tool_call_update", "toolCallId": call, "status": "failed",
                                                 "content": [{"type": "content", "content": {"type": "text", "text": tr("Saltata")}}]}));
                continue;
            }
            let written = if self.writes_through_editor.load(Ordering::SeqCst) {
                self.peer.request("fs/write_text_file", json!({"sessionId": session, "path": path.to_string_lossy(), "content": change.new})).map(|_| ())
            } else {
                write_no_follow(&path, &change.new).map_err(|e| e.to_string())
            };
            match written {
                Ok(()) => {
                    applied.push(change.rel.clone());
                    self.peer.update(session, json!({"sessionUpdate": "tool_call_update", "toolCallId": call, "status": "completed"}));
                }
                Err(e) => {
                    skipped.push(change.rel.clone());
                    self.peer.update(session, json!({"sessionUpdate": "tool_call_update", "toolCallId": call, "status": "failed",
                                                     "content": [{"type": "content", "content": {"type": "text", "text": e}}]}));
                }
            }
        }
        let summary = if proposed.is_empty() {
            tr("Earendel ha verificato il risultato; non serviva cambiare file.").to_string()
        } else {
            let mut s = trf!("Earendel ha verificato il risultato. Applicate: {}.", if applied.is_empty() { tr("nessuna").into() } else { applied.join(", ") });
            if !skipped.is_empty() {
                s.push_str(&trf!(" Saltate: {}.", skipped.join(", ")));
            }
            s
        };
        self.peer.update(session, text_update(&summary));
        Ok("end_turn")
    }
}

/// Reads the editor's lines until it closes stdin.
pub fn serve(agent: Arc<Agent>, reader: &mut dyn BufRead) {
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(&line) {
            Ok(message) if message.is_object() => agent.handle(message),
            Ok(_) => agent.peer.error(&Value::Null, -32600, "request must be a JSON object"),
            Err(_) => agent.peer.error(&Value::Null, -32700, "parse error"),
        }
    }
}

/// `earendel-host acp [--root DIR]`.
pub fn main_with(args: &[String]) -> i32 {
    let mut root = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--root" => root = rest.next().map(PathBuf::from),
            other => {
                eprintln!("earendel-host acp: unknown argument {other}");
                return 2;
            }
        }
    }
    let root = root.unwrap_or_else(|| PathBuf::from(crate::mcp::py_join(&crate::mcp::py_path(&projects_base()), "acp")));
    let model = std::env::var("EARENDEL_ACP_MODEL").unwrap_or_else(|_| crate::mcp::DEFAULT_MODEL.into());
    let peer = Arc::new(Peer::new(Box::new(std::io::stdout())));
    let agent = Arc::new(Agent::new(Arc::new(crate::mcp::JobRunner), &model, root, peer));
    serve(agent, &mut std::io::stdin().lock());
    0
}

fn projects_base() -> String {
    std::env::var("EARENDEL_PROJECTS_DIR")
        .unwrap_or_else(|_| crate::resident_model::io::home().join("Library/Application Support/Earendel/Projects").to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::JobOutcome;
    use std::io::BufReader;
    use std::os::unix::net::UnixStream;

    /// The developer job: edits the staged project, then reports Earendel's verdict.
    struct Job {
        ok: bool,
    }
    impl Runner for Job {
        fn run(&self, request: &str, language: &str, project: &Path, _model: &str, progress: Progress) -> JobOutcome {
            assert_eq!(language, "python");
            assert!(request.contains("aggiungi il totale"));
            progress("brief scritto".into());
            std::fs::write(project.join("main.py"), "print(sum([1, 2]))\n").unwrap();
            std::fs::write(project.join("test_main.py"), "def test(): pass\n").unwrap();
            if self.ok {
                Ok(json!({"ok": true}))
            } else {
                Ok(json!({"ok": false, "reason": "acceptance_failed"}))
            }
        }
    }

    /// A long job that ends only when its cancellation event is set (as the app's stop sets it).
    struct Endless {
        stopped: Arc<AtomicBool>,
    }
    impl Runner for Endless {
        fn run(&self, _: &str, _: &str, _: &Path, _: &str, _: Progress) -> JobOutcome {
            panic!("the agent must run the job with its stop event")
        }
        fn run_until(&self, _: &str, _: &str, project: &Path, _: &str, progress: Progress, stop: Event) -> JobOutcome {
            progress("costruisco".into());
            std::fs::write(project.join("main.py"), "print('half done')\n").unwrap();
            for _ in 0..1000 {
                if stop.is_set() {
                    self.stopped.store(true, Ordering::SeqCst);
                    return Err(("CancelledError".into(), String::new()));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(json!({"ok": true}))
        }
    }

    /// An editor: answers permission requests with `choice` and records writes and updates.
    struct Editor {
        stream: UnixStream,
        reader: BufReader<UnixStream>,
        writes: Vec<(String, String)>,
        updates: Vec<Value>,
        choice: &'static str,
    }

    impl Editor {
        fn send(&mut self, v: Value) {
            serde_json::to_writer(&mut self.stream, &v).unwrap();
            self.stream.write_all(b"\n").unwrap();
        }
        /// Reads until the answer to our request `id`, answering the agent's requests.
        fn until(&mut self, id: u64) -> Value {
            loop {
                let mut line = String::new();
                assert!(self.reader.read_line(&mut line).unwrap() > 0, "agent closed");
                let m: Value = serde_json::from_str(&line).unwrap();
                match (m.get("method").and_then(Value::as_str), m.get("id")) {
                    (None, Some(got)) if got == &json!(id) => return m,
                    (Some("session/update"), None) => self.updates.push(m["params"]["update"].clone()),
                    (Some("session/request_permission"), Some(rid)) => {
                        let rid = rid.clone();
                        let outcome = if self.choice == "cancel" {
                            json!({"outcome": "cancelled"})
                        } else {
                            json!({"outcome": "selected", "optionId": self.choice})
                        };
                        self.send(json!({"jsonrpc": "2.0", "id": rid, "result": {"outcome": outcome}}));
                    }
                    (Some("fs/write_text_file"), Some(rid)) => {
                        let rid = rid.clone();
                        self.writes.push((m["params"]["path"].as_str().unwrap().to_string(), m["params"]["content"].as_str().unwrap().to_string()));
                        self.send(json!({"jsonrpc": "2.0", "id": rid, "result": {}}));
                    }
                    other => panic!("unexpected {other:?}: {m}"),
                }
            }
        }
    }

    fn setup(ok: bool, choice: &'static str) -> (Editor, PathBuf, PathBuf) {
        setup_with(Arc::new(Job { ok }), choice)
    }

    fn setup_with(job: Arc<dyn Runner>, choice: &'static str) -> (Editor, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("earendel-acp-{}", crate::resident_model::io::uuid4_hex()));
        let (cwd, root) = (base.join("work"), base.join("staging"));
        std::fs::create_dir_all(cwd.join(".git")).unwrap();
        std::fs::create_dir_all(cwd.join("target")).unwrap();
        std::fs::write(cwd.join("main.py"), "print(1)\n").unwrap();
        std::fs::write(cwd.join(".git/HEAD"), "ref").unwrap();
        std::fs::write(cwd.join("target/big.bin"), [0u8, 159, 146, 150]).unwrap();
        let (agent_side, editor_side) = UnixStream::pair().unwrap();
        let peer = Arc::new(Peer::new(Box::new(agent_side.try_clone().unwrap())));
        let agent = Arc::new(Agent::new(job, "m", root.clone(), peer));
        std::thread::spawn(move || serve(agent, &mut BufReader::new(agent_side)));
        let reader = BufReader::new(editor_side.try_clone().unwrap());
        (Editor { stream: editor_side, reader, writes: Vec::new(), updates: Vec::new(), choice }, cwd, base)
    }

    fn open(editor: &mut Editor, cwd: &Path, fs: bool) -> String {
        editor.send(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": 1,
                           "clientCapabilities": {"fs": {"readTextFile": fs, "writeTextFile": fs}, "terminal": false}}}));
        let init = editor.until(1);
        assert_eq!(init["result"]["protocolVersion"], json!(1));
        assert_eq!(init["result"]["agentCapabilities"]["loadSession"], json!(false));
        editor.send(json!({"jsonrpc": "2.0", "id": 2, "method": "session/new", "params": {"cwd": cwd.to_string_lossy(), "mcpServers": []}}));
        editor.until(2)["result"]["sessionId"].as_str().unwrap().to_string()
    }

    fn prompt(editor: &mut Editor, session: &str, id: u64) -> Value {
        editor.send(json!({"jsonrpc": "2.0", "id": id, "method": "session/prompt", "params": {"sessionId": session,
                           "prompt": [{"type": "text", "text": "aggiungi il totale al programma"}]}}));
        editor.until(id)
    }

    #[test]
    fn a_verified_job_proposes_each_change_and_writes_through_the_editor_once_allowed() {
        let (mut editor, cwd, base) = setup(true, "allow_once");
        let session = open(&mut editor, &cwd, true);
        let done = prompt(&mut editor, &session, 3);
        assert_eq!(done["result"]["stopReason"], json!("end_turn"));
        let main = cwd.join("main.py").to_string_lossy().into_owned();
        let test = cwd.join("test_main.py").to_string_lossy().into_owned();
        assert_eq!(editor.writes, vec![(main.clone(), "print(sum([1, 2]))\n".to_string()), (test, "def test(): pass\n".to_string())]);
        // The agent never wrote the folder itself: the editor did (here, a fake that only records).
        assert_eq!(std::fs::read_to_string(cwd.join("main.py")).unwrap(), "print(1)\n");
        let kinds: Vec<&str> = editor.updates.iter().map(|u| u["sessionUpdate"].as_str().unwrap()).collect();
        assert!(kinds.contains(&"plan") && kinds.contains(&"tool_call") && kinds.contains(&"tool_call_update") && kinds.contains(&"agent_message_chunk"));
        let diff = editor.updates.iter().find(|u| u["kind"] == json!("edit")).unwrap();
        assert_eq!(diff["content"][0]["type"], json!("diff"));
        assert_eq!(diff["content"][0]["oldText"], json!("print(1)\n"));
        assert!(editor.updates.iter().any(|u| u["content"][0]["content"]["text"].as_str().is_some_and(|t| t.contains("brief scritto"))), "progress reaches the editor");
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn an_unaccepted_job_proposes_nothing_and_says_why() {
        let (mut editor, cwd, base) = setup(false, "allow_once");
        let session = open(&mut editor, &cwd, true);
        assert_eq!(prompt(&mut editor, &session, 3)["result"]["stopReason"], json!("end_turn"));
        assert!(editor.writes.is_empty());
        let said = editor.updates.iter().filter_map(|u| u["content"]["text"].as_str()).collect::<Vec<_>>().join(" ");
        assert!(said.contains("acceptance_failed") && said.contains("non propongo modifiche"), "{said}");
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn rejections_and_cancel_write_nothing_and_without_editor_fs_the_agent_writes_after_permission() {
        let (mut editor, cwd, base) = setup(true, "reject_always");
        let session = open(&mut editor, &cwd, true);
        assert_eq!(prompt(&mut editor, &session, 3)["result"]["stopReason"], json!("end_turn"));
        assert!(editor.writes.is_empty());
        std::fs::remove_dir_all(base).unwrap();

        let (mut editor, cwd, base) = setup(true, "cancel");
        let session = open(&mut editor, &cwd, true);
        assert_eq!(prompt(&mut editor, &session, 3)["result"]["stopReason"], json!("cancelled"));
        assert!(editor.writes.is_empty());
        std::fs::remove_dir_all(base).unwrap();

        let (mut editor, cwd, base) = setup(true, "allow_always");
        let session = open(&mut editor, &cwd, false);
        assert_eq!(prompt(&mut editor, &session, 3)["result"]["stopReason"], json!("end_turn"));
        assert_eq!(std::fs::read_to_string(cwd.join("main.py")).unwrap(), "print(sum([1, 2]))\n");
        assert!(cwd.join("test_main.py").is_file());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn the_editors_stop_stops_the_running_job_and_proposes_nothing() {
        let stopped = Arc::new(AtomicBool::new(false));
        let (mut editor, cwd, base) = setup_with(Arc::new(Endless { stopped: stopped.clone() }), "allow_once");
        let session = open(&mut editor, &cwd, true);
        editor.send(json!({"jsonrpc": "2.0", "id": 3, "method": "session/prompt", "params": {"sessionId": session,
                           "prompt": [{"type": "text", "text": "aggiungi il totale"}]}}));
        // Wait until the job reports progress, then press Stop.
        loop {
            let mut line = String::new();
            assert!(editor.reader.read_line(&mut line).unwrap() > 0);
            let m: Value = serde_json::from_str(&line).unwrap();
            let update = &m["params"]["update"];
            if update["sessionUpdate"] == json!("tool_call_update") && update["toolCallId"] == json!("earendel-job") {
                break;
            }
        }
        editor.send(json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": session}}));
        let done = editor.until(3);
        assert_eq!(done["result"]["stopReason"], json!("cancelled"));
        assert!(stopped.load(Ordering::SeqCst), "the job saw its cancellation event, not only the end of the turn");
        assert!(editor.writes.is_empty(), "nothing proposed after a stop");
        assert_eq!(std::fs::read_to_string(cwd.join("main.py")).unwrap(), "print(1)\n");
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn bad_sessions_and_methods_get_errors() {
        let (mut editor, cwd, base) = setup(true, "allow_once");
        let _ = open(&mut editor, &cwd, true);
        editor.send(json!({"jsonrpc": "2.0", "id": 5, "method": "session/new", "params": {"cwd": "relative/dir"}}));
        assert_eq!(editor.until(5)["error"]["code"], json!(-32602));
        editor.send(json!({"jsonrpc": "2.0", "id": 6, "method": "session/prompt", "params": {"sessionId": "nope", "prompt": [{"type": "text", "text": "x"}]}}));
        assert_eq!(editor.until(6)["error"]["code"], json!(-32602));
        editor.send(json!({"jsonrpc": "2.0", "id": 7, "method": "session/load", "params": {}}));
        assert_eq!(editor.until(7)["error"]["code"], json!(-32601));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn staging_skips_hidden_build_and_binary_files() {
        let (_editor, cwd, base) = setup(true, "allow_once");
        let files = snapshot(&cwd).unwrap();
        assert_eq!(files.keys().collect::<Vec<_>>(), ["main.py"]);
        let mut after = files.clone();
        after.insert("main.py".into(), b"print(2)\n".to_vec());
        after.insert("new.rs".into(), b"fn main() {}\n".to_vec());
        let changed = changes(&files, &after);
        assert_eq!(changed.iter().map(|c| c.rel.as_str()).collect::<Vec<_>>(), ["main.py", "new.rs"]);
        assert_eq!(changed[1].old, None);
        assert_eq!(language_of(&after), "python");
        // Nothing is written through a link in the editor's folder, nor outside it.
        std::os::unix::fs::symlink(std::env::temp_dir(), cwd.join("lib")).unwrap();
        assert!(target(&cwd, "lib/x.py").is_err());
        assert!(target(&cwd, "../x.py").is_err() && target(&cwd, "/etc/x").is_err());
        assert_eq!(target(&cwd, "src/new.py").unwrap(), cwd.join("src/new.py"));
        assert_eq!(prompt_text(&[json!({"type": "text", "text": "fix"}), json!({"type": "resource", "resource": {"uri": "file:///a.py", "text": "x=1"}})]), "fix\n\nContenuto di file:///a.py:\nx=1");
        std::fs::remove_dir_all(base).unwrap();
    }

    /// 0.5.0 session 5: the staging copy stopped at 2,000 files without a word, so on a project of
    /// thousands of files the job saw part of it, and a file past the cut that it wrote was proposed
    /// as new over the editor's own. Every text file is staged; past the memory bound the job is
    /// refused, never started on part of the project.
    #[test]
    fn staging_holds_every_text_file_of_a_large_project_or_refuses() {
        let base = std::env::temp_dir().join(format!("earendel-acp-large-{}", &crate::resident_model::io::uuid4_hex()[..12]));
        for i in 0..2_500 {
            let dir = base.join(format!("pkg{:02}", i / 100));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("m{i:04}.py")), format!("X = {i}\n")).unwrap();
        }
        let files = snapshot(&base).expect("within the bound");
        assert_eq!(files.len(), 2_500);
        assert!(files.contains_key("pkg24/m2499.py"));
        assert!(matches!(snapshot_within(&base, 1_000), Err(TooLarge { .. })), "past the bound: refused, not cut");
        std::fs::remove_dir_all(base).unwrap();
    }
}
