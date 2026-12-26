//! The chat service: commands, turns (one at a time per conversation, a queue behind it), Stop,
//! approvals and jobs (contract §4, §6). The HTTP layer (`api`) only parses and answers; what a
//! turn does is the [`Runner`]'s (the host's agentic loop, or a scripted one in tests).

use crate::model::*;
use crate::store::{self, Replay, Store, StoreError, Tx, R};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot, watch};

/// Fetches a page: (bytes, media type, name), or why not.
pub type Fetch = Box<dyn Fn(&str) -> Result<(Vec<u8>, String, String), String> + Send + Sync>;

/// Review routes for the chat's Codex edit. Presence does not imply sign-in or consent.
#[derive(Clone, Copy)]
pub struct DelegationReviewers {
    pub claude: bool,
    pub grok: bool,
}

/// What the host lends the chat: its version, readiness, models, settings it owns and fetching.
pub struct Config {
    pub host_version: String,
    /// How long a card waits for the person (Settings: 2–30 minutes); unanswered is no.
    pub approval_wait: Box<dyn Fn() -> Duration + Send + Sync>,
    pub readiness: Box<dyn Fn() -> (Ready, Vec<String>) + Send + Sync>,
    pub models: Box<dyn Fn() -> ModelList + Send + Sync>,
    /// Fetches a page for `POST /attachments/url`: (bytes, media type, name).
    pub fetch_url: Option<Fetch>,
    /// Origins allowed besides none at all (§2).
    pub origins: Vec<String>,
    /// Where the session token lives (None: kept in memory only, for tests).
    pub token_file: Option<PathBuf>,
    /// Turns the embedding of passages on for documents search.
    pub embedder: Option<Arc<dyn crate::documents::Embedder>>,
    /// The person's Documents settings (how a turn finds a file's passages, how a file is cut),
    /// read when used; None: Open WebUI's defaults.
    pub retrieval: Option<Box<dyn Fn() -> crate::documents::Retrieval + Send + Sync>>,
    /// Calls the person's external reranker (Admin › Documents); None: hybrid search scores by cosine.
    pub reranker: Option<Arc<dyn crate::documents::Rerank>>,
    /// The built web chat (`chat-ui/dist`), served at `/earendel/chat/` (§2.1); None: not served.
    pub ui_dir: Option<PathBuf>,
    /// How long a ticket from `POST /session/ticket` can be opened (§2.1).
    pub ticket_ttl: Duration,
    /// Starts a model's download (`POST /models/download`): what the host answered, or its
    /// refusal (status, reason).
    pub download_model: Option<DownloadModel>,
    /// The person is typing (`POST /activity`): the app's own check gives the engine back.
    pub activity: Option<Box<dyn Fn() + Send + Sync>>,
    /// The terminals' shell (§4.3); None: the person's login shell.
    pub shell: Option<String>,
    /// The person's terminal level (`terminal_level` of Arc's settings: "open", "protected", "ask"),
    /// read at each terminal's start; None: open.
    pub terminal_level: Option<Box<dyn Fn() -> String + Send + Sync>>,
    /// Local discovery for proposals only. None means the editor itself is unavailable.
    pub delegation_reviewers: Box<dyn Fn() -> Option<DelegationReviewers> + Send + Sync>,
    /// Fences a terminal's shell at a fenced level; None: such a terminal is refused.
    pub terminal_fence: Option<Arc<dyn TerminalFence>>,
    /// Lists a project folder for the `@` picker (`GET /conversations/{id}/project/files`):
    /// `/`-separated paths and whether the list was cut, or why the folder cannot be read.
    pub project_files: Option<ProjectFilesFn>,
    /// The folder of the project a conversation names (`Conversation.project`, the composer's
    /// chip): its name and folder, None when it is not one (gone, outside the projects). The host
    /// resolves it as its runner does, so the panels show the folder the next job works in.
    pub project_folder: Option<ProjectFolderFn>,
    /// A job's commands and their saved output, from its journal (`GET /jobs/{id}/commands`, §4.5).
    pub job_journal: Option<Arc<dyn JobJournal>>,
    /// Git in the project folders (`/git/…`, §4.9, 1.61.0): the host's; None: `503 git_unavailable`.
    pub project_git: Option<Arc<dyn ProjectGit>>,
    /// `<support>/onboarding-seen`, the 0.5 app's «presentation done» marker: `onboarding_seen`
    /// reads and writes it, so a Mac that finished the presentation never sees it again.
    pub onboarding_marker: Option<PathBuf>,
    /// The person's memory for `POST /onboarding` and the language line.
    pub person_memory: Option<Arc<dyn PersonMemory>>,
    /// The model's greeting at the presentation's end.
    pub greeter: Option<Arc<dyn Greeter>>,
    /// Read Aloud's voice (`POST /voice/speak`, 1.14.0); None: 503 `voice_unavailable`.
    pub speaker: Option<Arc<dyn Speaker>>,
    /// Dictation (`POST /voice/transcribe`, 1.26.0); None: 503 `voice_unavailable`.
    pub listener: Option<Arc<dyn Listener>>,
    /// Which voice sides this Mac has (`GET /system` → `voice`, 1.26.0); None: neither.
    pub voice: Option<Box<dyn Fn() -> crate::model::VoiceAvailability + Send + Sync>>,
    /// `<support>/voice.log`, where a call's numbers go (`POST /voice/log`, 1.26.0); None: 503.
    pub voice_log: Option<PathBuf>,
    /// The clock automatic archiving reads (milliseconds); None: the wall clock. Tests move it ahead.
    pub clock: Option<Box<dyn Fn() -> i64 + Send + Sync>>,
    /// The language the host itself speaks; `settings.language` is that value when set.
    pub app_language: Option<Arc<dyn AppLanguage>>,
    /// Whether a model id is one the host serves (`GET /models`' ids); a client's unknown id is
    /// `400 invalid` where it names one (create, PATCH, send, edit, regenerate, continue). None: any id.
    pub known_model: Option<Box<dyn Fn(&str) -> bool + Send + Sync>>,
    /// Open WebUI's Workspace while it stays the one place prompts, skills, custom models,
    /// knowledge and tools are kept (1.37.0); None: 503 `open_webui_unavailable`.
    pub open_webui: Option<Arc<dyn OpenWebUi>>,
    /// The tools the person can switch for a turn (`GET /tools`, 1.53.0), in their language, read
    /// when asked; None: none, and any `tools.ids` is taken.
    pub tools: Option<Box<dyn Fn() -> Vec<crate::model::ToolEntry> + Send + Sync>>,
}

/// Open WebUI's own REST API on this Mac (1.37.0), asked with the host's own session of its
/// account, as the chat's plug-ins are: the chat crate reads, Open WebUI stays the source.
pub trait OpenWebUi: Send + Sync {
    /// GET `path` (from the server's root, `/api/v1/...` with its query): the JSON it answered
    /// with 200, or why not (down, starting, refused, not JSON); an HTTP refusal reads
    /// `HTTP Error {code}: {reason}`, as Python's urllib says it.
    fn get(&self, path: &str) -> Result<serde_json::Value, String>;
    /// A cheap mark of what Open WebUI's `table` holds now, the same while nothing in it changed;
    /// None when it cannot tell, and then the caller asks again.
    fn stamp(&self, _table: &str) -> Option<String> {
        None
    }
    /// One of Open WebUI's saved settings (`config` table, e.g. `web.search.result_count`), as the
    /// JSON it keeps; None when it was never saved or cannot be read.
    fn setting(&self, _key: &str) -> Option<serde_json::Value> {
        None
    }
    /// One model's row as Open WebUI keeps it (`id`, `base_model_id`, `name`, `params`, `meta`,
    /// `is_active`): `Ok(None)` when it has none of that id, `Err` when it cannot be asked. By default
    /// from its REST API (`GET /api/v1/models/model?id=`, a 404 for none); the host reads its database.
    fn model_row(&self, id: &str) -> Result<Option<serde_json::Value>, String> {
        match self.get(&format!("/api/v1/models/model?id={}", crate::composer::encode(id))) {
            Ok(row) => Ok(Some(row)),
            Err(e) if e.starts_with("HTTP Error 404") => Ok(None),
            Err(e) => Err(e),
        }
    }
    /// One operation of the Earendel bridge (`scripts/earendel_bridge.py`), the action Open WebUI
    /// runs with the person's session to search a turn's files and run its built-in tools (1.37.0).
    /// Its answer without `ok` and `version`; why not, as [`BridgeError`] says. None by default.
    fn bridge(&self, call: &BridgeCall) -> Result<serde_json::Value, BridgeError> {
        Err(BridgeError::Missing(format!("this chat has no bridge for {}", call.op)))
    }
    /// POST `body` to `path` (as [`OpenWebUi::get`]): the JSON it answered with 200, or why not.
    /// Used for a page attached by its address (`process/url`, 1.50.0). None by default.
    fn post(&self, path: &str, _body: &serde_json::Value) -> Result<serde_json::Value, String> {
        Err(format!("this chat cannot post to Open WebUI ({path})"))
    }
}

/// The Earendel bridge's version this host speaks: `BRIDGE_VERSION` in `scripts/earendel_bridge.py`.
pub const BRIDGE_VERSION: u64 = 2;

/// One call of the bridge: the turn's model (an id Open WebUI lists), its conversation and message
/// (Open WebUI sees a temporary chat, `local:{conversation}`), the operation and its fields.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeCall {
    pub model: String,
    pub conversation: String,
    pub message: String,
    pub op: String,
    pub fields: serde_json::Map<String, Value>,
    pub timeout: Duration,
}

impl BridgeCall {
    /// The body Open WebUI's action route takes (`POST /api/chat/actions/{id}`): `model`, `chat_id`,
    /// `id` and `session_id` as it asks for them, then `op` and the fields.
    pub fn body(&self) -> Value {
        let mut body = self.fields.clone();
        body.insert("model".into(), json!(self.model));
        body.insert("chat_id".into(), json!(format!("local:{}", self.conversation)));
        body.insert("id".into(), json!(self.message));
        body.insert("session_id".into(), json!("earendel-host"));
        body.insert("op".into(), json!(self.op));
        Value::Object(body)
    }
}

/// Why the bridge gave no answer.
#[derive(Clone, Debug, PartialEq)]
pub enum BridgeError {
    /// Open WebUI cannot be asked now: down, starting, or it refused the session.
    Unreachable(String),
    /// Open WebUI answers but holds no bridge, or one of another version: setup pins it again.
    Missing(String),
    /// The operation ran in Open WebUI and failed: its reason.
    Failed(String),
}

impl BridgeError {
    pub fn reason(&self) -> &str {
        match self {
            BridgeError::Unreachable(r) | BridgeError::Missing(r) | BridgeError::Failed(r) => r,
        }
    }
}

/// What the action route answered, read: `{ok: true, ...}` of this version is the answer (without
/// `ok` and `version`); `ok: false` is the operation's failure; any other version is a stale bridge.
pub fn bridge_answer(answer: Value) -> Result<Value, BridgeError> {
    let Value::Object(mut answer) = answer else {
        return Err(BridgeError::Missing(format!("the bridge answered something else: {answer}")));
    };
    match answer.remove("version").and_then(|v| v.as_u64()) {
        Some(BRIDGE_VERSION) => {}
        other => {
            let had = other.map(|v| v.to_string()).unwrap_or_else(|| "none".into());
            return Err(BridgeError::Missing(format!("the bridge is version {had}, this chat speaks {BRIDGE_VERSION}")));
        }
    }
    match answer.remove("ok") {
        Some(Value::Bool(true)) => Ok(Value::Object(answer)),
        _ => Err(BridgeError::Failed(answer.get("error").and_then(Value::as_str).unwrap_or("the bridge failed").to_string())),
    }
}

/// Fences a terminal's shell at the protected level (§4.3), as a job's commands at that level run:
/// the host gives it.
/// One line of the person's memory the presentation keeps: `key` is `name`, `language`, `about` or
/// `folder`; `text` None removes the line it wrote before.
#[derive(Clone, Debug, PartialEq)]
pub struct MemoryLine {
    pub key: String,
    pub text: Option<String>,
}

/// The person's memory, the host's (`POST /onboarding`, 1.12.0): the chat crate decides the lines,
/// the host keeps them and the entry ids.
pub trait PersonMemory: Send + Sync {
    /// Writes the presentation's lines (each replaces the one of its key); the reasons of the lines
    /// not written, as `<key>: <reason>`.
    fn write(&self, lines: &[MemoryLine]) -> Vec<String>;
    /// The app's language changed: the presentation's language line follows it while its text is
    /// still one of [`crate::model::LANGUAGE_LINES`].
    fn follow_language(&self, english: bool);
    /// Memoria is off for one of these chat ids by the Open WebUI chat's per-chat marker (1.28.0).
    fn chat_off(&self, _chats: &[&str]) -> bool {
        false
    }
    /// Writes that marker for these ids: off writes it, on removes it, so both chats agree.
    fn set_chat(&self, _chats: &[&str], _on: bool) -> Result<(), String> {
        Ok(())
    }
    /// The person answered a `memory` card (1.30.0): allow confirms the proposal (as `text` when
    /// the person rewrote it), deny removes it. Called before the answer is saved; an error leaves
    /// the card pending.
    fn proposal_answered(&self, _card: &Approval, _allow: bool, _text: Option<&str>) -> Result<(), String> {
        Ok(())
    }
}

/// The presentation's last line from a model (`POST /onboarding/greeting`, 1.12.0): the host asks
/// a chat model only when one is already loaded, with a short limit; None keeps the fixed line.
pub trait Greeter: Send + Sync {
    /// The model's raw reply to `prompt`, or None.
    fn greet(&self, prompt: &str) -> Option<String>;
}

/// The language the host itself speaks in its job phases, cards and notes (the host's
/// `<support>/language`, which the 0.5 app's Settings write too): the chat's `settings.language` is
/// that one value, read from here and written here.
pub trait AppLanguage: Send + Sync {
    /// True for English; None when there is no language of the host's to follow.
    fn english(&self) -> Option<bool>;
    fn set(&self, english: bool) -> Result<(), String>;
}

/// The Mac's dictation (the engine's `/v1/audio/transcriptions`, whisper.cpp). Blocking: called off
/// the runtime.
pub trait Listener: Send + Sync {
    /// The text of `audio` (as recorded: `media_type` says what it is), in `language` («it», «en»;
    /// None: recognised), or the status and words of a refusal.
    fn transcribe(&self, audio: &[u8], media_type: &str, language: Option<&str>) -> Result<String, (u16, String)>;
}

/// The Mac's speech voice (the engine's `/v1/audio/speech`). Blocking: called off the runtime.
pub trait Speaker: Send + Sync {
    /// WAV bytes of `text` read by `voice` at `speed`, or the status and words of a refusal.
    fn speak(&self, text: &str, voice: &str, speed: f64) -> Result<Vec<u8>, (u16, String)>;
}

pub trait TerminalFence: Send + Sync {
    /// A shell for `project` at the protected level, or why it cannot be fenced.
    fn prepare(&self, project: &std::path::Path) -> Result<Box<dyn FencedTerminal>, String>;
}

/// One fenced shell, ready to start; dropped once its shell has ended, which ends the fence.
pub trait FencedTerminal: Send + Sync {
    /// The command line that starts `shell` on the terminal whose device is `tty`.
    fn command(&self, shell: &str, tty: &str) -> std::io::Result<Vec<String>>;
    /// The shell's environment before the terminal's own variables.
    fn env(&self) -> Vec<(String, String)>;
    /// The shell runs, with process group `group`.
    fn started(&mut self, group: i32);
}

/// Reads what a job's journal recorded (§4.5): the host gives it, from `<project>/.earendel/journal`.
pub trait JobJournal: Send + Sync {
    /// The commands `job` ran, oldest first, those still running last.
    fn commands(&self, job: &Job) -> Result<Vec<JobCommand>, String>;
    /// The saved output `output_id` of one of `job`'s commands; None when there is none.
    fn output(&self, job: &Job, output_id: &str) -> Result<Option<Vec<u8>>, String>;
    /// The review of `job`'s project folder (§4.8): its last job that changed files, with the ids
    /// of the chat's jobs.
    fn review(&self, _job: &Job) -> Result<crate::model::JobReview, UndoRefused> {
        Err(UndoRefused::unavailable())
    }
    /// Undo `job` (the newest job of the review) or, with `through`, every job back to that one.
    fn undo(&self, _job: &Job, _through: Option<&str>, _skip_changed: bool) -> Result<crate::model::JobUndo, UndoRefused> {
        Err(UndoRefused::unavailable())
    }
    /// Redo the undo of `job`.
    fn redo(&self, _job: &Job) -> Result<crate::model::JobRedo, UndoRefused> {
        Err(UndoRefused::unavailable())
    }
}

/// Git in a project folder (§4.9, 1.61.0), as Hermes' desktop does it: the host runs git (a real
/// binary, never a network command) and names folders by their project id. `dir` is the folder of
/// the project the request named, resolved as the runner resolves it.
pub trait ProjectGit: Send + Sync {
    fn status(&self, dir: &std::path::Path) -> Result<crate::model::GitStatus, GitRefused>;
    fn worktrees(&self, dir: &std::path::Path) -> Result<crate::model::GitWorktrees, GitRefused>;
    fn branches(&self, dir: &std::path::Path) -> Result<crate::model::GitBranches, GitRefused>;
    fn base_branches(&self, dir: &std::path::Path) -> Result<crate::model::GitBaseBranches, GitRefused>;
    fn add_worktree(&self, dir: &std::path::Path, cmd: &crate::model::AddWorktree) -> Result<crate::model::WorktreeOpened, GitRefused>;
    /// Removes the lane `dir` (never the main checkout); its branch stays.
    fn remove_worktree(&self, dir: &std::path::Path, force: bool) -> Result<crate::model::GitDone, GitRefused>;
    /// Merges the lane `dir` into the folder it came from (`POST /git/merge`).
    fn merge(&self, dir: &std::path::Path) -> Result<crate::model::GitDone, GitRefused>;
    fn switch_branch(&self, dir: &std::path::Path, branch: &str) -> Result<crate::model::GitDone, GitRefused>;
    fn commit(&self, dir: &std::path::Path, message: &str) -> Result<crate::model::GitDone, GitRefused>;
}

/// Why a git change did not happen: the status, a code a client puts in words, and git's own words.
#[derive(Clone, Debug, PartialEq)]
pub struct GitRefused {
    pub status: u16,
    pub code: String,
    pub message: String,
    /// The files that blocked it (a merge's conflicts).
    pub paths: Vec<String>,
}

impl GitRefused {
    pub fn new(status: u16, code: &str, message: impl Into<String>) -> GitRefused {
        GitRefused { status, code: code.to_string(), message: message.into(), paths: Vec::new() }
    }
}

/// Why a review, undo or redo did not happen (§4.8): the status, the code a client puts in words,
/// and the files that blocked it. Nothing was touched.
#[derive(Clone, Debug, PartialEq)]
pub struct UndoRefused {
    pub status: u16,
    pub code: String,
    pub message: String,
    pub paths: Vec<String>,
}

impl UndoRefused {
    /// A refusal of the journal (409), by its reason: not_last_job, changed_outside_arc,
    /// job_interrupted_during_write, snapshot_missing, workspace_refused, journal_unreadable,
    /// nothing_to_redo or newer_job.
    pub fn journal(reason: &str, paths: Vec<String>) -> UndoRefused {
        let message = match reason {
            "not_last_job" => "another job changed the project after this one",
            "changed_outside_arc" => "files the job changed were changed again outside Arc",
            "job_interrupted_during_write" => "the job stopped while it was writing a file",
            "snapshot_missing" => "the copy from before the job is missing",
            "workspace_refused" => "the project folder did not accept the change",
            "journal_unreadable" => "the project's journal cannot be read",
            "nothing_to_redo" => "there is no undo to redo",
            "newer_job" => "a job ran after the undo: redoing would erase its work",
            _ => "the journal refused",
        };
        UndoRefused { status: 409, code: reason.to_string(), message: format!("{message}; no file was touched"), paths }
    }

    fn unavailable() -> UndoRefused {
        UndoRefused { status: 503, code: "unavailable".into(), message: "this host does not read job journals".into(), paths: Vec::new() }
    }
}

pub type ProjectFilesFn = Box<dyn Fn(&std::path::Path) -> Result<(Vec<String>, bool), String> + Send + Sync>;

pub type ProjectFolderFn = Box<dyn Fn(&str) -> Option<(String, std::path::PathBuf)> + Send + Sync>;

pub type DownloadModel = Box<dyn Fn(&str) -> Result<Value, (u16, String)> + Send + Sync>;

