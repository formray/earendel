//! What the app's "Agenti" panel draws: the running job and its subagents, live, and the stop of
//! one subagent (`GET /earendel/agents`, `POST /earendel/agents/stop` in the host).
//!
//! Every job has a board. The tool loop reports each call to it ([`Board::step`], with the
//! journal's sequence number when the job keeps one); `delegate` opens a row per subagent and
//! closes it with the outcome. A stop asked from the panel wakes the subagent's wait on the model
//! and ends it at the next safe point (before a model call or a tool call): the subagent returns
//! `stopped_by_person` to Arc, which goes on with its own job. Nothing here changes what a
//! subagent does or when Arc delegates.
//!
//! The native host remembers the boards of the last [`KEEP`] jobs ([`remember`]), so finished
//! agents stay listed with their outcome; each board carries its project folder, which ties it to
//! the account that owns it.

use crate::refusals::Reason;
use crate::jobs_host::{monotonic, Background};
use pycompat::text;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use tokio::sync::Notify;

mod console;

/// Boards kept after their job ended (the panel lists the session's finished agents).
pub const KEEP: usize = 12;
/// What a subagent returns to Arc when the person stopped it.
pub const STOPPED_REASON: &str = Reason::StoppedByPerson.as_str();
pub const STOPPED_DETAIL: &str = "fermato dalla persona";
const GOAL_CHARS: usize = 160;
const SUMMARY_CHARS: usize = 240;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Queued,
    Working,
    Done,
    Failed,
    Stopped,
}

impl Status {
    pub fn key(self) -> &'static str {
        match self {
            Status::Queued => "queued",
            Status::Working => "working",
            Status::Done => "done",
            Status::Failed => "failed",
            Status::Stopped => "stopped",
        }
    }
    pub fn text(self) -> &'static str {
        let t = earendel_i18n::pick;
        match self {
            Status::Queued => t("In coda", "Queued"),
            Status::Working => t("Al lavoro", "Working"),
            Status::Done => t("Fatto", "Done"),
            Status::Failed => t("Non riuscito", "Failed"),
            Status::Stopped => t("Fermato", "Stopped"),
        }
    }
    fn ended(self) -> bool {
        matches!(self, Status::Done | Status::Failed | Status::Stopped)
    }
}

/// The name a person reads for a subagent's kind.
pub fn role_text(kind: &str) -> &'static str {
    let t = earendel_i18n::pick;
    match kind {
        "explore" => t("Esplorazione", "Exploring"),
        // Plain words (final7 retest): "Controllo", since "verifica" names a part's check.
        "diagnose" => t("Controllo", "Checking"),
        "experiment" => t("Esperimento", "Experiment"),
        "build" => t("Costruzione", "Building"),
        _ => t("Aiuto", "Helper"),
    }
}

#[derive(Debug)]
struct Row {
    id: String,
    kind: String,
    goal: String,
    model: String,
    status: Status,
    started: f64,
    ended: Option<f64>,
    last_step: Value,
    summary: String,
    stop_asked: bool,
    /// The builder has committed to handing back its files. Until close()
    /// publishes the outcome the row stays visible but cannot accept a Stop.
    handing_back: bool,
    checkpoint: std::sync::Weak<crate::journal::Journal>,
    wake: Arc<Notify>,
}

impl Row {
    fn new(id: String, kind: &str, goal: &str, model: &str, status: Status) -> Row {
        Row {
            id,
            kind: kind.to_string(),
            goal: text::head(text::strip(goal), GOAL_CHARS).to_string(),
            model: model.to_string(),
            status,
            started: monotonic(),
            ended: None,
            last_step: Value::Null,
            summary: String::new(),
            stop_asked: false,
            handing_back: false,
            checkpoint: std::sync::Weak::new(),
            wake: Arc::new(Notify::new()),
        }
    }

    fn stoppable(&self) -> bool {
        !self.status.ended() && !self.stop_asked && !self.handing_back
    }

    fn view(&self, now: f64, kind: Option<&str>) -> Value {
        let elapsed = (self.ended.unwrap_or(now) - self.started).max(0.0);
        let mut out = json!({
            "id": self.id,
            "role": kind.unwrap_or("arc"),
            "role_text": kind.map(role_text).unwrap_or("Arc"),
            "goal": self.goal,
            "model": self.model,
            "status": self.status.key(),
            "status_text": self.status.text(),
            "elapsed_ms": (elapsed * 1000.0).round() as i64,
            "last_step": self.last_step,
            "summary": self.summary,
            "stoppable": self.stoppable(),
        });
        if self.stop_asked && !self.status.ended() {
            out["status_text"] = json!(earendel_i18n::pick("Mi fermo\u{2026}", "Stopping\u{2026}"));
        }
        out
    }
}

