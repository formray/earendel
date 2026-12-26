// Generated from host/crates/chat/src/model.rs by `cargo run -p earendel-chat --features ts --bin chat-contract`.
// Do not edit: change the Rust types (and docs/0.5.0/chat-protocol.md) and regenerate.

export const PROTOCOL_VERSION = "1.67.0";

export type Conversation = { id: string, title: string, created_at: number, updated_at: number, pinned: boolean, archived: boolean, folder_id?: string | null, project?: string | null, model?: string | null, reasoning?: string | null, current_message_id?: string | null, last_read_at?: number | null, 
/**
 * Memoria for this chat: the person's confirmed entries reach its answers (on by default;
 * `PATCH {"personal_memory": false}` turns it off for this chat only). Kept in agreement with
 * the Open WebUI chat's per-chat marker (`PersonMemory::set_chat`, `chat_off`).
 */
personal_memory: boolean, 
/**
 * The person's own system prompt for this chat (Controls): it reaches every answer right after
 * Arc's head, as the Open WebUI chat's Controls prompt does. Absent when none is set.
 */
system_prompt?: string | null, 
/**
 * The person's model parameters for this chat (Controls); `{}` when none is set.
 */
params: ChatParams, 
/**
 * This chat's values for its prompt's `{{chat.variables.…}}` (the form above the composer,
 * 1.34.0), as given; `{}` when none is set.
 */
variables: { [key in string]: unknown }, imported_from?: ImportedFrom | null, 
/**
 * The last event seq of this conversation's stream.
 */
seq: number, 
/**
 * A temporary chat (1.39.0, id `temporary:…`): held only in the host's memory, never in the
 * list, the archive or the search, gone when the host restarts.
 */
temporary?: boolean, };

export type ImportedFrom = { source: string, id: string, imported_at: number, };

export type ChatParams = { temperature?: number | null, top_p?: number | null, top_k?: number | null, min_p?: number | null, typical_p?: number | null, repeat_penalty?: number | null, repeat_last_n?: number | null, presence_penalty?: number | null, frequency_penalty?: number | null, seed?: number | null, stop?: Array<string> | null, mirostat?: number | null, mirostat_tau?: number | null, mirostat_eta?: number | null, num_predict?: number | null, };

export type Role = "user" | "assistant";

export type MessageStatus = "queued" | "running" | "complete" | "stopped" | "failed" | "empty";

export type Message = { id: string, conversation_id: string, parent_id?: string | null, role: Role, status: MessageStatus, created_at: number, updated_at: number, model?: string | null, parts: Array<Part>, attachments: Array<AttachmentRef>, 
/**
 * What the person named with a question (1.36.0): another chat, a project file; left out when
 * none. A `{conversation_id}` stays context for every later turn of the branch.
 */
references?: Array<Reference>, 
/**
 * The Open WebUI skills a question named with «$» (1.37.0), by id; left out when none. Each
 * stays in the context of every later turn of the branch, as today's `<$id|label>` tag does.
 */
skills?: Array<string>, usage?: Usage | null, error?: string | null, client_message_id?: string | null, 
/**
 * The person's rating of an answer (`POST /messages/{id}/feedback`, 1.14.0).
 */
feedback?: Feedback | null, 
/**
 * The reasoning an answer ran with (1.52.0); left out on questions and on answers from before.
 */
reasoning?: ReasoningUsed | null, };

export type ToolStatus = "running" | "ok" | "error";

export type NoticeLevel = "info" | "warning" | "error";

export type Part = { "type": "text", text: string, } | { "type": "thinking", text: string, duration_ms?: number | null, } | { "type": "tool_call", call_id: string, name: string, arguments: unknown, status: ToolStatus, output?: string | null, started_at: number, finished_at?: number | null, } | { "type": "file", attachment_id: string, } | { "type": "job", job_id: string, } | { "type": "approval", approval_id: string, } | { "type": "notice", level: NoticeLevel, text: string, } | { "type": "sources", sources: Array<Source>, };

export type Source = { index: number, kind: SourceKind, 
/**
 * `kind: "chat"`: the chat read.
 */
conversation_id?: string | null, 
/**
 * `kind: "file"`: the attachment read (1.42.0).
 */
attachment_id?: string | null, 
/**
 * `kind: "knowledge"`: what «#» named of Open WebUI's knowledge (1.48.0), a knowledge base
 * (`collection`) or one of its files (`file`)...
 */
knowledge_kind?: KnowledgeKind | null, 
/**
 * ...and its id in Open WebUI.
 */
knowledge_id?: string | null, 
/**
 * `kind: "web"`: the web page attached by its address, its address (1.49.0; an attachment, with
 * its `attachment_id`, since 1.50.0).
 */
url?: string | null, 
/**
 * Its title (a file: its name; a web page: its address) when the turn read it.
 */
title: string, 
/**
 * What the model read of it, in order (1.45.0): a file's whole text or the passages its question
 * found, a card or a table's text, a chat's text; as b17's `sources[].document`. None when not
 * known (an answer from before 1.45.0).
 */
passages?: Array<string> | null, };

export type SourceKind = "chat" | "file" | "knowledge" | "web";

export type Usage = { prompt_tokens?: number | null, cached_tokens?: number | null, first_token_ms?: number | null, completion_tokens?: number | null, duration_ms?: number | null, tokens_per_second?: number | null, };

export type AttachmentRef = { attachment_id: string, name: string, media_type: string, size: number, };

export type AttachmentSource = "upload" | "url" | "arc" | "job" | "import";

export type TextStatus = "none" | "pending" | "ready" | "failed";