impl Config {
    /// The defaults for a host listening on `port`: its own page's origins (§2) follow the port, so
    /// an isolated host on another port serves and accepts its own page and refuses 47321's.
    pub fn for_port(port: u16) -> Config {
        Config {
            origins: vec![
                format!("http://127.0.0.1:{port}"),
                format!("http://localhost:{port}"),
                "tauri://localhost".into(),
            ],
            ..Config::default()
        }
    }

    /// The `Host` values of the allowed http origins: the only names under which the session
    /// cookie is honoured and handed out (a DNS-rebinding page has another name).
    pub fn host_names(&self) -> Vec<String> {
        self.origins.iter().filter_map(|o| o.strip_prefix("http://")).map(str::to_ascii_lowercase).collect()
    }
}

impl Default for Config {
    fn default() -> Config {
        Config {
            host_version: env!("CARGO_PKG_VERSION").into(),
            approval_wait: Box::new(|| Duration::from_secs(10 * 60)),
            readiness: Box::new(|| {
                (
                    Ready {
                        host: true,
                        engine: false,
                        models: false,
                    },
                    vec![],
                )
            }),
            models: Box::new(|| ModelList {
                models: vec![],
                default: None,
            }),
            fetch_url: None,
            origins: vec![
                "http://127.0.0.1:47321".into(),
                "http://localhost:47321".into(),
                "tauri://localhost".into(),
            ],
            token_file: None,
            embedder: None,
            retrieval: None,
            reranker: None,
            ui_dir: None,
            ticket_ttl: Duration::from_secs(60),
            download_model: None,
            activity: None,
            shell: None,
            terminal_level: None,
            delegation_reviewers: Box::new(crate::terminal::assignments::installed_reviewers),
            terminal_fence: None,
            project_files: None,
            project_folder: None,
            job_journal: None,
            project_git: None,
            onboarding_marker: None,
            person_memory: None,
            greeter: None,
            speaker: None,
            listener: None,
            voice: None,
            voice_log: None,
            clock: None,
            app_language: None,
            known_model: None,
            open_webui: None,
            tools: None,
        }
    }
}

/// The options a send carried, kept with its assistant message until its turn starts.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct TurnOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_search: Option<bool>,
    /// The tools the send chose (`tools.ids`, 1.53.0); None: those `default_on`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_ids: Option<Vec<String>>,
    /// Explicit action for the initial launch only. Never restore it from an assistant message.
    #[serde(skip)]
    pub project_job: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<Reference>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
}

/// What a runner gets for one turn.
#[derive(Clone, Debug)]
pub struct TurnInput {
    pub conversation: Conversation,
    /// The assistant message to write.
    pub message_id: String,
    /// The visible branch up to the question, oldest first (its last item is the user message).
    pub history: Vec<Message>,
    /// `POST /messages/{id}/continue`: the parts the answer already has; the runner goes on from
    /// its text (what it writes is appended). Empty for a new answer.
    pub answer_so_far: Vec<Part>,
    pub options: TurnOptions,
    pub settings: Settings,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TurnEnd {
    pub status: MessageStatus,
    pub error: Option<String>,
    pub usage: Option<Usage>,
}

impl TurnEnd {
    pub fn complete() -> TurnEnd {
        TurnEnd {
            status: MessageStatus::Complete,
            error: None,
            usage: None,
        }
    }
    pub fn failed(error: impl Into<String>) -> TurnEnd {
        TurnEnd {
            status: MessageStatus::Failed,
            error: Some(error.into()),
            usage: None,
        }
    }
}

pub type TurnFuture = Pin<Box<dyn Future<Output = TurnEnd> + Send>>;

/// Does one turn: writes the answer through the sink and returns how it ended.
pub trait Runner: Send + Sync + 'static {
    fn run(&self, input: TurnInput, sink: TurnSink) -> TurnFuture;
}

struct Active {
    message_id: String,
    stop: watch::Sender<bool>,
    stopping: bool,
    /// Set while the turn's project job runs: a send becomes a correction (§6.1).
    corrections: Option<JobInbox>,
}

struct JobInbox {
    job_id: String,
    sender: mpsc::UnboundedSender<String>,
    /// Index zero is the job card. The next ids are exactly the corrections sent, in order.
    anchors: Vec<String>,
    parent: String,
}

pub struct Inner {
    /// The person's chats, `chat.db` in the store's folder.
    pub disk: Store,
    /// Temporary chats (1.39.0): only in memory, gone when the host stops.
    pub memory: Store,
    pub config: Config,
    runner: Arc<dyn Runner>,
    token: Mutex<String>,
    turns: Mutex<HashMap<String, Active>>,
    waiters: Mutex<HashMap<String, oneshot::Sender<ApprovalAnswer>>>,
    pub(crate) indexer: Mutex<Option<mpsc::UnboundedSender<String>>>,
    /// One-time tickets for the page's session (§2.1): value and when it was made.
    pub(crate) tickets: Mutex<Vec<(String, Instant)>>,
    /// The chat's terminals (§4.3); hung up when the service goes.
    pub(crate) terminals: crate::terminal::Terminals,
    pub(crate) assignments: crate::terminal::assignments::Assignments,
    /// Serialize project selection with explicit external work and project notes.
    pub(crate) project_actions: Mutex<()>,
    /// The skills read from Open WebUI, kept while unchanged there (1.37.0).
    pub(crate) skill_cache: crate::composer::SkillCache,
    /// The import of a 0.5 install's chats (1.51.0, §9): running, or how the last one ended.
    pub(crate) import: Mutex<Option<crate::model::ImportStatus>>,
    /// The person's «max_tokens» written to Open WebUI's chat too (bug 060 A5).
    pub(crate) max_tokens_open_webui: Arc<crate::controls::MaxTokensSync>,
}