/// The job owns the process and its output. Its board can outlive both.
#[derive(Debug, Clone)]
struct CommandRow {
    id: String,
    number: u64,
    started: f64,
    handle: Weak<dyn Background>,
    stop_asked: bool,
}

impl CommandRow {
    fn view(&self, now: f64) -> Option<Value> {
        let handle = self.handle.upgrade()?;
        if handle.finished().is_some() {
            return None;
        }
        let label = earendel_i18n::pick("Comando", "Command");
        let status = if self.stop_asked {
            earendel_i18n::pick("Arresto in corso…", "Stopping…")
        } else {
            earendel_i18n::pick("In esecuzione", "Running")
        };
        Some(json!({
            "id": self.id,
            "role_text": format!("{label} #{}", self.number),
            "status": "working",
            "status_text": status,
            "elapsed_ms": ((now - self.started).max(0.0) * 1000.0).round() as i64,
            "stoppable": !self.stop_asked,
        }))
    }
}

#[derive(Debug)]
struct Inner {
    root: Option<PathBuf>,
    chat_id: Option<String>,
    job: Row,
    agents: Vec<Row>,
    commands: Vec<CommandRow>,
    /// The subagent that is working now: the tool loop's calls are its steps.
    /// The subagents working now. While any works, the tool loop's calls are theirs: each records
    /// its own steps ([`Agent::step`]), since several builders can work at the same time.
    active: Vec<String>,
}

/// One job's live tree.
#[derive(Debug)]
pub struct Board {
    inner: Mutex<Inner>,
}

impl Default for Board {
    fn default() -> Board {
        Board { inner: Mutex::new(Inner { root: None, chat_id: None, job: Row::new(new_id("j"), "", "", "", Status::Queued), agents: Vec::new(), commands: Vec::new(), active: Vec::new() }) }
    }
}

/// What the panel's stop found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// The subagent will stop at its next safe point.
    Asked,
    /// Cancelled in memory, but neither durable revocation path succeeded.
    RestartNotRevoked,
    /// It had already ended (or a stop was already asked).
    AlreadyEnded,
    /// No subagent with that id on this board.
    Unknown,
}

/// The handle `delegate` keeps for its subagent.
#[derive(Clone)]
pub struct Agent {
    pub id: String,
    board: Arc<Board>,
    wake: Arc<Notify>,
}

impl Agent {
    /// Serialize the last cancellation point with Board::stop. The caller
    /// performs all filesystem operations after releasing the board lock.
    pub(crate) fn begin_handoff(&self) -> bool {
        let mut b = self.board.lock();
        let Some(row) = b.agents.iter_mut().find(|r| r.id == self.id && r.stoppable()) else {
            return false;
        };
        row.handing_back = true;
        true
    }

    /// Serialize the opening of a private checkpoint with the panel's Stop.
    /// The board outlives the job, so never keep its journal open here.
    pub(crate) fn checkpoint(&self, journal: &Arc<crate::journal::Journal>, copy: &str) {
        let mut b = self.board.lock();
        if let Some(row) = b.agents.iter_mut().find(|r| r.id == self.id && !r.stop_asked) {
            row.checkpoint = Arc::downgrade(journal);
            journal.builder_copy(copy);
        }
    }

    /// True once the person asked this subagent to stop.
    pub fn stop_asked(&self) -> bool {
        self.board.lock().agents.iter().any(|r| r.id == self.id && r.stop_asked)
    }
    /// Completes when the person asks this subagent to stop (at once if they already did).
    pub async fn stopped(&self) {
        if self.stop_asked() {
            return;
        }
        self.wake.notified().await;
    }
    /// A tool call of this subagent starts.
    pub fn step(&self, tool: &str, arguments: &Value, seq: Option<u64>) {
        let step = step_of(tool, arguments, seq);
        let mut b = self.board.lock();
        if let Some(row) = b.agents.iter_mut().find(|r| r.id == self.id) {
            row.last_step = step;
        }
    }

    /// What this subagent's part became (a builder: merged files and its check), for the panel.
    pub fn outcome(&self, line: &str) {
        let mut b = self.board.lock();
        if let Some(row) = b.agents.iter_mut().find(|r| r.id == self.id) {
            row.summary = text::head(text::strip(line), SUMMARY_CHARS).to_string();
        }
    }