export type Attachment = { id: string, name: string, media_type: string, size: number, sha256: string, created_at: number, source: AttachmentSource, conversation_id?: string | null, message_id?: string | null, project_path?: string | null, url?: string | null, text_status: TextStatus, };

export type Folder = { id: string, name: string, parent_id?: string | null, created_at: number, updated_at: number, expanded: boolean, };

export type JobStatus = "running" | "stopping" | "delivered" | "stopped" | "failed";

export type JobProgress = { phase: string, round?: number | null, round_limit?: number | null, output_bytes?: number | null, thinking_bytes?: number | null, checks_started?: number | null, checks_completed?: number | null, checks_passed?: number | null, checks_failed?: number | null, phase_elapsed_ms?: number | null, last_event_age_ms?: number | null, last_fragment_age_ms?: number | null, };

export type JobStepKind = "tool" | "command" | "check" | "note" | "plan" | "thinking";

export type JobStep = { seq: number, at: number, kind: JobStepKind, title: string, detail?: string | null, status: ToolStatus, exit_code?: number | null, };

export type JobUpdate = { at: number, after_message_id: string, text: string, };

export type ChangeKind = "added" | "modified" | "deleted";

export type FileChange = { path: string, change: ChangeKind, diff?: string | null, diff_truncated: boolean, 
/**
 * Lines added and removed by the whole change, from the project's journal when the job ends
 * (1.57.0); absent while it runs and for a file without lines (a picture, a binary).
 */
plus?: number | null, minus?: number | null, };

export type DeliveredRun = { command: string, output: string, 
/**
 * How it ended, in [`Delivery::runs`] (1.61.0); absent in `run` and when the run reported none.
 */
exit_code?: number | null, };

export type DeliveredCommand = { command: string, exit_code?: number | null, output_tail?: string | null, };

export type DeliveryCheck = { name: string, ok: boolean, detail?: string | null, };

export type Delivery = { 
/**
 * The host's first sentence of the delivery, as 0.5's answer began: what happened («Done.», or
 * the limit the job stopped at) and what was made, with how to open or run it, in the app's
 * language when the job delivered. None from a host that does not write it (1.54.0).
 */
headline?: string | null, summary: string, files: Array<AttachmentRef>, commands: Array<DeliveredCommand>, checks: Array<DeliveryCheck>, how_to_run?: string | null, open_url?: string | null, 
/**
 * The limit the job stopped at before finishing, with its files delivered as they were
 * (`turn_limit`, `time_limit`, `no_progress`, `no_tool_calls`, `model_failed`, `cut_off`,
 * `error`): the card says it stopped, never that it finished (1.58.0). None when the job called
 * finish, or stopped quietly after its checks passed.
 */
limit?: string | null, 
/**
 * The program's run the delivery quotes, with what it printed, for the card's face (1.59.0): None
 * when the job's run printed nothing, or the delivery quotes no run (a page, a service).
 */
run?: DeliveredRun | null, 
/**
 * Every distinct command the job ran after its last edit, in the order they first ran, each with
 * its last 12 printed lines and how it ended (1.61.0, founder 2026-12-10: all open on the card, at
 * most 5, the rest folded). Empty when nothing ran after the last edit.
 */
runs?: Array<DeliveredRun>, };

export type Job = { id: string, conversation_id: string, message_id: string, 
/**
 * The person's request that started it: its question's text, at most [`REQUEST_CHARS`]
 * characters and `…` (1.10.0).
 */
request?: string | null, project: string, project_dir: string, status: JobStatus, started_at: number, finished_at?: number | null, progress?: JobProgress | null, steps: Array<JobStep>, changes: Array<FileChange>, delivery?: Delivery | null, error?: string | null, 
/**
 * Undone in its project folder (§4.8, 1.56.0): `true` after an undo of it, whoever asked (this
 * chat or the Projects page), until its redo. Absent when it is not undone. Whatever `status`
 * says, an undone job's files are back as they were before it (0.5's Activity: «Undone» wins).
 */
undone?: boolean | null, updates?: Array<JobUpdate>, };

export type ApprovalKind = "command" | "question" | "cloud_consent" | "memory";

export type ApprovalStatus = "pending" | "answered" | "expired" | "withdrawn";

export type ApprovalAnswer = { allow?: boolean | null, always?: boolean | null, 
/**
 * `null` is «Decidi tu» for a question; absent when not a question.
 */
choice?: number | null, text?: string | null, answered_at: number, };

export type DelegationConsentInfo = { project: string, reviewer?: string | null, astra: boolean, connectors: Array<string>, can_write: boolean, review_reads: boolean, temporary_blender?: boolean | null, unavailable: Array<string>, };

export type Approval = { id: string, conversation_id?: string | null, message_id?: string | null, job_id?: string | null, kind: ApprovalKind, status: ApprovalStatus, created_at: number, expires_at: number, command?: string | null, reason?: string | null, outside_sandbox?: boolean | null, question?: string | null, options?: Array<string> | null, text?: string | null, delegation?: DelegationConsentInfo | null, answer?: ApprovalAnswer | null, };

export type MatchKind = "text" | "vector" | "both";

export type DocumentHit = { attachment_id: string, name: string, passage: string, start: number, end: number, score: number, match: MatchKind, };

export type ReasoningLevel = { id: string, name: string, hint?: string | null, };

export type Progress = { done: number, total: number, };