#[derive(Clone)]
pub struct ChatService(pub Arc<Inner>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

mod project_memory;
mod coordination;
mod delegated_preview;
mod restart;

pub const RESTARTED: &str = "Earendel restarted while this answer was being written.";

// These are also the visible requests for a one-time automatic continuation.
// Both strings remain valid after switching the app language.
const RESUME_JOB: &str = "Riprendi il lavoro interrotto sul progetto";
const RESUME_JOB_EN: &str = "Resume the interrupted project job";

/// Keep admission and the native runner in agreement about explicit project actions.
pub fn resume_requested(text: &str) -> bool {
    matches!(text.trim(), RESUME_JOB | RESUME_JOB_EN)
}

pub fn paired_assignment(chat: &str, client_message_id: &str) -> bool {
    chat.starts_with("agent_") && client_message_id.starts_with("pair_")
}

/// An explicit project-check send carries its source job and a fresh nonce.
/// The request still goes through a normal project job. Never execute the stored text here.
pub fn check_source(client_message_id: &str) -> Option<&str> {
    let (source, nonce) = client_message_id.strip_prefix("check_")?.split_once('_')?;
    (source.len() == 32 && nonce.len() == 24 && source.bytes().chain(nonce.bytes()).all(|b| b.is_ascii_hexdigit()))
        .then_some(source)
}

const TITLE_CHARS: usize = 80;
pub const STEPS_KEPT: usize = 60;
pub const DIFF_CHARS: usize = 8000;
pub const DIFF_CARDS: usize = 12;
/// How often automatic archiving looks again, besides at start and when the days change.
const ARCHIVE_EVERY: Duration = Duration::from_secs(600);
pub const DIFF_TOTAL: usize = 40000;

/// The memory's refusal of a `memory` card (1.47.1), as the Memoria page's route answers it: its
/// reason as the code (`full`, `too_many_pending` 409; `not_found` 404; `too_long`, `empty` 400).
/// Anything else is a memory that could not be read or written: `storage`.
fn memory_refusal(reason: &str) -> StoreError {
    let message = format!("the memory proposal: {reason}");
    match reason {
        "full" => StoreError::new("full", message),
        "too_many_pending" => StoreError::new("too_many_pending", message),
        "not_found" => StoreError::new("not_found", message),
        "too_long" => StoreError::new("too_long", message),
        "empty" => StoreError::new("empty", message),
        _ => StoreError::new("storage", message),
    }
}
impl ChatService {
    /// Opens the store in `dir` and settles what a previous process left running.
    pub fn open(dir: &std::path::Path, config: Config, runner: Arc<dyn Runner>) -> R<ChatService> {
        let disk = Store::open(dir)?;
        // A temporary chat's attachment bytes: beside the store's folder, never inside it, emptied
        // at each start (what a previous process left is gone with its chats).
        let scratch = temporary_files(dir);
        let _ = std::fs::remove_dir_all(&scratch);
        let memory = Store::open_memory(scratch)?;
        let token = crate::token::load_or_create(config.token_file.as_deref())?;
        let service = ChatService(Arc::new(Inner {
            disk,
            memory,
            config,
            runner,
            token: Mutex::new(token),
            turns: Mutex::new(HashMap::new()),
            waiters: Mutex::new(HashMap::new()),
            indexer: Mutex::new(None),
            tickets: Mutex::new(Vec::new()),
            terminals: Default::default(),
            assignments: Default::default(),
            project_actions: Mutex::new(()),
            skill_cache: Default::default(),
            import: Mutex::new(None),
            max_tokens_open_webui: Default::default(),
        }));
        service.recover()?;
        let _ = service.archive_idle();
        // Check the final archive state before any authorized handoff.
        service.recover_assignments()?;
        service.archive_every(ARCHIVE_EVERY);
        Ok(service)
    }

    /// Memoria is off for one of these chat ids by the Open WebUI chat's marker.
    pub(crate) fn chat_memory_off(&self, chats: &[&str]) -> bool {
        self.0.config.person_memory.as_ref().is_some_and(|m| m.chat_off(chats))
    }

    /// Automatic archiving (gap B.6), as today's app does at each refresh of its sidebar
    /// (ArcSettings.swift `SessionSettings.toArchive`): with `EarendelAutoArchiveDays` chosen, every
    /// chat untouched for that many days goes to the archive, except a pinned one, one with a turn
    /// running (an answer or a question waiting), one with a job running or a card waiting, and one
    /// read since the last sweep (`ARCHIVE_EVERY`: the window on a chat marks it read on open and on
    /// focus). Returns the archived ids; each
    /// change goes out as `conversation.updated`.
    pub fn archive_idle(&self) -> R<Vec<String>> {
        let days = self.preferences()?.auto_archive_days;
        if days <= 0 {
            return Ok(Vec::new());
        }
        let now = self.0.config.clock.as_ref().map_or_else(store::now_ms, |clock| clock());
        let limit = now - days * 86_400_000;
        let looked = now - ARCHIVE_EVERY.as_millis() as i64;
        let candidates: Vec<String> = self.0.disk.read(|c| {
            let mut q = c.prepare(
                "SELECT id FROM conversations c WHERE archived = 0 AND pinned = 0 AND updated_at > 0 AND updated_at < ?1 \
                 AND (last_read_at IS NULL OR last_read_at < ?2) \
                 AND NOT EXISTS (SELECT 1 FROM jobs j WHERE j.conversation_id = c.id AND j.status IN ('running', 'stopping')) \
                 AND NOT EXISTS (SELECT 1 FROM approvals a WHERE a.conversation_id = c.id AND a.status = 'pending')",
            )?;
            let ids = q.query_map(rusqlite::params![limit, looked], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
            Ok(ids)
        })?;
        let running = self.running();
        let mut archived = Vec::new();
        for id in candidates.into_iter().filter(|id| !running.contains(id)) {
            self.patch_conversation(&id, PatchConversation { archived: Some(true), ..PatchConversation::default() })?;
            archived.push(id);
        }
        Ok(archived)
    }

    /// Archives every `every` while this service lives, without a window open (a thread of its own,
    /// so no runtime is needed).
    fn archive_every(&self, every: Duration) {
        let service = Arc::downgrade(&self.0);
        let _ = std::thread::Builder::new().name("chat-archive".into()).spawn(move || loop {
            std::thread::sleep(every);
            let Some(inner) = service.upgrade() else { return };
            let _ = ChatService(inner).archive_idle();
        });
    }

    /// The person's chats' store (`chat.db`): settings, the list, folders, search.
    pub fn store(&self) -> &Store {
        &self.0.disk
    }

    /// Both stores, the person's first: what reads every chat that works now (the status bar, the
    /// engine's users, the routines) reads temporary chats too.
    pub fn stores(&self) -> [&Store; 2] {
        [&self.0.disk, &self.0.memory]
    }

    /// The person's Documents settings now (Open WebUI's defaults when the host lends none).
    pub fn retrieval(&self) -> crate::documents::Retrieval {
        self.0.config.retrieval.as_ref().map_or_else(Default::default, |r| r())
    }

    /// The store a conversation lives in: a temporary chat's is in memory (1.39.0).
    pub fn store_of(&self, conversation_id: &str) -> &Store {
        if is_temporary(conversation_id) {
            &self.0.memory
        } else {
            &self.0.disk
        }
    }

    /// The store that has this message (a temporary chat's are in memory).
    pub fn store_of_message(&self, message_id: &str) -> &Store {
        let held = self.0.memory.read(|c| {
            Ok(c.query_row("SELECT 1 FROM messages WHERE id = ?1", [message_id], |_| Ok(())).optional()?.is_some())
        });
        if matches!(held, Ok(true)) {
            &self.0.memory
        } else {
            &self.0.disk
        }
    }

    /// The store that has this row of `table` (`approvals`, `attachments`, `jobs`) by id.
    pub fn store_of_row(&self, table: &str, id: &str) -> &Store {
        let sql = format!("SELECT 1 FROM {table} WHERE id = ?1");
        let held = self.0.memory.read(|c| Ok(c.query_row(&sql, [id], |_| Ok(())).optional()?.is_some()));
        if matches!(held, Ok(true)) {
            &self.0.memory
        } else {
            &self.0.disk
        }
    }

    pub fn token(&self) -> String {
        lock(&self.0.token).clone()
    }

    pub fn rotate_token(&self) -> R<String> {
        let token = crate::token::rotate(self.0.config.token_file.as_deref())?;
        *lock(&self.0.token) = token.clone();
        Ok(token)
    }

    /// Turns, jobs and cards left open by a process that ended: failed, failed, withdrawn.
    fn recover(&self) -> R<()> {
        let store = &self.0.disk;
        store.write(|tx| {
            let open: Vec<(String, String, String)> = {
                let mut stmt = tx.tx.prepare("SELECT id, conversation_id, status FROM messages WHERE status IN ('running', 'queued')")?;
                let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                rows.collect::<Result<_, _>>()?
            };
            let now = store::now_ms();
            for (id, conversation, status) in open {
                let mut m = store::get_message(&tx.tx, &id)?;
                m.status = MessageStatus::Failed;
                m.error = Some(RESTARTED.into());
                m.updated_at = now;
                close_tool_calls(&mut m, now);
                store::save_message(&tx.tx, &m)?;
                store::index_message(&tx.tx, &m)?;
                tx.emit(Some(&conversation), EventBody::MessageUpdated(m.clone()));
                if status == "running" {
                    tx.emit(Some(&conversation), EventBody::TurnFinished(finished(&m)));
                }
            }
            for mut job in store::jobs_where(&tx.tx, None, true)? {
                if job.status != JobStatus::Running || !store::approvals_where(&tx.tx, Some(&job.conversation_id), true)?.is_empty() {
                    restart::remove(&tx.tx, &job.id)?;
                }
                job.status = JobStatus::Failed;
                job.error = Some(RESTARTED.into());
                job.finished_at = Some(now);
                store::save_job(&tx.tx, &job)?;
                let conversation = job.conversation_id.clone();
                tx.emit(Some(&conversation), EventBody::JobFinished(job));
            }
            for mut a in store::approvals_where(&tx.tx, None, true)? {
                a.status = ApprovalStatus::Withdrawn;
                store::save_approval(&tx.tx, &a, None)?;
                let conversation = a.conversation_id.clone();
                tx.emit(conversation.as_deref(), EventBody::ApprovalResolved(a));
            }
            Ok(())
        })
    }

    // --------------------------------------------------------------------------------------------
    // Conversations

    /// `400 invalid` for a model id the host does not serve ([`Config::known_model`]) and that is not
    /// one of the person's Workspace models on one it serves (1.37.0). While Open WebUI cannot be
    /// asked, such an id is taken: the turn says why it cannot run.
    fn check_model(&self, model: Option<&str>) -> R<()> {
        match (model.filter(|m| !m.is_empty()), &self.0.config.known_model) {
            (Some(m), Some(known)) if !known(m) => {
                let workspace = match &self.0.config.open_webui {
                    Some(webui) => crate::composer::is_workspace_model(webui.as_ref(), m, &|b| known(b)).unwrap_or(true),
                    None => false,
                };
                if workspace {
                    Ok(())
                } else {
                    Err(StoreError::invalid(format!("unknown model: {m} (GET /models lists the models)")))
                }
            }
            _ => Ok(()),
        }
    }

    /// `400 invalid` for a tool id `GET /tools` does not list (1.53.0); a host that lends no list takes any.
    fn check_tools(&self, tools: Option<&ToolChoice>) -> R<()> {
        let (Some(ids), Some(list)) = (tools.and_then(|t| t.ids.as_ref()), &self.0.config.tools) else { return Ok(()) };
        let known = list();
        match ids.iter().find(|id| !known.iter().any(|t| &t.id == *id)) {
            Some(id) => Err(StoreError::invalid(format!("unknown tool: {id} (GET /tools lists the tools)"))),
            None => Ok(()),
        }
    }

    /// `GET /tools` (1.53.0).
    pub fn tools(&self) -> crate::model::ToolList {
        crate::model::ToolList { tools: self.0.config.tools.as_ref().map(|list| list()).unwrap_or_default() }
    }

    /// `GET /models`: the host's, then the person's Workspace models while Open WebUI answers.
    pub fn models(&self) -> crate::model::ModelList {
        let mut list = (self.0.config.models)();
        if let Some(webui) = &self.0.config.open_webui {
            if let Ok(more) = crate::composer::workspace_models(webui.as_ref(), &mut list.models, &self.0.skill_cache) {
                list.models.extend(more);
            }
        }
        list
    }

    pub fn create_conversation(&self, cmd: CreateConversation) -> R<(u16, Conversation)> {
        self.check_model(cmd.model.as_deref())?;
        let temporary = cmd.temporary == Some(true);
        if temporary && cmd.folder_id.is_some() {
            return Err(StoreError::invalid("a temporary chat is not saved: it has no folder"));
        }
        let id = match &cmd.id {
            Some(id) if temporary => match id.strip_prefix(TEMPORARY) {
                Some(rest) if store::valid_id(rest) => id.clone(),
                _ => return Err(StoreError::invalid("a temporary chat's id is temporary: and 1-64 characters of A-Z a-z 0-9 _ -")),
            },
            Some(id) if !store::valid_id(id) => {
                return Err(StoreError::invalid(
                    "id must be 1-64 characters of A-Z a-z 0-9 _ -",
                ))
            }
            Some(id) => id.clone(),
            None if temporary => format!("{TEMPORARY}{}", store::new_id()),
            None => store::new_id(),
        };
        let store = self.store_of(&id);
        let status = store.write(|tx| {
            if let Some(folder) = &cmd.folder_id {
                folder_exists(&tx.tx, folder)?;
            }
            if let Ok(existing) = store::get_conversation(&tx.tx, &id) {
                let same = cmd.title.as_ref().is_none_or(|t| *t == existing.title)
                    && cmd.project == existing.project
                    && cmd.model == existing.model
                    && cmd.reasoning == existing.reasoning
                    && cmd.folder_id == existing.folder_id;
                return if same {
                    Ok(200)
                } else {
                    Err(StoreError::new(
                        "id_reused",
                        "a conversation with this id exists with other fields",
                    ))
                };
            }
            let now = store::now_ms();
            let conv = Conversation {
                id: id.clone(),
                title: cmd.title.clone().unwrap_or_default(),
                created_at: now,
                updated_at: now,
                pinned: false,
                archived: false,
                folder_id: cmd.folder_id.clone(),
                project: cmd.project.clone(),
                model: cmd.model.clone(),
                reasoning: cmd.reasoning.clone(),
                current_message_id: None,
                last_read_at: None,
                personal_memory: true,
                system_prompt: None,
                params: Default::default(),
                variables: Default::default(),
                imported_from: None,
                seq: 0,
                temporary,
            };
            store::insert_conversation(&tx.tx, &conv, None)?;
            // The app stream lists it; the conversation's own stream starts with its first change.
            // A temporary chat is in no list.
            if !temporary {
                tx.emit_app(Some(&id), EventBody::ConversationCreated(conv));
            }
            Ok(201)
        })?;
        Ok((status, store.read(|c| store::get_conversation(c, &id))?))
    }

    pub fn list_conversations(
        &self,
        archived: Option<bool>,
        pinned: Option<bool>,
        folder: Option<&str>,
        q: Option<&str>,
        limit: i64,
        before: Option<i64>,
    ) -> R<ConversationList> {
        let limit = limit.clamp(1, 500);
        self.0.disk.read(|c| {
            let mut sql = format!(
                "SELECT {} FROM conversations WHERE archived = ?1",
                store::CONVERSATION_COLUMNS
            );
            let mut args: Vec<rusqlite::types::Value> =
                vec![(archived.unwrap_or(false) as i64).into()];
            if let Some(p) = pinned {
                args.push((p as i64).into());
                sql.push_str(&format!(" AND pinned = ?{}", args.len()));
            }
            if let Some(f) = folder {
                if f.is_empty() {
                    sql.push_str(" AND folder_id IS NULL");
                } else {
                    args.push(f.to_string().into());
                    sql.push_str(&format!(" AND folder_id = ?{}", args.len()));
                }
            }
            if let Some(q) = q.filter(|q| !q.trim().is_empty()) {
                args.push(
                    format!(
                        "%{}%",
                        q.trim()
                            .replace('\\', "\\\\")
                            .replace('%', "\\%")
                            .replace('_', "\\_")
                    )
                    .into(),
                );
                sql.push_str(&format!(" AND title LIKE ?{} ESCAPE '\\'", args.len()));
            }
            if let Some(b) = before {
                args.push(b.into());
                sql.push_str(&format!(" AND updated_at < ?{}", args.len()));
            }
            args.push((limit + 1).into());
            sql.push_str(&format!(
                " ORDER BY updated_at DESC, id LIMIT ?{}",
                args.len()
            ));
            let mut stmt = c.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(args), |r| {
                store::conversation_row(c, r)
            })?;
            let mut conversations: Vec<Conversation> = rows.collect::<Result<_, _>>()?;
            let next = if conversations.len() as i64 > limit {
                conversations.truncate(limit as usize);
                conversations.last().map(|c| c.updated_at)
            } else {
                None
            };
            Ok(ConversationList {
                conversations,
                next,
            })
        })
    }

    pub fn snapshot(&self, id: &str) -> R<Snapshot> {
        let store = &*self.store_of(id);
        store.read(|c| {
            let conversation = store::get_conversation(c, id)?;
            Ok(Snapshot {
                seq: conversation.seq,
                messages: store.messages_now(c, id)?,
                jobs: store::jobs_where(c, Some(id), false)?,
                approvals: store::approvals_where(c, Some(id), true)?,
                conversation,
            })
        })
    }

    pub fn patch_conversation(&self, id: &str, cmd: PatchConversation) -> R<Conversation> {
        self.check_model(cmd.model.as_ref().and_then(|m| m.as_deref()))?;
        let store = &*self.store_of(id);
        let temporary = is_temporary(id);
        let _scope = cmd.project.as_ref().map(|_| lock(&self.0.project_actions));
        let mut changed_project = false;
        if temporary && (cmd.archived.is_some() || cmd.pinned.is_some() || cmd.folder_id.is_some()) {
            return Err(StoreError::invalid("a temporary chat is not saved: it cannot be archived, pinned or put in a folder"));
        }
        // A temporary chat's switch stays on the chat, in memory: no marker names it on disk.
        if let (Some(on), Some(memory), false) = (cmd.personal_memory, &self.0.config.person_memory, temporary) {
            // The Open WebUI chat's marker first, on this id and the imported chat's old one: a
            // failure changes nothing.
            let conv = store.read(|c| store::get_conversation(c, id))?;
            let old = conv.imported_from.as_ref().map(|i| i.id.as_str());
            let ids: Vec<&str> = [Some(id), old].into_iter().flatten().collect();
            memory.set_chat(&ids, on).map_err(|e| StoreError::new("storage", format!("the chat's Memoria switch: {e}")))?;
        }
        store.write(|tx| {
            let mut conv = store::get_conversation(&tx.tx, id)?;
            // As today's Open WebUI chat: archiving and moving to a folder touch the chat
            // (`updated_at`: the list's order, the unread mark, the idle days before the automatic
            // archive) and mark it read at that time, so neither makes it look new; archiving takes
            // it out of its folder; a move unpins it, and into a folder takes it out of the archive. A
            // branch switch touches it without marking it read. Nothing else touches it: pinning (a
            // pinned or unpinned chat keeps its place, 6c's rc.1 row 1.15; Open WebUI moved it to the
            // top as «now»), the title, model, reasoning, project, Memoria switch, Controls, the
            // reading. A field the patch gives wins over another field's side effect.
            let (mut touch, mut read) = (false, false);
            if let Some(t) = cmd.title {
                // Even re-entering the visible title is an explicit choice.
                if let Some(current) = &conv.current_message_id {
                    take_title_permission(&tx.tx, current)?;
                }
                conv.title = t;
            }
            if let Some(f) = cmd.folder_id.clone() {
                if let Some(f) = &f {
                    folder_exists(&tx.tx, f)?;
                }
                if f != conv.folder_id {
                    (touch, read) = (true, true);
                    conv.pinned = false;
                    if f.is_some() {
                        conv.archived = false;
                    }
                }
                conv.folder_id = f;
            }
            if let Some(a) = cmd.archived {
                if a != conv.archived {
                    (touch, read) = (true, true);
                    if cmd.folder_id.is_none() {
                        conv.folder_id = None;
                    }
                }
                conv.archived = a;
            }
            if let Some(p) = cmd.pinned {
                conv.pinned = p;
            }
            if let Some(p) = cmd.project {
                changed_project = conv.project != p;
                conv.project = p;
            }
            if let Some(m) = cmd.model {
                conv.model = m;
            }
            if let Some(r) = cmd.reasoning {
                conv.reasoning = r;
            }
            if let Some(m) = cmd.current_message_id {
                let message = store::get_message(&tx.tx, &m)?;
                if message.conversation_id != id {
                    return Err(StoreError::invalid(
                        "current_message_id is not a message of this conversation",
                    ));
                }
                touch |= conv.current_message_id.as_deref() != Some(m.as_str());
                conv.current_message_id = Some(m);
            }
            if let Some(r) = cmd.last_read_at {
                conv.last_read_at = Some(r);
            }
            if let Some(on) = cmd.personal_memory {
                conv.personal_memory = on;
            }
            if let Some(prompt) = cmd.system_prompt {
                conv.system_prompt = prompt.filter(|p| !p.trim().is_empty());
            }
            if let Some(params) = cmd.params {
                conv.params = params;
            }
            // Saved as given and without touching the chat, as today's `update_chat_variables_by_id`.
            if let Some(variables) = cmd.variables {
                conv.variables = variables;
            }
            if touch {
                conv.updated_at = conv.updated_at.max(store::now_ms());
            }
            if read {
                conv.last_read_at = Some(conv.last_read_at.unwrap_or(0).max(conv.updated_at));
            }
            store::save_conversation(&tx.tx, &conv)?;
            tx.emit(Some(id), EventBody::ConversationUpdated(conv));
            Ok(())
        })?;
        if changed_project {
            self.cancel_assignments(id);
        }
        store.read(|c| store::get_conversation(c, id))
    }

    pub fn delete_conversation(&self, id: &str) -> R<()> {
        let _scope = lock(&self.0.project_actions);
        let store = &*self.store_of(id);
        store.read(|c| store::get_conversation(c, id))?;
        if let Some(active) = lock(&self.0.turns).get_mut(id) {
            active.stopping = true;
            let _ = active.stop.send(true);
        }
        let orphans = store.write(|tx| {
            let t = &tx.tx;
            let shas: Vec<String> = {
                let mut stmt = t.prepare(
                    "SELECT DISTINCT sha256 FROM attachments WHERE conversation_id = ?1",
                )?;
                let rows = stmt.query_map([id], |r| r.get(0))?;
                rows.collect::<Result<_, _>>()?
            };
            crate::documents::delete_passages(
                t,
                "attachment_id IN (SELECT id FROM attachments WHERE conversation_id = ?1)",
                id,
            )?;
            store.live().retain(|_, m| m.conversation_id != id);
            t.execute("DELETE FROM attachments WHERE conversation_id = ?1", [id])?;
            t.execute("DELETE FROM message_text WHERE conversation_id = ?1", [id])?;
            t.execute("DELETE FROM messages WHERE conversation_id = ?1", [id])?;
            t.execute("DELETE FROM jobs WHERE conversation_id = ?1", [id])?;
            t.execute("DELETE FROM approvals WHERE conversation_id = ?1", [id])?;
            t.execute("DELETE FROM events WHERE stream = ?1", [id])?;
            t.execute("DELETE FROM streams WHERE stream = ?1", [id])?;
            t.execute("DELETE FROM conversations WHERE id = ?1", [id])?;
            let mut orphans = Vec::new();
            for sha in shas {
                let used: i64 = t.query_row(
                    "SELECT COUNT(*) FROM attachments WHERE sha256 = ?1",
                    [&sha],
                    |r| r.get(0),
                )?;
                if used == 0 {
                    orphans.push(sha);
                }
            }
            tx.emit_app(
                Some(id),
                EventBody::ConversationDeleted(Removed { id: id.to_string() }),
            );
            Ok(orphans)
        })?;
        self.cancel_assignments(id);
        for sha in orphans {
            let _ = std::fs::remove_file(store.bytes_path(&sha));
        }
        Ok(())
    }

    // --------------------------------------------------------------------------------------------
    // Sends, edits, regenerations

    /// An earlier command with this key, in the store of the chat it acted on.
    fn replay(&self, store: &Store, key: &str, raw: &[u8]) -> R<Option<Value>> {
        match store.read(|c| store::replay(c, key, raw))? {
            Replay::New => Ok(None),
            Replay::Same(v) => Ok(Some(v)),
            Replay::Conflict => Err(StoreError::new(
                "id_reused",
                "this id was used with another body",
            )),
        }
    }

    /// `POST /conversations/{id}/messages`. Returns (status, body).
    pub fn send(&self, conversation_id: &str, cmd: SendMessage, raw: &[u8]) -> R<(u16, Value)> {
        self.send_inner(conversation_id, cmd, raw, None)
    }

    fn send_inner(&self, conversation_id: &str, cmd: SendMessage, raw: &[u8], restart: Option<&str>) -> R<(u16, Value)> {
        self.check_model(cmd.model.as_deref())?;
        self.check_tools(cmd.tools.as_ref())?;
        let skills = skill_ids(&cmd.skills)?;
        if !store::valid_id(&cmd.client_message_id) {
            return Err(StoreError::invalid(
                "client_message_id must be 1-64 characters of A-Z a-z 0-9 _ -",
            ));
        }
        cites_no_temporary(conversation_id, &cmd.references)?;
        let key = format!("send:{conversation_id}:{}", cmd.client_message_id);
        let mut turns = lock(&self.0.turns);
        if let Some(v) = self.replay(self.store_of(conversation_id), &key, raw)? {
            return Ok((200, v));
        }
        // A second window can start work after the card or queue read its snapshot.
        // Never feed an explicit action to a running job as a correction.
        let assignment = paired_assignment(conversation_id, &cmd.client_message_id);
        let resume = !assignment && resume_requested(&cmd.text);
        let check = check_source(&cmd.client_message_id).map(str::to_owned);
        let project_job = restart.is_none() && cmd.tools.as_ref().is_some_and(|t| t.project_job == Some(true));
        if project_job {
            if is_temporary(conversation_id) {
                return Err(StoreError::invalid("a project job requires a saved chat"));
            }
            if cmd.text.trim().is_empty() {
                return Err(StoreError::invalid("a project job needs a request"));
            }
            if assignment || resume || check.is_some() {
                return Err(StoreError::invalid("choose only one project action"));
            }
        }
        if (assignment || resume || check.is_some() || project_job) && turns.contains_key(conversation_id) {
            return Err(StoreError::new("busy", "A turn is already running in this chat."));
        }
        let options = TurnOptions {
            model: cmd.model.clone(),
            reasoning: cmd.reasoning.clone(),
            web_search: cmd.tools.as_ref().and_then(|t| t.web_search),
            tool_ids: cmd.tools.as_ref().and_then(|t| t.ids.clone()),
            project_job,
            references: cmd.references.clone(),
            client_id: cmd.client_id.clone(),
        };
        // A send while the turn's project job runs is a correction for the job (§6.1).
        let correction = turns
            .get_mut(conversation_id)
            .filter(|a| !a.stopping)
            .and_then(|a| a.corrections.as_mut());
        if let Some(inbox) = correction {
            let store = self.store_of(conversation_id);
            let (value, anchor) = store.write(|tx| {
                let mut conv = store::get_conversation(&tx.tx, conversation_id)?;
                let attachments =
                    self.claim_attachments(&tx.tx, conversation_id, &cmd.attachments)?;
                let now = store::now_ms();
                let user = user_message(
                    conversation_id,
                    // Consecutive follow-ups stay on one visible branch.
                    Some(inbox.parent.clone()),
                    &cmd.text,
                    attachments,
                    &cmd.client_message_id,
                    now,
                    cmd.references.clone(),
                    skills.clone(),
                );
                store::insert_message(&tx.tx, &user)?;
                self.link_attachments(&tx.tx, &user)?;
                let assistant = store.message_now(&tx.tx, &inbox.anchors[0])?;
                conv.current_message_id = Some(user.id.clone());
                conv.updated_at = now;
                store::save_conversation(&tx.tx, &conv)?;
                tx.emit(
                    Some(conversation_id),
                    EventBody::MessageCreated(user.clone()),
                );
                tx.emit(
                    Some(conversation_id),
                    EventBody::JobCorrectionReceived(JobCorrection {
                        job_id: inbox.job_id.clone(),
                        message_id: user.id.clone(),
                    }),
                );
                tx.emit(Some(conversation_id), EventBody::ConversationUpdated(conv));
                let anchor = user.id.clone();
                let value = serde_json::to_value(SendResult {
                    user: Some(user),
                    assistant,
                })?;
                store::remember(&tx.tx, &key, raw, &value)?;
                Ok((value, anchor))
            })?;
            inbox.parent = anchor.clone();
            // The actor ignores empty text, including an attachment-only follow-up.
            if !cmd.text.trim().is_empty() {
                inbox.anchors.push(anchor);
            }
            let _ = inbox.sender.send(cmd.text.clone());
            return Ok((202, value));
        }
        let text = cmd.text.clone();
        let parent = cmd.parent_id.clone();
        let attachment_ids = cmd.attachments.clone();
        let client_message_id = cmd.client_message_id.clone();
        let references = cmd.references.clone();
        self.enqueue(
            &mut turns,
            conversation_id,
            &key,
            raw,
            options,
            move |svc, tx, conv, now| {
                if let Some(job) = restart {
                    svc.consume_restart(&tx.tx, job, conv, parent.as_ref(), cmd.model.as_deref())?;
                }
                // Check the saved destination in the same transaction that inserts the turn.
                if let Some(source) = check {
                    let origin = store::get_job(&tx.tx, &source)?;
                    let matches = conv.project.as_deref().is_some_and(|id| {
                        if id.contains("/.worktrees/") {
                            origin.project_dir.ends_with(&format!("/{id}"))
                        } else {
                            store::project_id_of_dir(&origin.project_dir).as_deref() == Some(id)
                                && !origin.project_dir.contains("/.worktrees/")
                        }
                    });
                    if !matches || conv.archived || conv.temporary || parent != conv.current_message_id {
                        return Err(StoreError::new("busy", "Review the project check again in the current chat."));
                    }
                }
                if assignment && (parent.is_some() || conv.archived || conv.current_message_id.is_some()
                    || tx.tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM messages WHERE conversation_id=?1)",
                        [conversation_id], |r| r.get::<_, bool>(0),
                    )?)
                {
                    return Err(StoreError::new("busy", "This assignment needs an empty chat."));
                }
                if resume && (parent.is_none() || parent != conv.current_message_id
                    || tx.tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM messages WHERE conversation_id=?1 AND parent_id=?2)",
                        rusqlite::params![conversation_id, parent], |r| r.get::<_, bool>(0),
                    )?)
                {
                    return Err(StoreError::new("busy", "The interrupted answer is no longer the current leaf."));
                }
                let parent = match parent {
                    Some(p) => {
                        let m = store::get_message(&tx.tx, &p)?;
                        if m.conversation_id != conv.id {
                            return Err(StoreError::invalid(
                                "parent_id is not a message of this conversation",
                            ));
                        }
                        Some(p)
                    }
                    None => conv.current_message_id.clone(),
                };
                let attachments = svc.claim_attachments(&tx.tx, &conv.id, &attachment_ids)?;
                Ok((
                    Some(user_message(
                        &conv.id,
                        parent,
                        &text,
                        attachments,
                        &client_message_id,
                        now,
                        references,
                        skills,
                    )),
                    None,
                ))
            },
        )
    }

    /// `POST /messages/{id}/edit`: a sibling of the user message `id` and its answer.
    pub fn edit(&self, message_id: &str, cmd: EditMessage, raw: &[u8]) -> R<(u16, Value)> {
        self.check_model(cmd.model.as_deref())?;
        self.check_tools(cmd.tools.as_ref())?;
        let skills = skill_ids(&cmd.skills)?;
        if !store::valid_id(&cmd.client_message_id) {
            return Err(StoreError::invalid(
                "client_message_id must be 1-64 characters of A-Z a-z 0-9 _ -",
            ));
        }
        let store = self.store_of_message(message_id);
        let original = store.read(|c| store::get_message(c, message_id))?;
        if original.role != Role::User {
            return Err(StoreError::invalid(
                "only a question can be edited; regenerate an answer instead",
            ));
        }
        cites_no_temporary(&original.conversation_id, &cmd.references)?;
        let key = format!("edit:{message_id}:{}", cmd.client_message_id);
        let mut turns = lock(&self.0.turns);
        if let Some(v) = self.replay(store, &key, raw)? {
            return Ok((200, v));
        }
        let options = TurnOptions {
            model: cmd.model.clone(),
            reasoning: cmd.reasoning.clone(),
            web_search: cmd.tools.as_ref().and_then(|t| t.web_search),
            tool_ids: cmd.tools.as_ref().and_then(|t| t.ids.clone()),
            project_job: false,
            references: cmd.references.clone(),
            client_id: cmd.client_id.clone(),
        };
        let conversation_id = original.conversation_id.clone();
        self.enqueue(
            &mut turns,
            &conversation_id,
            &key,
            raw,
            options,
            move |svc, tx, conv, now| {
                let attachments = svc.claim_attachments(&tx.tx, &conv.id, &cmd.attachments)?;
                Ok((
                    Some(user_message(
                        &conv.id,
                        original.parent_id.clone(),
                        &cmd.text,
                        attachments,
                        &cmd.client_message_id,
                        now,
                        cmd.references.clone(),
                        skills,
                    )),
                    None,
                ))
            },
        )
    }

    /// `POST /messages/{id}/regenerate`: a sibling of the assistant message `id`.
    pub fn regenerate(&self, message_id: &str, cmd: Regenerate, raw: &[u8]) -> R<(u16, Value)> {
        self.check_model(cmd.model.as_deref())?;
        self.check_tools(cmd.tools.as_ref())?;
        if !store::valid_id(&cmd.client_message_id) {
            return Err(StoreError::invalid(
                "client_message_id must be 1-64 characters of A-Z a-z 0-9 _ -",
            ));
        }
        let store = self.store_of_message(message_id);
        let original = store.read(|c| store::get_message(c, message_id))?;
        if original.role != Role::Assistant {
            return Err(StoreError::invalid(
                "only an answer can be regenerated; edit a question instead",
            ));
        }
        let key = format!("regenerate:{message_id}:{}", cmd.client_message_id);
        let mut turns = lock(&self.0.turns);
        if let Some(v) = self.replay(store, &key, raw)? {
            return Ok((200, v));
        }
        let options = TurnOptions {
            model: cmd.model.clone(),
            reasoning: cmd.reasoning.clone(),
            web_search: cmd.tools.as_ref().and_then(|t| t.web_search),
            tool_ids: cmd.tools.as_ref().and_then(|t| t.ids.clone()),
            client_id: cmd.client_id.clone(),
            ..TurnOptions::default()
        };
        let conversation_id = original.conversation_id.clone();
        let client_message_id = cmd.client_message_id.clone();
        self.enqueue(
            &mut turns,
            &conversation_id,
            &key,
            raw,
            options,
            move |_, _, _, _| Ok((None, Some((original.parent_id.clone(), client_message_id)))),
        )
    }

    /// `POST /messages/{id}/continue` (1.14.0): the ended answer `id` goes on in place, the last
    /// of its branch and with text to go on from; it waits as `queued` while another turn runs.
    pub fn continue_answer(&self, message_id: &str, cmd: ContinueAnswer) -> R<SendResult> {
        self.check_model(cmd.model.as_deref())?;
        self.check_tools(cmd.tools.as_ref())?;
        let store = self.store_of_message(message_id);
        let mut turns = lock(&self.0.turns);
        let (conversation_id, assistant) = store.write(|tx| {
            let mut m = store.message_now(&tx.tx, message_id)?;
            if m.role != Role::Assistant {
                return Err(StoreError::invalid("only an answer can be continued"));
            }
            if matches!(m.status, MessageStatus::Running | MessageStatus::Queued) {
                return Err(busy("the answer is still being written"));
            }
            let children: i64 = tx.tx.query_row("SELECT COUNT(*) FROM messages WHERE parent_id = ?1", [message_id], |r| r.get(0))?;
            if children > 0 {
                return Err(StoreError::invalid("only the last answer of a branch can be continued"));
            }
            if !m.parts.iter().any(|p| matches!(p, Part::Text { text } if !text.trim().is_empty())) {
                return Err(StoreError::invalid("the answer has no text to go on from; regenerate it instead"));
            }
            let idle = !turns.contains_key(&m.conversation_id);
            let mut options: TurnOptions = store::message_extra(&tx.tx, message_id)?.map(serde_json::from_value).transpose()?.unwrap_or_default();
            if cmd.model.is_some() {
                options.model = cmd.model.clone();
                m.model = cmd.model.clone();
            }
            if cmd.reasoning.is_some() {
                options.reasoning = cmd.reasoning.clone();
            }
            // Each field given replaces the answer's; one left out or null keeps it.
            if let Some(tools) = &cmd.tools {
                if tools.web_search.is_some() {
                    options.web_search = tools.web_search;
                }
                if tools.ids.is_some() {
                    options.tool_ids = tools.ids.clone();
                }
            }
            options.client_id = cmd.client_id.clone();
            store::set_message_extra(&tx.tx, message_id, &serde_json::to_value(&options)?)?;
            let now = store::now_ms();
            m.status = if idle { MessageStatus::Running } else { MessageStatus::Queued };
            m.error = None;
            m.updated_at = now;
            store::save_message(&tx.tx, &m)?;
            let mut conv = store::get_conversation(&tx.tx, &m.conversation_id)?;
            conv.current_message_id = Some(m.id.clone());
            conv.updated_at = now;
            store::save_conversation(&tx.tx, &conv)?;
            let id = m.conversation_id.clone();
            tx.emit(Some(&id), EventBody::MessageUpdated(m.clone()));
            tx.emit(Some(&id), EventBody::ConversationUpdated(conv));
            if idle {
                tx.emit(Some(&id), EventBody::TurnStarted(TurnStarted { message_id: m.id.clone(), model: m.model.clone(), path: None }));
                store.live().insert(m.id.clone(), m.clone());
            }
            Ok((id, m))
        })?;
        if assistant.status == MessageStatus::Running {
            self.launch(&mut turns, &conversation_id, message_id, false);
        }
        Ok(SendResult { user: None, assistant })
    }

    /// `PATCH /messages/{id}` on an answer (1.14.0): the person's own words become a sibling of
    /// `id`, complete at once (no turn runs); the original stays. Text only: the original's steps,
    /// files and cards are not carried over.
    pub fn edit_answer(&self, message_id: &str, cmd: EditAnswer, raw: &[u8]) -> R<(u16, Value)> {
        if !store::valid_id(&cmd.client_message_id) {
            return Err(StoreError::invalid("client_message_id must be 1-64 characters of A-Z a-z 0-9 _ -"));
        }
        let text = cmd.text.trim();
        if text.is_empty() {
            return Err(StoreError::invalid("the answer's text is empty"));
        }
        let store = self.store_of_message(message_id);
        let original = store.read(|c| store.message_now(c, message_id))?;
        if original.role != Role::Assistant {
            return Err(StoreError::invalid("only an answer is edited here; a question is edited with POST /messages/{id}/edit"));
        }
        let key = format!("edit-answer:{message_id}:{}", cmd.client_message_id);
        let _turns = lock(&self.0.turns);
        if let Some(v) = self.replay(store, &key, raw)? {
            return Ok((200, v));
        }
        let value = store.write(|tx| {
            let original = store.message_now(&tx.tx, message_id)?;
            if matches!(original.status, MessageStatus::Running | MessageStatus::Queued) {
                return Err(busy("the answer is still being written"));
            }
            let mut conv = store::get_conversation(&tx.tx, &original.conversation_id)?;
            let now = store::now_ms();
            let m = Message {
                id: store::new_id(),
                conversation_id: conv.id.clone(),
                parent_id: original.parent_id.clone(),
                role: Role::Assistant,
                status: MessageStatus::Complete,
                created_at: now,
                updated_at: now,
                model: original.model.clone(),
                parts: vec![Part::Text { text: text.to_string() }],
                attachments: vec![],
                usage: None,
                error: None,
                client_message_id: Some(cmd.client_message_id.clone()),
                feedback: None,
                reasoning: None,
                references: vec![],
                skills: vec![],
            };
            store::insert_message(&tx.tx, &m)?;
            if let Some(extra) = store::message_extra(&tx.tx, message_id)? {
                store::set_message_extra(&tx.tx, &m.id, &extra)?;
            }
            conv.current_message_id = Some(m.id.clone());
            conv.updated_at = now;
            store::save_conversation(&tx.tx, &conv)?;
            tx.emit(Some(&conv.id), EventBody::MessageCreated(m.clone()));
            tx.emit(Some(&conv.id.clone()), EventBody::ConversationUpdated(conv));
            let value = serde_json::to_value(SendResult { user: None, assistant: m })?;
            store::remember(&tx.tx, &key, raw, &value)?;
            Ok(value)
        })?;
        Ok((201, value))
    }

    /// `POST /messages/{id}/feedback` (1.14.0): the person's rating of an ended answer; a null
    /// rating takes it away.
    pub fn rate(&self, message_id: &str, cmd: RateAnswer) -> R<Message> {
        let store = self.store_of_message(message_id);
        store.write(|tx| {
            let mut m = store.message_now(&tx.tx, message_id)?;
            if m.role != Role::Assistant {
                return Err(StoreError::invalid("only an answer is rated"));
            }
            if matches!(m.status, MessageStatus::Running | MessageStatus::Queued) {
                return Err(busy("rate the answer when it has ended"));
            }
            m.feedback = cmd.rating.map(|rating| Feedback {
                rating,
                note: cmd.note.as_deref().map(|n| one_line(n, NOTE_CHARS)).filter(|n| !n.is_empty()),
                at: store::now_ms(),
            });
            store::set_feedback(&tx.tx, message_id, m.feedback.as_ref())?;
            tx.emit(Some(&m.conversation_id.clone()), EventBody::MessageUpdated(m.clone()));
            Ok(m)
        })
    }

    /// A quiet line after the fact (a `notice` part, as any): what the host did for the job `job_id`
    /// once its turn was over, at the end of the latest ended answer of the job's conversation, where
    /// the person is reading (a skill learned from it, 2026-12-10). The answer's id; None when the job
    /// or an ended answer is not there.
    pub fn notice_after_job(&self, job_id: &str, level: NoticeLevel, text: &str) -> R<Option<String>> {
        let store = self.store_of_row("jobs", job_id);
        store.write(|tx| {
            let Ok(job) = store::get_job(&tx.tx, job_id) else { return Ok(None) };
            let ended = |m: &Message| m.role == Role::Assistant && !matches!(m.status, MessageStatus::Running | MessageStatus::Queued);
            let Some(answer) = store::messages_of(&tx.tx, &job.conversation_id)?.into_iter().rev().find(ended) else { return Ok(None) };
            if store.live().contains_key(&answer.id) {
                return Ok(None); // still being written: never under a turn
            }
            let mut m = answer;
            let part = Part::Notice { level, text: text.into() };
            m.parts.push(part.clone());
            m.updated_at = store::now_ms();
            store::save_message(&tx.tx, &m)?;
            let index = m.parts.len() as i64 - 1;
            tx.emit(Some(&m.conversation_id), EventBody::PartAdded(PartEvent { message_id: m.id.clone(), index, part }));
            Ok(Some(m.id))
        })
    }

    /// `POST /conversations/{id}/fork` (1.14.0): a new conversation with the branch from the first
    /// message to `message_id`, new ids and no client ids. Files become the fork's own rows over the
    /// same bytes (with their passages), so either conversation can go without the other; jobs and
    /// approvals stay in the source (a `job` or `approval` part keeps its id).
    pub fn fork(&self, conversation_id: &str, cmd: ForkConversation, raw: &[u8]) -> R<(u16, Conversation)> {
        if is_temporary(conversation_id) {
            return Err(StoreError::invalid("a temporary chat is not saved: it cannot be forked into a saved one"));
        }
        let new_id = match &cmd.id {
            Some(id) if !store::valid_id(id) => return Err(StoreError::invalid("id must be 1-64 characters of A-Z a-z 0-9 _ -")),
            Some(id) => id.clone(),
            None => store::new_id(),
        };
        let key = cmd.id.as_ref().map(|id| format!("fork:{id}"));
        let store = &self.0.disk;
        if let Some(key) = &key {
            if self.replay(store, key, raw)?.is_some() {
                return Ok((200, store.read(|c| store::get_conversation(c, &new_id))?));
            }
        }
        let pending = store.write(|tx| {
            let t = &tx.tx;
            let source = store::get_conversation(t, conversation_id)?;
            let target = store.message_now(t, &cmd.message_id)?;
            if target.conversation_id != source.id {
                return Err(StoreError::not_found("message"));
            }
            if store::get_conversation(t, &new_id).is_ok() {
                return Err(StoreError::new("id_reused", "a conversation with this id exists"));
            }
            let mut chain = vec![target];
            while let Some(parent) = chain.last().and_then(|m| m.parent_id.clone()) {
                chain.push(store.message_now(t, &parent)?);
                if chain.len() > 100_000 {
                    return Err(StoreError::invalid("message tree has a cycle"));
                }
            }
            chain.reverse();
            if chain.iter().any(|m| matches!(m.status, MessageStatus::Running | MessageStatus::Queued)) {
                return Err(busy("the branch is still being written: fork it when its answer has ended"));
            }
            let now = store::now_ms();
            let title = cmd.title.as_deref().map(|t| one_line(t, TITLE_CHARS)).filter(|t| !t.is_empty());
            let mut conv = Conversation {
                id: new_id.clone(),
                title: title.unwrap_or_else(|| source.title.clone()),
                created_at: now,
                updated_at: now,
                pinned: false,
                archived: false,
                folder_id: source.folder_id.clone(),
                project: source.project.clone(),
                model: source.model.clone(),
                reasoning: source.reasoning.clone(),
                current_message_id: None,
                last_read_at: None,
                personal_memory: source.personal_memory,
                system_prompt: source.system_prompt.clone(),
                params: source.params.clone(),
                variables: source.variables.clone(),
                imported_from: None,
                seq: 0,
                temporary: false,
            };
            store::insert_conversation(t, &conv, None)?;
            let mut messages: HashMap<String, String> = HashMap::new();
            let mut files: HashMap<String, String> = HashMap::new();
            let mut pending = Vec::new();
            for m in chain {
                let id = store::new_id();
                let mut file = |old: &str| -> R<String> {
                    if let Some(new) = files.get(old) {
                        return Ok(new.clone());
                    }
                    let Ok(mut a) = store::get_attachment(t, old) else { return Ok(old.to_string()) };
                    a.id = store::new_id();
                    a.conversation_id = Some(new_id.clone());
                    a.message_id = Some(id.clone());
                    store::insert_attachment(t, &a, None, None)?;
                    crate::documents::copy_passages(t, old, &a.id)?;
                    if a.text_status == TextStatus::Pending {
                        pending.push(a.id.clone());
                    }
                    files.insert(old.to_string(), a.id.clone());
                    Ok(a.id)
                };
                let mut attachments = Vec::with_capacity(m.attachments.len());
                for a in &m.attachments {
                    attachments.push(AttachmentRef { attachment_id: file(&a.attachment_id)?, ..a.clone() });
                }
                let mut parts = Vec::with_capacity(m.parts.len());
                for p in &m.parts {
                    parts.push(match p {
                        Part::File { attachment_id } => Part::File { attachment_id: file(attachment_id)? },
                        other => other.clone(),
                    });
                }
                let copy = Message {
                    id: id.clone(),
                    conversation_id: new_id.clone(),
                    parent_id: m.parent_id.as_ref().and_then(|p| messages.get(p).cloned()),
                    parts,
                    attachments,
                    client_message_id: None,
                    feedback: None,
                    reasoning: None,
                    ..m.clone()
                };
                store::insert_message(t, &copy)?;
                if let Some(extra) = store::message_extra(t, &m.id)? {
                    store::set_message_extra(t, &id, &extra)?;
                }
                messages.insert(m.id.clone(), id);
            }
            conv.current_message_id = messages.get(&cmd.message_id).cloned();
            store::save_conversation(t, &conv)?;
            if let Some(key) = &key {
                store::remember(t, key, raw, &serde_json::to_value(&conv)?)?;
            }
            tx.emit_app(Some(&new_id), EventBody::ConversationCreated(conv));
            Ok(pending)
        })?;
        for id in pending {
            crate::documents::queue(self, &id);
        }
        Ok((201, store.read(|c| store::get_conversation(c, &new_id))?))
    }

    /// `POST /conversations/{id}/save` (1.41.0), today's «Save Chat»: the temporary chat becomes a
    /// saved one with a new id, whole: every message (ids kept), its files with their bytes, cards and
    /// jobs. Then the temporary one is gone. Refused while it is still answering or a job or a card
    /// waits; a saved chat is `400`.
    pub fn save_temporary(&self, conversation_id: &str, cmd: SaveConversation, raw: &[u8]) -> R<(u16, Conversation)> {
        if !is_temporary(conversation_id) {
            return Err(StoreError::invalid("only a temporary chat is saved: this one already is"));
        }
        let new_id = match &cmd.id {
            Some(id) if !store::valid_id(id) || is_temporary(id) => return Err(StoreError::invalid("id must be 1-64 characters of A-Z a-z 0-9 _ -")),
            Some(id) => id.clone(),
            None => store::new_id(),
        };
        let key = cmd.id.as_ref().map(|id| format!("save:{id}"));
        let (disk, memory) = (&self.0.disk, &self.0.memory);
        if let Some(key) = &key {
            if self.replay(disk, key, raw)?.is_some() {
                return Ok((200, disk.read(|c| store::get_conversation(c, &new_id))?));
            }
        }
        if lock(&self.0.turns).contains_key(conversation_id) {
            return Err(busy("the chat is still answering: save it when its answer has ended"));
        }
        let (source, messages, attachments, jobs, approvals) = memory.read(|c| {
            let source = store::get_conversation(c, conversation_id)?;
            let mut messages = Vec::new();
            for m in memory.messages_now(c, conversation_id)? {
                let extra = store::message_extra(c, &m.id)?;
                messages.push((m, extra));
            }
            let ids: Vec<String> = {
                let mut stmt = c.prepare("SELECT id FROM attachments WHERE conversation_id = ?1 ORDER BY rowid")?;
                let rows = stmt.query_map([conversation_id], |r| r.get(0))?;
                rows.collect::<Result<_, _>>()?
            };
            let attachments = ids.iter().map(|id| store::get_attachment(c, id)).collect::<R<Vec<_>>>()?;
            let jobs = store::jobs_where(c, Some(conversation_id), false)?;
            let mut approvals = Vec::new();
            for a in store::approvals_where(c, Some(conversation_id), false)? {
                let answer: Option<String> = c.query_row("SELECT answer_id FROM approvals WHERE id = ?1", [&a.id], |r| r.get(0))?;
                approvals.push((a, answer));
            }
            Ok((source, messages, attachments, jobs, approvals))
        })?;
        if messages.iter().any(|(m, _)| matches!(m.status, MessageStatus::Running | MessageStatus::Queued))
            || jobs.iter().any(|j| matches!(j.status, JobStatus::Running | JobStatus::Stopping))
            || approvals.iter().any(|(a, _)| a.status == ApprovalStatus::Pending)
        {
            return Err(busy("the chat is still working: save it when its answer, job or card has ended"));
        }
        for a in &attachments {
            disk.put_bytes(&memory.get_bytes(&a.sha256)?)?;
        }
        let mut pending = Vec::new();
        let conv = disk.write(|tx| {
            let t = &tx.tx;
            if store::get_conversation(t, &new_id).is_ok() {
                return Err(StoreError::new("id_reused", "a conversation with this id exists"));
            }
            let conv = Conversation { id: new_id.clone(), temporary: false, ..source.clone() };
            store::insert_conversation(t, &conv, None)?;
            t.execute_batch("PRAGMA defer_foreign_keys = ON")?;
            for (m, extra) in &messages {
                store::insert_message(t, &Message { conversation_id: new_id.clone(), ..m.clone() })?;
                if let Some(extra) = extra {
                    store::set_message_extra(t, &m.id, extra)?;
                }
            }
            for a in &attachments {
                // Its passages are read again from the bytes, now in the store.
                let text_status = if a.text_status == TextStatus::Ready { TextStatus::Pending } else { a.text_status.clone() };
                if text_status == TextStatus::Pending {
                    pending.push(a.id.clone());
                }
                store::insert_attachment(t, &Attachment { conversation_id: Some(new_id.clone()), text_status, ..a.clone() }, None, None)?;
            }
            for j in &jobs {
                store::save_job(t, &Job { conversation_id: new_id.clone(), ..j.clone() })?;
            }
            for (a, answer) in &approvals {
                store::save_approval(t, &Approval { conversation_id: Some(new_id.clone()), ..a.clone() }, answer.as_deref())?;
            }
            if let Some(key) = &key {
                store::remember(t, key, raw, &serde_json::to_value(&conv)?)?;
            }
            tx.emit_app(Some(&new_id), EventBody::ConversationCreated(conv.clone()));
            Ok(conv)
        })?;
        // A page still reading the temporary chat's stream learns where it went; then it ends.
        let saved = disk.read(|c| store::get_conversation(c, &conv.id))?;
        memory.write(|tx| {
            tx.emit(Some(conversation_id), EventBody::ConversationSaved(Saved { id: conversation_id.to_string(), conversation: saved.clone() }));
            Ok(())
        })?;
        self.delete_conversation(conversation_id)?;
        memory.close_stream(conversation_id);
        for id in pending {
            crate::documents::queue(self, &id);
        }
        Ok((201, saved))
    }

    /// Writes the user message (if any) and a new assistant message, then starts its turn when
    /// none runs in the conversation, or leaves it `queued` (§6.1).
    #[allow(clippy::type_complexity)]
    fn enqueue(
        &self,
        turns: &mut HashMap<String, Active>,
        conversation_id: &str,
        key: &str,
        raw: &[u8],
        options: TurnOptions,
        build: impl FnOnce(
            &ChatService,
            &mut Tx<'_>,
            &Conversation,
            i64,
        ) -> R<(Option<Message>, Option<(Option<String>, String)>)>,
    ) -> R<(u16, Value)> {
        let idle = !turns.contains_key(conversation_id);
        let store = &*self.store_of(conversation_id);
        let (value, assistant_id) = store.write(|tx| {
            let mut conv = store::get_conversation(&tx.tx, conversation_id)?;
            let now = store::now_ms();
            let (user, regenerate) = build(self, tx, &conv, now)?;
            let (parent, client_message_id) = match (&user, regenerate) {
                (Some(u), _) => (Some(u.id.clone()), None),
                (None, Some((parent, cmid))) => (parent, Some(cmid)),
                (None, None) => return Err(StoreError::invalid("nothing to answer")),
            };
            if let Some(u) = &user {
                store::insert_message(&tx.tx, u)?;
                self.link_attachments(&tx.tx, u)?;
            }
            let assistant = Message {
                id: store::new_id(),
                conversation_id: conversation_id.to_string(),
                parent_id: parent,
                role: Role::Assistant,
                status: if idle {
                    MessageStatus::Running
                } else {
                    MessageStatus::Queued
                },
                created_at: now,
                updated_at: now,
                model: options.model.clone().or_else(|| conv.model.clone()),
                parts: vec![],
                attachments: vec![],
                usage: None,
                error: None,
                client_message_id,
                feedback: None,
                reasoning: None,
                references: vec![],
                skills: vec![],
            };
            store::insert_message(&tx.tx, &assistant)?;
            let mut extra = serde_json::to_value(&options)?;
            if let Some(u) = &user {
                if conv.title.trim().is_empty() {
                    conv.title = title_from(&u.text());
                    if u.parent_id.is_none() && conv.current_message_id.is_none() {
                        // Only the opening answer owns the provisional title. An edit or
                        // fork can copy this metadata but has a different assistant id.
                        extra["auto_title_for"] = json!(assistant.id);
                    }
                }
            }
            store::set_message_extra(&tx.tx, &assistant.id, &extra)?;
            conv.current_message_id = Some(assistant.id.clone());
            conv.updated_at = now;
            store::save_conversation(&tx.tx, &conv)?;
            if let Some(u) = &user {
                tx.emit(Some(conversation_id), EventBody::MessageCreated(u.clone()));
            }
            tx.emit(
                Some(conversation_id),
                EventBody::MessageCreated(assistant.clone()),
            );
            tx.emit(Some(conversation_id), EventBody::ConversationUpdated(conv));
            if idle {
                tx.emit(
                    Some(conversation_id),
                    EventBody::TurnStarted(TurnStarted {
                        message_id: assistant.id.clone(),
                        model: assistant.model.clone(),
                        path: None,
                    }),
                );
            }
            let value = serde_json::to_value(SendResult {
                user,
                assistant: assistant.clone(),
            })?;
            store::remember(&tx.tx, key, raw, &value)?;
            if idle {
                store.live().insert(assistant.id.clone(), assistant.clone());
            }
            Ok((value, assistant.id))
        })?;
        if idle {
            self.launch(turns, conversation_id, &assistant_id, options.project_job);
        }
        Ok((202, value))
    }

    fn claim_attachments(
        &self,
        c: &rusqlite::Connection,
        conversation_id: &str,
        ids: &[String],
    ) -> R<Vec<AttachmentRef>> {
        let mut out = Vec::new();
        for id in ids {
            let a = store::get_attachment(c, id)?;
            if a.conversation_id
                .as_deref()
                .is_some_and(|c| c != conversation_id)
            {
                return Err(StoreError::invalid(format!(
                    "attachment {id} belongs to another conversation"
                )));
            }
            out.push(store::attachment_ref(&a));
        }
        Ok(out)
    }

    fn link_attachments(&self, c: &rusqlite::Connection, m: &Message) -> R<()> {
        for a in &m.attachments {
            c.execute(
                "UPDATE attachments SET conversation_id = ?2, message_id = COALESCE(message_id, ?3) WHERE id = ?1",
                rusqlite::params![a.attachment_id, m.conversation_id, m.id],
            )?;
        }
        Ok(())
    }

    // --------------------------------------------------------------------------------------------
    // Turns

    /// Registers the running turn of `message_id` and starts its task.
    fn launch(&self, turns: &mut HashMap<String, Active>, conversation_id: &str, message_id: &str, project_job: bool) {
        let (stop, stop_rx) = watch::channel(false);
        turns.insert(
            conversation_id.to_string(),
            Active {
                message_id: message_id.to_string(),
                stop,
                stopping: false,
                corrections: None,
            },
        );
        let svc = self.clone();
        let conversation_id = conversation_id.to_string();
        let message_id = message_id.to_string();
        tokio::spawn(async move {
            let end = match svc.turn_input(&conversation_id, &message_id) {
                Ok(mut input) => {
                    input.options.project_job = project_job;
                    let sink = TurnSink {
                        svc: svc.clone(),
                        conversation_id: conversation_id.clone(),
                        message_id: message_id.clone(),
                        stop: stop_rx,
                    };
                    let work = svc.0.runner.run(input, sink);
                    match tokio::spawn(work).await {
                        Ok(end) => end,
                        Err(e) => TurnEnd::failed(format!("the turn ended unexpectedly: {e}")),
                    }
                }
                Err(e) => TurnEnd::failed(e.message),
            };
            svc.finish(&conversation_id, &message_id, end);
        });
    }

    fn turn_input(&self, conversation_id: &str, message_id: &str) -> R<TurnInput> {
        let mut input = self.stored_turn_input(conversation_id, message_id)?;
        if let Some(english) = self.0.config.app_language.as_ref().and_then(|l| l.english()) {
            input.settings.language = language_code(english).into();
        }
        Ok(input)
    }

    /// Another chat as a turn reads it (1.36.0): its title and its current branch, oldest first, as
    /// clients see it now. None when there is no such chat (deleted since it was named).
    pub fn current_branch(&self, conversation_id: &str) -> R<Option<(String, Vec<Message>)>> {
        let store = &*self.store_of(conversation_id);
        store.read(|c| {
            let conversation = match store::get_conversation(c, conversation_id) {
                Ok(conversation) => conversation,
                Err(e) if e.code == "not_found" => return Ok(None),
                Err(e) => return Err(e),
            };
            let mut branch = Vec::new();
            let mut next = conversation.current_message_id.clone();
            while let Some(id) = next {
                let m = store.message_now(c, &id)?;
                next = m.parent_id.clone();
                branch.push(m);
                if branch.len() > 100_000 {
                    return Err(StoreError::invalid("message tree has a cycle"));
                }
            }
            branch.reverse();
            Ok(Some((conversation.title, branch)))
        })
    }

    fn stored_turn_input(&self, conversation_id: &str, message_id: &str) -> R<TurnInput> {
        // The person's settings are on disk, whichever store the chat is in.
        let settings = self.0.disk.read(store::settings)?;
        let store = &*self.store_of(conversation_id);
        store.read(|c| {
            let conversation = store::get_conversation(c, conversation_id)?;
            let message = store::get_message(c, message_id)?;
            let options: TurnOptions = store::message_extra(c, message_id)?
                .map(serde_json::from_value)
                .transpose()?
                .unwrap_or_default();
            let mut history = Vec::new();
            let mut next = message.parent_id.clone();
            while let Some(id) = next {
                let m = store.message_now(c, &id)?;
                next = m.parent_id.clone();
                history.push(m);
                if history.len() > 100_000 {
                    return Err(StoreError::invalid("message tree has a cycle"));
                }
            }
            history.reverse();
            Ok(TurnInput {
                conversation,
                message_id: message_id.to_string(),
                history,
                answer_so_far: message.parts.clone(),
                options,
                settings,
            })
        })
    }

    /// Ends the turn of `message_id` (exactly one `turn.finished`), then starts the next queued.
    fn finish(&self, conversation_id: &str, message_id: &str, end: TurnEnd) {
        let mut turns = lock(&self.0.turns);
        let stopped = turns
            .get(conversation_id)
            .is_some_and(|a| a.message_id == message_id && a.stopping);
        let store = &*self.store_of(conversation_id);
        let mut dropped_waiters = Vec::new();
        let result = store.write(|tx| {
            let now = store::now_ms();
            let mut m = match store.message_now(&tx.tx, message_id) {
                Ok(m) => m,
                Err(_) => return Ok(()), // the conversation was deleted
            };
            m.status = if stopped {
                MessageStatus::Stopped
            } else {
                end.status
            };
            m.error = if stopped { None } else { end.error.clone() };
            // Its sources alone (1.38.0) are not an answer.
            if m.status == MessageStatus::Complete && m.parts.iter().all(|p| matches!(p, Part::Sources { .. })) {
                m.status = MessageStatus::Empty;
                m.error
                    .get_or_insert_with(|| "The model closed without an answer.".into());
            }
            m.usage = end.usage.clone().or(m.usage.take());
            m.updated_at = now;
            close_tool_calls(&mut m, now);
            store::save_message(&tx.tx, &m)?;
            store::index_message(&tx.tx, &m)?;
            store.live().remove(message_id);
            for mut a in store::approvals_where(&tx.tx, Some(conversation_id), true)? {
                // A `memory` card waits for nothing: it stays for the person after the turn.
                if a.message_id.as_deref() == Some(message_id) && a.kind != ApprovalKind::Memory {
                    a.status = ApprovalStatus::Withdrawn;
                    store::save_approval(&tx.tx, &a, None)?;
                    dropped_waiters.push(a.id.clone());
                    tx.emit(Some(conversation_id), EventBody::ApprovalResolved(a));
                }
            }
            for mut job in store::jobs_where(&tx.tx, Some(conversation_id), true)? {
                if job.message_id == message_id {
                    restart::remove(&tx.tx, &job.id)?;
                    job.status = if stopped {
                        JobStatus::Stopped
                    } else {
                        JobStatus::Failed
                    };
                    job.error.get_or_insert_with(|| {
                        "The turn ended before the job reported its end.".into()
                    });
                    job.finished_at = Some(now);
                    store::save_job(&tx.tx, &job)?;
                    tx.emit(Some(conversation_id), EventBody::JobFinished(job));
                }
            }
            if let Ok(mut conv) = store::get_conversation(&tx.tx, conversation_id) {
                conv.updated_at = now;
                store::save_conversation(&tx.tx, &conv)?;
                tx.emit(Some(conversation_id), EventBody::ConversationUpdated(conv));
            }
            tx.emit(Some(conversation_id), EventBody::MessageUpdated(m.clone()));
            tx.emit(Some(conversation_id), EventBody::TurnFinished(finished(&m)));
            Ok(())
        });
        if let Err(e) = result {
            eprintln!(
                "earendel-chat: could not end the turn {message_id}: {}",
                e.message
            );
        }
        {
            let mut waiters = lock(&self.0.waiters);
            for id in dropped_waiters {
                waiters.remove(&id);
            }
        }
        if turns
            .get(conversation_id)
            .is_some_and(|a| a.message_id == message_id)
        {
            turns.remove(conversation_id);
        }
        self.start_next(&mut turns, conversation_id);
    }

    fn start_next(&self, turns: &mut HashMap<String, Active>, conversation_id: &str) {
        if turns.contains_key(conversation_id) {
            return;
        }
        let store = &*self.store_of(conversation_id);
        let next = store.write(|tx| {
            let id: Option<String> = tx
                .tx
                .query_row(
                    "SELECT id FROM messages WHERE conversation_id = ?1 AND role = 'assistant' AND status = 'queued' ORDER BY created_at, rowid LIMIT 1",
                    [conversation_id],
                    |r| r.get(0),
                )
                .ok();
            let Some(id) = id else { return Ok(None) };
            let mut m = store::get_message(&tx.tx, &id)?;
            m.status = MessageStatus::Running;
            m.updated_at = store::now_ms();
            store::save_message(&tx.tx, &m)?;
            tx.emit(Some(conversation_id), EventBody::MessageUpdated(m.clone()));
            tx.emit(Some(conversation_id), EventBody::TurnStarted(TurnStarted { message_id: id.clone(), model: m.model.clone(), path: None }));
            store.live().insert(id.clone(), m);
            Ok(Some(id))
        });
        match next {
            Ok(Some(id)) => self.launch(turns, conversation_id, &id, false),
            Ok(None) => {}
            Err(e) => eprintln!(
                "earendel-chat: could not start the next turn: {}",
                e.message
            ),
        }
    }

    /// `POST /conversations/{id}/stop` (§6.2).
    pub fn stop(&self, conversation_id: &str) -> R<StopResult> {
        let store = &*self.store_of(conversation_id);
        store.read(|c| store::get_conversation(c, conversation_id))?;
        let mut turns = lock(&self.0.turns);
        let mut stopping = Stopping::default();
        let running = turns
            .get_mut(conversation_id)
            .filter(|a| !a.stopping)
            .map(|a| {
                a.stopping = true;
                a.corrections = None;
                let _ = a.stop.send(true);
                a.message_id.clone()
            });
        store.write(|tx| {
            if let Some(id) = &running {
                stopping.message_ids.push(id.clone());
                for mut job in store::jobs_where(&tx.tx, Some(conversation_id), true)? {
                    if &job.message_id == id && job.status == JobStatus::Running {
                        restart::remove(&tx.tx, &job.id)?;
                        job.status = JobStatus::Stopping;
                        store::save_job(&tx.tx, &job)?;
                        stopping.job_ids.push(job.id.clone());
                    }
                }
            }
            let queued: Vec<String> = {
                let mut stmt = tx.tx.prepare("SELECT id FROM messages WHERE conversation_id = ?1 AND role = 'assistant' AND status = 'queued' ORDER BY created_at, rowid")?;
                let rows = stmt.query_map([conversation_id], |r| r.get(0))?;
                rows.collect::<Result<_, _>>()?
            };
            let now = store::now_ms();
            for id in queued {
                let mut m = store::get_message(&tx.tx, &id)?;
                m.status = MessageStatus::Stopped;
                m.updated_at = now;
                store::save_message(&tx.tx, &m)?;
                tx.emit(Some(conversation_id), EventBody::MessageUpdated(m.clone()));
                tx.emit(Some(conversation_id), EventBody::TurnFinished(finished(&m)));
                stopping.message_ids.push(id);
            }
            Ok(())
        })?;
        Ok(StopResult { stopping })
    }

    /// Whether a turn runs in `conversation_id` (for the shell's «a job is running» question).
    pub fn running(&self) -> Vec<String> {
        lock(&self.0.turns).keys().cloned().collect()
    }

    // --------------------------------------------------------------------------------------------
    // Approvals

    pub fn answer(&self, id: &str, cmd: AnswerApproval) -> R<Approval> {
        if !store::valid_id(&cmd.answer_id) {
            return Err(StoreError::invalid(
                "answer_id must be 1-64 characters of A-Z a-z 0-9 _ -",
            ));
        }
        let store = &*self.store_of_row("approvals", id);
        // A `memory` card: no turn waits on it, so its time is checked here, and the host keeps or
        // drops the proposal before the answer is saved.
        let card = store.read(|c| store::get_approval(c, id))?;
        if card.kind == ApprovalKind::Memory && card.status == ApprovalStatus::Pending {
            if store::now_ms() >= card.expires_at {
                return self.poll_approval(id);
            }
            let allow = cmd.allow.ok_or_else(|| StoreError::invalid("allow is required"))?;
            if let Some(memory) = &self.0.config.person_memory {
                memory
                    .proposal_answered(&card, allow, cmd.text.as_deref().map(str::trim).filter(|t| !t.is_empty()))
                    .map_err(|e| memory_refusal(&e))?;
            }
        }
        let (approval, newly) = store.write(|tx| {
            let mut a = store::get_approval(&tx.tx, id)?;
            if a.status != ApprovalStatus::Pending {
                return Ok((a, false));
            }
            let mut answer = ApprovalAnswer {
                answered_at: store::now_ms(),
                ..ApprovalAnswer::default()
            };
            match a.kind {
                ApprovalKind::Command | ApprovalKind::CloudConsent | ApprovalKind::Memory => {
                    answer.allow = Some(
                        cmd.allow
                            .ok_or_else(|| StoreError::invalid("allow is required"))?,
                    );
                    answer.always = cmd.always.filter(|_| a.kind == ApprovalKind::Command);
                    answer.text = cmd.text.clone().filter(|_| a.kind == ApprovalKind::Memory);
                }
                ApprovalKind::Question => {
                    // Browser sign-in happens in the browser. Reject free text before it
                    // could be persisted or broadcast in an approval.resolved event.
                    if a.reason.as_deref() == Some("browser_sign_in")
                        && (!matches!(cmd.choice, Some(Some(0 | 1))) || cmd.text.is_some())
                    {
                        return Err(StoreError::invalid("choose one of the two browser options"));
                    }
                    if let Some(Some(i)) = cmd.choice {
                        let n = a.options.as_ref().map_or(0, |o| o.len()) as i64;
                        if i < 0 || i >= n {
                            return Err(StoreError::invalid("choice is not one of the options"));
                        }
                    }
                    if cmd.choice.is_none() && cmd.text.is_none() {
                        return Err(StoreError::invalid(
                            "choice (an index or null) or text is required",
                        ));
                    }
                    answer.choice = cmd.choice;
                    answer.text = cmd.text.clone();
                }
            }
            a.answer = Some(answer);
            a.status = ApprovalStatus::Answered;
            store::save_approval(&tx.tx, &a, Some(&cmd.answer_id))?;
            tx.emit(
                a.conversation_id.clone().as_deref(),
                EventBody::ApprovalResolved(a.clone()),
            );
            Ok((a, true))
        })?;
        if newly {
            if let (Some(waiter), Some(answer)) =
                (lock(&self.0.waiters).remove(id), approval.answer.clone())
            {
                let _ = waiter.send(answer);
            }
        }
        Ok(approval)
    }

    /// A card asked from a thread that polls (a project job's command approval): pending now,
    /// with `approval.requested` and, when the message is being written, its `approval` part.
    /// Its id starts with `chat-`.
    pub fn request_approval(
        &self,
        conversation_id: Option<&str>,
        message_id: Option<&str>,
        job_id: Option<&str>,
        ask: Ask,
        wait: Duration,
    ) -> R<Approval> {
        let now = store::now_ms();
        let approval = Approval {
            id: format!("chat-{}", &store::new_id()[..24]),
            conversation_id: conversation_id.map(str::to_string),
            message_id: message_id.map(str::to_string),
            job_id: job_id.map(str::to_string).or(ask.job_id),
            kind: ask.kind.unwrap_or(ApprovalKind::Command),
            status: ApprovalStatus::Pending,
            created_at: now,
            expires_at: now + wait.as_millis() as i64,
            command: ask.command,
            reason: ask.reason,
            outside_sandbox: ask.outside_sandbox,
            question: ask.question,
            options: ask.options,
            text: ask.text,
            delegation: ask.delegation,
            answer: None,
        };
        let store = &*conversation_id.map_or(&self.0.disk, |c| self.store_of(c));
        store.write(|tx| {
            store::save_approval(&tx.tx, &approval, None)?;
            if let (Some(c), Some(m)) = (conversation_id, message_id) {
                let mut live = store.live();
                if let Some(msg) = live.get_mut(m) {
                    msg.parts.push(Part::Approval {
                        approval_id: approval.id.clone(),
                    });
                    msg.updated_at = now;
                    store::save_message(&tx.tx, msg)?;
                    let index = msg.parts.len() as i64 - 1;
                    drop(live);
                    tx.emit(
                        Some(c),
                        EventBody::PartAdded(PartEvent {
                            message_id: m.to_string(),
                            index,
                            part: Part::Approval {
                                approval_id: approval.id.clone(),
                            },
                        }),
                    );
                }
            }
            tx.emit(
                conversation_id,
                EventBody::ApprovalRequested(approval.clone()),
            );
            Ok(())
        })?;
        Ok(approval)
    }

    /// The card as it stands; a pending one past its time becomes `expired` here.
    pub fn poll_approval(&self, id: &str) -> R<Approval> {
        let a = self.store_of_row("approvals", id).read(|c| store::get_approval(c, id))?;
        if a.status == ApprovalStatus::Pending && store::now_ms() >= a.expires_at {
            self.resolve_unanswered(id, ApprovalStatus::Expired);
            return self.store_of_row("approvals", id).read(|c| store::get_approval(c, id));
        }
        Ok(a)
    }

    /// The asker stopped waiting: a pending card is withdrawn.
    pub fn withdraw_approval(&self, id: &str) {
        self.resolve_unanswered(id, ApprovalStatus::Withdrawn);
    }

    fn resolve_unanswered(&self, id: &str, status: ApprovalStatus) {
        lock(&self.0.waiters).remove(id);
        let _ = self.store_of_row("approvals", id).write(|tx| {
            let mut a = store::get_approval(&tx.tx, id)?;
            if a.status == ApprovalStatus::Pending {
                a.status = status;
                store::save_approval(&tx.tx, &a, None)?;
                tx.emit(
                    a.conversation_id.clone().as_deref(),
                    EventBody::ApprovalResolved(a),
                );
            }
            Ok(())
        });
    }

    // --------------------------------------------------------------------------------------------
    // Settings

    /// The models changed (a download started, ended or moved): `models.updated` on the app
    /// stream, clients read `GET /models` again.
    pub fn models_changed(&self) -> R<()> {
        self.0.disk.write(|tx| {
            tx.emit(None, EventBody::ModelsUpdated(ModelsUpdated {}));
            Ok(())
        })
    }

    /// Where the import of a 0.5 install's chats stands (`GET /import`), if one ran or runs.
    pub fn import_status(&self) -> Option<crate::model::ImportStatus> {
        lock(&self.0.import).clone()
    }

    /// The import moved on: kept for `GET /import` and, with `announce`, `import.updated` on the app
    /// stream (a state read back from its record at start is only kept).
    pub fn set_import_status(&self, status: crate::model::ImportStatus, announce: bool) -> R<()> {
        *lock(&self.0.import) = Some(status.clone());
        if !announce {
            return Ok(());
        }
        self.0.disk.write(|tx| {
            tx.emit(None, EventBody::ImportUpdated(status));
            Ok(())
        })
    }

    /// Jobs of `conversation` were undone in their project folder (§4.8), by this chat's route or by
    /// another client: `job.undone` on its stream and the app stream, so every view of them reads
    /// them again. `job_ids` newest first. A temporary chat's go to its own store, in memory (1.39.0).
    pub fn jobs_undone(&self, conversation: &str, project_id: &str, job_ids: Vec<String>) -> R<()> {
        if job_ids.is_empty() {
            return Ok(());
        }
        self.store_of(conversation).write(|tx| {
            // Each job says it is undone from now on (1.56.0), in the same write as the event.
            for id in &job_ids {
                mark_undone(&tx.tx, id, true)?;
            }
            let body = EventBody::JobUndone(crate::model::JobsUndone { project_id: project_id.to_string(), job_ids });
            tx.emit(Some(conversation), body);
            Ok(())
        })
    }

    /// The last undo of `job_id`'s folder was redone (§4.8): `job.redone`, as [`Self::jobs_undone`].
    pub fn job_redone(&self, conversation: &str, project_id: &str, job_id: &str) -> R<()> {
        let body = EventBody::JobRedone(crate::model::JobRedone { project_id: project_id.to_string(), job_id: job_id.to_string() });
        self.store_of(conversation).write(|tx| {
            mark_undone(&tx.tx, job_id, false)?;
            tx.emit(Some(conversation), body);
            Ok(())
        })
    }

    /// The settings as a client reads them: `onboarding_seen` is the app's marker when there is one.
    pub fn settings(&self) -> R<Settings> {
        let mut s = self.0.disk.read(store::settings)?;
        if let Some(marker) = &self.0.config.onboarding_marker {
            s.onboarding_seen = marker.exists();
        }
        if let Some(english) = self.0.config.app_language.as_ref().and_then(|l| l.english()) {
            s.language = language_code(english).into();
        }
        Ok(s)
    }

    /// `POST /onboarding` (1.12.0): the person, the language and «seen» in one settings change, then
    /// the presentation's memory lines through the host. A memory line not written is reported, not
    /// an error: the settings are saved either way.
    pub fn onboarding(&self, a: OnboardingAnswers) -> R<OnboardingResult> {
        if !["en", "it"].contains(&a.language.as_str()) {
            return Err(StoreError::invalid("language is en or it"));
        }
        // The presentation asks for these four; the profile set in Settings stays.
        let saved = self.0.disk.read(store::settings)?.person;
        let person = clean_person(Person { name: a.name, call_name: a.call_name, about: a.about, projects_folder: a.projects_folder, ..saved })?;
        if person.name.is_empty() {
            return Err(StoreError::invalid("name is needed"));
        }
        let english = a.language == "en";
        let lines = memory_lines(&person, english);
        let settings = self.change_settings(
            PatchSettings { language: Some(a.language), person: Some(person), onboarding_seen: Some(true), ..PatchSettings::default() },
            false,
        )?;
        let memory_failures = match &self.0.config.person_memory {
            Some(memory) => memory.write(&lines),
            None => vec!["memory: unavailable".to_string()],
        };
        Ok(OnboardingResult { settings, memory_failures })
    }

    /// `POST /onboarding/greeting` (1.12.0): a loaded model's one short line, else the fixed one.
    /// Blocking (the host's model call): run it off the async workers.
    pub fn greeting(&self, req: GreetingRequest) -> R<Greeting> {
        let saved = self.0.disk.read(store::settings)?;
        let language = req.language.unwrap_or(saved.language);
        if !["en", "it"].contains(&language.as_str()) {
            return Err(StoreError::invalid("language is en or it"));
        }
        let name = one_line(&req.name.unwrap_or(saved.person.name), NAME_CHARS);
        let call = one_line(&req.call_name.unwrap_or(saved.person.call_name), CALL_NAME_CHARS);
        let addressed = if call.is_empty() { name } else { call };
        let english = language == "en";
        let said = self.0.config.greeter.as_ref().and_then(|g| g.greet(&greeting_prompt(&addressed, english))).and_then(|r| clean_greeting(&r));
        Ok(match said {
            Some(line) => Greeting { greeting: line, from: "model".into() },
            None => Greeting { greeting: fixed_greeting(&addressed, english), from: "fixed".into() },
        })
    }

    /// `GET /workspace/repositories` (1.27.0): the repositories under the saved folders.
    pub fn repositories(&self) -> R<RepositoryList> {
        let p = self.preferences()?;
        let (repositories, truncated) = crate::workspace::repositories::find(&p.repo_roots, &p.repo_excludes);
        Ok(RepositoryList { roots: p.repo_roots, repositories, truncated })
    }

    /// `GET /preferences` (1.21.0).
    pub fn preferences(&self) -> R<Preferences> {
        self.0.disk.read(store::preferences)
    }

    /// `PATCH /preferences` (1.21.0): every given key checked first, then saved together and sent
    /// whole on the app stream.
    pub fn patch_preferences(&self, cmd: PatchPreferences) -> R<Preferences> {
        check_preferences(&cmd)?;
        let days_chosen = cmd.auto_archive_days.is_some();
        let saved = self.0.disk.write(|tx| {
            let mut p = store::preferences(&tx.tx)?;
            let PatchPreferences {
                notify_when_arc_finishes,
                notify_approval,
                notify_needs_answer,
                notify_reply_ready,
                notify_failed,
                notify_background,
                keep_mac_awake,
                shortcuts,
                auto_archive_days,
                work_folder,
                repo_roots,
                repo_excludes,
                voice_dictation,
                voice_language,
                voice_max_seconds,
                terminal_env,
                language,
                person_avatar,
                person_initials,
                arc_avatar,
                setup_sky,
                theme,
                accent,
                custom_accent,
                high_contrast,
                interface_font,
                interface_scale,
                chat_text_size,
                line_spacing,
                code_font,
                code_size,
                density,
                composer_style,
                chat_width,
                transcript_view,
                reasoning_open,
                diff_view,
                reduce_motion,
                view_mode,
                terminal_font,
                right_column,
                web_sidebar,
                sessions_hidden,
                sidebar_width,
                panel_width,
                terminal_height,
                session_grouping,
                session_order,
                session_state,
                session_archived,
                terminal_bottom,
                terminal_shown,
                session_tabs,
                session_selected,
                panel_tabs,
                panel_selected,
                quick_entry_enabled,
                quick_entry_shortcut,
                added_models,
                chatgpt_plan_welcomed,
                project_order,
                project_names,
                projects_folded,
                projects_show_all,
            } = cmd;
            macro_rules! set {
                ($($field:ident),*) => {$(if let Some(v) = $field { p.$field = v; })*};
            }
            set!(
                notify_when_arc_finishes,
                notify_approval,
                notify_needs_answer,
                notify_reply_ready,
                notify_failed,
                notify_background,
                keep_mac_awake,
                shortcuts,
                auto_archive_days,
                work_folder,
                repo_roots,
                repo_excludes,
                voice_dictation,
                voice_language,
                voice_max_seconds,
                terminal_env,
                language,
                person_avatar,
                person_initials,
                arc_avatar,
                setup_sky,
                theme,
                accent,
                custom_accent,
                high_contrast,
                interface_font,
                interface_scale,
                chat_text_size,
                line_spacing,
                code_font,
                code_size,
                density,
                composer_style,
                chat_width,
                transcript_view,
                reasoning_open,
                diff_view,
                reduce_motion,
                view_mode,
                terminal_font,
                right_column,
                web_sidebar,
                sessions_hidden,
                sidebar_width,
                panel_width,
                terminal_height,
                session_grouping,
                session_order,
                session_state,
                session_archived,
                terminal_bottom,
                terminal_shown,
                session_tabs,
                session_selected,
                panel_tabs,
                panel_selected,
                quick_entry_enabled,
                quick_entry_shortcut,
                added_models,
                chatgpt_plan_welcomed,
                project_order,
                project_names,
                projects_folded,
                projects_show_all
            );
            // The initials as `Avatars.swift` keeps them: letters and digits, upper case, two at most.
            p.person_initials = p.person_initials.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_uppercase().chars().take(2).collect();
            // Each panel once, the first in its place (`ChatPanelHost.init`).
            let mut seen = Vec::new();
            p.panel_tabs.retain(|t| if seen.contains(t) { false } else { seen.push(t.clone()); true });
            // A size outside its range is brought inside, as today's app does (PaneWidths).
            p.sidebar_width = p.sidebar_width.clamp(200.0, 420.0);
            p.panel_width = p.panel_width.clamp(320.0, 760.0);
            p.terminal_height = p.terminal_height.clamp(120.0, 640.0);
            store::save_preferences(&tx.tx, &p)?;
            tx.emit(None, EventBody::PreferencesUpdated(p.clone()));
            Ok(p)
        })?;
        if days_chosen {
            let _ = self.archive_idle();
        }
        Ok(saved)
    }

    /// The person's Controls defaults brought from elsewhere (the Open WebUI import): each kept only
    /// where the person has none here, so a choice made in the new chat is never overwritten.
    pub fn adopt_person_controls(&self, prompt: Option<String>, params: ChatParams) -> R<()> {
        self.0.disk.write(|tx| {
            let mut s = store::settings(&tx.tx)?;
            if s.system_prompt.is_none() {
                s.system_prompt = prompt;
            }
            if s.params.is_empty() {
                s.params = params;
            }
            store::save_settings(&tx.tx, &s)
        })
    }

    /// The fields of a chat's variables form (1.34.0): as today, only a Workspace model's own System
    /// Prompt defines them (`info.meta.chat_variables_schema`, Chat.svelte 640-689); the person's
    /// prompt and the chat's Controls prompt are rendered with the stored values and their inline
    /// defaults but open no form.
    pub fn variable_fields(&self, id: &str) -> R<crate::model::VariableFields> {
        let conv = self.store_of(id).read(|c| store::get_conversation(c, id))?;
        Ok(crate::model::VariableFields { fields: crate::controls::form_fields(self.model_prompt(conv.model.as_deref()).as_deref()) })
    }

    /// The fields of a new chat's form before it exists, for the model it will use (1.34.0).
    pub fn new_chat_variable_fields(&self, model: Option<&str>) -> R<crate::model::VariableFields> {
        Ok(crate::model::VariableFields { fields: crate::controls::form_fields(self.model_prompt(model).as_deref()) })
    }

    /// A model's own System Prompt: only a Workspace model has one (1.37.0), read from Open WebUI
    /// (`GET /api/v1/models/model?id=`); none for the host's own models or while Open WebUI cannot
    /// be asked.
    fn model_prompt(&self, model: Option<&str>) -> Option<String> {
        let model = model.filter(|m| !m.is_empty())?;
        if self.0.config.known_model.as_ref().is_some_and(|known| known(model)) {
            return None;
        }
        let webui = self.0.config.open_webui.as_ref()?;
        crate::composer::workspace_prompt(webui.as_ref(), model)
    }

    /// The person's profile from an import (1.34.0), field by field only where none is set here.
    pub fn adopt_person_profile(&self, profile: Person) -> R<()> {
        self.0.disk.write(|tx| {
            let mut s = store::settings(&tx.tx)?;
            let p = s.person.clone();
            let incoming = clean_person(profile.clone()).unwrap_or_default();
            s.person = Person {
                email: p.email.or(incoming.email),
                bio: p.bio.or(incoming.bio),
                gender: p.gender.or(incoming.gender),
                birth_date: p.birth_date.or(incoming.birth_date),
                ..p
            };
            store::save_settings(&tx.tx, &s)
        })
    }

    /// The person's variables from an import, kept only when none is set here (1.34.0).
    pub fn adopt_person_variables(&self, variables: std::collections::BTreeMap<String, String>) -> R<()> {
        if variables.is_empty() {
            return Ok(());
        }
        self.0.disk.write(|tx| {
            let mut s = store::settings(&tx.tx)?;
            if s.variables.is_empty() {
                s.variables = variables;
            }
            store::save_settings(&tx.tx, &s)
        })
    }

    /// An imported chat's variables, kept only when it has none (a chat imported before 1.34.0, or
    /// one whose values came later in Open WebUI); the chat is not touched.
    pub fn adopt_chat_variables(&self, id: &str, variables: serde_json::Map<String, Value>) -> R<bool> {
        if variables.is_empty() {
            return Ok(false);
        }
        let mut adopted = false;
        self.0.disk.write(|tx| {
            let mut conv = store::get_conversation(&tx.tx, id)?;
            if conv.variables.is_empty() {
                conv.variables = variables;
                store::save_conversation(&tx.tx, &conv)?;
                tx.emit(Some(id), EventBody::ConversationUpdated(conv));
                adopted = true;
            }
            Ok(())
        })?;
        Ok(adopted)
    }

    pub fn patch_settings(&self, cmd: PatchSettings) -> R<Settings> {
        self.change_settings(cmd, true)
    }

    /// A settings change; `follow` asks the host to move the presentation's language line along a
    /// changed language (the presentation writes its own line instead).
    fn change_settings(&self, mut cmd: PatchSettings, follow: bool) -> R<Settings> {
        if let Some(person) = cmd.person.take() {
            cmd.person = Some(clean_person(person)?);
        }
        if cmd
            .language
            .as_deref()
            .is_some_and(|l| !["en", "it"].contains(&l))
        {
            return Err(StoreError::invalid("language is en or it"));
        }
        if cmd
            .appearance
            .as_deref()
            .is_some_and(|l| !["system", "light", "dark"].contains(&l))
        {
            return Err(StoreError::invalid("appearance is system, light or dark"));
        }
        if cmd
            .tool_calls
            .as_deref()
            .is_some_and(|l| !["technical", "simple", "transcript"].contains(&l))
        {
            return Err(StoreError::invalid(
                "tool_calls is technical, simple or transcript",
            ));
        }
        if let Some(Some(avatar)) = &cmd.avatar {
            let ok = [
                "data:image/png;base64,",
                "data:image/jpeg;base64,",
                "data:image/gif;base64,",
                "data:image/webp;base64,",
            ]
            .iter()
            .any(|p| avatar.starts_with(p));
            if !ok || avatar.len() > 2 * 1024 * 1024 {
                return Err(StoreError::invalid(
                    "avatar is a data URL of a PNG, JPEG, GIF or WebP up to 2 MB",
                ));
            }
        }
        if let (Some(seen), Some(marker)) = (cmd.onboarding_seen, &self.0.config.onboarding_marker) {
            let kept = if seen {
                marker.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(marker, "1\n"))
            } else {
                std::fs::remove_file(marker).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
            };
            kept.map_err(|e| StoreError::invalid(&format!("the presentation's marker: {e}")))?;
        }
        let host = self.0.config.app_language.clone();
        let host_before = host.as_ref().and_then(|l| l.english());
        if let (Some(v), Some(host)) = (&cmd.language, &host) {
            host.set(v == "en").map_err(|e| StoreError::invalid(format!("the app's language: {e}")))?;
        }
        let marker = self.0.config.onboarding_marker.clone();
        let mut language_changed = None;
        // The person's «max_tokens» when this change moves it (Open WebUI's chat gets it too).
        let mut bound_moved = None;
        let saved = self.0.disk.write(|tx| {
            let mut s = store::settings(&tx.tx)?;
            if let Some(english) = host_before {
                s.language = language_code(english).into();
            }
            if let Some(v) = cmd.language {
                if v != s.language {
                    language_changed = Some(v == "en");
                }
                s.language = v;
            }
            if let Some(v) = cmd.person {
                s.person = v;
            }
            if let Some(prompt) = cmd.system_prompt {
                s.system_prompt = prompt.filter(|p| !p.trim().is_empty());
            }
            if let Some(params) = cmd.params {
                if params.num_predict != s.params.num_predict {
                    bound_moved = Some(params.num_predict);
                }
                s.params = params;
            }
            // As today's `validate_user_variables` saves them (the API refused anything else).
            if let Some(variables) = cmd.variables {
                s.variables = variables.into_iter().map(|(k, v)| (k, v.replace("\r\n", "\n"))).collect();
            }
            if let Some(v) = cmd.onboarding_seen {
                s.onboarding_seen = v;
            }
            if let Some(marker) = &marker {
                s.onboarding_seen = marker.exists();
            }
            if let Some(v) = cmd.appearance {
                s.appearance = v;
            }
            if let Some(v) = cmd.reasoning_default {
                s.reasoning_default = v;
            }
            if let Some(v) = cmd.tool_calls {
                s.tool_calls = v;
            }
            if let Some(v) = cmd.avatar {
                s.avatar = v;
            }
            if let Some(v) = cmd.voice {
                s.voice = v;
            }
            if let Some(v) = cmd.web_search_default {
                s.web_search_default = v;
                store::save_web_search_chosen(&tx.tx, v)?;
            }
            store::save_settings(&tx.tx, &s)?;
            tx.emit(None, EventBody::SettingsUpdated(s.clone()));
            Ok(s)
        })?;
        if let (true, Some(english), Some(memory)) = (follow, language_changed, &self.0.config.person_memory) {
            memory.follow_language(english);
        }
        if let (Some(bound), Some(webui)) = (bound_moved, &self.0.config.open_webui) {
            self.0.max_tokens_open_webui.send(webui.clone(), bound);
        }
        Ok(saved)
    }

    /// Drops events older than `keep` of streams with no turn running (§5: kept ≥ 24 h).
    pub fn prune_events(&self, keep: Duration) -> R<usize> {
        Ok(self.prune_events_in(&self.0.disk, keep)? + self.prune_events_in(&self.0.memory, keep)?)
    }

    fn prune_events_in(&self, store: &Store, keep: Duration) -> R<usize> {
        let running: Vec<String> = lock(&self.0.turns).keys().cloned().collect();
        let cutoff = store::now_ms() - keep.as_millis() as i64;
        store.write(|tx| {
            let streams: Vec<(String, i64)> = {
                let mut stmt = tx.tx.prepare("SELECT stream, seq FROM streams")?;
                let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<Result<_, _>>()?
            };
            let mut dropped = 0;
            for (stream, seq) in streams {
                if running.contains(&stream) {
                    continue;
                }
                dropped += tx.tx.execute(
                    "DELETE FROM events WHERE stream = ?1 AND at < ?2",
                    rusqlite::params![stream, cutoff],
                )?;
                let first: Option<i64> = tx.tx.query_row(
                    "SELECT MIN(seq) FROM events WHERE stream = ?1",
                    [&stream],
                    |r| r.get(0),
                )?;
                tx.tx.execute(
                    "UPDATE streams SET retained_from = ?2 WHERE stream = ?1",
                    rusqlite::params![stream, first.unwrap_or(seq + 1)],
                )?;
            }
            Ok(dropped)
        })
    }
}

