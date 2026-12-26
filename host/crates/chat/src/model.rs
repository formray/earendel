//! The contract's types (docs/0.5.0/chat-protocol.md §3–§5). Every type a client sees is here, and
//! the TypeScript in `contract/chat/v1/` is generated from these (feature `ts`). Times are
//! milliseconds since the epoch, durations milliseconds.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `PROTOCOL_VERSION` of the TypeScript contract and of `GET /system` and `hello`.
pub const PROTOCOL: &str = "1.67.0";
/// The characters of a job's request ([`Job::request`]).
pub const REQUEST_CHARS: usize = 500;
/// The presentation's answer-language lines, exactly as it writes them in either language: a memory
/// line is the presentation's own (and follows Settings › Language) only while it is one of these.
pub const LANGUAGE_LINES: [&str; 4] = ["Rispondimi in inglese.", "Rispondimi in italiano.", "Answer me in English.", "Answer me in Italian."];
/// Limits of the person's answers, in characters (one line each; a longer one is cut and ends in `…`).
pub const NAME_CHARS: usize = 80;
pub const CALL_NAME_CHARS: usize = 60;
pub const ABOUT_CHARS: usize = 200;
/// A rating's note (`Feedback.note`).
pub const NOTE_CHARS: usize = 1000;
/// What one `POST /voice/speak` reads.
pub const SPEAK_CHARS: usize = 4000;

/// A switch that is on unless the stored value says otherwise.
fn on() -> bool {
    true
}

macro_rules! contract {
    ($($item:item)*) => {
        $(
            #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
            $item
        )*
    };
}

contract! {

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub pinned: bool,
    pub archived: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_read_at: Option<i64>,
    /// Memoria for this chat: the person's confirmed entries reach its answers (on by default;
    /// `PATCH {"personal_memory": false}` turns it off for this chat only). Kept in agreement with
    /// the Open WebUI chat's per-chat marker (`PersonMemory::set_chat`, `chat_off`).
    #[serde(default = "on")]
    pub personal_memory: bool,
    /// The person's own system prompt for this chat (Controls): it reaches every answer right after
    /// Arc's head, as the Open WebUI chat's Controls prompt does. Absent when none is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
    /// The person's model parameters for this chat (Controls); `{}` when none is set.
    #[serde(default)]
    pub params: ChatParams,
    /// This chat's values for its prompt's `{{chat.variables.…}}` (the form above the composer,
    /// 1.34.0), as given; `{}` when none is set.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(type = "{ [key in string]: unknown }"))]
    pub variables: serde_json::Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_from: Option<ImportedFrom>,
    /// The last event seq of this conversation's stream.
    pub seq: i64,
    /// A temporary chat (1.39.0, id `temporary:…`): held only in the host's memory, never in the
    /// list, the archive or the search, gone when the host restarts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub temporary: bool,
}