    /// The subagent is now talking to the model.
    pub fn working(&self) {
        let mut b = self.board.lock();
        if let Some(row) = b.agents.iter_mut().find(|r| r.id == self.id) {
            if row.status == Status::Queued {
                row.status = Status::Working;
            }
        }
    }
    /// The subagent ended with `outcome` (what Arc receives) or an error.
    pub fn close(&self, outcome: Result<&Value, &str>) {
        let mut b = self.board.lock();
        b.active.retain(|id| id != &self.id);
        let Some(row) = b.agents.iter_mut().find(|r| r.id == self.id) else { return };
        let (status, summary) = match outcome {
            Ok(v) if v.get("ok") == Some(&json!(true)) => (Status::Done, v.get("result").and_then(Value::as_str).unwrap_or("").to_string()),
            Ok(v) if v.get("reason") == Some(&json!(STOPPED_REASON)) => (Status::Stopped, earendel_i18n::pick("Fermato dalla persona", "Stopped by you").to_string()),
            Ok(v) => (Status::Failed, v.get("reason").and_then(Value::as_str).unwrap_or("").to_string()),
            Err(error) => (Status::Failed, error.to_string()),
        };
        row.status = status;
        row.summary = text::head(text::strip(&summary), SUMMARY_CHARS).to_string();
        row.ended = Some(monotonic());
    }
}

fn new_id(prefix: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("{prefix}{}-{:x}", NEXT.fetch_add(1, Ordering::SeqCst), std::process::id())
}

/// The words a person reads for one tool call: the tool and what it works on.
pub fn step_of(tool: &str, arguments: &Value, seq: Option<u64>) -> Value {
    let target = ["path", "profile", "command", "line", "task", "query"]
        .iter()
        .find_map(|k| arguments.get(*k).and_then(Value::as_str).filter(|s| !s.trim().is_empty()))
        .map(|s| text::head(text::strip(s), 80).to_string())
        .unwrap_or_default();
    let shown = if target.is_empty() { tool.to_string() } else { format!("{tool} \u{b7} {target}") };
    json!({"tool": tool, "target": target, "text": shown, "seq": seq})
}

impl Board {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The job id the panel uses for the job's own row.
    pub fn job_id(&self) -> String {
        self.lock().job.id.clone()
    }

    /// The job starts: its project folder (which account owns it), model and goal.
    pub fn begin(&self, root: Option<&Path>, chat_id: Option<&str>, job_id: Option<&str>, model: &str, goal: &str) {
        let mut b = self.lock();
        b.root = root.map(Path::to_path_buf);
        b.chat_id = chat_id.map(str::to_string);
        let id = job_id.map(str::to_string).unwrap_or_else(|| b.job.id.clone());
        b.job = Row::new(id, "", goal, model, Status::Working);
    }

    /// The job ended: `outcome` is `done`, `failed` or `stopped`.
    pub fn end(&self, status: Status, summary: &str) {
        let mut b = self.lock();
        b.job.status = status;
        b.job.ended = Some(monotonic());
        if !summary.is_empty() {
            b.job.summary = text::head(text::strip(summary), SUMMARY_CHARS).to_string();
        }
        // A subagent cannot outlive its job.
        let ended = b.job.ended;
        for row in b.agents.iter_mut().filter(|r| !r.status.ended()) {
            row.status = if row.stop_asked { Status::Stopped } else { Status::Failed };
            row.ended = ended;
        }
        b.active.clear();
        b.commands.clear();
    }

    /// What the job says it is doing now (its live step line).
    pub fn note(&self, line: &str) {
        let mut b = self.lock();
        if b.active.is_empty() && !line.trim().is_empty() {
            b.job.summary = text::head(text::strip(line), SUMMARY_CHARS).to_string();
        }
    }

    /// A tool call starts: the working subagent's step, or the job's own.
    pub fn step(&self, tool: &str, arguments: &Value, seq: Option<u64>) {
        let step = step_of(tool, arguments, seq);
        let mut b = self.lock();
        if b.active.is_empty() {
            b.job.last_step = step;
        }
    }

    /// `delegate` opens a subagent row (queued until it talks to the model).
    pub fn open(self: &Arc<Self>, kind: &str, task: &str, model: &str) -> Agent {
        let row = Row::new(new_id("a"), kind, task, model, Status::Queued);
        let agent = Agent { id: row.id.clone(), board: self.clone(), wake: row.wake.clone() };
        let mut b = self.lock();
        b.active.push(row.id.clone());
        b.agents.push(row);
        agent
    }