fn folder_exists(c: &rusqlite::Connection, id: &str) -> R<()> {
    let n: i64 = c.query_row("SELECT COUNT(*) FROM folders WHERE id = ?1", [id], |r| {
        r.get(0)
    })?;
    if n == 0 {
        return Err(StoreError::not_found("folder"));
    }
    Ok(())
}

/// The skills a question names (1.37.0): Open WebUI skill ids as its «$» picker makes them
/// (`[a-z0-9_-]+`, utils/skills.py `SKILL_ID_RE`), each once, in the order given.
fn skill_ids(given: &[String]) -> R<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for id in given {
        let ok = !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
        if !ok {
            return Err(StoreError::invalid(format!("skills: {id:?} is not an Open WebUI skill id (a-z 0-9 _ -)")));
        }
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
    if out.len() > 50 {
        return Err(StoreError::invalid("skills: at most 50"));
    }
    Ok(out)
}

fn user_message(
    conversation_id: &str,
    parent: Option<String>,
    text: &str,
    attachments: Vec<AttachmentRef>,
    client_message_id: &str,
    now: i64,
    references: Vec<Reference>,
    skills: Vec<String>,
) -> Message {
    Message {
        id: store::new_id(),
        conversation_id: conversation_id.to_string(),
        parent_id: parent,
        role: Role::User,
        status: MessageStatus::Complete,
        created_at: now,
        updated_at: now,
        model: None,
        parts: if text.is_empty() {
            vec![]
        } else {
            vec![Part::Text {
                text: text.to_string(),
            }]
        },
        attachments,
        usage: None,
        error: None,
        client_message_id: Some(client_message_id.to_string()),
        feedback: None,
        reasoning: None,
        references,
        skills,
    }
}