/// A chat's model parameters (Controls › Advanced Params): the engine's sampling options by their
/// own names, and `num_predict`, the most tokens one answer writes (Controls' «Max Tokens»). A name
/// not here is refused (`num_ctx` among them: the context is the engine's, never below 256K).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct ChatParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_k: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_p: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typical_p: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat_penalty: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat_last_n: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence_penalty: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency_penalty: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirostat: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirostat_tau: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirostat_eta: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub num_predict: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ImportedFrom {
    pub source: String,
    pub id: String,
    pub imported_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MessageStatus {
    Queued,
    Running,
    Complete,
    Stopped,
    Failed,
    Empty,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Message {
    pub id: String,
    pub conversation_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub role: Role,
    pub status: MessageStatus,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub parts: Vec<Part>,
    pub attachments: Vec<AttachmentRef>,
    /// What the person named with a question (1.36.0): another chat, a project file; left out when
    /// none. A `{conversation_id}` stays context for every later turn of the branch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Vec<Reference>>", optional))]
    pub references: Vec<Reference>,
    /// The Open WebUI skills a question named with «$» (1.37.0), by id; left out when none. Each
    /// stays in the context of every later turn of the branch, as today's `<$id|label>` tag does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Vec<String>>", optional))]
    pub skills: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_message_id: Option<String>,
    /// The person's rating of an answer (`POST /messages/{id}/feedback`, 1.14.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback: Option<Feedback>,
    /// The reasoning an answer ran with (1.52.0); left out on questions and on answers from before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<ReasoningUsed>,
}

/// An answer's reasoning (1.52.0): `chosen` is the level the send or the chat named, none for
/// Automatic; `used` is what the turn applied: `off`, `on` (a plain switch) or the level's id.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ReasoningUsed {
    pub chosen: Option<String>,
    pub used: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Rating {
    Good,
    Bad,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Feedback {
    pub rating: Rating,
    /// What the person added, one paragraph (`NOTE_CHARS`; longer is cut and ends in "…").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub at: i64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Running,
    Ok,
    Error,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NoticeLevel {
    Info,
    Warning,
    Error,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Part {
    Text {
        text: String,
    },
    Thinking {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_ms: Option<i64>,
    },
    ToolCall {
        call_id: String,
        name: String,
        #[cfg_attr(feature = "ts", ts(type = "unknown"))]
        arguments: Value,
        status: ToolStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
        started_at: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        finished_at: Option<i64>,
    },
    File {
        attachment_id: String,
    },
    Job {
        job_id: String,
    },
    Approval {
        approval_id: String,
    },
    Notice {
        level: NoticeLevel,
        text: String,
    },
    /// What the answer's `[n]` names (1.38.0): the other chats its turn read, numbered as the
    /// model read them. Added once, before any text; only the host's own steps (`view_file`,
    /// `search_document`, 1.45.2) may come before it.
    Sources {
        sources: Vec<Source>,
    },
}

/// One thing an answer may cite as `[index]` (1.38.0).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Source {
    pub index: u32,
    pub kind: SourceKind,
    /// `kind: "chat"`: the chat read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    /// `kind: "file"`: the attachment read (1.42.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment_id: Option<String>,
    /// `kind: "knowledge"`: what «#» named of Open WebUI's knowledge (1.48.0), a knowledge base
    /// (`collection`) or one of its files (`file`)...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knowledge_kind: Option<KnowledgeKind>,
    /// ...and its id in Open WebUI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knowledge_id: Option<String>,
    /// `kind: "web"`: the web page attached by its address, its address (1.49.0; an attachment, with
    /// its `attachment_id`, since 1.50.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Its title (a file: its name; a web page: its address) when the turn read it.
    pub title: String,
    /// What the model read of it, in order (1.45.0): a file's whole text or the passages its question
    /// found, a card or a table's text, a chat's text; as b17's `sources[].document`. None when not
    /// known (an answer from before 1.45.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passages: Option<Vec<String>>,
}

/// What a source is; a client treats an unknown kind as "other".
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Chat,
    /// A file the branch's questions attached (1.42.0).
    File,
    /// Open WebUI's knowledge the branch's questions named with «#» (1.48.0); a folder's files too
    /// (1.49.0), each its own source.
    Knowledge,
    /// A web page the branch's questions attached by its address (`POST /attachments/url`), its text
    /// read once when attached (1.49.0, 1.50.0).
    Web,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Usage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_tokens: Option<i64>,
    // Prefix already in the local model slot, separate from newly evaluated tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_tokens: Option<i64>,
    // From the first chat request to the first nonempty reasoning, text or tool chunk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_token_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion_tokens: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_per_second: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AttachmentRef {
    pub attachment_id: String,
    pub name: String,
    pub media_type: String,
    pub size: i64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentSource {
    Upload,
    Url,
    Arc,
    Job,
    Import,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TextStatus {
    None,
    Pending,
    Ready,
    Failed,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub media_type: String,
    pub size: i64,
    pub sha256: String,
    pub created_at: i64,
    pub source: AttachmentSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub text_status: TextStatus,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Folder {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub expanded: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Running,
    Stopping,
    Delivered,
    Stopped,
    Failed,
}

/// The job runner's bounded progress snapshot (`developer_jobs::clean_job_progress`), same keys.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct JobProgress {
    pub phase: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round_limit: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_bytes: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_bytes: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks_started: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks_completed: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks_passed: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks_failed: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_elapsed_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_event_age_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_fragment_age_ms: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JobStepKind {
    Tool,
    Command,
    Check,
    Note,
    Plan,
    /// One model turn's reasoning: `title` its first sentence, `detail` the reasoning, `running` while the
    /// model thinks (1.56.0).
    Thinking,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JobStep {
    pub seq: i64,
    pub at: i64,
    pub kind: JobStepKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub status: ToolStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FileChange {
    pub path: String,
    pub change: ChangeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    pub diff_truncated: bool,
    /// Lines added and removed by the whole change, from the project's journal when the job ends
    /// (1.57.0); absent while it runs and for a file without lines (a picture, a binary).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plus: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minus: Option<u64>,
}

/// The run a delivery quotes in its details («During the checks `…` printed …»): the command as the
/// person runs it and all that the job's run of it printed (1.59.0).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DeliveredRun {
    pub command: String,
    pub output: String,
    /// How it ended, in [`Delivery::runs`] (1.61.0); absent in `run` and when the run reported none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DeliveredCommand {
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tail: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DeliveryCheck {
    pub name: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// What a job delivered: facts only, no verdict (founder decision 2026-11-25).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Delivery {
    /// The host's first sentence of the delivery, as 0.5's answer began: what happened («Done.», or
    /// the limit the job stopped at) and what was made, with how to open or run it, in the app's
    /// language when the job delivered. None from a host that does not write it (1.54.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headline: Option<String>,
    pub summary: String,
    pub files: Vec<AttachmentRef>,
    pub commands: Vec<DeliveredCommand>,
    pub checks: Vec<DeliveryCheck>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how_to_run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_url: Option<String>,
    /// The limit the job stopped at before finishing, with its files delivered as they were
    /// (`turn_limit`, `time_limit`, `no_progress`, `no_tool_calls`, `model_failed`, `cut_off`,
    /// `error`): the card says it stopped, never that it finished (1.58.0). None when the job called
    /// finish, or stopped quietly after its checks passed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<String>,
    /// The program's run the delivery quotes, with what it printed, for the card's face (1.59.0): None
    /// when the job's run printed nothing, or the delivery quotes no run (a page, a service).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<DeliveredRun>,
    /// Every distinct command the job ran after its last edit, in the order they first ran, each with
    /// its last 12 printed lines and how it ended (1.61.0, founder 2026-12-10: all open on the card, at
    /// most 5, the rest folded). Empty when nothing ran after the last edit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<DeliveredRun>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JobUpdate {
    pub at: i64,
    pub after_message_id: String,
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Job {
    pub id: String,
    pub conversation_id: String,
    pub message_id: String,
    /// The person's request that started it: its question's text, at most [`REQUEST_CHARS`]
    /// characters and `…` (1.10.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    pub project: String,
    pub project_dir: String,
    pub status: JobStatus,
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<JobProgress>,
    pub steps: Vec<JobStep>,
    pub changes: Vec<FileChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<Delivery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Undone in its project folder (§4.8, 1.56.0): `true` after an undo of it, whoever asked (this
    /// chat or the Projects page), until its redo. Absent when it is not undone. Whatever `status`
    /// says, an undone job's files are back as they were before it (0.5's Activity: «Undone» wins).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone: Option<bool>,
    // Public replies belong to the conversation, independent of the rolling activity log.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(as = "Option<Vec<JobUpdate>>", optional))]
    pub updates: Vec<JobUpdate>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalKind {
    Command,
    Question,
    CloudConsent,
    Memory,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalStatus {
    Pending,
    Answered,
    Expired,
    Withdrawn,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ApprovalAnswer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always: Option<bool>,
    /// `null` is «Decidi tu» for a question; absent when not a question.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number | null"))]
    pub choice: Option<Option<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub answered_at: i64,
}

/// The host's proposed scope, independent of the wording of the brief.
/// A possible connector write still requires separate consent for each call.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct DelegationConsentInfo {
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<String>,
    pub astra: bool,
    pub connectors: Vec<String>,
    pub can_write: bool,
    pub review_reads: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temporary_blender: Option<bool>,
    pub unavailable: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Approval {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
    pub kind: ApprovalKind,
    pub status: ApprovalStatus,
    pub created_at: i64,
    pub expires_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outside_sandbox: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation: Option<DelegationConsentInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<ApprovalAnswer>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MatchKind {
    Text,
    Vector,
    Both,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DocumentHit {
    pub attachment_id: String,
    pub name: String,
    pub passage: String,
    pub start: i64,
    pub end: i64,
    pub score: f64,
    #[serde(rename = "match")]
    pub matched: MatchKind,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ReasoningLevel {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Progress {
    pub done: i64,
    pub total: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ModelChoice {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
    /// The model itself («Inkling 2 Mini»); for an Arc level whose model the engine does not name, the
    /// level's words («Arc Heavy»). Never the caller id (1.25.0).
    pub name: String,
    /// The Arc level's words («Arc Heavy»), when `name` is the model it holds (1.25.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The model file's quantization as the engine names it («Q8_0») (1.25.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quant: Option<String>,
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloading: Option<Progress>,
    /// An Arc level's state in the engine (1.55.0): `loaded` (in memory), `downloaded` (on the Mac,
    /// loads when used), `downloading`, `queued`, `on_request`, `failed`… as `/earendel/downloads`
    /// says it; absent for a cloud or Workspace model, or without the engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    pub reasoning: Vec<ReasoningLevel>,
    pub vision: bool,
    pub cloud: bool,
    /// A Workspace model of the person's (Open WebUI, 1.37.0): the Arc model it runs on; its
    /// `reasoning`, `available` and `reason` are that model's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// A Workspace model's description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// What the composer selects on choosing a Workspace model, as today's page fills it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defaults: Option<ModelDefaults>,
}

/// A Workspace model's composer defaults (1.37.0), what today's page (`Chat.svelte`, on a model
/// change) selects on choosing it; Open WebUI's ids, in its order, each once.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ModelDefaults {
    /// Its tools (`meta.toolIds`, even an empty list); None when it names none: the composer keeps
    /// the person's own default tools. The page keeps only the tools the person can see (its Tools
    /// list); the composer does the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
    /// Its skills that are on (`meta.skillIds`); none selected when it names none.
    pub skills: Vec<String>,
    /// Its default filters among the filters it has (`meta.defaultFilterIds`); None when it names
    /// none: the composer leaves its filters as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filters: Option<Vec<String>>,
    /// Web search on or off (`meta.defaultFeatureIds` holds `web_search`), only for a model whose
    /// capabilities allow web search and that names default features; None: as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_search: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct VoiceSettings {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    pub interruption: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Settings {
    pub language: String,
    pub appearance: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_default: Option<String>,
    pub tool_calls: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    pub voice: VoiceSettings,
    pub web_search_default: bool,
    /// Who the person is (1.12.0); empty on a store saved before.
    #[serde(default)]
    pub person: Person,
    /// The presentation was finished or skipped (1.12.0): the app's `onboarding-seen` marker.
    #[serde(default)]
    pub onboarding_seen: bool,
    /// The person's default System Prompt (Settings › General): a chat without its own reads it.
    /// Absent when none is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
    /// The person's default model parameters (Settings › General › Advanced Parameters): a chat's
    /// own win name by name; `{}` when none is set.
    #[serde(default)]
    pub params: ChatParams,
    /// The person's `{{user.variables.…}}` (Settings › Account › User Variables, 1.34.0): lowercase
    /// snake-case keys, text values; `{}` when none is set.
    #[serde(default)]
    pub variables: std::collections::BTreeMap<String, String>,
}

/// The person, as the presentation and Settings › General keep them (1.12.0). `projects_folder` is
/// where the person keeps their own projects (the local projects picker opens there); the host's
/// Projects folder does not move with it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Person {
    #[serde(default)]
    pub name: String,
    /// How Arc calls them; empty: the name.
    #[serde(default)]
    pub call_name: String,
    #[serde(default)]
    pub about: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projects_folder: Option<String>,
    /// The profile a System Prompt reads (1.34.0), as today's Settings › Account keeps it:
    /// `{{USER_EMAIL}}`, `{{USER_BIO}}`, `{{USER_GENDER}}`, `{{USER_BIRTH_DATE}}` and `{{USER_AGE}}`.
    /// One line each, left out when empty; `birth_date` is a real calendar day, `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bio: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gender: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub birth_date: Option<String>,
}

/// The preferences the shell and the host read without the page that set them (1.21.0). The names
/// are the app's UserDefaults keys, so a settings file goes both ways unchanged. `EarendelTerminalEnv`
/// never travels in that file: it is not exported, imported or reset (a file from elsewhere must not
/// choose what the person's shell runs).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Preferences {
    #[serde(rename = "notifyWhenArcFinishes")]
    pub notify_when_arc_finishes: bool,
    #[serde(rename = "EarendelNotify.approval")]
    pub notify_approval: bool,
    #[serde(rename = "EarendelNotify.needsAnswer")]
    pub notify_needs_answer: bool,
    #[serde(rename = "EarendelNotify.replyReady")]
    pub notify_reply_ready: bool,
    #[serde(rename = "EarendelNotify.failed")]
    pub notify_failed: bool,
    #[serde(rename = "EarendelNotify.background")]
    pub notify_background: bool,
    #[serde(rename = "keepMacAwakeWhileArcWorks")]
    pub keep_mac_awake: bool,
    /// Command id → `"control+option+shift+command+<key code>"` (the modifiers that apply, in that
    /// order), `""` = no shortcut; a missing id is the default. Replaced whole on `PATCH`.
    #[serde(rename = "EarendelShortcuts")]
    pub shortcuts: std::collections::BTreeMap<String, String>,
    /// 0 (never), 7, 14, 30, 60 or 90.
    #[serde(rename = "EarendelAutoArchiveDays")]
    pub auto_archive_days: i64,
    /// Where a terminal opens without a project or a folder asked: an absolute path, or `""`.
    #[serde(rename = "EarendelWorkFolder")]
    pub work_folder: String,
    /// Absolute paths, in the person's order.
    #[serde(rename = "EarendelRepoRoots")]
    pub repo_roots: Vec<String>,
    /// Folder names skipped when repositories are searched.
    #[serde(rename = "EarendelRepoExcludes")]
    pub repo_excludes: Vec<String>,
    #[serde(rename = "EarendelVoiceDictation")]
    pub voice_dictation: bool,
    /// `auto`, `it` or `en`.
    #[serde(rename = "EarendelVoiceLanguage")]
    pub voice_language: String,
    /// 0 (no limit), 30, 60, 120 or 300.
    #[serde(rename = "EarendelVoiceMaxSeconds")]
    pub voice_max_seconds: i64,
    /// `NAME=value` lines (`#` starts a comment) every new terminal gets.
    #[serde(rename = "EarendelTerminalEnv")]
    pub terminal_env: String,
    // The look and the window's layout (1.24.0, 6b's table): today's UserDefaults keys the page
    // kept only in the browser. `settingsLastSection` stays the Settings window's own.
    /// `system` (like the Mac), `it` or `en`; v1 `language` keeps the resolved one.
    #[serde(rename = "EarendelLanguage")]
    pub language: String,
    /// `initials` or `image` (the picture itself is v1 `avatar`).
    #[serde(rename = "EarendelPersonAvatar")]
    pub person_avatar: String,
    /// One or two letters or digits in upper case, as today's app keeps them (a longer text is cut to
    /// its first two); empty: from the name.
    #[serde(rename = "EarendelPersonInitials")]
    pub person_initials: String,
    /// `circle` or `particles`.
    #[serde(rename = "EarendelArcAvatar")]
    pub arc_avatar: String,
    /// The introduction's backdrop: `nebulosa` or `polvere` (stardust).
    #[serde(rename = "EarendelSetupSky")]
    pub setup_sky: String,
    /// earendel, notte, carta, ardesia, catppuccin, solarized, everforest, nord, rosepine, tokyonight, one, helix or caldera.
    #[serde(rename = "EarendelTheme")]
    pub theme: String,
    /// earendel, indigo, sage, plum, graphite, orange, coral, raspberry, gold or custom.
    #[serde(rename = "EarendelAccent")]
    pub accent: String,
    /// system, rounded, serif, avenir or charter.
    #[serde(rename = "EarendelInterfaceFont")]
    pub interface_font: String,
    /// Percent: 90, 100, 110, 125, 150 or 175.
    #[serde(rename = "EarendelInterfaceScale")]
    pub interface_scale: i64,
    /// Percent: 85, 100, 115, 130 or 150.
    #[serde(rename = "EarendelChatTextSize")]
    pub chat_text_size: i64,
    /// tight, normal or airy.
    #[serde(rename = "EarendelLineSpacing")]
    pub line_spacing: String,
    /// sfMono, menlo, monaco or courier.
    #[serde(rename = "EarendelCodeFont")]
    pub code_font: String,
    /// Points: 12, 13, 14, 15, 16 or 18.
    #[serde(rename = "EarendelCodeSize")]
    pub code_size: i64,
    /// comfortable or compact.
    #[serde(rename = "EarendelDensity")]
    pub density: String,
    /// claude or codex.
    #[serde(rename = "EarendelComposerStyle")]
    pub composer_style: String,
    /// narrow, medium or full.
    #[serde(rename = "EarendelChatWidth")]
    pub chat_width: String,
    /// normal, reasoning or detailed.
    #[serde(rename = "EarendelTranscriptView")]
    pub transcript_view: String,
    #[serde(rename = "EarendelReasoningOpen")]
    pub reasoning_open: bool,
    /// open, closed or hidden.
    #[serde(rename = "EarendelDiffView")]
    pub diff_view: String,
    #[serde(rename = "EarendelReduceMotion")]
    pub reduce_motion: bool,
    /// simple or advanced.
    #[serde(rename = "EarendelViewMode")]
    pub view_mode: String,
    /// A font name, at most 1000 characters.
    #[serde(rename = "EarendelTerminalFont")]
    pub terminal_font: String,
    #[serde(rename = "EarendelRightColumn")]
    pub right_column: bool,
    #[serde(rename = "EarendelWebSidebar")]
    pub web_sidebar: bool,
    #[serde(rename = "EarendelSessionsHidden")]
    pub sessions_hidden: bool,
    /// Points, 200 to 420: a value outside is brought inside, as today's app does.
    #[serde(rename = "EarendelSidebarWidth")]
    pub sidebar_width: f64,
    /// Points, 320 to 760, brought inside like the sidebar's.
    #[serde(rename = "EarendelPanelWidth")]
    pub panel_width: f64,
    /// Points, 120 to 640, brought inside like the sidebar's.
    #[serde(rename = "EarendelTerminalHeight")]
    pub terminal_height: f64,
    /// date or project.
    #[serde(rename = "EarendelSessionGrouping")]
    pub session_grouping: String,
    /// recent or title.
    #[serde(rename = "EarendelSessionOrder")]
    pub session_order: String,
    /// all, working, unread, attention or quiet.
    #[serde(rename = "EarendelSessionState")]
    pub session_state: String,
    #[serde(rename = "EarendelSessionArchived")]
    pub session_archived: bool,
    #[serde(rename = "EarendelTerminalBottom")]
    pub terminal_bottom: bool,
    #[serde(rename = "EarendelTerminalShown")]
    pub terminal_shown: bool,
    /// The open chat tabs' conversation ids in order (`""`: a new session's).
    #[serde(rename = "EarendelSessionTabs")]
    pub session_tabs: Vec<String>,
    /// The shown tab's index, 0 to 199.
    #[serde(rename = "EarendelSessionSelected")]
    pub session_selected: i64,
    /// The side panel's open tabs in order: changes, browser, files, terminal or activity.
    #[serde(rename = "EarendelPanelTabs")]
    pub panel_tabs: Vec<String>,
    /// The shown panel tab, or `""`.
    #[serde(rename = "EarendelPanelSelected")]
    pub panel_selected: String,
    #[serde(rename = "EarendelQuickEntryEnabled")]
    pub quick_entry_enabled: bool,
    /// Stored like `EarendelShortcuts`' values; `""`: the default, `control+option+49` (⌃⌥Space).
    #[serde(rename = "EarendelQuickEntryShortcut")]
    pub quick_entry_shortcut: String,
    /// The GGUF files added from the Mac: absolute paths, in order.
    #[serde(rename = "EarendelAddedModels")]
    pub added_models: Vec<String>,
    /// The ChatGPT plan's one-time notice was shown.
    #[serde(rename = "EarendelChatGPTPlanWelcomed")]
    pub chatgpt_plan_welcomed: bool,
    /// The sidebar's projects in the person's order: project ids (`Conversation.project`), 1.60.0.
    #[serde(rename = "EarendelProjectOrder")]
    pub project_order: Vec<String>,
    /// Project id → the name the person gave it in the sidebar (each at most 64 UTF-16 units), 1.60.0.
    /// Replaced whole on `PATCH`.
    #[serde(rename = "EarendelProjectNames")]
    pub project_names: std::collections::BTreeMap<String, String>,
    /// The project ids whose sidebar section is folded, 1.60.0.
    #[serde(rename = "EarendelProjectsFolded")]
    pub projects_folded: Vec<String>,
    /// Every project in the sidebar lists all its chats (else its first few), 1.60.0.
    #[serde(rename = "EarendelProjectsShowAll")]
    pub projects_show_all: bool,
    // Appearance (1.65.0). Keep the chosen sRGB color even while a preset is selected.
    #[serde(rename = "EarendelCustomAccent")]
    pub custom_accent: String,
    #[serde(rename = "EarendelHighContrast")]
    pub high_contrast: bool,
}

// ------------------------------------------------------------------------------------------------
// Commands (request bodies)

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct CreateConversation {
    /// `temporary:<id>` with `temporary: true`, else 1-64 of A-Z a-z 0-9 _ -.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// A temporary chat (1.39.0): never saved, gone when the host restarts; no folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temporary: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
}

/// `PATCH /conversations/{id}`: absent fields are left as they are; `null` clears an optional one.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct PatchConversation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    #[cfg_attr(feature = "ts", ts(optional, type = "string | null"))]
    pub folder_id: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    #[cfg_attr(feature = "ts", ts(optional, type = "string | null"))]
    pub project: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    #[cfg_attr(feature = "ts", ts(optional, type = "string | null"))]
    pub model: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    #[cfg_attr(feature = "ts", ts(optional, type = "string | null"))]
    pub reasoning: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_read_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal_memory: Option<bool>,
    /// `null` or a blank text clears it.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    #[cfg_attr(feature = "ts", ts(optional, type = "string | null"))]
    pub system_prompt: Option<Option<String>>,
    /// Replaces the whole set; `{}` clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<ChatParams>,
    /// Replaces the whole map, saved as given (1.34.0); `{}` clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(type = "{ [key in string]: unknown } | null"))]
    pub variables: Option<serde_json::Map<String, Value>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum Reference {
    Conversation { conversation_id: String },
    Path { path: String },
    /// An item cited in Open WebUI's composer (1.40.0): `kind` is Open WebUI's `type` as it is
    /// (`note`, `folder`, `collection`, `url`…), `id` its id (a web page's: its url), `name` its label.
    /// Told apart from the others by its three keys; nothing reads its content yet.
    OpenWebUi { kind: String, id: String, name: String },
}

/// What «#» names of Open WebUI's knowledge: a whole knowledge base, or one file of it.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum KnowledgeKind {
    Collection,
    File,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ToolChoice {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_search: Option<bool>,
    /// The tools of `GET /tools` the turn may offer the model (1.53.0); null or absent: those with
    /// `default_on`. An empty list is none of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<String>>,
    // Ask for project work on this send only (1.67.0). Grants no additional permissions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_job: Option<bool>,
}

/// What a tool of `GET /tools` is (1.53.0): one function, or a server of several.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Tool,
    Server,
}

/// One tool the person can switch for a turn (1.53.0), named in the person's language.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ToolEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: ToolKind,
    /// On in a new chat (`tools.ids` null).
    pub default_on: bool,
    /// Reads what the person keeps on this Mac: a cloud model's turn never has it.
    pub local_only: bool,
}

/// `GET /tools` (1.53.0).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ToolList {
    pub tools: Vec<ToolEntry>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct SendMessage {
    pub client_message_id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub attachments: Vec<String>,
    #[serde(default)]
    pub references: Vec<Reference>,
    /// Skills named with «$» (1.37.0): Open WebUI skill ids, kept on the question.
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<ToolChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct EditMessage {
    pub client_message_id: String,
    pub text: String,
    #[serde(default)]
    pub attachments: Vec<String>,
    #[serde(default)]
    pub references: Vec<Reference>,
    /// Skills named with «$» (1.37.0): Open WebUI skill ids, kept on the question.
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    /// The composer's tools as a send carries them (1.53.0); absent: the defaults (on a continue,
    /// each field left out or null keeps what the answer ran with).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<ToolChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Regenerate {
    pub client_message_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    /// The composer's tools as a send carries them (1.53.0); absent: the defaults (on a continue,
    /// each field left out or null keeps what the answer ran with).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<ToolChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
}

/// `POST /messages/{id}/continue`: the answer goes on with these, else with what it had.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ContinueAnswer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    /// The composer's tools as a send carries them (1.53.0); absent: the defaults (on a continue,
    /// each field left out or null keeps what the answer ran with).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<ToolChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
}

/// `PATCH /messages/{id}` on an answer: the person's own words, a new sibling (no turn runs).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct EditAnswer {
    pub client_message_id: String,
    pub text: String,
}

/// `POST /conversations/{id}/save` (1.41.0): a temporary chat becomes a saved one, whole.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct SaveConversation {
    /// The saved conversation's id (as `POST /conversations`): asked again once saved, it is `200`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// `POST /conversations/{id}/fork`: a new conversation with the branch up to `message_id`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ForkConversation {
    pub message_id: String,
    /// The new conversation's id (as `POST /conversations`): the same fork asked again is 200.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Else the source's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// `POST /messages/{id}/feedback`: `rating` null (or absent) takes the rating away.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct RateAnswer {
    #[serde(default)]
    pub rating: Option<Rating>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// `POST /voice/speak`: the text read aloud, answered as `audio/wav`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct SpeakRequest {
    /// At most `SPEAK_CHARS`: a sentence or a paragraph at a time.
    pub text: String,
    /// Else `settings.voice.voice`, else the voice of `settings.language`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// 0.5 to 2; 1 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct StopRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct AnswerApproval {
    pub answer_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always: Option<bool>,
    /// For a question: the option's index, or `null` for «Decidi tu».
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number | null"))]
    pub choice: Option<Option<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct UrlAttachment {
    pub url: String,
    pub client_request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct FolderInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    #[cfg_attr(feature = "ts", ts(optional, type = "string | null"))]
    pub parent_id: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expanded: Option<bool>,
}

/// `PATCH /settings`: absent keys are left as they are; an unknown key refuses the whole change
/// (`400 invalid`, 1.36.1), as `PATCH /preferences` does.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct PatchSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    #[cfg_attr(feature = "ts", ts(optional, type = "string | null"))]
    pub reasoning_default: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    #[cfg_attr(feature = "ts", ts(optional, type = "string | null"))]
    pub avatar: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<VoiceSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web_search_default: Option<bool>,
    /// The whole person (each answer bounded as in `POST /onboarding`): it replaces the saved one, so
    /// a field left out is emptied; send the person from `GET /settings` with the changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<Person>,
    /// `true`: Skip (seen, nothing else saved); `false`: shown again at the next start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub onboarding_seen: Option<bool>,
    /// `null` or a blank text clears it.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "double_option")]
    #[cfg_attr(feature = "ts", ts(optional, type = "string | null"))]
    pub system_prompt: Option<Option<String>>,
    /// Replaces the whole set; `{}` clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<ChatParams>,
    /// Replaces the whole map (1.34.0); `{}` clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variables: Option<std::collections::BTreeMap<String, String>>,
}

/// `PATCH /preferences` (1.21.0): absent keys are left as they are; an unknown key or a bad value
/// refuses the whole change (`400 invalid`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct PatchPreferences {
    #[serde(rename = "notifyWhenArcFinishes", default, skip_serializing_if = "Option::is_none")]
    pub notify_when_arc_finishes: Option<bool>,
    #[serde(rename = "EarendelNotify.approval", default, skip_serializing_if = "Option::is_none")]
    pub notify_approval: Option<bool>,
    #[serde(rename = "EarendelNotify.needsAnswer", default, skip_serializing_if = "Option::is_none")]
    pub notify_needs_answer: Option<bool>,
    #[serde(rename = "EarendelNotify.replyReady", default, skip_serializing_if = "Option::is_none")]
    pub notify_reply_ready: Option<bool>,
    #[serde(rename = "EarendelNotify.failed", default, skip_serializing_if = "Option::is_none")]
    pub notify_failed: Option<bool>,
    #[serde(rename = "EarendelNotify.background", default, skip_serializing_if = "Option::is_none")]
    pub notify_background: Option<bool>,
    #[serde(rename = "keepMacAwakeWhileArcWorks", default, skip_serializing_if = "Option::is_none")]
    pub keep_mac_awake: Option<bool>,
    #[serde(rename = "EarendelShortcuts", default, skip_serializing_if = "Option::is_none")]
    pub shortcuts: Option<std::collections::BTreeMap<String, String>>,
    #[serde(rename = "EarendelAutoArchiveDays", default, skip_serializing_if = "Option::is_none")]
    pub auto_archive_days: Option<i64>,
    #[serde(rename = "EarendelWorkFolder", default, skip_serializing_if = "Option::is_none")]
    pub work_folder: Option<String>,
    #[serde(rename = "EarendelRepoRoots", default, skip_serializing_if = "Option::is_none")]
    pub repo_roots: Option<Vec<String>>,
    #[serde(rename = "EarendelRepoExcludes", default, skip_serializing_if = "Option::is_none")]
    pub repo_excludes: Option<Vec<String>>,
    #[serde(rename = "EarendelVoiceDictation", default, skip_serializing_if = "Option::is_none")]
    pub voice_dictation: Option<bool>,
    #[serde(rename = "EarendelVoiceLanguage", default, skip_serializing_if = "Option::is_none")]
    pub voice_language: Option<String>,
    #[serde(rename = "EarendelVoiceMaxSeconds", default, skip_serializing_if = "Option::is_none")]
    pub voice_max_seconds: Option<i64>,
    #[serde(rename = "EarendelTerminalEnv", default, skip_serializing_if = "Option::is_none")]
    pub terminal_env: Option<String>,
    #[serde(rename = "EarendelLanguage", default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(rename = "EarendelPersonAvatar", default, skip_serializing_if = "Option::is_none")]
    pub person_avatar: Option<String>,
    #[serde(rename = "EarendelPersonInitials", default, skip_serializing_if = "Option::is_none")]
    pub person_initials: Option<String>,
    #[serde(rename = "EarendelArcAvatar", default, skip_serializing_if = "Option::is_none")]
    pub arc_avatar: Option<String>,
    #[serde(rename = "EarendelSetupSky", default, skip_serializing_if = "Option::is_none")]
    pub setup_sky: Option<String>,
    #[serde(rename = "EarendelTheme", default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(rename = "EarendelAccent", default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(rename = "EarendelCustomAccent", default, skip_serializing_if = "Option::is_none")]
    pub custom_accent: Option<String>,
    #[serde(rename = "EarendelHighContrast", default, skip_serializing_if = "Option::is_none")]
    pub high_contrast: Option<bool>,
    #[serde(rename = "EarendelInterfaceFont", default, skip_serializing_if = "Option::is_none")]
    pub interface_font: Option<String>,
    #[serde(rename = "EarendelInterfaceScale", default, skip_serializing_if = "Option::is_none")]
    pub interface_scale: Option<i64>,
    #[serde(rename = "EarendelChatTextSize", default, skip_serializing_if = "Option::is_none")]
    pub chat_text_size: Option<i64>,
    #[serde(rename = "EarendelLineSpacing", default, skip_serializing_if = "Option::is_none")]
    pub line_spacing: Option<String>,
    #[serde(rename = "EarendelCodeFont", default, skip_serializing_if = "Option::is_none")]
    pub code_font: Option<String>,
    #[serde(rename = "EarendelCodeSize", default, skip_serializing_if = "Option::is_none")]
    pub code_size: Option<i64>,
    #[serde(rename = "EarendelDensity", default, skip_serializing_if = "Option::is_none")]
    pub density: Option<String>,
    #[serde(rename = "EarendelComposerStyle", default, skip_serializing_if = "Option::is_none")]
    pub composer_style: Option<String>,
    #[serde(rename = "EarendelChatWidth", default, skip_serializing_if = "Option::is_none")]
    pub chat_width: Option<String>,
    #[serde(rename = "EarendelTranscriptView", default, skip_serializing_if = "Option::is_none")]
    pub transcript_view: Option<String>,
    #[serde(rename = "EarendelReasoningOpen", default, skip_serializing_if = "Option::is_none")]
    pub reasoning_open: Option<bool>,
    #[serde(rename = "EarendelDiffView", default, skip_serializing_if = "Option::is_none")]
    pub diff_view: Option<String>,
    #[serde(rename = "EarendelReduceMotion", default, skip_serializing_if = "Option::is_none")]
    pub reduce_motion: Option<bool>,
    #[serde(rename = "EarendelViewMode", default, skip_serializing_if = "Option::is_none")]
    pub view_mode: Option<String>,
    #[serde(rename = "EarendelTerminalFont", default, skip_serializing_if = "Option::is_none")]
    pub terminal_font: Option<String>,
    #[serde(rename = "EarendelRightColumn", default, skip_serializing_if = "Option::is_none")]
    pub right_column: Option<bool>,
    #[serde(rename = "EarendelWebSidebar", default, skip_serializing_if = "Option::is_none")]
    pub web_sidebar: Option<bool>,
    #[serde(rename = "EarendelSessionsHidden", default, skip_serializing_if = "Option::is_none")]
    pub sessions_hidden: Option<bool>,
    #[serde(rename = "EarendelSidebarWidth", default, skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<f64>,
    #[serde(rename = "EarendelPanelWidth", default, skip_serializing_if = "Option::is_none")]
    pub panel_width: Option<f64>,
    #[serde(rename = "EarendelTerminalHeight", default, skip_serializing_if = "Option::is_none")]
    pub terminal_height: Option<f64>,
    #[serde(rename = "EarendelSessionGrouping", default, skip_serializing_if = "Option::is_none")]
    pub session_grouping: Option<String>,
    #[serde(rename = "EarendelSessionOrder", default, skip_serializing_if = "Option::is_none")]
    pub session_order: Option<String>,
    #[serde(rename = "EarendelSessionState", default, skip_serializing_if = "Option::is_none")]
    pub session_state: Option<String>,
    #[serde(rename = "EarendelSessionArchived", default, skip_serializing_if = "Option::is_none")]
    pub session_archived: Option<bool>,
    #[serde(rename = "EarendelTerminalBottom", default, skip_serializing_if = "Option::is_none")]
    pub terminal_bottom: Option<bool>,
    #[serde(rename = "EarendelTerminalShown", default, skip_serializing_if = "Option::is_none")]
    pub terminal_shown: Option<bool>,
    #[serde(rename = "EarendelSessionTabs", default, skip_serializing_if = "Option::is_none")]
    pub session_tabs: Option<Vec<String>>,
    #[serde(rename = "EarendelSessionSelected", default, skip_serializing_if = "Option::is_none")]
    pub session_selected: Option<i64>,
    #[serde(rename = "EarendelPanelTabs", default, skip_serializing_if = "Option::is_none")]
    pub panel_tabs: Option<Vec<String>>,
    #[serde(rename = "EarendelPanelSelected", default, skip_serializing_if = "Option::is_none")]
    pub panel_selected: Option<String>,
    #[serde(rename = "EarendelQuickEntryEnabled", default, skip_serializing_if = "Option::is_none")]
    pub quick_entry_enabled: Option<bool>,
    #[serde(rename = "EarendelQuickEntryShortcut", default, skip_serializing_if = "Option::is_none")]
    pub quick_entry_shortcut: Option<String>,
    #[serde(rename = "EarendelAddedModels", default, skip_serializing_if = "Option::is_none")]
    pub added_models: Option<Vec<String>>,
    #[serde(rename = "EarendelChatGPTPlanWelcomed", default, skip_serializing_if = "Option::is_none")]
    pub chatgpt_plan_welcomed: Option<bool>,
    #[serde(rename = "EarendelProjectOrder", default, skip_serializing_if = "Option::is_none")]
    pub project_order: Option<Vec<String>>,
    #[serde(rename = "EarendelProjectNames", default, skip_serializing_if = "Option::is_none")]
    pub project_names: Option<std::collections::BTreeMap<String, String>>,
    #[serde(rename = "EarendelProjectsFolded", default, skip_serializing_if = "Option::is_none")]
    pub projects_folded: Option<Vec<String>>,
    #[serde(rename = "EarendelProjectsShowAll", default, skip_serializing_if = "Option::is_none")]
    pub projects_show_all: Option<bool>,
}

/// `POST /onboarding`: the presentation's answers. `language` is `en` or `it`; `name` is needed.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct OnboardingAnswers {
    pub name: String,
    #[serde(default)]
    pub call_name: String,
    #[serde(default)]
    pub about: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projects_folder: Option<String>,
    pub language: String,
}

/// `POST /onboarding/greeting`: whom to greet and in which language; each absent field is the saved
/// one (`Settings.person`, `Settings.language`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct GreetingRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// The presentation's last line: `from` is `model` (a loaded model said it) or `fixed`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Greeting {
    pub greeting: String,
    pub from: String,
}

/// What `POST /onboarding` saved: the settings, and the memory lines not written (`<key>: <reason>`;
/// empty when all were).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct OnboardingResult {
    pub settings: Settings,
    pub memory_failures: Vec<String>,
}

// ------------------------------------------------------------------------------------------------
// Answers

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Ready {
    pub host: bool,
    pub engine: bool,
    pub models: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SystemInfo {
    pub protocol: String,
    pub host_version: String,
    pub ready: Ready,
    pub reasons: Vec<String>,
    /// Which voice sides this Mac has (1.26.0): the client shows the microphone, the call and Read
    /// Aloud only where they are.
    #[serde(default)]
    pub voice: VoiceAvailability,
}

/// The voice the app ships, as the engine's voice manifest says (1.26.0): `dictation` for
/// `POST /voice/transcribe` (and the call's listening), `speech` for `POST /voice/speak`. A voice
/// whose weights still download is listed: its refusal says how far it is.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct VoiceAvailability {
    pub dictation: bool,
    pub speech: bool,
}

/// `POST /voice/transcribe` (1.26.0): what the person said, as text.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Transcription {
    pub text: String,
}

/// `POST /models/download` and `/models/download/cancel`: the model's id from `GET /models`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ModelDownload {
    pub model: String,
}

/// `GET /conversations/{id}/project/files`: the files of the conversation's project folder (its
/// last job's) for the `@` picker; none before the first job.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectFiles {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_dir: Option<String>,
    pub files: Vec<String>,
    /// More files match than are listed.
    pub truncated: bool,
}

/// `GET /conversations/{id}/project` (§4.4): the conversation's project folder (its last job's).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    /// The folder is there on disk.
    pub exists: bool,
    /// A job of the conversation runs: files are read-only until it ends.
    pub busy: bool,
}

/// `GET /git/status` (§4.9, 1.61.0): the git state of a project folder, as the composer's coding row
/// shows it (Hermes' `repoStatus`). `repo: false` for a folder that is not a repository (the row is
/// hidden); `git_missing` when this Mac has no git at all.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct GitStatus {
    pub repo: bool,
    #[serde(default)]
    pub git_missing: bool,
    /// The project id of this folder (`Conversation.project`), a lane's included.
    pub project: String,
    /// The project id of the repository's main checkout (the same as `project` there).
    pub main_project: String,
    /// The folder is a worktree lane (`<main>/.worktrees/<slug>`).
    #[serde(default)]
    pub lane: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    #[serde(default)]
    pub detached: bool,
    #[serde(default)]
    pub ahead: u32,
    #[serde(default)]
    pub behind: u32,
    #[serde(default)]
    pub staged: u32,
    #[serde(default)]
    pub unstaged: u32,
    #[serde(default)]
    pub untracked: u32,
    #[serde(default)]
    pub conflicted: u32,
    #[serde(default)]
    pub changed: u32,
    /// Lines added and removed against HEAD, untracked files' lines counted as added.
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub removed: u32,
    /// At most 200 changed files.
    #[serde(default)]
    pub files: Vec<GitFile>,
}