export type ModelChoice = { id: string, slot?: string | null, 
/**
 * The model itself («Inkling 2 Mini»); for an Arc level whose model the engine does not name, the
 * level's words («Arc Heavy»). Never the caller id (1.25.0).
 */
name: string, 
/**
 * The Arc level's words («Arc Heavy»), when `name` is the model it holds (1.25.0).
 */
label?: string | null, 
/**
 * The model file's quantization as the engine names it («Q8_0») (1.25.0).
 */
quant?: string | null, available: boolean, reason?: string | null, downloading?: Progress | null, 
/**
 * An Arc level's state in the engine (1.55.0): `loaded` (in memory), `downloaded` (on the Mac,
 * loads when used), `downloading`, `queued`, `on_request`, `failed`… as `/earendel/downloads`
 * says it; absent for a cloud or Workspace model, or without the engine.
 */
state?: string | null, reasoning: Array<ReasoningLevel>, vision: boolean, cloud: boolean, 
/**
 * A Workspace model of the person's (Open WebUI, 1.37.0): the Arc model it runs on; its
 * `reasoning`, `available` and `reason` are that model's.
 */
base?: string | null, 
/**
 * A Workspace model's description.
 */
description?: string | null, 
/**
 * What the composer selects on choosing a Workspace model, as today's page fills it.
 */
defaults?: ModelDefaults | null, };

export type ModelDefaults = { 
/**
 * Its tools (`meta.toolIds`, even an empty list); None when it names none: the composer keeps
 * the person's own default tools. The page keeps only the tools the person can see (its Tools
 * list); the composer does the same.
 */
tools?: Array<string> | null, 
/**
 * Its skills that are on (`meta.skillIds`); none selected when it names none.
 */
skills: Array<string>, 
/**
 * Its default filters among the filters it has (`meta.defaultFilterIds`); None when it names
 * none: the composer leaves its filters as they are.
 */
filters?: Array<string> | null, 
/**
 * Web search on or off (`meta.defaultFeatureIds` holds `web_search`), only for a model whose
 * capabilities allow web search and that names default features; None: as it is.
 */
web_search?: boolean | null, };

export type VoiceSettings = { enabled: boolean, voice?: string | null, interruption: boolean, };

export type Settings = { language: string, appearance: string, reasoning_default?: string | null, tool_calls: string, avatar?: string | null, voice: VoiceSettings, web_search_default: boolean, 
/**
 * Who the person is (1.12.0); empty on a store saved before.
 */
person: Person, 
/**
 * The presentation was finished or skipped (1.12.0): the app's `onboarding-seen` marker.
 */
onboarding_seen: boolean, 
/**
 * The person's default System Prompt (Settings › General): a chat without its own reads it.
 * Absent when none is set.
 */
system_prompt?: string | null, 
/**
 * The person's default model parameters (Settings › General › Advanced Parameters): a chat's
 * own win name by name; `{}` when none is set.
 */
params: ChatParams, 
/**
 * The person's `{{user.variables.…}}` (Settings › Account › User Variables, 1.34.0): lowercase
 * snake-case keys, text values; `{}` when none is set.
 */
variables: { [key in string]: string }, };