fn finished(m: &Message) -> TurnFinished {
    TurnFinished {
        message_id: m.id.clone(),
        status: m.status,
        error: m.error.clone(),
        usage: m.usage.clone(),
    }
}

/// A tool call still `running` when its turn ends did not report its end.
fn close_tool_calls(m: &mut Message, now: i64) {
    for part in &mut m.parts {
        if let Part::ToolCall {
            status,
            finished_at,
            ..
        } = part
        {
            if *status == ToolStatus::Running {
                *status = ToolStatus::Error;
                *finished_at = Some(now);
            }
        }
    }
}

/// Where a temporary chat's attachment bytes go: a folder beside `dir`.
fn temporary_files(dir: &std::path::Path) -> std::path::PathBuf {
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "chat".into());
    dir.with_file_name(format!("{name}-temporary"))
}

/// A saved chat's question keeps its references and its answer the cited chats' titles: naming a
/// temporary chat there would save it (1.39.0). A temporary chat may cite any chat.
fn cites_no_temporary(conversation_id: &str, references: &[Reference]) -> R<()> {
    let cited = references.iter().any(|r| matches!(r, Reference::Conversation { conversation_id } if is_temporary(conversation_id)));
    if cited && !is_temporary(conversation_id) {
        return Err(StoreError::invalid("a saved chat cannot cite a temporary one: it would be saved with it"));
    }
    Ok(())
}