/// One changed file of [`GitStatus`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GitFile {
    pub path: String,
    pub staged: bool,
    pub unstaged: bool,
    pub untracked: bool,
    pub conflicted: bool,
}

/// One worktree of a repository (`GET /git/worktrees`, 1.61.0): the main checkout first.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GitWorktree {
    /// Its project id: a chat names it in `Conversation.project` to work there.
    pub project: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub detached: bool,
    pub is_main: bool,
}

/// `GET /git/worktrees` (1.61.0).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct GitWorktrees {
    pub worktrees: Vec<GitWorktree>,
}

/// A branch for «Open an existing branch» (`GET /git/branches`, 1.61.0): local heads first, then
/// remote-tracking refs with no local branch, newest commit first.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GitBranch {
    pub name: String,
    pub checked_out: bool,
    pub is_default: bool,
    pub is_remote: bool,
    /// The project id of the worktree it is checked out in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_project: Option<String>,
}

/// `GET /git/branches` (1.61.0).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct GitBranches {
    pub branches: Vec<GitBranch>,
}

/// A base a new lane can branch off (`GET /git/base-branches`, 1.61.0), newest commit first; the
/// default one is `origin/HEAD`, else `init.defaultBranch`, `main`, `master`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct GitBaseBranch {
    pub name: String,
    pub is_remote: bool,
    pub is_default: bool,
}