export type Preferences = { notifyWhenArcFinishes: boolean, "EarendelNotify.approval": boolean, "EarendelNotify.needsAnswer": boolean, "EarendelNotify.replyReady": boolean, "EarendelNotify.failed": boolean, "EarendelNotify.background": boolean, keepMacAwakeWhileArcWorks: boolean, 
/**
 * Command id → `"control+option+shift+command+<key code>"` (the modifiers that apply, in that
 * order), `""` = no shortcut; a missing id is the default. Replaced whole on `PATCH`.
 */
EarendelShortcuts: { [key in string]: string }, 
/**
 * 0 (never), 7, 14, 30, 60 or 90.
 */
EarendelAutoArchiveDays: number, 
/**
 * Where a terminal opens without a project or a folder asked: an absolute path, or `""`.
 */
EarendelWorkFolder: string, 
/**
 * Absolute paths, in the person's order.
 */
EarendelRepoRoots: Array<string>, 
/**
 * Folder names skipped when repositories are searched.
 */
EarendelRepoExcludes: Array<string>, EarendelVoiceDictation: boolean, 
/**
 * `auto`, `it` or `en`.
 */
EarendelVoiceLanguage: string, 
/**
 * 0 (no limit), 30, 60, 120 or 300.
 */
EarendelVoiceMaxSeconds: number, 
/**
 * `NAME=value` lines (`#` starts a comment) every new terminal gets.
 */
EarendelTerminalEnv: string, 
/**
 * `system` (like the Mac), `it` or `en`; v1 `language` keeps the resolved one.
 */
EarendelLanguage: string, 
/**
 * `initials` or `image` (the picture itself is v1 `avatar`).
 */
EarendelPersonAvatar: string, 
/**
 * One or two letters or digits in upper case, as today's app keeps them (a longer text is cut to
 * its first two); empty: from the name.
 */
EarendelPersonInitials: string, 
/**
 * `circle` or `particles`.
 */
EarendelArcAvatar: string, 
/**
 * The introduction's backdrop: `nebulosa` or `polvere` (stardust).
 */
EarendelSetupSky: string, 
/**
 * earendel, notte, carta, ardesia, catppuccin, solarized, everforest, nord, rosepine, tokyonight, one, helix or caldera.
 */
EarendelTheme: string, 
/**
 * earendel, indigo, sage, plum, graphite, orange, coral, raspberry, gold or custom.
 */
EarendelAccent: string, 
/**
 * system, rounded, serif, avenir or charter.
 */
EarendelInterfaceFont: string, 
/**
 * Percent: 90, 100, 110, 125, 150 or 175.
 */
EarendelInterfaceScale: number, 
/**
 * Percent: 85, 100, 115, 130 or 150.
 */
EarendelChatTextSize: number, 
/**
 * tight, normal or airy.
 */
EarendelLineSpacing: string, 
/**
 * sfMono, menlo, monaco or courier.
 */
EarendelCodeFont: string, 
/**
 * Points: 12, 13, 14, 15, 16 or 18.
 */
EarendelCodeSize: number, 
/**
 * comfortable or compact.
 */
EarendelDensity: string, 
/**
 * claude or codex.
 */
EarendelComposerStyle: string, 
/**
 * narrow, medium or full.
 */
EarendelChatWidth: string, 
/**
 * normal, reasoning or detailed.
 */
EarendelTranscriptView: string, EarendelReasoningOpen: boolean, 
/**
 * open, closed or hidden.
 */
EarendelDiffView: string, EarendelReduceMotion: boolean, 
/**
 * simple or advanced.
 */
EarendelViewMode: string, 
/**
 * A font name, at most 1000 characters.
 */
EarendelTerminalFont: string, EarendelRightColumn: boolean, EarendelWebSidebar: boolean, EarendelSessionsHidden: boolean, 
/**
 * Points, 200 to 420: a value outside is brought inside, as today's app does.
 */
EarendelSidebarWidth: number, 
/**
 * Points, 320 to 760, brought inside like the sidebar's.
 */
EarendelPanelWidth: number, 
/**
 * Points, 120 to 640, brought inside like the sidebar's.
 */
EarendelTerminalHeight: number, 
/**
 * date or project.
 */
EarendelSessionGrouping: string, 
/**
 * recent or title.
 */
EarendelSessionOrder: string, 
/**
 * all, working, unread, attention or quiet.
 */
EarendelSessionState: string, EarendelSessionArchived: boolean, EarendelTerminalBottom: boolean, EarendelTerminalShown: boolean, 
/**
 * The open chat tabs' conversation ids in order (`""`: a new session's).
 */
EarendelSessionTabs: Array<string>, 
/**
 * The shown tab's index, 0 to 199.
 */
EarendelSessionSelected: number, 
/**
 * The side panel's open tabs in order: changes, browser, files, terminal or activity.
 */
EarendelPanelTabs: Array<string>, 
/**
 * The shown panel tab, or `""`.
 */
EarendelPanelSelected: string, EarendelQuickEntryEnabled: boolean, 
/**
 * Stored like `EarendelShortcuts`' values; `""`: the default, `control+option+49` (⌃⌥Space).
 */
EarendelQuickEntryShortcut: string, 
/**
 * The GGUF files added from the Mac: absolute paths, in order.
 */
EarendelAddedModels: Array<string>, 
/**
 * The ChatGPT plan's one-time notice was shown.
 */
EarendelChatGPTPlanWelcomed: boolean, 
/**
 * The sidebar's projects in the person's order: project ids (`Conversation.project`), 1.60.0.
 */
EarendelProjectOrder: Array<string>, 
/**
 * Project id → the name the person gave it in the sidebar (each at most 64 UTF-16 units), 1.60.0.
 * Replaced whole on `PATCH`.
 */
EarendelProjectNames: { [key in string]: string }, 
/**
 * The project ids whose sidebar section is folded, 1.60.0.
 */
EarendelProjectsFolded: Array<string>, 
/**
 * Every project in the sidebar lists all its chats (else its first few), 1.60.0.
 */
EarendelProjectsShowAll: boolean, EarendelCustomAccent: string, EarendelHighContrast: boolean, };

export type Person = { name: string, 
/**
 * How Arc calls them; empty: the name.
 */
call_name: string, about: string, projects_folder?: string | null, 
/**
 * The profile a System Prompt reads (1.34.0), as today's Settings › Account keeps it:
 * `{{USER_EMAIL}}`, `{{USER_BIO}}`, `{{USER_GENDER}}`, `{{USER_BIRTH_DATE}}` and `{{USER_AGE}}`.
 * One line each, left out when empty; `birth_date` is a real calendar day, `YYYY-MM-DD`.
 */
email?: string | null, bio?: string | null, gender?: string | null, birth_date?: string | null, };

export type CreateConversation = { 
/**
 * `temporary:<id>` with `temporary: true`, else 1-64 of A-Z a-z 0-9 _ -.
 */
id?: string | null, 
/**
 * A temporary chat (1.39.0): never saved, gone when the host restarts; no folder.
 */
temporary?: boolean | null, title?: string | null, project?: string | null, model?: string | null, reasoning?: string | null, folder_id?: string | null, };

export type PatchConversation = { title?: string | null, pinned?: boolean | null, archived?: boolean | null, folder_id?: string | null, project?: string | null, model?: string | null, reasoning?: string | null, current_message_id?: string | null, last_read_at?: number | null, personal_memory?: boolean | null, 
/**
 * `null` or a blank text clears it.
 */
system_prompt?: string | null, 
/**
 * Replaces the whole set; `{}` clears it.
 */
params?: ChatParams | null, 
/**
 * Replaces the whole map, saved as given (1.34.0); `{}` clears it.
 */
variables?: { [key in string]: unknown } | null, };

export type Reference = { conversation_id: string, } | { path: string, } | { kind: string, id: string, name: string, };

export type ToolChoice = { web_search?: boolean | null, 
/**
 * The tools of `GET /tools` the turn may offer the model (1.53.0); null or absent: those with
 * `default_on`. An empty list is none of them.
 */
ids?: Array<string> | null, project_job?: boolean | null, };

export type ToolKind = "tool" | "server";

export type ToolEntry = { id: string, name: string, description: string, kind: ToolKind, 
/**
 * On in a new chat (`tools.ids` null).
 */
default_on: boolean, 
/**
 * Reads what the person keeps on this Mac: a cloud model's turn never has it.
 */
local_only: boolean, };

export type ToolList = { tools: Array<ToolEntry>, };