fn take_title_permission(tx: &rusqlite::Transaction<'_>, id: &str) -> R<bool> {
    let Some(mut extra) = store::message_extra(tx, id)? else { return Ok(false) };
    if extra["auto_title_for"].as_str() != Some(id) {
        return Ok(false);
    }
    extra.as_object_mut().unwrap().remove("auto_title_for");
    store::set_message_extra(tx, id, &extra)?;
    Ok(true)
}

/// A provisional title until the opening answer identifies a subject or the person renames the chat.
pub fn title_from(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if line.chars().count() <= TITLE_CHARS {
        return line.to_string();
    }
    let cut: String = line.chars().take(TITLE_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

async fn until_stopped(rx: &mut watch::Receiver<bool>) {
    if rx.wait_for(|v| *v).await.is_err() {
        std::future::pending::<()>().await;
    }
}

// ------------------------------------------------------------------------------------------------
// What a runner writes through

/// The assistant message a runner writes: deltas, parts, files, cards and jobs.
#[derive(Clone)]
pub struct TurnSink {
    svc: ChatService,
    pub conversation_id: String,
    pub message_id: String,
    stop: watch::Receiver<bool>,
}

/// A card a runner asks the person (the sink fills ids, status and times).
#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub kind: Option<ApprovalKind>,
    pub job_id: Option<String>,
    pub command: Option<String>,
    pub reason: Option<String>,
    pub outside_sandbox: Option<bool>,
    pub question: Option<String>,
    pub options: Option<Vec<String>>,
    pub text: Option<String>,
    pub delegation: Option<DelegationConsentInfo>,
}

impl TurnSink {
    pub fn stopped(&self) -> bool {
        *self.stop.borrow()
    }

    /// Resolves when the person presses Stop.
    pub async fn wait_stop(&self) {
        let mut rx = self.stop.clone();
        until_stopped(&mut rx).await
    }

    pub fn stop_receiver(&self) -> watch::Receiver<bool> {
        self.stop.clone()
    }

    pub fn service(&self) -> &ChatService {
        &self.svc
    }

    /// The Open WebUI the service reads the person's Workspace from (`Config::open_webui`).
    pub fn open_webui(&self) -> Option<Arc<dyn OpenWebUi>> {
        self.svc.0.config.open_webui.clone()
    }

    /// The person's active skills for this turn, with the text of the `mentioned` ones
    /// ([`crate::composer::turn_skills`]); None without Open WebUI.
    pub fn skills(&self, mentioned: &[String]) -> Option<Result<Vec<crate::composer::Skill>, String>> {
        let webui = self.svc.0.config.open_webui.as_ref()?;
        Some(crate::composer::turn_skills(webui.as_ref(), mentioned, &self.svc.0.skill_cache))
    }

    /// The conversation's latest job, if any: its folder is where a follow-up request works.
    pub fn last_job(&self) -> R<Option<Job>> {
        let jobs = (*self.svc.store_of(&self.conversation_id)).read(|c| store::jobs_where(c, Some(&self.conversation_id), false))?;
        Ok(jobs.into_iter().next_back())
    }

    /// Update the sidebar as soon as the first turn has a subject. Consume the
    /// permission and publish the title in the same transaction, without touching
    /// chronological order, unread state, the question, or the project path.
    pub fn suggest_title(&self, subject: &str) -> R<bool> {
        let title = one_line(subject, TITLE_CHARS);
        if title.is_empty() || self.stopped() {
            return Ok(false);
        }
        let store = self.svc.store_of(&self.conversation_id);
        store.write(|tx| {
            let mut conv = store::get_conversation(&tx.tx, &self.conversation_id)?;
            if conv.current_message_id.as_deref() != Some(self.message_id.as_str())
                || self.stopped() || !take_title_permission(&tx.tx, &self.message_id)?
                || title == conv.title
            {
                return Ok(false);
            }
            conv.title = title;
            store::save_conversation(&tx.tx, &conv)?;
            tx.emit(Some(&self.conversation_id), EventBody::ConversationUpdated(conv));
            Ok(true)
        })
    }

    /// The project a job made becomes the conversation's own, announced as any change of it: a chat's
    /// project is a stored fact, never inferred from its jobs (Giuseppe 2026-12-10, option A).
    pub fn set_project(&self, project: &str) -> R<()> {
        let _scope = lock(&self.svc.0.project_actions);
        let store = &(*self.svc.store_of(&self.conversation_id));
        store.write(|tx| {
            let mut conv = store::get_conversation(&tx.tx, &self.conversation_id)?;
            if conv.project.as_deref() == Some(project) {
                return Ok(false);
            }
            conv.project = Some(project.to_string());
            store::save_conversation(&tx.tx, &conv)?;
            tx.emit(Some(&self.conversation_id), EventBody::ConversationUpdated(conv));
            Ok(true)
        }).map(|changed| {
            if changed {
                self.svc.cancel_assignments(&self.conversation_id);
            }
        })
    }

    /// Changes the live message in one transaction with its events; `f` returns whether the row
    /// must be written now (a part was added or changed) and the events.
    fn change(&self, f: impl FnOnce(&mut Message) -> R<(bool, Vec<EventBody>)>) -> R<()> {
        let store = &(*self.svc.store_of(&self.conversation_id));
        store.write(|tx| {
            let mut live = store.live();
            if !live.contains_key(&self.message_id) {
                let m = store::get_message(&tx.tx, &self.message_id)?;
                live.insert(self.message_id.clone(), m);
            }
            let m = live.get_mut(&self.message_id).expect("inserted above");
            let (save, events) = f(m)?;
            m.updated_at = store::now_ms();
            if save {
                store::save_message(&tx.tx, m)?;
            }
            drop(live);
            for e in events {
                tx.emit(Some(&self.conversation_id), e);
            }
            Ok(())
        })
    }

    fn append(&self, delta: &str, thinking: bool) -> R<()> {
        if delta.is_empty() {
            return Ok(());
        }
        let id = self.message_id.clone();
        self.change(|m| {
            let last = m.parts.len().checked_sub(1);
            let appended = match m.parts.last_mut() {
                Some(Part::Text { text }) if !thinking => {
                    text.push_str(delta);
                    true
                }
                Some(Part::Thinking {
                    text,
                    duration_ms: None,
                }) if thinking => {
                    text.push_str(delta);
                    true
                }
                _ => false,
            };
            if appended {
                let d = Delta {
                    message_id: id.clone(),
                    index: last.unwrap_or(0) as i64,
                    text: delta.to_string(),
                };
                return Ok((
                    false,
                    vec![if thinking {
                        EventBody::ThinkingDelta(d)
                    } else {
                        EventBody::TextDelta(d)
                    }],
                ));
            }
            let part = if thinking {
                Part::Thinking {
                    text: delta.to_string(),
                    duration_ms: None,
                }
            } else {
                Part::Text {
                    text: delta.to_string(),
                }
            };
            m.parts.push(part.clone());
            Ok((
                true,
                vec![EventBody::PartAdded(PartEvent {
                    message_id: id.clone(),
                    index: m.parts.len() as i64 - 1,
                    part,
                })],
            ))
        })
    }

    pub fn text(&self, delta: &str) -> R<()> {
        self.append(delta, false)
    }

    /// The answer's parts as they stand now.
    pub fn parts(&self) -> R<Vec<Part>> {
        let store = &(*self.svc.store_of(&self.conversation_id));
        if let Some(m) = store.live().get(&self.message_id) {
            return Ok(m.parts.clone());
        }
        store.read(|c| store::get_message(c, &self.message_id)).map(|m| m.parts)
    }

    /// The answer's text becomes `text` (the turn's last step: a note added, a figure guarded, a
    /// verified value). As the Open WebUI chat's outlet does, the tool calls and every other part stay
    /// and the text is one: the last text part holds it, the ones before it are emptied (indices stay,
    /// so each change is a `part.updated`). An answer with no text part gets one. The same text: nothing.
    pub fn replace_text(&self, text: &str) -> R<()> {
        let id = self.message_id.clone();
        self.change(|m| {
            let texts: Vec<usize> = m.parts.iter().enumerate().filter(|(_, p)| matches!(p, Part::Text { .. })).map(|(i, _)| i).collect();
            let now: String = texts.iter().map(|&i| if let Part::Text { text } = &m.parts[i] { text.as_str() } else { "" }).collect();
            if now == text {
                return Ok((false, vec![]));
            }
            let Some(&last) = texts.last() else {
                let part = Part::Text { text: text.to_string() };
                m.parts.push(part.clone());
                return Ok((true, vec![EventBody::PartAdded(PartEvent { message_id: id.clone(), index: m.parts.len() as i64 - 1, part })]));
            };
            let mut events = Vec::new();
            for &i in &texts {
                let want = if i == last { text } else { "" };
                if let Part::Text { text: t } = &mut m.parts[i] {
                    if t == want {
                        continue;
                    }
                    *t = want.to_string();
                }
                events.push(EventBody::PartUpdated(PartEvent { message_id: id.clone(), index: i as i64, part: m.parts[i].clone() }));
            }
            Ok((true, events))
        })
    }

    pub fn thinking(&self, delta: &str) -> R<()> {
        self.append(delta, true)
    }

    /// Closes the open thinking part with how long it took.
    pub fn thinking_done(&self, duration_ms: i64) -> R<()> {
        let id = self.message_id.clone();
        self.change(|m| {
            let Some((i, part)) = m.parts.iter_mut().enumerate().rev().find(|(_, p)| {
                matches!(
                    p,
                    Part::Thinking {
                        duration_ms: None,
                        ..
                    }
                )
            }) else {
                return Ok((false, vec![]));
            };
            if let Part::Thinking { duration_ms: d, .. } = part {
                *d = Some(duration_ms);
            }
            Ok((
                true,
                vec![EventBody::PartUpdated(PartEvent {
                    message_id: id.clone(),
                    index: i as i64,
                    part: part.clone(),
                })],
            ))
        })
    }

    /// Adds a part; returns its index.
    pub fn part(&self, part: Part) -> R<i64> {
        let id = self.message_id.clone();
        let mut index = 0;
        self.change(|m| {
            m.parts.push(part.clone());
            index = m.parts.len() as i64 - 1;
            Ok((
                true,
                vec![EventBody::PartAdded(PartEvent {
                    message_id: id.clone(),
                    index,
                    part,
                })],
            ))
        })?;
        Ok(index)
    }

    pub fn tool_start(&self, call_id: &str, name: &str, arguments: Value) -> R<i64> {
        self.part(Part::ToolCall {
            call_id: call_id.into(),
            name: name.into(),
            arguments,
            status: ToolStatus::Running,
            output: None,
            started_at: store::now_ms(),
            finished_at: None,
        })
    }

    pub fn tool_finish(&self, index: i64, ok: bool, output: Option<String>) -> R<()> {
        let id = self.message_id.clone();
        self.change(|m| {
            let Some(part) = m.parts.get_mut(index as usize) else {
                return Err(StoreError::invalid("no such part"));
            };
            if let Part::ToolCall {
                status,
                output: o,
                finished_at,
                ..
            } = part
            {
                *status = if ok {
                    ToolStatus::Ok
                } else {
                    ToolStatus::Error
                };
                *o = output;
                *finished_at = Some(store::now_ms());
            }
            Ok((
                true,
                vec![EventBody::PartUpdated(PartEvent {
                    message_id: id.clone(),
                    index,
                    part: part.clone(),
                })],
            ))
        })
    }

    pub fn notice(&self, level: NoticeLevel, text: &str) -> R<i64> {
        self.part(Part::Notice {
            level,
            text: text.into(),
        })
    }

    pub fn set_usage(&self, usage: Usage) -> R<()> {
        self.change(|m| {
            m.usage = Some(usage);
            Ok((false, vec![]))
        })
    }

    /// The reasoning this answer runs with (1.52.0).
    pub fn set_reasoning(&self, reasoning: crate::model::ReasoningUsed) -> R<()> {
        self.change(|m| {
            m.reasoning = Some(reasoning);
            Ok((true, vec![]))
        })
    }

    /// Conversation stream only. The tool and attachment parts still begin at dispatch.
    pub fn preparing_file(&self, preparing_file: bool) -> R<()> {
        self.change(|m| {
            Ok((false, vec![EventBody::TurnActivity(TurnActivity { message_id: m.id.clone(), preparing_file })]))
        })
    }

    pub fn set_model(&self, model: &str) -> R<()> {
        self.change(|m| {
            if m.model.as_deref() == Some(model) {
                return Ok((false, vec![]));
            }
            // Auto is resolved after turn.started. The live card needs the
            // actual model to offer local recovery while the job is running.
            m.model = Some(model.to_string());
            Ok((true, vec![EventBody::MessageUpdated(m.clone())]))
        })
    }

    /// Stores a file Arc made and adds it to the answer as a `file` part.
    pub fn file(
        &self,
        name: &str,
        media_type: &str,
        bytes: &[u8],
        source: AttachmentSource,
        project_path: Option<&str>,
    ) -> R<Attachment> {
        let a = crate::attachments::put(
            &self.svc,
            name,
            media_type,
            bytes,
            source,
            Some(&self.conversation_id),
            Some(&self.message_id),
            project_path,
            None,
            None,
        )?;
        self.part(Part::File {
            attachment_id: a.id.clone(),
        })?;
        Ok(a)
    }

    /// A `memory` card in this answer (1.30.0): the proposal `text` for the person to confirm. Nothing
    /// waits on it; it stays pending after the turn, until answered or its time is up.
    pub fn propose_memory(&self, text: &str) -> R<Approval> {
        let wait = (self.svc.0.config.approval_wait)();
        let ask = Ask { kind: Some(ApprovalKind::Memory), text: Some(text.to_string()), ..Ask::default() };
        self.svc.request_approval(Some(&self.conversation_id), Some(&self.message_id), None, ask, wait)
    }

    /// The conversation's `memory` cards still waiting for the person.
    pub fn pending_memory_cards(&self) -> R<Vec<Approval>> {
        let now = store::now_ms();
        let cards = (*self.svc.store_of(&self.conversation_id)).read(|c| store::approvals_with(c, Some(&self.conversation_id), Some("pending")))?;
        Ok(cards.into_iter().filter(|a| a.kind == ApprovalKind::Memory && a.expires_at > now).collect())
    }

    /// Asks the person; `None` when unanswered in time (a no / «Decidi tu») or stopped.
    pub async fn ask(&self, ask: Ask) -> R<Option<ApprovalAnswer>> {
        let wait = (self.svc.0.config.approval_wait)();
        let now = store::now_ms();
        let approval = Approval {
            id: store::new_id(),
            conversation_id: Some(self.conversation_id.clone()),
            message_id: Some(self.message_id.clone()),
            job_id: ask.job_id,
            kind: ask.kind.unwrap_or(ApprovalKind::Question),
            status: ApprovalStatus::Pending,
            created_at: now,
            expires_at: now + wait.as_millis() as i64,
            command: ask.command,
            reason: ask.reason,
            outside_sandbox: ask.outside_sandbox,
            question: ask.question,
            options: ask.options,
            text: ask.text,
            delegation: ask.delegation,
            answer: None,
        };
        let (answered, answer_rx) = oneshot::channel();
        lock(&self.svc.0.waiters).insert(approval.id.clone(), answered);
        let store = &(*self.svc.store_of(&self.conversation_id));
        let id = self.message_id.clone();
        let saved = store.write(|tx| {
            store::save_approval(&tx.tx, &approval, None)?;
            let mut live = store.live();
            if let Some(m) = live.get_mut(&id) {
                m.parts.push(Part::Approval {
                    approval_id: approval.id.clone(),
                });
                m.updated_at = now;
                store::save_message(&tx.tx, m)?;
                let index = m.parts.len() as i64 - 1;
                drop(live);
                tx.emit(
                    Some(&self.conversation_id),
                    EventBody::PartAdded(PartEvent {
                        message_id: id.clone(),
                        index,
                        part: Part::Approval {
                            approval_id: approval.id.clone(),
                        },
                    }),
                );
            }
            tx.emit(
                Some(&self.conversation_id),
                EventBody::ApprovalRequested(approval.clone()),
            );
            Ok(())
        });
        if let Err(e) = saved {
            lock(&self.svc.0.waiters).remove(&approval.id);
            return Err(e);
        }
        let mut stop = self.stop.clone();
        tokio::select! {
            answer = answer_rx => Ok(answer.ok()),
            _ = tokio::time::sleep(wait) => {
                self.svc.resolve_unanswered(&approval.id, ApprovalStatus::Expired);
                Ok(None)
            }
            _ = until_stopped(&mut stop) => {
                self.svc.resolve_unanswered(&approval.id, ApprovalStatus::Withdrawn);
                Ok(None)
            }
        }
    }

    /// Starts a project job in this turn: a `job` part, `job.started`, and from now on a send in
    /// this conversation arrives on the returned receiver as a correction.
    pub fn start_job(
        &self,
        project: &str,
        project_dir: &str,
    ) -> R<(JobSink, mpsc::UnboundedReceiver<String>)> {
        let now = store::now_ms();
        let job = Job {
            id: store::new_id(),
            conversation_id: self.conversation_id.clone(),
            message_id: self.message_id.clone(),
            request: None,
            project: project.into(),
            project_dir: project_dir.into(),
            status: JobStatus::Running,
            started_at: now,
            finished_at: None,
            progress: None,
            updates: vec![],
            steps: vec![],
            changes: vec![],
            delivery: None,
            error: None,
            undone: None,
        };
        let store = &(*self.svc.store_of(&self.conversation_id));
        let job = store.write(|tx| {
            let job = Job { request: store::request_of(&tx.tx, &job.message_id)?, ..job };
            store::save_job(&tx.tx, &job)?;
            tx.emit(
                Some(&self.conversation_id),
                EventBody::JobStarted(job.clone()),
            );
            Ok(job)
        })?;
        self.part(Part::Job {
            job_id: job.id.clone(),
        })?;
        let (tx, rx) = mpsc::unbounded_channel();
        if let Some(active) = lock(&self.svc.0.turns).get_mut(&self.conversation_id) {
            if active.message_id == self.message_id && !active.stopping {
                active.corrections = Some(JobInbox {
                    job_id: job.id.clone(),
                    sender: tx,
                    anchors: vec![self.message_id.clone()],
                    parent: self.message_id.clone(),
                });
            }
        }
        let sink = JobSink {
            svc: self.svc.clone(),
            conversation_id: self.conversation_id.clone(),
            job_id: job.id.clone(),
            stop: self.stop.clone(),
            last_progress: Mutex::new(None),
        };
        Ok((sink, rx))
    }
}

/// What a running project job reports.
pub struct JobSink {
    svc: ChatService,
    pub conversation_id: String,
    pub job_id: String,
    stop: watch::Receiver<bool>,
    last_progress: Mutex<Option<(Instant, JobProgress)>>,
}

impl JobSink {
    pub fn stopped(&self) -> bool {
        *self.stop.borrow()
    }

    pub fn stop_receiver(&self) -> watch::Receiver<bool> {
        self.stop.clone()
    }

    fn change(&self, f: impl FnOnce(&mut Job) -> Option<EventBody>) -> R<()> {
        let store = &(*self.svc.store_of(&self.conversation_id));
        store.write(|tx| {
            let mut job = store::get_job(&tx.tx, &self.job_id)?;
            if let Some(event) = f(&mut job) {
                if job.status != JobStatus::Running { restart::remove(&tx.tx, &job.id)?; }
                store::save_job(&tx.tx, &job)?;
                tx.emit(Some(&self.conversation_id), event);
            }
            Ok(())
        })
    }

    /// Once a second for counters. A file transition cannot wait for the next
    /// token because most of the file may arrive as a single completed call.
    pub fn progress(&self, progress: JobProgress) -> R<()> {
        {
            let mut last = lock(&self.last_progress);
            if let Some((at, previous)) = last.as_ref() {
                let preparing = |p: &JobProgress| matches!(p.phase.as_str(), "preparing_file" | "preparing_edit");
                let boundary = previous.phase != progress.phase && (preparing(previous) || preparing(&progress));
                if *previous == progress || (!boundary && at.elapsed() < Duration::from_secs(1)) {
                    return Ok(());
                }
            }
            *last = Some((Instant::now(), progress.clone()));
        }
        let id = self.job_id.clone();
        self.change(|job| {
            job.progress = Some(progress.clone());
            Some(EventBody::JobProgress(JobProgressEvent {
                job_id: id,
                progress,
            }))
        })
    }

    /// Only the chat owns the ids. A later question can arrive during generation, so
    /// anchor the reply to the last correction actually included in the model's turn.
    pub fn update(&self, text: &str, received: usize) -> R<()> {
        let turns = lock(&self.svc.0.turns);
        let after = turns.get(&self.conversation_id)
            .filter(|a| !a.stopping)
            .and_then(|a| a.corrections.as_ref())
            .filter(|inbox| inbox.job_id == self.job_id)
            .and_then(|inbox| inbox.anchors.get(received))
            .ok_or_else(|| StoreError::invalid("No active project message for this update"))?;
        let update = JobUpdate { at: store::now_ms(), after_message_id: after.clone(), text: text.into() };
        self.change(|job| {
            job.updates.push(update.clone());
            Some(EventBody::JobUpdate(JobUpdateEvent { job_id: self.job_id.clone(), update }))
        })
    }

    /// A journal row began or ended (same `seq`: the row is replaced); the job keeps the last 60.
    pub fn step(&self, step: JobStep) -> R<()> {
        let id = self.job_id.clone();
        self.change(|job| {
            match job.steps.iter_mut().find(|s| s.seq == step.seq) {
                Some(s) => *s = step.clone(),
                None => job.steps.push(step.clone()),
            }
            // Over 60: a finished turn's reasoning goes first, the oldest first, so it never
            // pushes out a step that ran (B13, 1.56.0); then the oldest rows.
            let mut extra = job.steps.len().saturating_sub(STEPS_KEPT);
            while extra > 0 {
                let Some(i) = job.steps.iter().position(|s| {
                    s.kind == JobStepKind::Thinking && s.status != ToolStatus::Running
                }) else {
                    break;
                };
                job.steps.remove(i);
                extra -= 1;
            }
            job.steps.drain(..extra);
            Some(EventBody::JobStep(JobStepEvent { job_id: id, step }))
        })
    }

    /// A project file changed; diffs bounded as the live view's (8,000 characters, 12 cards,
    /// 40,000 characters per job).
    pub fn file_changed(&self, mut change: FileChange) -> R<()> {
        let id = self.job_id.clone();
        self.change(|job| {
            job.changes.retain(|c| c.path != change.path);
            if let Some(diff) = change.diff.take() {
                let used: usize = job
                    .changes
                    .iter()
                    .filter_map(|c| c.diff.as_ref())
                    .map(|d| d.chars().count())
                    .sum();
                let cards = job.changes.iter().filter(|c| c.diff.is_some()).count();
                let room = DIFF_TOTAL.saturating_sub(used).min(DIFF_CHARS);
                if cards >= DIFF_CARDS || room == 0 {
                    change.diff_truncated = true;
                } else if diff.chars().count() > room {
                    change.diff = Some(diff.chars().take(room).collect());
                    change.diff_truncated = true;
                } else {
                    change.diff = Some(diff);
                }
            }
            job.changes.push(change.clone());
            Some(EventBody::JobFileChanged(JobFileEvent {
                job_id: id,
                change,
            }))
        })
    }

    /// Each changed file's lines added and removed over the whole change (path, plus, minus), as the
    /// journal's review counts them: the card's totals are then true beyond the diffs kept for display
    /// (0.5's «N files · +X −Y»). A path the job did not report is left out. One write, one event per file.
    pub fn line_counts(&self, counts: &[(String, Option<u64>, Option<u64>)]) -> R<()> {
        let id = self.job_id.clone();
        let store = &(*self.svc.store_of(&self.conversation_id));
        store.write(|tx| {
            let mut job = store::get_job(&tx.tx, &self.job_id)?;
            let mut changed = Vec::new();
            for change in job.changes.iter_mut() {
                let Some((_, plus, minus)) = counts.iter().find(|(p, _, _)| *p == change.path) else { continue };
                if change.plus != *plus || change.minus != *minus {
                    (change.plus, change.minus) = (*plus, *minus);
                    changed.push(change.clone());
                }
            }
            if !changed.is_empty() {
                store::save_job(&tx.tx, &job)?;
                for change in changed {
                    tx.emit(Some(&self.conversation_id), EventBody::JobFileChanged(JobFileEvent { job_id: id.clone(), change }));
                }
            }
            Ok(())
        })
    }

    /// Ends the job: `delivered` with its delivery, `stopped` or `failed`.
    pub fn finish(
        &self,
        status: JobStatus,
        delivery: Option<Delivery>,
        error: Option<String>,
    ) -> R<Job> {
        let status = if self.stopped() && status != JobStatus::Delivered {
            JobStatus::Stopped
        } else {
            status
        };
        // Corrections stop going to the job before `job.finished` is written (the turns lock
        // orders this with sends): a send after it is queued. Words that reached the receiver
        // before stay there for the runner to read after the job.
        let mut turns = lock(&self.svc.0.turns);
        if let Some(active) = turns.get_mut(&self.conversation_id) {
            if active
                .corrections
                .as_ref()
                .is_some_and(|inbox| inbox.job_id == self.job_id)
            {
                active.corrections = None;
            }
        }
        let mut out = None;
        self.change(|job| {
            job.status = status;
            job.delivery = delivery;
            job.error = error;
            job.finished_at = Some(store::now_ms());
            out = Some(job.clone());
            Some(EventBody::JobFinished(job.clone()))
        })?;
        drop(turns);
        out.ok_or_else(|| StoreError::not_found("job"))
    }
}

/// `json!` of an error body.
pub fn error_body(code: &str, message: &str) -> Value {
    json!({"error": {"code": code, "message": message}})
}

/// `text` on one line (runs of white space, line and paragraph separators as one space), cut at
/// `limit` characters with `…` (the 0.5 app's `oneLine`).
fn language_code(english: bool) -> &'static str {
    if english {
        "en"
    } else {
        "it"
    }
}