/// `GET /git/base-branches` (1.61.0).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct GitBaseBranches {
    pub branches: Vec<GitBaseBranch>,
}

/// `POST /git/worktree` (1.61.0): a new lane on `branch` off `base` (the current HEAD when absent),
/// or `existing_branch` opened (its worktree when it has one, a switch for the default branch, a new
/// lane otherwise). The project is made a repository first when it is not one.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct AddWorktree {
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub existing_branch: Option<String>,
}

/// What `POST /git/worktree` made or opened: the lane's project id and folder, and its branch.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct WorktreeOpened {
    pub project: String,
    pub path: String,
    pub branch: String,
}

/// `POST /git/worktree/remove` (1.61.0): `git worktree remove` of the lane `project` (its branch
/// stays); `force` discards its uncommitted changes. Unforced on a dirty lane: `409 worktree_dirty`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct RemoveWorktree {
    pub project: String,
    #[serde(default)]
    pub force: bool,
}

/// `POST /git/merge` (1.61.0, Earendel's own: Hermes has none): the lane `project`'s branch into the
/// branch of the folder it came from (a lane into its project; a project made in a person's own
/// repository into the branch checked out there). Offline. Refused, touching nothing, when either
/// side has uncommitted changes (`409 uncommitted`, `409 target_dirty`) or the merge would conflict
/// (`409 merge_conflict`, the files in `paths`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct MergeWorktree {
    pub project: String,
}