export type SendMessage = { client_message_id: string, text: string, parent_id?: string | null, attachments: Array<string>, references: Array<Reference>, 
/**
 * Skills named with «$» (1.37.0): Open WebUI skill ids, kept on the question.
 */
skills: Array<string>, model?: string | null, reasoning?: string | null, tools?: ToolChoice | null, client_id?: string | null, };

export type EditMessage = { client_message_id: string, text: string, attachments: Array<string>, references: Array<Reference>, 
/**
 * Skills named with «$» (1.37.0): Open WebUI skill ids, kept on the question.
 */
skills: Array<string>, model?: string | null, reasoning?: string | null, 
/**
 * The composer's tools as a send carries them (1.53.0); absent: the defaults (on a continue,
 * each field left out or null keeps what the answer ran with).
 */
tools?: ToolChoice | null, client_id?: string | null, };

export type Regenerate = { client_message_id: string, model?: string | null, reasoning?: string | null, 
/**
 * The composer's tools as a send carries them (1.53.0); absent: the defaults (on a continue,
 * each field left out or null keeps what the answer ran with).
 */
tools?: ToolChoice | null, client_id?: string | null, };

export type ContinueAnswer = { model?: string | null, reasoning?: string | null, 
/**
 * The composer's tools as a send carries them (1.53.0); absent: the defaults (on a continue,
 * each field left out or null keeps what the answer ran with).
 */
tools?: ToolChoice | null, client_id?: string | null, };

export type EditAnswer = { client_message_id: string, text: string, };

export type ForkConversation = { message_id: string, 
/**
 * The new conversation's id (as `POST /conversations`): the same fork asked again is 200.
 */
id?: string | null, 
/**
 * Else the source's title.
 */
title?: string | null, };

export type SaveConversation = { 
/**
 * The saved conversation's id (as `POST /conversations`): asked again once saved, it is `200`.
 */
id?: string | null, };

export type Rating = "good" | "bad";

export type Feedback = { rating: Rating, 
/**
 * What the person added, one paragraph (`NOTE_CHARS`; longer is cut and ends in "…").
 */
note?: string | null, at: number, };

export type ReasoningUsed = { chosen: string | null, used: string, };

export type RateAnswer = { rating: Rating | null, note?: string | null, };

export type SpeakRequest = { 
/**
 * At most `SPEAK_CHARS`: a sentence or a paragraph at a time.
 */
text: string, 
/**
 * Else `settings.voice.voice`, else the voice of `settings.language`.
 */
voice?: string | null, 
/**
 * 0.5 to 2; 1 when absent.
 */
speed?: number | null, };

export type StopRequest = { client_id?: string | null, };

export type AnswerApproval = { answer_id: string, allow?: boolean | null, always?: boolean | null, 
/**
 * For a question: the option's index, or `null` for «Decidi tu».
 */
choice?: number | null, text?: string | null, };

export type UrlAttachment = { url: string, client_request_id: string, conversation_id?: string | null, };

export type FolderInput = { id?: string | null, name?: string | null, parent_id?: string | null, expanded?: boolean | null, };

export type PatchSettings = { language?: string | null, appearance?: string | null, reasoning_default?: string | null, tool_calls?: string | null, avatar?: string | null, voice?: VoiceSettings | null, web_search_default?: boolean | null, 
/**
 * The whole person (each answer bounded as in `POST /onboarding`): it replaces the saved one, so
 * a field left out is emptied; send the person from `GET /settings` with the changes.
 */
person?: Person | null, 
/**
 * `true`: Skip (seen, nothing else saved); `false`: shown again at the next start.
 */
onboarding_seen?: boolean | null, 
/**
 * `null` or a blank text clears it.
 */
system_prompt?: string | null, 
/**
 * Replaces the whole set; `{}` clears it.
 */
params?: ChatParams | null, 
/**
 * Replaces the whole map (1.34.0); `{}` clears it.
 */
variables?: { [key in string]: string } | null, };

export type PatchPreferences = { notifyWhenArcFinishes?: boolean | null, "EarendelNotify.approval"?: boolean | null, "EarendelNotify.needsAnswer"?: boolean | null, "EarendelNotify.replyReady"?: boolean | null, "EarendelNotify.failed"?: boolean | null, "EarendelNotify.background"?: boolean | null, keepMacAwakeWhileArcWorks?: boolean | null, EarendelShortcuts?: { [key in string]: string } | null, EarendelAutoArchiveDays?: number | null, EarendelWorkFolder?: string | null, EarendelRepoRoots?: Array<string> | null, EarendelRepoExcludes?: Array<string> | null, EarendelVoiceDictation?: boolean | null, EarendelVoiceLanguage?: string | null, EarendelVoiceMaxSeconds?: number | null, EarendelTerminalEnv?: string | null, EarendelLanguage?: string | null, EarendelPersonAvatar?: string | null, EarendelPersonInitials?: string | null, EarendelArcAvatar?: string | null, EarendelSetupSky?: string | null, EarendelTheme?: string | null, EarendelAccent?: string | null, EarendelCustomAccent?: string | null, EarendelHighContrast?: boolean | null, EarendelInterfaceFont?: string | null, EarendelInterfaceScale?: number | null, EarendelChatTextSize?: number | null, EarendelLineSpacing?: string | null, EarendelCodeFont?: string | null, EarendelCodeSize?: number | null, EarendelDensity?: string | null, EarendelComposerStyle?: string | null, EarendelChatWidth?: string | null, EarendelTranscriptView?: string | null, EarendelReasoningOpen?: boolean | null, EarendelDiffView?: string | null, EarendelReduceMotion?: boolean | null, EarendelViewMode?: string | null, EarendelTerminalFont?: string | null, EarendelRightColumn?: boolean | null, EarendelWebSidebar?: boolean | null, EarendelSessionsHidden?: boolean | null, EarendelSidebarWidth?: number | null, EarendelPanelWidth?: number | null, EarendelTerminalHeight?: number | null, EarendelSessionGrouping?: string | null, EarendelSessionOrder?: string | null, EarendelSessionState?: string | null, EarendelSessionArchived?: boolean | null, EarendelTerminalBottom?: boolean | null, EarendelTerminalShown?: boolean | null, EarendelSessionTabs?: Array<string> | null, EarendelSessionSelected?: number | null, EarendelPanelTabs?: Array<string> | null, EarendelPanelSelected?: string | null, EarendelQuickEntryEnabled?: boolean | null, EarendelQuickEntryShortcut?: string | null, EarendelAddedModels?: Array<string> | null, EarendelChatGPTPlanWelcomed?: boolean | null, EarendelProjectOrder?: Array<string> | null, EarendelProjectNames?: { [key in string]: string } | null, EarendelProjectsFolded?: Array<string> | null, EarendelProjectsShowAll?: boolean | null, };