fn busy(message: &str) -> StoreError {
    StoreError::new("busy", message)
}

pub fn one_line(text: &str, limit: usize) -> String {
    let line = text.split(|c: char| c.is_whitespace() || c == '\u{2028}' || c == '\u{2029}').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(limit) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line,
    }
}

/// The person's answers bounded: one line each, the folder an absolute path or none.
fn clean_person(p: Person) -> R<Person> {
    let folder = match p.projects_folder.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(f) if f.starts_with('/') && f.len() <= 1024 && !f.chars().any(char::is_control) => Some(f.to_string()),
        Some(_) => return Err(StoreError::invalid("projects_folder is an absolute path of at most 1024 bytes")),
    };
    let given = |v: Option<String>, limit: usize| v.map(|v| one_line(&v, limit)).filter(|v| !v.is_empty());
    let birth_date = given(p.birth_date, NAME_CHARS);
    if birth_date.as_deref().is_some_and(|d| crate::controls::calendar_day(d).is_none()) {
        return Err(StoreError::invalid("birth_date is a real calendar day, YYYY-MM-DD"));
    }
    Ok(Person {
        name: one_line(&p.name, NAME_CHARS),
        call_name: one_line(&p.call_name, CALL_NAME_CHARS),
        about: one_line(&p.about, ABOUT_CHARS),
        projects_folder: folder,
        email: given(p.email, NAME_CHARS),
        bio: given(p.bio, ABOUT_CHARS),
        gender: given(p.gender, NAME_CHARS),
        birth_date,
    })
}