/// `POST /git/switch` (1.61.0): `git switch <branch>` in the folder of `project`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct SwitchBranch {
    pub project: String,
    pub branch: String,
}

/// `POST /git/commit` (1.61.0): commit the folder of `project` (everything when nothing is staged).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct GitCommit {
    pub project: String,
    pub message: String,
}

/// What a git change answered: the branch now checked out (merged into, for a merge) and the new
/// commit, when there is one.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct GitDone {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProjectEntryKind {
    File,
    Folder,
    /// A symbolic link: shown, never followed.
    Link,
}

/// One entry of the project tree.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectEntry {
    pub name: String,
    /// `/`-separated, from the project folder.
    pub path: String,
    pub kind: ProjectEntryKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<i64>,
    /// A document the Mac may open in its app: read, never run (no link, script or executable).
    pub openable: bool,
}

/// `GET /conversations/{id}/project/tree`: one folder's entries, or the paths matching `q`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectTree {
    /// The folder listed ("" for the project folder, also for a filter's matches).
    pub path: String,
    pub entries: Vec<ProjectEntry>,
    /// More entries than listed (2,000 per folder; a filter looks at 10,000 at most).
    pub truncated: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProjectFileKind {
    /// UTF-8 text without NUL bytes, at most 10 MB: shown in the editor.
    Text,
    /// An image, PDF, audio or video: shown from its raw content.
    Media,
    Binary,
    /// Over 10 MB: not opened in the editor.
    TooLarge,
}