export type Ready = { host: boolean, engine: boolean, models: boolean, };

export type SystemInfo = { protocol: string, host_version: string, ready: Ready, reasons: Array<string>, 
/**
 * Which voice sides this Mac has (1.26.0): the client shows the microphone, the call and Read
 * Aloud only where they are.
 */
voice: VoiceAvailability, };

export type VoiceAvailability = { dictation: boolean, speech: boolean, };

export type Transcription = { text: string, };

export type SessionTicket = { ticket: string, path: string, expires_in_ms: number, };

export type ModelDownload = { model: string, };

export type ProjectFiles = { project_dir?: string | null, files: Array<string>, 
/**
 * More files match than are listed.
 */
truncated: boolean, };

export type ProjectInfo = { name?: string | null, dir?: string | null, 
/**
 * The folder is there on disk.
 */
exists: boolean, 
/**
 * A job of the conversation runs: files are read-only until it ends.
 */
busy: boolean, };

export type GitStatus = { repo: boolean, git_missing: boolean, 
/**
 * The project id of this folder (`Conversation.project`), a lane's included.
 */
project: string, 
/**
 * The project id of the repository's main checkout (the same as `project` there).
 */
main_project: string, 
/**
 * The folder is a worktree lane (`<main>/.worktrees/<slug>`).
 */
lane: boolean, branch?: string | null, default_branch?: string | null, detached: boolean, ahead: number, behind: number, staged: number, unstaged: number, untracked: number, conflicted: number, changed: number, 
/**
 * Lines added and removed against HEAD, untracked files' lines counted as added.
 */
added: number, removed: number, 
/**
 * At most 200 changed files.
 */
files: Array<GitFile>, };

export type GitFile = { path: string, staged: boolean, unstaged: boolean, untracked: boolean, conflicted: boolean, };

export type GitWorktree = { 
/**
 * Its project id: a chat names it in `Conversation.project` to work there.
 */
project: string, path: string, branch?: string | null, detached: boolean, is_main: boolean, };

export type GitWorktrees = { worktrees: Array<GitWorktree>, };

export type GitBranch = { name: string, checked_out: boolean, is_default: boolean, is_remote: boolean, 
/**
 * The project id of the worktree it is checked out in.
 */
worktree_project?: string | null, };

export type GitBranches = { branches: Array<GitBranch>, };

export type GitBaseBranch = { name: string, is_remote: boolean, is_default: boolean, };

export type GitBaseBranches = { branches: Array<GitBaseBranch>, };

export type AddWorktree = { project: string, branch?: string | null, base?: string | null, existing_branch?: string | null, };

export type WorktreeOpened = { project: string, path: string, branch: string, };

export type RemoveWorktree = { project: string, force: boolean, };

export type MergeWorktree = { project: string, };

export type SwitchBranch = { project: string, branch: string, };

export type GitCommit = { project: string, message: string, };

export type GitDone = { branch?: string | null, commit?: string | null, };

export type ProjectEntryKind = "file" | "folder" | "link";

export type ProjectEntry = { name: string, 
/**
 * `/`-separated, from the project folder.
 */
path: string, kind: ProjectEntryKind, size?: number | null, modified?: number | null, 
/**
 * A document the Mac may open in its app: read, never run (no link, script or executable).
 */
openable: boolean, };

export type ProjectTree = { 
/**
 * The folder listed ("" for the project folder, also for a filter's matches).
 */
path: string, entries: Array<ProjectEntry>, 
/**
 * More entries than listed (2,000 per folder; a filter looks at 10,000 at most).
 */
truncated: boolean, };

export type ProjectFileKind = "text" | "media" | "binary" | "too_large";

export type LineEnds = "lf" | "crlf" | "mixed";

export type ProjectFile = { path: string, kind: ProjectFileKind, 
/**
 * The text (CR LF shown as LF), only when `kind` is `text`.
 */
text?: string | null, line_ends?: LineEnds | null, media_type: string, size: number, modified: number, 
/**
 * The version on disk: `If-Match` of a save.
 */
stamp: string, 
/**
 * A save would be accepted now (text, one kind of line end, no job running).
 */
writable: boolean, };

export type SaveProjectFile = { text: string, line_ends?: LineEnds | null, };

export type ProjectFileSaved = { path: string, stamp: string, size: number, };

export type JobCommand = { call_id: string, command: string, cwd?: string | null, profile?: string | null, path?: string | null, started_at?: number | null, ended_at?: number | null, exit_code?: number | null, timed_out: boolean, cancelled: boolean, running: boolean, 
/**
 * Its saved output: `GET /jobs/{id}/commands/{output_id}/output`.
 */
output_id?: string | null, check_passed?: boolean | null, };