/// `~/Code` for a folder in the home folder.
fn display_path(path: &str) -> String {
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && path == home => "~".into(),
        Ok(home) if !home.is_empty() && path.starts_with(&format!("{home}/")) => format!("~{}", &path[home.len()..]),
        _ => path.to_string(),
    }
}

/// The presentation's memory lines, in the language the person chose, first person as the lines a
/// person writes in chat: one per subject, `None` for a subject left empty (its old line goes).
pub fn memory_lines(p: &Person, english: bool) -> Vec<MemoryLine> {
    let line = |key: &str, text: Option<String>| MemoryLine { key: key.into(), text };
    let call = if p.call_name.is_empty() || p.call_name == p.name {
        String::new()
    } else if english {
        format!(" Call me {}.", p.call_name)
    } else {
        format!(" Chiamami {}.", p.call_name)
    };
    let name = (!p.name.is_empty()).then(|| if english { format!("My name is {}.{call}", p.name) } else { format!("Mi chiamo {}.{call}", p.name) });
    let language = if english { LANGUAGE_LINES[2] } else { LANGUAGE_LINES[1] };
    let about = (!p.about.is_empty()).then(|| if english { format!("About me and Earendel: {}", p.about) } else { format!("Di me e di Earendel: {}", p.about) });
    let folder = p.projects_folder.as_deref().map(|f| {
        let shown = one_line(&display_path(f), 200);
        if english { format!("My projects are in {shown}.") } else { format!("I miei progetti sono in {shown}.") }
    });
    vec![line("name", name), line("language", Some(language.into())), line("about", about), line("folder", folder)]
}

/// The presentation's fixed last line, in the chosen language.
pub fn fixed_greeting(name: &str, english: bool) -> String {
    match (english, name.is_empty()) {
        (true, true) => "Nice to meet you. I'm ready when you are.".into(),
        (true, false) => format!("Nice to meet you, {name}. I'm ready when you are."),
        (false, true) => "Piacere di conoscerti. Quando vuoi, sono qui.".into(),
        (false, false) => format!("Piacere, {name}. Quando vuoi, sono qui."),
    }
}

/// The model's prompt: only the name and the language, nothing else the person answered.
pub fn greeting_prompt(name: &str, english: bool) -> String {
    let name = one_line(name, CALL_NAME_CHARS);
    if english {
        let name = if name.is_empty() { "the person".to_string() } else { name };
        format!("You are Arc, Earendel's assistant. Greet {name} in English, in a single short and warm sentence, with no questions and no emoji.")
    } else {
        let name = if name.is_empty() { "la persona".to_string() } else { name };
        format!("Sei Arc, l’assistente di Earendel. Saluta {name} in italiano, in una sola frase breve e calda, senza domande, senza emoji.")
    }
}

/// The model's reply made safe to show: its first line after any thinking, without markup marks or
/// quotes, 4 to 160 characters and no `<`; None when nothing usable is left.
pub fn clean_greeting(reply: &str) -> Option<String> {
    let text = reply.rsplit_once("</think>").map_or(reply, |(_, after)| after);
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let line = line.trim_matches(|c: char| "\"“”«»*_#` ".contains(c));
    let n = line.chars().count();
    ((4..=160).contains(&n) && !line.contains('<')).then(|| line.to_string())
}

/// The values `PATCH /preferences` takes (6b's B.4 list and, since 1.24.0, the look's table): the
/// app's choices, absolute paths, folder names, shortcuts as the app stores them, and terminal
/// variables by today's rules.
fn check_preferences(p: &PatchPreferences) -> R<()> {
    const PATH_CHARS: usize = 4096;
    const ENTRIES: usize = 200;
    let absolute = |path: &str| path.starts_with('/') && path.len() <= PATH_CHARS && !path.contains('\0');
    let refuse = |why: &str| Err(StoreError::invalid(why.to_string()));
    if p.auto_archive_days.is_some_and(|d| ![0, 7, 14, 30, 60, 90].contains(&d)) {
        return refuse("EarendelAutoArchiveDays is 0, 7, 14, 30, 60 or 90");
    }
    if p.voice_max_seconds.is_some_and(|s| ![0, 30, 60, 120, 300].contains(&s)) {
        return refuse("EarendelVoiceMaxSeconds is 0, 30, 60, 120 or 300");
    }
    if p.voice_language.as_deref().is_some_and(|l| !["auto", "it", "en"].contains(&l)) {
        return refuse("EarendelVoiceLanguage is auto, it or en");
    }
    if p.work_folder.as_deref().is_some_and(|f| !f.is_empty() && !absolute(f)) {
        return refuse("EarendelWorkFolder is an absolute path or empty");
    }
    if p.repo_roots.as_ref().is_some_and(|r| r.len() > ENTRIES || !r.iter().all(|f| absolute(f))) {
        return refuse("EarendelRepoRoots are absolute paths");
    }
    let folder_name = |n: &String| !n.trim().is_empty() && n.len() <= 255 && !n.contains('/') && !n.contains('\0');
    if p.repo_excludes.as_ref().is_some_and(|e| e.len() > ENTRIES || !e.iter().all(folder_name)) {
        return refuse("EarendelRepoExcludes are folder names");
    }
    if let Some(shortcuts) = &p.shortcuts {
        let id = |k: &String| !k.is_empty() && k.len() <= 64;
        if shortcuts.len() > ENTRIES || !shortcuts.iter().all(|(k, v)| id(k) && (v.is_empty() || stored_shortcut(v))) {
            return refuse("EarendelShortcuts maps a command id to \"\" or a key like \"command+45\"");
        }
    }
    if p.custom_accent.as_deref().is_some_and(|s| {
        s.len() != 7 || !s.starts_with('#') || !s.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
    }) {
        return refuse("EarendelCustomAccent must be an sRGB color in #RRGGBB format");
    }
    // The look and the window (1.24.0): each a choice of today's app, or a bounded text or list.
    let choices: [(&str, &Option<String>, &[&str]); 19] = [
        ("EarendelLanguage", &p.language, &["system", "it", "en"]),
        ("EarendelPersonAvatar", &p.person_avatar, &["initials", "image"]),
        ("EarendelArcAvatar", &p.arc_avatar, &["circle", "particles"]),
        ("EarendelSetupSky", &p.setup_sky, &["nebulosa", "polvere"]),
        (
            "EarendelTheme",
            &p.theme,
            &["earendel", "notte", "carta", "ardesia", "catppuccin", "solarized", "everforest", "nord", "rosepine", "tokyonight", "one", "helix", "caldera"],
        ),
        ("EarendelAccent", &p.accent, &["earendel", "indigo", "sage", "plum", "graphite", "orange", "coral", "raspberry", "gold", "custom"]),
        ("EarendelInterfaceFont", &p.interface_font, &["system", "rounded", "serif", "avenir", "charter"]),
        ("EarendelLineSpacing", &p.line_spacing, &["tight", "normal", "airy"]),
        ("EarendelCodeFont", &p.code_font, &["sfMono", "menlo", "monaco", "courier"]),
        ("EarendelDensity", &p.density, &["comfortable", "compact"]),
        ("EarendelComposerStyle", &p.composer_style, &["claude", "codex"]),
        ("EarendelChatWidth", &p.chat_width, &["narrow", "medium", "full"]),
        ("EarendelTranscriptView", &p.transcript_view, &["normal", "reasoning", "detailed"]),
        ("EarendelDiffView", &p.diff_view, &["open", "closed", "hidden"]),
        ("EarendelViewMode", &p.view_mode, &["simple", "advanced"]),
        ("EarendelSessionGrouping", &p.session_grouping, &["date", "project", "status"]),
        ("EarendelSessionOrder", &p.session_order, &["recent", "created", "title"]),
        ("EarendelSessionState", &p.session_state, &["all", "working", "unread", "attention", "quiet"]),
        ("EarendelPanelSelected", &p.panel_selected, &["", "changes", "browser", "files", "terminal", "activity"]),
    ];
    for (key, value, allowed) in choices {
        if value.as_deref().is_some_and(|v| !allowed.contains(&v)) {
            return refuse(&format!("{key} is one of: {}", allowed.join(", ")));
        }
    }
    let numbers: [(&str, Option<i64>, &[i64]); 3] = [
        ("EarendelInterfaceScale", p.interface_scale, &[90, 100, 110, 125, 150, 175]),
        ("EarendelChatTextSize", p.chat_text_size, &[85, 100, 115, 130, 150]),
        ("EarendelCodeSize", p.code_size, &[12, 13, 14, 15, 16, 18]),
    ];
    for (key, value, allowed) in numbers {
        if value.is_some_and(|v| !allowed.contains(&v)) {
            let allowed: Vec<String> = allowed.iter().map(i64::to_string).collect();
            return refuse(&format!("{key} is one of: {}", allowed.join(", ")));
        }
    }
    const TEXT_CHARS: usize = 1000;
    for (key, value) in [("EarendelPersonInitials", &p.person_initials), ("EarendelTerminalFont", &p.terminal_font)] {
        if value.as_ref().is_some_and(|v| v.chars().count() > TEXT_CHARS || v.contains('\0')) {
            return refuse(&format!("{key} is at most {TEXT_CHARS} characters"));
        }
    }
    // A font family's name is one line (`TerminalFont.choices` lists the Mac's families).
    if p.terminal_font.as_deref().is_some_and(|f| f.chars().any(char::is_control)) {
        return refuse("EarendelTerminalFont is a font family's name, one line");
    }
    if p.session_selected.is_some_and(|i| !(0..ENTRIES as i64).contains(&i)) {
        return refuse("EarendelSessionSelected is a tab's index, 0 to 199");
    }
    if p.session_tabs.as_ref().is_some_and(|t| t.len() > ENTRIES || t.iter().any(|id| id.len() > 128 || id.contains('\0'))) {
        return refuse("EarendelSessionTabs are at most 200 conversation ids");
    }
    let panels = ["changes", "browser", "files", "terminal", "activity"];
    if p.panel_tabs.as_ref().is_some_and(|t| t.len() > ENTRIES || !t.iter().all(|k| panels.contains(&k.as_str()))) {
        return refuse(&format!("EarendelPanelTabs are panels: {}", panels.join(", ")));
    }
    if p.quick_entry_shortcut.as_deref().is_some_and(|v| !v.is_empty() && !stored_shortcut(v)) {
        return refuse("EarendelQuickEntryShortcut is \"\" or a key like \"control+option+49\"");
    }
    if p.added_models.as_ref().is_some_and(|m| m.len() > ENTRIES || !m.iter().all(|f| absolute(f))) {
        return refuse("EarendelAddedModels are absolute paths");
    }
    // The sidebar's projects (1.60.0), bounded as the page checks them (prefs.ts `checked`, lengths
    // in UTF-16 units): lists of at most 200 ids up to 4096, names up to 64 by ids up to 64.
    let units = |s: &str| s.encode_utf16().count();
    let ids = |l: &Option<Vec<String>>| l.as_ref().is_some_and(|l| l.len() > ENTRIES || l.iter().any(|id| units(id) > PATH_CHARS || id.contains('\0')));
    if ids(&p.project_order) {
        return refuse("EarendelProjectOrder is at most 200 project ids");
    }
    if ids(&p.projects_folded) {
        return refuse("EarendelProjectsFolded is at most 200 project ids");
    }
    if p.project_names.as_ref().is_some_and(|m| {
        m.len() > ENTRIES || m.iter().any(|(k, v)| k.is_empty() || units(k) > 64 || units(v) > 64 || k.contains('\0') || v.contains('\0'))
    }) {
        return refuse("EarendelProjectNames maps a project id to a name, each at most 64 characters");
    }
    if let Some(text) = &p.terminal_env {
        if text.len() > 16 * 1024 {
            return refuse("EarendelTerminalEnv is at most 16 KB");
        }
        let (_, problems) = crate::workspace::shell::preference_env(text);
        if !problems.is_empty() {
            return refuse(&format!("EarendelTerminalEnv: {}", problems.join("; ")));
        }
    }
    Ok(())
}

/// A shortcut as the app stores it (QuickEntry.swift `stored`): modifier names, then a key code
/// below 128, joined by `+`.
fn stored_shortcut(v: &str) -> bool {
    let mut parts: Vec<&str> = v.split('+').collect();
    let Some(code) = parts.pop() else { return false };
    code.parse::<u32>().is_ok_and(|c| c < 128) && parts.iter().all(|m| ["control", "option", "shift", "command"].contains(m))
}

/// `job_id`'s `undone` (1.56.0): `true` after an undo, absent again after its redo. A job the store
/// does not hold (removed with its conversation) is left alone.
fn mark_undone(tx: &rusqlite::Transaction<'_>, job_id: &str, undone: bool) -> R<()> {
    let job = match store::get_job(tx, job_id) {
        Ok(job) => job,
        Err(e) if e.code == "not_found" => return Ok(()),
        Err(e) => return Err(e),
    };
    let undone = undone.then_some(true);
    if job.undone != undone {
        store::save_job(tx, &Job { undone, ..job })?;
    }
    Ok(())
}