/// A text file's line ends: LF, CR LF on every line (shown as LF, written back), or mixed (read-only).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LineEnds {
    Lf,
    Crlf,
    Mixed,
}

/// `GET /conversations/{id}/project/file`: a file as the editor shows it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectFile {
    pub path: String,
    pub kind: ProjectFileKind,
    /// The text (CR LF shown as LF), only when `kind` is `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_ends: Option<LineEnds>,
    pub media_type: String,
    pub size: i64,
    pub modified: i64,
    /// The version on disk: `If-Match` of a save.
    pub stamp: String,
    /// A save would be accepted now (text, one kind of line end, no job running).
    pub writable: bool,
}

/// `PUT /conversations/{id}/project/file`: the editor's text (line ends as LF). `line_ends` only
/// for a file created again (`If-None-Match: *`), default LF; an existing file keeps its own.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct SaveProjectFile {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_ends: Option<LineEnds>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectFileSaved {
    pub path: String,
    pub stamp: String,
    pub size: i64,
}

/// One command Arc ran in a job (§4.5), from the job's journal: what the Terminal panel's «Arc's
/// commands» shows. `command` is empty for a host check, which `profile` names.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct JobCommand {
    pub call_id: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    pub timed_out: bool,
    pub cancelled: bool,
    pub running: bool,
    /// Its saved output: `GET /jobs/{id}/commands/{output_id}/output`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_id: Option<String>,
    // True only for a successful run_check against the current files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_passed: Option<bool>,
}

/// `GET /jobs/{id}/commands`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JobCommands {
    pub job_id: String,
    pub commands: Vec<JobCommand>,
}

/// `GET /jobs/{id}/commands/{output_id}/output`: the last `tail` bytes of a command's saved output.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JobCommandOutput {
    pub output_id: String,
    /// UTF-8 (invalid bytes replaced), starting on a whole character.
    pub text: String,
    /// The saved output's whole size in bytes.
    pub size: i64,
    /// Only its end is in `text`.
    pub truncated: bool,
}

/// One file of the job a review shows (§4.8): what the job did to it and its diff from before the
/// job to the file now. `plus`, `minus` and `diff` are null when the copy from before the job is
/// missing or the file cannot be read.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ReviewFile {
    pub path: String,
    /// added, deleted or modified.
    pub op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_sha256: Option<String>,
    /// Changed again after the job, outside Arc.
    pub changed_outside: bool,
    pub plus: Option<i64>,
    pub minus: Option<i64>,
    pub diff: Option<String>,
    /// The diff was cut at the host's limit (64 KB).
    pub diff_truncated: bool,
}

/// A job that can still be undone (a review's `history`, newest first), or the undo that can be
/// redone (`redo`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ReviewJob {
    pub job_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<i64>,
    pub files: Vec<String>,
}

/// `GET /jobs/{id}/review` (§4.8): the last job that changed files in the job's project folder
/// (`job_id`, null when none did), the jobs that can still be undone and the undo that can be redone.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct JobReview {
    /// The project as `/earendel/projects` names it (`chat/<name>`).
    pub project_id: String,
    pub job_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<i64>,
    /// How the job ended (delivered, failed, …; `interrupted` when its journal has no end).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    pub files: Vec<ReviewFile>,
    pub changed_outside: Vec<String>,
    /// Files the job was writing when it stopped: their state is unknown.
    pub open_intents: Vec<String>,
    /// Every file can go back.
    pub restorable: bool,
    /// The files changed outside Arc can stay and the others go back (`skip_changed`).
    pub restorable_skipping: bool,
    pub history: Vec<ReviewJob>,
    pub redo: Option<ReviewJob>,
}

/// `POST /jobs/{id}/undo` (§4.8): `{id}` is the newest job the review showed. With
/// `through_job_id` (a job of the review's `history`), that job and every newer one are undone,
/// newest first. `skip_changed`: files changed outside Arc stay as they are.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct UndoJob {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_changed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub through_job_id: Option<String>,
}

/// A file an undo put back: `removed` (the job had created it), `recreated` (it had deleted it) or
/// `reverted`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct RestoredFile {
    pub path: String,
    pub op: String,
}

/// One job an undo through several jobs undid.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct UndoneJob {
    pub job_id: String,
    pub restored: Vec<RestoredFile>,
    pub skipped: Vec<String>,
}

/// Where an undo through several jobs stopped: the job it could not undo and why (a refusal code
/// of §4.8); the jobs undone before it stay undone.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct UndoStopped {
    pub job_id: String,
    pub reason: String,
    pub paths: Vec<String>,
}

/// The answer of `POST /jobs/{id}/undo`. `job_id` is the oldest job undone (`through_job_id` when
/// given, else `{id}`), as `/earendel/projects/review/restore` answers. One job: `restored` and
/// `skipped`; through several: `undone` and, when it stopped early, `stopped`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct JobUndo {
    pub project_id: String,
    pub job_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored: Option<Vec<RestoredFile>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone: Option<Vec<UndoneJob>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<UndoStopped>,
}

/// The answer of `POST /jobs/{id}/redo`: the files back as the job left them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct JobRedo {
    pub project_id: String,
    pub job_id: String,
    pub redone: Vec<String>,
}

/// How fenced a terminal's shell is (§4.3): the person's terminal level, as a job's commands run.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TerminalLevel {
    /// The person's own shell, environment and network, as Terminal.app runs it (the default).
    #[default]
    Open,
    /// Inside the project folder's sandbox, as a job's commands at «Protected» or «Ask».
    Protected,
}

/// A terminal of the chat (§4.3): the person's own shell on a PTY on this Mac.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TerminalInfo {
    pub id: String,
    pub shell: String,
    pub cwd: String,
    pub cols: i64,
    pub rows: i64,
    pub created_at: i64,
    /// The conversation it was opened for, whose project folder is `cwd` when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    pub level: TerminalLevel,
    /// The shell's exit code once it has ended (128 + signal when a signal ended it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
}

/// `POST /terminals`: where and how large. The folder is the conversation's project folder when it
/// has one, else `cwd`, else the home folder; 80×24 unless asked.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct CreateTerminal {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// The person's own variables (Settings › Workspace › Terminal); the shell's and the
    /// terminal's own names and Earendel's are not taken.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub env: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cols: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<i64>,
}

/// `POST /terminals/{id}/input`: the keys as text (UTF-8, control characters included).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct TerminalInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
}

/// `POST /terminals/{id}/resize`: 1 to 1000 each.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct TerminalSize {
    pub cols: i64,
    pub rows: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TerminalList {
    pub terminals: Vec<TerminalInfo>,
}

/// `GET /workspace/repositories` (1.27.0): the git repositories under the person's folders
/// (`EarendelRepoRoots`), as today's Settings › Spazio di lavoro finds them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RepositoryList {
    /// The folders searched, as saved.
    pub roots: Vec<String>,
    /// Folder by folder, then by name; at most 200.
    pub repositories: Vec<Repository>,
    /// More were there than the 200 listed.
    pub truncated: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Repository {
    /// The folder's name.
    pub name: String,
    /// Its absolute path.
    pub path: String,
}

/// The `output` frame of `GET /terminals/{id}/stream`: the PTY's bytes, base64.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TerminalOutput {
    pub data: String,
}

/// The last frame of `GET /terminals/{id}/stream`: the shell ended with `code`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TerminalExit {
    pub code: i64,
}

/// `POST /session/ticket` (§2.1): open `path` once, within `expires_in_ms`, to get the cookie.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SessionTicket {
    pub ticket: String,
    pub path: String,
    pub expires_in_ms: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ConversationList {
    pub conversations: Vec<Conversation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
}