export type JobCommands = { job_id: string, commands: Array<JobCommand>, };

export type JobCommandOutput = { output_id: string, 
/**
 * UTF-8 (invalid bytes replaced), starting on a whole character.
 */
text: string, 
/**
 * The saved output's whole size in bytes.
 */
size: number, 
/**
 * Only its end is in `text`.
 */
truncated: boolean, };

export type ReviewFile = { path: string, 
/**
 * added, deleted or modified.
 */
op: string, before_sha256?: string | null, after_sha256?: string | null, current_sha256?: string | null, 
/**
 * Changed again after the job, outside Arc.
 */
changed_outside: boolean, plus: number | null, minus: number | null, diff: string | null, 
/**
 * The diff was cut at the host's limit (64 KB).
 */
diff_truncated: boolean, };

export type ReviewJob = { job_id: string, request?: string | null, started?: number | null, ended?: number | null, files: Array<string>, };

export type JobReview = { 
/**
 * The project as `/earendel/projects` names it (`chat/<name>`).
 */
project_id: string, job_id: string | null, started?: number | null, ended?: number | null, 
/**
 * How the job ended (delivered, failed, …; `interrupted` when its journal has no end).
 */
outcome?: string | null, request?: string | null, files: Array<ReviewFile>, changed_outside: Array<string>, 
/**
 * Files the job was writing when it stopped: their state is unknown.
 */
open_intents: Array<string>, 
/**
 * Every file can go back.
 */
restorable: boolean, 
/**
 * The files changed outside Arc can stay and the others go back (`skip_changed`).
 */
restorable_skipping: boolean, history: Array<ReviewJob>, redo: ReviewJob | null, };

export type UndoJob = { skip_changed?: boolean | null, through_job_id?: string | null, };

export type RestoredFile = { path: string, op: string, };

export type UndoneJob = { job_id: string, restored: Array<RestoredFile>, skipped: Array<string>, };

export type UndoStopped = { job_id: string, reason: string, paths: Array<string>, };

export type JobUndo = { project_id: string, job_id: string, restored?: Array<RestoredFile> | null, skipped?: Array<string> | null, undone?: Array<UndoneJob> | null, stopped?: UndoStopped | null, };

export type JobRedo = { project_id: string, job_id: string, redone: Array<string>, };

export type TerminalLevel = "open" | "protected";

export type TerminalInfo = { id: string, shell: string, cwd: string, cols: number, rows: number, created_at: number, 
/**
 * The conversation it was opened for, whose project folder is `cwd` when it has one.
 */
conversation_id?: string | null, level: TerminalLevel, 
/**
 * The shell's exit code once it has ended (128 + signal when a signal ended it).
 */
exit_code?: number | null, };

export type CreateTerminal = { conversation_id?: string | null, cwd?: string | null, 
/**
 * The person's own variables (Settings › Workspace › Terminal); the shell's and the
 * terminal's own names and Earendel's are not taken.
 */
env?: { [key in string]: string }, cols?: number | null, rows?: number | null, };

export type TerminalInput = { data?: string | null, };

export type TerminalSize = { cols: number, rows: number, };

export type TerminalList = { terminals: Array<TerminalInfo>, };

export type RepositoryList = { 
/**
 * The folders searched, as saved.
 */
roots: Array<string>, 
/**
 * Folder by folder, then by name; at most 200.
 */
repositories: Array<Repository>, 
/**
 * More were there than the 200 listed.
 */
truncated: boolean, };

export type Repository = { 
/**
 * The folder's name.
 */
name: string, 
/**
 * Its absolute path.
 */
path: string, };

export type TerminalOutput = { data: string, };

export type TerminalExit = { code: number, };

export type ConversationList = { conversations: Array<Conversation>, next?: number | null, };

export type Snapshot = { conversation: Conversation, messages: Array<Message>, jobs: Array<Job>, approvals: Array<Approval>, seq: number, };

export type SendResult = { user?: Message | null, assistant: Message, };

export type Stopping = { message_ids: Array<string>, job_ids: Array<string>, };

export type StopResult = { stopping: Stopping, };

export type SearchHit = { conversation_id: string, message_id?: string | null, title: string, snippet: string, at: number, };

export type SearchHits = { hits: Array<SearchHit>, };

export type DocumentHits = { hits: Array<DocumentHit>, };

export type ModelList = { models: Array<ModelChoice>, default?: string | null, };

export type JobList = { jobs: Array<Job>, };

export type RunningTurn = { conversation_id: string, message_id: string, 
/**
 * `queued` or `running`.
 */
status: MessageStatus, created_at: number, model?: string | null, };

export type TurnList = { turns: Array<RunningTurn>, seq: number, };

export type OnboardingAnswers = { name: string, call_name: string, about: string, projects_folder?: string | null, language: string, };

export type OnboardingResult = { settings: Settings, memory_failures: Array<string>, };

export type GreetingRequest = { name?: string | null, call_name?: string | null, language?: string | null, };

export type Greeting = { greeting: string, from: string, };

export type ApprovalList = { approvals: Array<Approval>, };

export type FolderList = { folders: Array<Folder>, };

export type ErrorDetail = { code: string, message: string, 
/**
 * The field a refused body got wrong, where the host names it (the Controls' parameters, 1.33.0).
 */
field?: string | null, };

export type ErrorBody = { error: ErrorDetail, };

export type VariableFields = { fields: Array<{ key: string, type: string, required: boolean, label?: unknown, placeholder?: unknown, default?: unknown, options?: unknown[], min?: unknown, max?: unknown, step?: unknown, minlength?: unknown, maxlength?: unknown }>, };

export type PromptItem = { command: string, name: string, content: string, };