    /// Only a live background run has a panel control. The local number is for
    /// command_status, while the panel needs a distinct id across jobs.
    pub fn command(&self, number: u64, started: f64, handle: Weak<dyn Background>) {
        let id = format!("cmd-{}", crate::journal::new_job_id());
        let mut b = self.lock();
        if !b.job.status.ended() {
            b.commands.push(CommandRow { id, number, started, handle, stop_asked: false });
        }
    }

    /// The panel's stop of one subagent or one command.
    pub fn stop(&self, id: &str) -> Stop {
        let mut b = self.lock();
        if let Some(row) = b.commands.iter_mut().find(|r| r.id == id) {
            if row.stop_asked {
                return Stop::AlreadyEnded;
            }
            row.stop_asked = true;
            let handle = row.handle.upgrade();
            drop(b);
            // A journaled handle may do file I/O on completion. Never hold the
            // board mutex across a call into the runner.
            let Some(handle) = handle else { return Stop::AlreadyEnded };
            if handle.finished().is_some() {
                return Stop::AlreadyEnded;
            }
            handle.stop();
            return Stop::Asked;
        }
        let Some(row) = b.agents.iter_mut().find(|r| r.id == id) else { return Stop::Unknown };
        if !row.stoppable() {
            return Stop::AlreadyEnded;
        }
        let revoked = row.checkpoint.upgrade().is_none_or(|journal| journal.builder_stopped());
        row.stop_asked = true;
        // notify_one keeps a permit when nobody waits yet: the next wait returns at once.
        row.wake.notify_one();
        if revoked { Stop::Asked } else { Stop::RestartNotRevoked }
    }

    pub fn has_agent(&self, id: &str) -> bool {
        let b = self.lock();
        b.agents.iter().any(|r| r.id == id) || b.commands.iter().any(|r| r.id == id)
    }

    /// Read on demand without touching the model's cursor or consuming the
    /// final report. The regular board snapshot never includes this output.
    pub fn command_output(&self, id: &str) -> Option<Value> {
        let handle = self.lock().commands.iter().find(|r| r.id == id)?.handle.upgrade()?;
        let (bytes, end, ports) = handle.console_tail(16 * 1024);
        let truncated = end > bytes.len();
        let (output, redacted) = console::display(&bytes, truncated);
        let result = handle.finished();
        let running = result.is_none();
        let exit_code = result.as_ref().and_then(|v| v["exit_code"].as_i64());
        Some(json!({
            "id": id, "output": output, "truncated": truncated, "redacted": redacted,
            "running": running, "exit_code": exit_code, "ports": if running { ports } else { Vec::new() }
        }))
    }

    pub fn root(&self) -> Option<PathBuf> {
        self.lock().root.clone()
    }

    /// The conversation the job works for, when its runner named one (the new chat's jobs).
    pub fn chat_id(&self) -> Option<String> {
        self.lock().chat_id.clone()
    }

    pub fn running(&self) -> bool {
        !self.lock().job.status.ended()
    }

    /// The tree as the panel draws it.
    pub fn snapshot(&self, now: f64) -> Value {
        let b = self.lock();
        let mut job = b.job.view(now, None);
        job["chat_id"] = json!(b.chat_id);
        job["agents"] = Value::Array(b.agents.iter().map(|r| r.view(now, Some(&r.kind))).collect());
        let commands = b.commands.clone();
        drop(b);
        let mut live = Vec::new();
        for row in commands {
            if let Some(view) = row.view(now) {
                live.push(view);
            } else {
                self.lock().commands.retain(|r| r.id != row.id);
            }
        }
        job["commands"] = Value::Array(live);
        job
    }
}

/// The native host's recent boards, newest last.
fn recent() -> MutexGuard<'static, VecDeque<Arc<Board>>> {
    static RECENT: Mutex<VecDeque<Arc<Board>>> = Mutex::new(VecDeque::new());
    RECENT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Keep `board` listed (the native host calls it when a job starts).
pub fn remember(board: &Arc<Board>) {
    let mut list = recent();
    if list.iter().any(|b| Arc::ptr_eq(b, board)) {
        return;
    }
    list.push_back(board.clone());
    while list.len() > KEEP {
        list.pop_front();
    }
}

/// The remembered boards whose project lies under `account`, newest first.
pub fn boards_under(account: &Path) -> Vec<Arc<Board>> {
    boards_where(|b| b.root().is_some_and(|r| r.starts_with(account)))
}