/// `GET /conversations/{id}`: the state at `seq`; stream with `after=seq` from here.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub conversation: Conversation,
    pub messages: Vec<Message>,
    pub jobs: Vec<Job>,
    pub approvals: Vec<Approval>,
    pub seq: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SendResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<Message>,
    pub assistant: Message,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Stopping {
    pub message_ids: Vec<String>,
    pub job_ids: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct StopResult {
    pub stopping: Stopping,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SearchHit {
    pub conversation_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    pub title: String,
    pub snippet: String,
    pub at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SearchHits {
    pub hits: Vec<SearchHit>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DocumentHits {
    pub hits: Vec<DocumentHit>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ModelList {
    pub models: Vec<ModelChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JobList {
    pub jobs: Vec<Job>,
}

/// An answer under way (`GET /turns`, 1.10.0).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RunningTurn {
    pub conversation_id: String,
    pub message_id: String,
    /// `queued` or `running`.
    pub status: MessageStatus,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// The answers under way, oldest first, and the app stream's seq they were read at: follow the
/// stream from `seq` (`GET /stream?after=seq`) and no turn event is lost or seen twice.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TurnList {
    pub turns: Vec<RunningTurn>,
    pub seq: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ApprovalList {
    pub approvals: Vec<Approval>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FolderList {
    pub folders: Vec<Folder>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ErrorDetail {
    pub code: String,
    pub message: String,
    /// The field a refused body got wrong, where the host names it (the Controls' parameters, 1.33.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

/// The fields of a chat's variables form (`GET /conversations/{id}/variable-fields`, 1.34.0), as
/// today's `get_chat_variables_schema` reads them from the prompt the chat uses: each has `key`,
/// `type` and `required`, and any of `label`, `placeholder`, `default`, `options`, `min`, `max`,
/// `step`, `minlength`, `maxlength` its definition gives.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct VariableFields {
    #[cfg_attr(feature = "ts", ts(type = "Array<{ key: string, type: string, required: boolean, label?: unknown, placeholder?: unknown, default?: unknown, options?: unknown[], min?: unknown, max?: unknown, step?: unknown, minlength?: unknown, maxlength?: unknown }>"))]
    pub fields: Vec<serde_json::Map<String, Value>>,
}

/// One of the person's prompts in Open WebUI's Workspace (`GET /prompts`, 1.37.0): «/» then
/// `command` puts `content` in the composer, as today's «/» does.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PromptItem {
    pub command: String,
    pub name: String,
    pub content: String,
}

/// The active prompts, newest first, as Open WebUI lists them for today's «/».
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PromptList {
    pub prompts: Vec<PromptItem>,
}

/// One of the person's skills in Open WebUI's Workspace (`GET /skills`, 1.37.0): «$» names it in a
/// send's `skills`. `active` false: listed as today's «$» lists it, but a turn does not use it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SkillItem {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub active: bool,
}

/// One of Open WebUI's knowledge for «#» (`GET /knowledge`, 1.37.0): a knowledge base (its
/// description) or a file of the person's knowledge (the name of its knowledge base, when it has one).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct KnowledgeItem {
    pub kind: KnowledgeKind,
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Open WebUI's knowledge for the typed text (`?q=`), as today's «#» lists it: bases, then files.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct KnowledgeList {
    pub items: Vec<KnowledgeItem>,
}

/// Open WebUI's first page of skills for the typed text (`?q=`), as today's «$» shows it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SkillList {
    pub skills: Vec<SkillItem>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

// ------------------------------------------------------------------------------------------------
// Events (§5)

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Hello {
    pub protocol: String,
    pub seq: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Removed {
    pub id: String,
}

/// `conversation.saved` (1.41.0), the last event of a temporary chat's own stream: `id` was saved as
/// `conversation`. The stream then ends.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Saved {
    pub id: String,
    pub conversation: Conversation,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PartEvent {
    pub message_id: String,
    pub index: i64,
    pub part: Part,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Delta {
    pub message_id: String,
    pub index: i64,
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TurnStarted {
    pub message_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// Transient hint for direct chat attachments. No partial arguments or proposed file paths.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TurnActivity {
    pub message_id: String,
    pub preparing_file: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TurnFinished {
    pub message_id: String,
    pub status: MessageStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JobProgressEvent {
    pub job_id: String,
    pub progress: JobProgress,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JobUpdateEvent {
    pub job_id: String,
    pub update: JobUpdate,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JobStepEvent {
    pub job_id: String,
    pub step: JobStep,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JobFileEvent {
    pub job_id: String,
    pub change: FileChange,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JobCorrection {
    pub job_id: String,
    pub message_id: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SnapshotRequired {
    pub reason: String,
}

/// `job.undone` (1.47.0): jobs of the conversation undone in their project folder (§4.8), by this
/// chat or another client (the app's `/earendel/projects`), newest first.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JobsUndone {
    pub project_id: String,
    pub job_ids: Vec<String>,
}

/// `job.redone` (1.47.0): the last undo of the folder was redone, the job's files back as it left them.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct JobRedone {
    pub project_id: String,
    pub job_id: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ModelsUpdated {}

/// Where an import stands (1.51.0, §9): `running` while chats come over, then `done`, or `failed`
/// (the source could not be read, or some chats could not be imported) and tried again at the next start.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ImportState {
    Running,
    Done,
    Failed,
}

/// A chat the import could not bring over, and why (nothing of it was written).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ImportFailure {
    /// Its id in the source.
    pub chat_id: String,
    pub title: String,
    pub reason: String,
}

/// The import of a 0.5 install's chats at the first start (1.51.0, §9): `GET /import` and
/// `import.updated` on the app stream. `chats_done` of `chats_in_source` while it runs (imported,
/// already there or failed); the counts it ended with after.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ImportStatus {
    /// `open-webui`.
    pub source: String,
    pub state: ImportState,
    pub chats_in_source: usize,
    pub chats_done: usize,
    pub chats_imported: usize,
    /// Already here from an earlier run.
    pub chats_skipped: usize,
    pub messages_imported: usize,
    pub files_imported: usize,
    /// Files a message named but neither their row nor their bytes were found: a notice in the message.
    pub files_missing: usize,
    pub failed: Vec<ImportFailure>,
    /// Why the source could not be read (`failed` with no chat failed).
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional, type = "string | null"))]
    pub error: Option<String>,
    pub started_at: i64,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional, type = "number | null"))]
    pub finished_at: Option<i64>,
}

/// An event's type and data (`{"type": …, "data": …}` in the frame).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", content = "data")]
pub enum EventBody {
    #[serde(rename = "hello")]
    Hello(Hello),
    #[serde(rename = "conversation.created")]
    ConversationCreated(Conversation),
    #[serde(rename = "conversation.updated")]
    ConversationUpdated(Conversation),
    #[serde(rename = "conversation.deleted")]
    ConversationDeleted(Removed),
    #[serde(rename = "conversation.saved")]
    ConversationSaved(Saved),
    #[serde(rename = "message.created")]
    MessageCreated(Message),
    #[serde(rename = "message.updated")]
    MessageUpdated(Message),
    #[serde(rename = "part.added")]
    PartAdded(PartEvent),
    #[serde(rename = "part.updated")]
    PartUpdated(PartEvent),
    #[serde(rename = "text.delta")]
    TextDelta(Delta),
    #[serde(rename = "thinking.delta")]
    ThinkingDelta(Delta),
    #[serde(rename = "turn.started")]
    TurnStarted(TurnStarted),
    #[serde(rename = "turn.activity")]
    TurnActivity(TurnActivity),
    #[serde(rename = "turn.finished")]
    TurnFinished(TurnFinished),
    #[serde(rename = "job.started")]
    JobStarted(Job),
    #[serde(rename = "job.progress")]
    JobProgress(JobProgressEvent),
    #[serde(rename = "job.update")]
    JobUpdate(JobUpdateEvent),
    #[serde(rename = "job.step")]
    JobStep(JobStepEvent),
    #[serde(rename = "job.file_changed")]
    JobFileChanged(JobFileEvent),
    #[serde(rename = "job.correction_received")]
    JobCorrectionReceived(JobCorrection),
    #[serde(rename = "job.finished")]
    JobFinished(Job),
    #[serde(rename = "job.undone")]
    JobUndone(JobsUndone),
    #[serde(rename = "job.redone")]
    JobRedone(JobRedone),
    #[serde(rename = "approval.requested")]
    ApprovalRequested(Approval),
    #[serde(rename = "approval.resolved")]
    ApprovalResolved(Approval),
    #[serde(rename = "attachment.updated")]
    AttachmentUpdated(Attachment),
    #[serde(rename = "settings.updated")]
    SettingsUpdated(Settings),
    #[serde(rename = "preferences.updated")]
    PreferencesUpdated(Preferences),
    #[serde(rename = "models.updated")]
    ModelsUpdated(ModelsUpdated),
    #[serde(rename = "import.updated")]
    ImportUpdated(ImportStatus),
    #[serde(rename = "snapshot_required")]
    SnapshotRequired(SnapshotRequired),
}

/// One frame of a stream: `data:` of the SSE event.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Event {
    /// Absent only on `hello`, which is not numbered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    pub at: i64,
    #[serde(flatten)]
    pub body: EventBody,
}

}

// Serde buffers flattened fields with deserialize_any. With serde_json's arbitrary_precision,
// that buffer represents decimals as private maps, which a typed f64 cannot read directly.
// Recover JSON numbers at the envelope boundary before decoding the tagged payload.
impl<'de> Deserialize<'de> for Event {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Frame {
            seq: Option<i64>,
            conversation_id: Option<String>,
            at: i64,
            #[serde(flatten)]
            body: Value,
        }
        let Frame { seq, conversation_id, at, body } = Frame::deserialize(d)?;
        let body = serde_json::from_value(body).map_err(serde::de::Error::custom)?;
        Ok(Self { seq, conversation_id, at, body })
    }
}

impl EventBody {
    /// The SSE `event:` name.
    pub fn name(&self) -> &'static str {
        match self {
            EventBody::Hello(_) => "hello",
            EventBody::ConversationCreated(_) => "conversation.created",
            EventBody::ConversationUpdated(_) => "conversation.updated",
            EventBody::ConversationDeleted(_) => "conversation.deleted",
            EventBody::ConversationSaved(_) => "conversation.saved",
            EventBody::MessageCreated(_) => "message.created",
            EventBody::MessageUpdated(_) => "message.updated",
            EventBody::PartAdded(_) => "part.added",
            EventBody::PartUpdated(_) => "part.updated",
            EventBody::TextDelta(_) => "text.delta",
            EventBody::ThinkingDelta(_) => "thinking.delta",
            EventBody::TurnStarted(_) => "turn.started",
            EventBody::TurnActivity(_) => "turn.activity",
            EventBody::TurnFinished(_) => "turn.finished",
            EventBody::JobStarted(_) => "job.started",
            EventBody::JobProgress(_) => "job.progress",
            EventBody::JobUpdate(_) => "job.update",
            EventBody::JobStep(_) => "job.step",
            EventBody::JobFileChanged(_) => "job.file_changed",
            EventBody::JobCorrectionReceived(_) => "job.correction_received",
            EventBody::JobFinished(_) => "job.finished",
            EventBody::JobUndone(_) => "job.undone",
            EventBody::JobRedone(_) => "job.redone",
            EventBody::ApprovalRequested(_) => "approval.requested",
            EventBody::ApprovalResolved(_) => "approval.resolved",
            EventBody::AttachmentUpdated(_) => "attachment.updated",
            EventBody::SettingsUpdated(_) => "settings.updated",
            EventBody::PreferencesUpdated(_) => "preferences.updated",
            EventBody::ModelsUpdated(_) => "models.updated",
            EventBody::ImportUpdated(_) => "import.updated",
            EventBody::SnapshotRequired(_) => "snapshot_required",
        }
    }

    /// Whether the app stream (`GET /stream`) also carries it (§5.2).
    pub fn app_wide(&self) -> bool {
        matches!(
            self,
            EventBody::ConversationCreated(_)
                | EventBody::ConversationUpdated(_)
                | EventBody::ConversationDeleted(_)
                | EventBody::TurnStarted(_)
                | EventBody::TurnFinished(_)
                | EventBody::JobStarted(_)
                | EventBody::JobFinished(_)
                | EventBody::JobUndone(_)
                | EventBody::JobRedone(_)
                | EventBody::ApprovalRequested(_)
                | EventBody::ApprovalResolved(_)
                | EventBody::SettingsUpdated(_)
                | EventBody::PreferencesUpdated(_)
                | EventBody::ModelsUpdated(_)
                | EventBody::ImportUpdated(_)
        )
    }
}

impl Message {
    /// The message's visible text: its text parts joined (what search and the model read).
    pub fn text(&self) -> String {
        let mut out = String::new();
        for part in &self.parts {
            if let Part::Text { text } = part {
                out.push_str(text);
            }
        }
        out
    }
}

/// `serde(with)` for `Option<Option<T>>`: absent → None, `null` → Some(None), value → Some(Some).
pub mod double_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(
        value: &Option<Option<T>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(inner) => inner.serialize(s),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(d).map(Some)
    }
}