export type PromptList = { prompts: Array<PromptItem>, };

export type SkillItem = { id: string, name: string, description?: string | null, active: boolean, };

export type SkillList = { skills: Array<SkillItem>, };

export type KnowledgeKind = "collection" | "file";

export type KnowledgeItem = { kind: KnowledgeKind, id: string, name: string, description?: string | null, };

export type KnowledgeList = { items: Array<KnowledgeItem>, };

export type Hello = { protocol: string, seq: number, };

export type Removed = { id: string, };

export type Saved = { id: string, conversation: Conversation, };

export type PartEvent = { message_id: string, index: number, part: Part, };

export type Delta = { message_id: string, index: number, text: string, };

export type TurnStarted = { message_id: string, model?: string | null, path?: string | null, };

export type TurnActivity = { message_id: string, preparing_file: boolean, };

export type TurnFinished = { message_id: string, status: MessageStatus, error?: string | null, usage?: Usage | null, };

export type JobProgressEvent = { job_id: string, progress: JobProgress, };

export type JobStepEvent = { job_id: string, step: JobStep, };

export type JobUpdateEvent = { job_id: string, update: JobUpdate, };

export type JobFileEvent = { job_id: string, change: FileChange, };

export type JobCorrection = { job_id: string, message_id: string, };

export type JobsUndone = { project_id: string, job_ids: Array<string>, };

export type JobRedone = { project_id: string, job_id: string, };

export type SnapshotRequired = { reason: string, };

export type ModelsUpdated = Record<symbol, never>;

export type ImportState = "running" | "done" | "failed";

export type ImportFailure = { 
/**
 * Its id in the source.
 */
chat_id: string, title: string, reason: string, };

export type ImportStatus = { 
/**
 * `open-webui`.
 */
source: string, state: ImportState, chats_in_source: number, chats_done: number, chats_imported: number, 
/**
 * Already here from an earlier run.
 */
chats_skipped: number, messages_imported: number, files_imported: number, 
/**
 * Files a message named but neither their row nor their bytes were found: a notice in the message.
 */
files_missing: number, failed: Array<ImportFailure>, 
/**
 * Why the source could not be read (`failed` with no chat failed).
 */
error?: string | null, started_at: number, finished_at?: number | null, };

export type EventBody = { "type": "hello", "data": Hello } | { "type": "conversation.created", "data": Conversation } | { "type": "conversation.updated", "data": Conversation } | { "type": "conversation.deleted", "data": Removed } | { "type": "conversation.saved", "data": Saved } | { "type": "message.created", "data": Message } | { "type": "message.updated", "data": Message } | { "type": "part.added", "data": PartEvent } | { "type": "part.updated", "data": PartEvent } | { "type": "text.delta", "data": Delta } | { "type": "thinking.delta", "data": Delta } | { "type": "turn.started", "data": TurnStarted } | { "type": "turn.activity", "data": TurnActivity } | { "type": "turn.finished", "data": TurnFinished } | { "type": "job.started", "data": Job } | { "type": "job.progress", "data": JobProgressEvent } | { "type": "job.update", "data": JobUpdateEvent } | { "type": "job.step", "data": JobStepEvent } | { "type": "job.file_changed", "data": JobFileEvent } | { "type": "job.correction_received", "data": JobCorrection } | { "type": "job.finished", "data": Job } | { "type": "job.undone", "data": JobsUndone } | { "type": "job.redone", "data": JobRedone } | { "type": "approval.requested", "data": Approval } | { "type": "approval.resolved", "data": Approval } | { "type": "attachment.updated", "data": Attachment } | { "type": "settings.updated", "data": Settings } | { "type": "preferences.updated", "data": Preferences } | { "type": "models.updated", "data": ModelsUpdated } | { "type": "import.updated", "data": ImportStatus } | { "type": "snapshot_required", "data": SnapshotRequired };

export type Event = { 
/**
 * Absent only on `hello`, which is not numbered.
 */
seq?: number | null, conversation_id?: string | null, at: number, } & ({ "type": "hello", "data": Hello } | { "type": "conversation.created", "data": Conversation } | { "type": "conversation.updated", "data": Conversation } | { "type": "conversation.deleted", "data": Removed } | { "type": "conversation.saved", "data": Saved } | { "type": "message.created", "data": Message } | { "type": "message.updated", "data": Message } | { "type": "part.added", "data": PartEvent } | { "type": "part.updated", "data": PartEvent } | { "type": "text.delta", "data": Delta } | { "type": "thinking.delta", "data": Delta } | { "type": "turn.started", "data": TurnStarted } | { "type": "turn.activity", "data": TurnActivity } | { "type": "turn.finished", "data": TurnFinished } | { "type": "job.started", "data": Job } | { "type": "job.progress", "data": JobProgressEvent } | { "type": "job.update", "data": JobUpdateEvent } | { "type": "job.step", "data": JobStepEvent } | { "type": "job.file_changed", "data": JobFileEvent } | { "type": "job.correction_received", "data": JobCorrection } | { "type": "job.finished", "data": Job } | { "type": "job.undone", "data": JobsUndone } | { "type": "job.redone", "data": JobRedone } | { "type": "approval.requested", "data": Approval } | { "type": "approval.resolved", "data": Approval } | { "type": "attachment.updated", "data": Attachment } | { "type": "settings.updated", "data": Settings } | { "type": "preferences.updated", "data": Preferences } | { "type": "models.updated", "data": ModelsUpdated } | { "type": "import.updated", "data": ImportStatus } | { "type": "snapshot_required", "data": SnapshotRequired });

/** The SSE `event:` names (`EventBody["type"]`). */
export type EventType = EventBody["type"];