/// The remembered boards `keep` accepts, newest first.
pub fn boards_where(keep: impl Fn(&Board) -> bool) -> Vec<Arc<Board>> {
    recent().iter().rev().filter(|b| keep(b)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_subagent_row_goes_from_queued_to_its_outcome_and_steps_follow_the_active_one() {
        let board = Arc::new(Board::default());
        board.begin(Some(Path::new("/p/acct/progetto-1")), Some("c1"), Some("job-1"), "qwen3.6:35b-coding", "Somma le spese");
        board.step("read_file", &json!({"path": "main.py"}), Some(4));
        let agent = board.open("explore", "Trova dove si legge il CSV", "qwen3.6:35b-coding");
        let tree = board.snapshot(monotonic());
        assert_eq!(tree["agents"][0]["status"], "queued");
        agent.working();
        board.step("list_files", &json!({}), Some(5));
        agent.step("list_files", &json!({}), Some(5));
        let tree = board.snapshot(monotonic());
        assert_eq!(tree["last_step"]["text"], "read_file \u{b7} main.py", "the job's own step stays");
        assert_eq!(tree["agents"][0]["last_step"]["seq"], 5);
        assert_eq!((tree["agents"][0]["status"].clone(), tree["agents"][0]["role_text"].clone()), (json!("working"), json!("Esplorazione")));
        assert_eq!(role_text("build"), "Costruzione");
        agent.close(Ok(&json!({"ok": true, "result": "In main.py, riga 3."})));
        board.step("write_file", &json!({"path": "main.py", "content": "x"}), Some(6));
        let tree = board.snapshot(monotonic());
        assert_eq!((tree["agents"][0]["status"].clone(), tree["agents"][0]["summary"].clone()), (json!("done"), json!("In main.py, riga 3.")));
        assert_eq!(tree["last_step"]["target"], "main.py", "after the subagent, steps are the job's again");
        assert_eq!(tree["agents"][0]["stoppable"], false);
    }

    #[test]
    fn a_builder_handoff_and_a_panel_stop_are_mutually_exclusive() {
        let board = Arc::new(Board::default());
        let stopped = board.open("build", "first", "m");
        stopped.working();
        assert_eq!(board.stop(&stopped.id), Stop::Asked);
        assert!(!stopped.begin_handoff());

        let committing = board.open("build", "second", "m");
        committing.working();
        assert!(committing.begin_handoff());
        assert!(!committing.begin_handoff());
        assert_eq!(board.stop(&committing.id), Stop::AlreadyEnded);
        assert!(!committing.stop_asked());
        let row = &board.snapshot(monotonic())["agents"][1];
        assert_eq!(row["stoppable"], false);
        assert_eq!(row["status"], "working", "publish the actual outcome only after the writes");
        committing.close(Err("write failed"));
        assert_eq!(board.snapshot(monotonic())["agents"][1]["status"], "failed");
    }

    #[test]
    fn a_stop_wakes_the_wait_once_and_a_second_stop_finds_it_asked() {
        let board = Arc::new(Board::default());
        let agent = board.open("diagnose", "Perché il test fallisce?", "m");
        assert_eq!(board.stop("nope"), Stop::Unknown);
        assert_eq!(board.stop(&agent.id), Stop::Asked);
        assert_eq!(board.stop(&agent.id), Stop::AlreadyEnded);
        assert_eq!(board.snapshot(monotonic())["agents"][0]["status_text"], "Mi fermo\u{2026}");
        crate::bridge::block_on(async { tokio::time::timeout(std::time::Duration::from_secs(1), agent.stopped()).await }).expect("woken");
        earendel_i18n::in_english(|| agent.close(Ok(&json!({"ok": false, "reason": STOPPED_REASON}))));
        assert_eq!(board.snapshot(monotonic())["agents"][0]["status"], "stopped");
        // 6d: a helper the person stopped reads in the app's language, as its job does.
        assert_eq!(board.snapshot(monotonic())["agents"][0]["summary"], "Stopped by you");
    }

    #[test]
    fn only_boards_under_the_account_are_listed_newest_first() {
        let mine = Arc::new(Board::default());
        mine.begin(Some(Path::new("/P/aaa/progetto-1")), None, None, "m", "uno");
        let other = Arc::new(Board::default());
        other.begin(Some(Path::new("/P/bbb/progetto-2")), None, None, "m", "due");
        let newer = Arc::new(Board::default());
        newer.begin(Some(Path::new("/P/aaa/progetto-3")), None, None, "m", "tre");
        for b in [&mine, &other, &newer, &mine] {
            remember(b);
        }
        let listed = boards_under(Path::new("/P/aaa"));
        let ids: Vec<String> = listed.iter().map(|b| b.job_id()).collect();
        assert_eq!(ids, vec![newer.job_id(), mine.job_id()]);
        newer.end(Status::Done, "Consegnato");
        assert!(!newer.running());
    }
}