impl Default for Preferences {
    /// Today's app's (6b's B.4 list and, since 1.24.0, its table of the look's keys).
    fn default() -> Self {
        Preferences {
            notify_when_arc_finishes: true,
            notify_approval: false,
            notify_needs_answer: false,
            notify_reply_ready: true,
            notify_failed: true,
            notify_background: true,
            keep_mac_awake: true,
            shortcuts: Default::default(),
            auto_archive_days: 0,
            work_folder: String::new(),
            repo_roots: Vec::new(),
            repo_excludes: ["node_modules", ".build", "build", "target", "Library", ".Trash"].map(String::from).to_vec(),
            voice_dictation: true,
            voice_language: "auto".into(),
            voice_max_seconds: 0,
            terminal_env: String::new(),
            language: "system".into(),
            person_avatar: "initials".into(),
            person_initials: String::new(),
            arc_avatar: "circle".into(),
            setup_sky: "nebulosa".into(),
            theme: "earendel".into(),
            accent: "earendel".into(),
            custom_accent: "#7C5CFC".into(),
            high_contrast: false,
            interface_font: "system".into(),
            // 110% unless the person chose a scale (founder, 2026-12-04).
            interface_scale: 110,
            chat_text_size: 100,
            line_spacing: "normal".into(),
            code_font: "sfMono".into(),
            code_size: 14,
            density: "comfortable".into(),
            composer_style: "claude".into(),
            chat_width: "medium".into(),
            // Reasoning unless the person chose another view (6a, rc.4, 2026-12-05).
            transcript_view: "reasoning".into(),
            reasoning_open: false,
            diff_view: "open".into(),
            reduce_motion: false,
            view_mode: "simple".into(),
            terminal_font: "JetBrainsMono Nerd Font Mono".into(),
            right_column: false,
            web_sidebar: false,
            sessions_hidden: false,
            sidebar_width: 260.0,
            panel_width: 320.0,
            terminal_height: 220.0,
            // By project unless the person chose dates (1.60.0, the sidebar's projects).
            session_grouping: "project".into(),
            session_order: "recent".into(),
            session_state: "all".into(),
            session_archived: false,
            terminal_bottom: false,
            terminal_shown: true,
            session_tabs: Vec::new(),
            session_selected: 0,
            panel_tabs: Vec::new(),
            panel_selected: String::new(),
            quick_entry_enabled: true,
            quick_entry_shortcut: String::new(),
            added_models: Vec::new(),
            chatgpt_plan_welcomed: false,
            project_order: Vec::new(),
            project_names: Default::default(),
            projects_folded: Vec::new(),
            projects_show_all: false,
        }
    }
}

impl ChatParams {
    /// Every parameter's name, as the engine reads it.
    pub const NAMES: [&'static str; 15] = [
        "temperature",
        "top_p",
        "top_k",
        "min_p",
        "typical_p",
        "repeat_penalty",
        "repeat_last_n",
        "presence_penalty",
        "frequency_penalty",
        "seed",
        "stop",
        "mirostat",
        "mirostat_tau",
        "mirostat_eta",
        "num_predict",
    ];

    pub fn is_empty(&self) -> bool {
        *self == ChatParams::default()
    }

    /// The sampling options a turn sends the engine (`num_predict` apart: the turn's own bound).
    pub fn sampling(&self) -> serde_json::Map<String, Value> {
        let mut map = match serde_json::to_value(self) {
            Ok(Value::Object(m)) => m,
            _ => serde_json::Map::new(),
        };
        map.remove("num_predict");
        map
    }

    /// The Open WebUI chat's `chat.params`, read leniently as its Controls panel wrote them: numbers
    /// or numeric text, `max_tokens` for `num_predict`, a stop list as text split at the commas.
    /// Anything else (Open WebUI's own settings, `num_ctx`) is left out.
    pub fn from_open_webui(params: &Value) -> ChatParams {
        let mut out = serde_json::Map::new();
        let Some(given) = params.as_object() else { return ChatParams::default() };
        for name in Self::NAMES {
            let raw = match name {
                "num_predict" => given.get("num_predict").filter(|v| !v.is_null()).or_else(|| given.get("max_tokens")),
                _ => given.get(name),
            };
            let Some(raw) = raw.filter(|v| !v.is_null()) else { continue };
            let value = if name == "stop" {
                match raw {
                    Value::String(s) => Some(Value::from(s.split(',').map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>())),
                    Value::Array(a) if a.iter().all(Value::is_string) => Some(raw.clone()),
                    _ => None,
                }
            } else {
                let number = match raw {
                    Value::Number(n) => n.as_f64(),
                    Value::String(s) => s.trim().parse::<f64>().ok(),
                    _ => None,
                };
                number.filter(|n| n.is_finite()).map(|n| if n.fract() == 0.0 && n.abs() < 9.0e15 { Value::from(n as i64) } else { Value::from(n) })
            };
            if let Some(v) = value {
                out.insert(name.into(), v);
            }
        }
        // One at a time: a value of the wrong kind (a fraction for `top_k`) leaves only that one out.
        let mut kept = ChatParams::default();
        for (k, v) in out {
            let mut one = serde_json::to_value(&kept).unwrap_or_default();
            one[&k] = v;
            if let Ok(p) = serde_json::from_value(one) {
                kept = p;
            }
        }
        kept
    }
}

/// A temporary chat's id begins with this (1.39.0), as today's `temporary:<socket>`.
pub const TEMPORARY: &str = "temporary:";

pub fn is_temporary(conversation_id: &str) -> bool {
    conversation_id.starts_with(TEMPORARY)
}

#[cfg(test)]
#[test]
fn delegation_scope_survives_approval_events_and_legacy_cards_remain_unchanged() {
    use serde_json::json;
    let old = json!({
        "id": "test", "kind": "cloud_consent", "reason": "delegate_edit",
        "status": "pending", "created_at": 1, "expires_at": 2, "text": "Original brief"
    });
    let legacy: Approval = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(json!(legacy), old);
    for reviewer in [None, Some("claude"), Some("grok")] {
        let mut current = old.clone();
        let mut scope = json!({
            "project":"Example", "astra":true, "connectors":["Studio"],
            "can_write":true, "review_reads":reviewer == Some("claude"), "unavailable":["Other"]
        });
        if let Some(name) = reviewer {
            scope["reviewer"] = json!(name);
        }
        current["delegation"] = scope;
        let card: Approval = serde_json::from_value(current.clone()).unwrap();
        assert_eq!(json!(EventBody::ApprovalRequested(card.clone()))["data"], current);
        assert_eq!(json!(EventBody::ApprovalResolved(card))["data"], current);
    }
}

#[test]
fn persisted_events_keep_decimal_fields_and_large_values_across_replay() {
    // Decimal preferences, turn speeds and sampling controls all pass through the same envelope.
    for wire in [
        r#"{"type":"preferences.updated","data":{"EarendelSidebarWidth":260.5},"at":1}"#,
        r#"{"at":2,"type":"turn.finished","data":{"message_id":"m","status":"complete","usage":{"tokens_per_second":38.75}}}"#,
        r#"{"at":3,"type":"conversation.updated","data":{"id":"c","title":"test","created_at":1,"updated_at":2,"seq":1,"pinned":false,"archived":false,"params":{"temperature":0.3},"variables":{"n":18446744073709551616}}}"#,
    ] {
        let saved: Value = serde_json::from_str(wire).unwrap();
        let event: Event = serde_json::from_str(wire).unwrap();
        let decoded = serde_json::to_value(event).unwrap();
        for (name, value) in saved["data"].as_object().unwrap() {
            assert_eq!(decoded["data"][name], *value, "{name}");
        }
    }
    let invalid = r#"{"at":4,"type":"preferences.updated","data":{"EarendelSidebarWidth":"invalid"}}"#;
    assert!(serde_json::from_str::<Event>(invalid).is_err());
}
