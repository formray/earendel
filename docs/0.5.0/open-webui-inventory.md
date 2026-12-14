# What Earendel uses of Open WebUI (0.5.0 inventory)

Written 2026-12-03 on `claude/050-chat-protocol-cb9432` (from RC7, `3378e5a6e`) from the sources, not
from memory. It is the acceptance list for the new web chat (session 6) and the Tauri shell (session 7):
every row marked **keep** or **replace** must work in the new chat, tried live control by control
(founder rule: no control ships untested), before Open WebUI is removed. A row marked **drop** says why.

Sources read: `host/crates/host/src/chat_server.rs` (the environment Open WebUI is started with: the
authoritative on/off list), `task_loop/{completion,handle,recall,workspace,pins}.rs`,
`developer_runtime/live.rs`, `command_approval.rs`, `person_questions.rs`,
`scripts/patch_open_webui.py`, `packaging/{loader,composer,chat-cards,heavy-discovery}.js`,
`packaging/EarendelWindow.swift` (and the Swift files that call `/api/v1/…`), the live inventory checks in
`tests/live/inventory_parts/part_[a-i].py` and `tests/live/inventory-H.md`, `docs/LEARNINGS.md`, and the
schema of a read-only copy of `webui.db` (alembic `d4c1a8e37b62`).

Status words:
- **keep**: the person keeps the function as it is today; the new chat implements it on the host API.
- **replace**: the function stays, but its mechanism changes (host-owned instead of an Open WebUI patch,
  injected script or Python plug-in). The "New home" column says where.
- **drop**: not carried over; the reason is given. Nothing Earendel exposes today is dropped silently.
- **drop, pending live check**: proposed as drop, but founder rule (2026-12-04): 0.6.0 loses no
  feature or option of today's app, so a row is dropped only after the coordinator has checked in the
  live app that a person cannot reach it today. Until then it is not dropped.
- *(not verified)*: the row is inferred from code that was read but not seen working in this session.

"Host API" below means the contract in [chat-protocol.md](chat-protocol.md), served by the Rust host.

## 1. Conversations and the sidebar

| # | Function | Where it lives today | Status | New home |
|---|---|---|---|---|
| 1.1 | List of conversations, newest first | Open WebUI `GET /api/v1/chats/`; the native sidebar merges it with `/api/v1/chats/pinned` (`task_loop/workspace.rs::chats`, LEARNINGS 2026-11-01: pinned chats are left out of the plain list) | replace | `GET /conversations` (pinned included, one list, one source) |
| 1.2 | New conversation (⌘N, the tab bar's +, Quick Entry) | `EarendelWindow.newConversation`, Open WebUI `/api/v1/chats/new` on first send | replace | `POST /conversations` with a client id; the first `send` may create it |
| 1.3 | Title from the first line (at most 80 characters), then the host's title for a job | `patch_open_webui.py` TITLE patch and FIRST_LINE fallback; `task_loop/view.rs`; `developer_runtime::job_chat_title`; Open WebUI's title generation is off (`completion.rs::prepare_completion`) | replace | Host sets `title` on the first message (first line, 80 chars), a job may retitle; `conversation.updated` event. No model-written titles (they were broken, LEARNINGS 2026-11-01) |
| 1.4 | Rename | Native menu → `POST /api/v1/chats/{id}` (`EarendelWindow.renameSession`) | replace | `PATCH /conversations/{id}` `{title}` |
| 1.5 | Delete | Native menu → `DELETE /api/v1/chats/{id}` | replace | `DELETE /conversations/{id}` (projects on disk are never deleted with a chat) |
| 1.6 | Pin / unpin | Native sidebar → `POST /api/v1/chats/{id}/pin` (a toggle) | replace | `PATCH /conversations/{id}` `{pinned}` (explicit value, not a toggle) |
| 1.7 | Archive, list archived, restore | `POST /api/v1/chats/{id}/archive` (toggle), `GET /api/v1/chats/archived?page=1`; auto-archive of old sessions (`EarendelWindow.autoArchive`); Settings › archived chats (`SettingsArcPages.swift`) | replace | `PATCH /conversations/{id}` `{archived}`; `GET /conversations?archived=true` |
| 1.8 | Search across chats (titles, questions, Arc's answers, job journals) | Host `session_search.rs` (FTS5 over a copy of `webui.db` `chat.history`, LEARNINGS 2026-11-02); sidebar search field | replace | `GET /search?q=` over the host's own store (FTS5 on messages); job journals stay indexed as today |
| 1.9 | Folders | Open WebUI `folder` table and its own sidebar, shown only when the person turns on the web sidebar (`toggleWebSidebar`); the native sidebar has no folders. Real `webui.db` copy: 0 folders | keep | `folders` resource; imported (§9). Folder UI in the new sidebar is the UI session's choice, the data must not be lost |
| 1.10 | Tabs of open chats, saved across launches | Native (`SessionTabs`, `EarendelWindow.renderTabs`) | keep (shell) | Shell/UI state; uses conversation ids only |
| 1.11 | Unread marker, last read | Native `markSeen`; Open WebUI `chat.last_read_at` | keep | `PATCH /conversations/{id}` `{last_read_at}` |
| 1.12 | Open a chat by link `/c/<id>` (notifications, Quick Entry, routines) | Web view navigation (`EarendelWindow.openChat`) | keep | UI route; the shell opens it |
| 1.13 | Tags | Open WebUI tags; tag generation turned off by the host (`prepare_completion`). Real copy: 0 tags | drop, pending live check | Never shown in Earendel; imported as data on the conversation (§9) so nothing is lost |
| 1.14 | Share link, community sharing | `ENABLE_COMMUNITY_SHARING=false`, `ui.enable_community_sharing=false` (`chat_server.rs`) | drop, pending live check | Off today; offline product |
| 1.15 | Export a chat (JSON, text, PDF) from Open WebUI's chat menu | Open WebUI's own menu *(not verified: Earendel hides most of that menu)* | keep | `GET /conversations/{id}/export?format=json\|md`; the whole app's backup stays `earendel-setup backup` (it will include the new store) |
| 1.16 | Chat in a project (composer project chip, "Progetto" switch) | `composer.js` → `earendelComposerProject` bridge; `X-Earendel-Project`-style header injected by the page script (RC7 trials: project work was gated on a header the native page script injected) | replace | `conversation.project` field set with `PATCH`; never a header a page script must add |

## 2. The composer

| # | Function | Where it lives today | Status | New home |
|---|---|---|---|---|
| 2.1 | Text entry, Enter to send, Shift-Enter new line | Open WebUI `MessageInput.svelte` | keep | UI |
| 2.2 | Text sent exactly as typed (`--` stays `--`, straight quotes stay straight) | Broken today: the web view's macOS substitutions turn `--` into `—` and quotes into curly ones (LEARNINGS 2026-11-27) | replace (fix) | UI turns substitutions off; host stores bytes verbatim (contract invariant "Fidelity"); test in both |
| 2.3 | Model selector (Light / Medium / Heavy named by their model, cloud models, t3code style) | Open WebUI selector restyled by `loader.js` (§ model selector, 1441–1860), engine list from `/api/v1/models/all`, `/earendel/models/heavy`, `heavy-discovery.js` | replace | `GET /models` on the host API (local slots with the model each uses now, cloud models, availability, reasoning levels); `conversation.model` and per-send `model` |
| 2.4 | Download a model from the selector | `loader.js` → `earendelModelChoice` bridge → `POST /earendel/models/download` | keep | Same host route; the UI calls it directly (no native bridge needed) |
| 2.5 | Reasoning control (Automatico / Acceso / model's named efforts), saved per chat | `loader.js` §Ragionamento (607–1160), `X-Earendel-Thinking` header, `context_budget.apply_chat_thinking`, `GET /earendel/reasoning` | replace | `send.reasoning` field; `conversation.reasoning` default; levels from `GET /models` |
| 2.6 | Web search toggle | Open WebUI built-in `web_search` (`pins.rs::builtin_tools`), host external search callback (`web_search.rs`, `ENABLE_WEB_SEARCH`, `BYPASS_WEB_SEARCH_*`) | keep (core, founder) | `send.tools.web_search`; the host runs `search_web` / `fetch_url` itself in Arc's loop |
| 2.7 | Tool groups (the wrench count), connectors' tools | `loader.js` 3686; `TOOL_SERVER_CONNECTIONS` (connectors MCP, session search MCP) | replace | `send.tools` list; the host offers connector tools to Arc directly (no MCP hop through Open WebUI) |
| 2.8 | "+" menu: attach a file from the Mac | Open WebUI upload `POST /api/v1/files/` | keep | `POST /attachments` (bytes verbatim, sha256) then `send.attachments` |
| 2.9 | "+" menu: attach a web page by address | Open WebUI fetches the page (`Allega pagina web`) | keep | `POST /attachments` `{url}`: the host fetches with `earendel-web` (`fetch_url`), stores the text as an attachment |
| 2.10 | "+" menu: attach another chat | Open WebUI "Reference Chats" | keep | `send.references: [{conversation}]`; the host adds that chat's visible text |
| 2.11 | "+" menu items hidden: Capture, Attach Files (library), Notes, Knowledge | `loader.js` 3727 hides them | drop, pending live check | Capture does not exist in the web view; the library duplicates 2.8; notes and knowledge are not Earendel features (documents live in projects, memory in Memoria) |
| 2.12 | `@` references to the chat's project files | `loader.js` 2350; host `at_references.rs` | keep | `send.references: [{path}]`; `GET /conversations/{id}/project/files?q=` for the picker |
| 2.13 | Paste and drag-and-drop of files and images | Open WebUI | keep | UI → `POST /attachments` |
| 2.14 | Voice dictation into the composer | Open WebUI STT (`AUDIO_STT_*` → engine whisper); native `Dictation.swift` for Quick Entry | keep | `POST /voice/transcribe` (host passes to the engine's `/v1/audio/transcriptions`) |
| 2.15 | Draft kept when switching chats | Open WebUI local storage | keep | UI (local) |
| 2.16 | Cloud project consent before sending | `loader.js` 4610; `/earendel/cloud/project-turn`; `CANCEL_PATCH` rolls back the optimistic pair | replace | when the cloud model starts a project job, an `approval.requested` (kind `cloud_consent`) before the job is created: nothing held or run before the answer; no optimistic pair to roll back (protocol §12 1.35.0) |
| 2.17 | Send while Arc is working (a correction to a running job) | Open WebUI queues the message while the last answer is not done; `QUEUE_OLD/NEW` patch lifts it for a job; host waits for a stopped job (`STOPPED_JOB_WAIT_S`) | replace | Host accepts every `send`; a message arriving during a turn is `queued` (a message state, never 409) or handed to the running job (`job.correction_received`). LEARNINGS 2026-11-25 |
| 2.18 | First-message timer of a new session | `loader.js` 1874 | keep | UI, driven by `turn.started` / first `text.delta` events |

## 3. A turn: answer, reasoning, tools

| # | Function | Where it lives today | Status | New home |
|---|---|---|---|---|
| 3.1 | Streaming answer text | Open WebUI streams the engine through its own middleware; the host forwards and watches (`turns.rs::single_forward`) | replace | `text.delta` events from the host's own loop |
| 3.2 | Reasoning shown in a collapsible block, animated while it thinks | Open WebUI reasoning block; `patch_open_webui.py` (a tool call ends the reasoning), `chat_reasoning.js` display patch | replace | `thinking.delta` events and a `thinking` part with duration |
| 3.3 | Every message goes to Arc as one agentic conversation | Today: host routes (rules + classifier, `chat_agent.rs`) to chat / file / command / project; chat answers run in Open WebUI's tool loop (6 tool calls max, `CHAT_RESPONSE_MAX_TOOL_CALL_ITERATIONS`) | replace | Host runs one loop per turn; tools include starting a project job. The event stream does not depend on whether a router or one loop chose the path (contract invariant) |
| 3.4 | Tool calls shown (Tecnica / Semplice / Trascrizione levels) | Open WebUI tool-call blocks; `loader.js` 2725 and transcript view 2816; host writes `<details>` blocks | replace | `tool.started` / `tool.finished` events and `tool_call` parts; display level is UI |
| 3.5 | Stop | Open WebUI `stopResponse` + `STOP_OLD/NEW` patch; page-script Stop (`earendel-arc-stop`, `/earendel/running` poll every 2 s); native Ferma (`runChatStop`); host `POST /api/tasks/chat/{id}/stop`, `cancel_turns`; LEARNINGS 2026-11-25 (three silent Stops) | replace | `POST /conversations/{id}/stop`; completion is a `turn.finished{status:"stopped"}` event, never an HTTP status; job cancel reaches the model call |
| 3.6 | Regenerate an answer | Open WebUI regenerate (new sibling branch) | keep | `POST /messages/{id}/regenerate`; tree with `current` pointer |
| 3.7 | Edit a question and resend | Open WebUI edit (new sibling branch) | keep | `POST /messages/{id}/edit` |
| 3.8 | Switch between sibling answers (‹ 1/2 ›) | Open WebUI history tree (`parentId`, `childrenIds`, `currentId`) | keep | `PATCH /conversations/{id}` `{current_message}`; full tree in `GET /conversations/{id}` |
| 3.9 | Copy a message, copy a code block | Open WebUI | keep | UI |
| 3.10 | Read aloud (TTS) | Open WebUI TTS (`AUDIO_TTS_*` → engine) | keep | `POST /voice/speak` → audio bytes |
| 3.11 | Usage ⓘ under an answer (tokens, speed) | Open WebUI usage; `loader.js` 4545 rewrites it | keep | `turn.finished.usage` (prompt/eval tokens, tok/s, duration) |
| 3.12 | Thumbs up/down feedback | Open WebUI feedback table; evaluation arena off | keep | Reachable today on every Arc message («Good Response», «Bad Response»; coordinator's live walk of b17, 2026-12-04). The host stores the rating per message (`POST /messages/{id}/feedback`, queued); existing feedback rows are imported as data |
| 3.13 | Follow-up suggestions | Off (`follow_up_generation=false`, `prepare_completion`) | drop, pending live check | Off today |
| 3.14 | Markdown, tables, code with highlighting, math | Open WebUI renderer; `TILDE` patch; brackets/dollars escaped by the host (LEARNINGS 2026-10-29) | keep | UI (Shiki); the host stores plain Markdown and never escapes for one renderer |
| 3.15 | Dates in the chat's language | `loader.js` 3798 | keep | UI; timestamps are integers (ms) in the API |
| 3.16 | "Arc ha terminato senza scrivere" / empty-close handling, one resend | `recall.rs`, `reasoning::ended_empty` (LEARNINGS 2026-11-02/03) | keep | Host loop; `turn.finished{status:"empty"}` with the reason |
| 3.17 | Answers in the person's language (English first) | `chat_context.rs` ARC_SYSTEM / ARC_SYSTEM_EN, `language.rs` | keep | Host loop |
| 3.18 | Context budget (long chats, big attachments, tables as cards) | `scripts/context_budget.py` filter (1,535 lines) pinned into Open WebUI | replace | Ported to Rust in the host loop (task 4) |
| 3.19 | Calculations checked (calculator) | `scripts/calculator.py` in the filter; `earendel_core::calculator` *(Rust copy exists)* | replace | Host loop uses the Rust copy only (LEARNINGS 2026-10-29: two copies drifted) |
| 3.20 | Avatars beside answers | `loader.js` 2310, `Avatars.swift`, `/api/v1/auths/update/profile` | replace | `GET/PUT /settings` `{avatar}`; UI draws it |
| 3.21 | Personal memory proposals ("ricorda che…") | Host `personal_memory.rs`, MCP tool through Open WebUI's tool servers; Open WebUI memories off (`ENABLE_MEMORIES=false`) | replace | A host tool in Arc's loop, its card an `approval.requested` (kind `memory`) |
| 3.22 | Personality / system prefix | `chat_context.rs`, `test_chat_personality.py`, `test_chat_system_prefix.py` | keep | Host loop |

## 4. Attachments, documents, files Arc makes

| # | Function | Where it lives today | Status | New home |
|---|---|---|---|---|
| 4.1 | Upload any file; bytes kept exactly (CSV not altered) | Open WebUI `file` table + `uploads/`; LEARNINGS: altered CSV uploads | replace | `POST /attachments`: bytes verbatim, sha256 recorded, never re-encoded |
| 4.2 | Documents search (RAG) over attached documents | Open WebUI retrieval with Chroma (`VECTOR_DB=chroma`, embeddings `qwen3-embedding:4b` through the engine, `RAG_SYSTEM_CONTEXT`); `search_document` tool | replace | Host `documents` index: SQLite FTS5 + `sqlite-vec`, same embedding model (task 5) |
| 4.3 | Readers: PDF (with OCR), DOCX, XLSX, PPTX, text, mail, archives | Host `earendel-documents` crate, `/earendel/...` routes, `write_file_tool.py` readers | keep | Host (already Rust) |
| 4.4 | Tables: exact answers with `query_table` (CSV, XLSX, XML) | `earendel-tables` crate, `/earendel/tables`, `context_budget.py` card, `earendel_tabular.py` guard | replace | Host loop tool `query_table` (Rust crate exists; the Python guard and weekday note are ported) |
| 4.5 | Audio and video readers (transcript, keyframes) | Host `media_route.rs`, `earendel-media` | keep | Host |
| 4.6 | Images: the model sees them (`see_image_filter.py`, vision model) | Python filter pinned into Open WebUI | replace | Host loop passes images to a vision-capable model (port of `see_image_filter.py`) |
| 4.7 | Arc writes a file to download (`write_file`: text, CSV, JSON, Markdown, HTML, DOCX, XLSX, PPTX, ZIP; front-end prototype) | `scripts/write_file_tool.py` (2,407 lines) as an Open WebUI tool, stored through Open WebUI `Files`/`Storage` | replace | Host tool `write_file`; file stored as an attachment of Arc's message; `file.created` event (task 4) |
| 4.8 | Scarica (Download) next to every file in the chat | `loader.js` 81–515 binds Download to the rendered chip (`CHIP` patch, LEARNINGS 2026-12-01 identity traps) | replace | Every attachment has `GET /attachments/{id}/content?download=1`; identity is the attachment id |
| 4.9 | File preview dialog (PDF, HTML, text) and "open in editor" for project files | `loader.js` 516; `EarendelWindow.showAttachment` / `earendelAttachmentDocument` bridge; `ChatPolicy.swift` | replace | `GET /attachments/{id}/content` (inline, byte ranges); `attachment.project_path` when it is a project file |
| 4.10 | Range requests so players open media inline | `patch_open_webui.py` (FileResponse) | keep | Host serves `Range` |
| 4.11 | Run a command on attached files (`run_command`, per-chat sandbox `in/` `out/`) | Host `chat_commands.rs` | keep | Host loop tool; outputs become attachments |

## 5. Projects and jobs in the chat

| # | Function | Where it lives today | Status | New home |
|---|---|---|---|---|
| 5.1 | Start a project job from a message | Host routing (`chat_agent.rs`) → `developer_runtime/owned.rs` | replace | Arc's loop tool `start_project`; `job.started` event |
| 5.2 | Live view of a job: phase, clocks, steps, reasoning while it works | `developer_runtime/live.rs` renders HTML/Markdown into an Open WebUI message once a second; `loader.js` status stack (2032), steps arriving (3937) | replace | Typed `job.progress` (the job's bounded snapshot, `developer_jobs::clean_job_progress`), `job.step` (journal rows), `thinking.delta` |
| 5.3 | File changes as diff cards | Host writes ```diff blocks (`live.rs` CARDS), `loader.js` 2525 draws cards | replace | `file.changed` events with path, kind and unified diff (bounded as today: 8,000 chars a card, 12 cards, 40,000 chars) |
| 5.4 | Delivery: files, "What Arc did", how to run it, Download (ZIP) | `developer_runtime/answer.rs`, `recall.rs::declare_message`, `completion.rs::store_file` | replace | `job.delivered` event and a `delivery` part (facts only: files, commands run with exit codes, checks; no verdict — founder 2026-11-25) |
| 5.5 | Ask approvals as cards in the chat (command approval) | `command_approval.rs` (`GET/POST /earendel/commands`), `chat-cards.js` in an isolated content world, `ChatCards.swift` | replace | `approval.requested` / `approval.resolved` events, `POST /approvals/{id}` with an idempotent `answer_id`. The card's isolation from page scripts is a shell/UI concern kept in the UI session |
| 5.6 | Arc's questions to the person (`ask_person`) as cards | `person_questions.rs`, same cards | replace | `approval.requested` kind `question` (options, free text, «Decidi tu») |
| 5.7 | Undo this job / review changes | `/earendel/open-undo` link intercepted by the window; journal undo | keep | Link target is a host route (`POST /jobs/{id}/undo`); UI shows it |
| 5.8 | Open a delivered web page in the Browser panel | `EarendelWindow.openDeliveredPages`, `ChatBrowser.swift` | keep (shell) | `job.delivered.open_url`; the shell decides where to open it |
| 5.9 | Notifications when a job ends while the window is away | `ArcActivityWatcher` polls `/earendel/jobs` | replace | The shell listens to the global event stream (`job.delivered`, `turn.finished`) |
| 5.10 | Running jobs per window (Stop scoped to the window's own work) | `X-Earendel-Window` header injected by the page script; `/earendel/running` | replace | `client_id` on commands (contract); `GET /jobs?running=true` |
| 5.11 | Right panels (Files, Changes, Terminal, Browser), agents board | Native Swift panels over host routes (`/earendel/sessions`, `/earendel/agents`, `/earendel/artifacts`) | keep | Host routes stay; the new chat links to them by conversation and job id |
| 5.12 | Learning from corrections and confirmations | `lessons.rs`, `developer_runtime/learn.rs` | keep | Host |

## 6. Voice

| # | Function | Where it lives today | Status | New home |
|---|---|---|---|---|
| 6.1 | Voice call (listen, think, speak) with interruption | Open WebUI `CallOverlay.svelte`; `loader.js` 3988 (microphone recovery, gates, gain, `voice.log`), 4289 (orb); engine voice (`AUDIO_*` env) | keep | UI owns capture and the orb; host `POST /voice/transcribe` and `POST /voice/speak`; `voice.log` stays (shell bridge or `POST /voice/log`) |
| 6.2 | Voice errors in words, never «503» | `patch_open_webui.py` (body read before the error), `loader.js` 3823 | keep | Host returns `{reason}` text; UI shows it |
| 6.3 | Default voice, voice interruption on | `chat_server.rs` `voice_default()`, `ui.default_interface_settings` | keep | `settings.voice` |

## 7. Settings and pages served by Open WebUI

| # | Function | Where it lives today | Status | New home |
|---|---|---|---|---|
| 7.1 | Sign-in page, account, password | Open WebUI auth (`WEBUI_AUTH=true`, `.env` admin account), `EarendelWindow.localSession` / `signedInSession` / `earendel-setup session-token`, token recovery from `localStorage` | replace | Host session token (one local person); the shell gets it from the host (task 6). No sign-in page |
| 7.2 | Open WebUI user settings (interface, theme, language, chat bubble, notifications…) | `/api/v1/users/user/settings` written by `AppearanceSettings.swift`, `ArcSettings.swift`, onboarding | replace | `GET/PATCH /settings` on the host (only what Earendel uses: language, appearance, reasoning default, tool-call display, avatar, voice) |
| 7.3 | Admin panel (models, connections, documents, web search, audio, images, code execution, evaluations, functions, tools, pipelines, DB export) | Open WebUI admin pages, reachable today: the person's account is admin (`routers/auths.py` 860-877) and the user menu shows «Admin Panel» once View › «Use Open WebUI's sidebar» is on (`EarendelWindow.swift` 249, `UserMenu.svelte` 536-555). Earendel pins its config into `config` (`chat_server.rs::pin_saved_settings`) | keep, through Open WebUI | Founder, 2026-12-04: what 0.6.0 does not make native stays reachable as today from a View item that opens Open WebUI; replaced section by section after 0.6.0 |
| 7.4 | Workspace: models, knowledge, prompts, tools, functions, skills | Open WebUI workspace pages, reachable today as 7.3 (`workspace/+layout.svelte` 49-55, 151-227; in the composer `/`, `#`, `$`, `MessageInput.svelte` 1427, 1516, 1554) | partly native in 0.6.0, the rest through Open WebUI | Founder, 2026-12-04: the composer is native for «/» Prompts, «#» Knowledge, «$» Skills, the Workspace models in the model menu and Tools in «+», reading Open WebUI as the one source of truth (host 1.37.0); the pages themselves through Open WebUI |
| 7.5 | Notes, channels, calendar, automations, image generation, code interpreter | Notes, calendar and automations are **on** today: `ENABLE_NOTES`, `ENABLE_CALENDAR`, `ENABLE_AUTOMATIONS` default True (`config.py` 2050 and its neighbours) and Earendel does not set them; Notes is pinned in the sidebar (`Sidebar.svelte` 97), all three are in the user menu (`UserMenu.svelte` 287, 333, 379); an automation runs a prompt on a schedule and makes a real chat (`utils/automations.py` 348, 408). What is off is only Arc's builtin tools for them (`pin_chat_models.rs` 585-594) and «Attach Notes»/«Attach Knowledge» in «+» (`loader.js` 3739). Channels are off (`ENABLE_CHANNELS` default False, `config.py` 2028); image generation and code interpreter are off as Arc's tools | keep, through Open WebUI | As 7.3. Earendel's own Routines (`RoutinesView.swift`) are a separate feature, not a replacement for automations |
| 7.6 | Playground, arena, leaderboard (Open WebUI's) | The Playground is **on** for admin (`UserMenu.svelte` 425-447); `ENABLE_EVALUATION_ARENA_MODELS=false` turns off only the arena models | keep, through Open WebUI | As 7.3 |
| 7.7 | Italian strings missing from Open WebUI's it-IT file | `loader.js` 1161 fills them | replace | UI's own i18n (English first) |
| 7.8 | Interface zoom, light/dark/system appearance, reduced motion | Native menu + `workspaceScript()` / `AppearanceSettings.pageScript` | keep | Shell + UI read `settings.appearance` |

## 8. What the native window does that is not window chrome (task 6)

| # | Function | Where it lives today | Status | New home |
|---|---|---|---|---|
| 8.1 | Setup run and its progress lines | `EarendelWindow.runPreparation` (runs `earendel-setup setup-runner mac-setup.sh`) | keep (shell) | Shell starts it; host gains `GET /system/status` so the UI can show readiness |
| 8.2 | Wait for the chat to answer before showing it | `chatIsUp` probe of 47322 through 47321 | replace | `GET /system/status` (host, engine, models ready); no second server to wait for |
| 8.3 | Session token: sign-in with `.env`, else a token made by `earendel-setup session-token`, cookie, `localStorage` injection, recovery timer | `localSession`, `keepSessionCookie`, `startupScript`, `startTokenRecovery` | replace | Host-issued session (contract §Auth); the shell receives it once and passes it to the page |
| 8.4 | Fetch hook adding `X-Earendel-Window` and `X-Earendel-Stop-Response` | `startupScript` | replace | `client_id` field; Stop names the conversation, the host knows the shown answer |
| 8.5 | Page Stop button, its note, polling `/earendel/running` | `startupScript` | replace | Event stream (`turn.*`, `job.*`) and `POST /stop` |
| 8.6 | Verification activity ping on typing | `startupScript` → `/earendel/verification/activity` | keep | UI calls the same route |
| 8.7 | Draft binding of a new chat to its saved id (`earendelTurn` bridge) | `ChatPageBridge` turns, `tabs.bindDraft` | replace | Conversation ids are created by the client (or returned by `POST /conversations`) before the first send |
| 8.8 | Docker chats one-time import offer | `offerDockerChats`, `earendel-setup docker-chats` | keep | Unchanged (older installs); after it, the Open WebUI import (§9) |
| 8.9 | Local storage seeding (theme, sidebar, controls panel, view mode, locale, English table) | `workspaceScript`, `startupScript` | drop, pending live check | Those keys exist only to tame Open WebUI |

## 9. Data in `webui.db` and what the import carries

Counts on a read-only copy of the real database (2026-12-03 23:27, made with SQLite's backup API):
26 chats, 54 `chat_message` rows, 14 files, 0 folders, 0 `chat_file` rows, 0 tags, 0 notes,
0 knowledge, 0 memories, 1 user, no pinned and no archived chat.

| Data | Import | Notes |
|---|---|---|
| `chat` (title, created/updated, pinned, archived, folder, `chat.history` tree with `currentId`) | yes, whole tree | Every branch, not only the visible one (regenerated answers are kept) |
| `chat_message` (content, output with function calls, files, sources, usage, error, status history) | yes | Compared with `chat.history` per message; differences recorded |
| `file` + `uploads/` bytes | yes, bytes copied and hashed | The link to messages is in the message JSON (`files`), not in `chat_file` (0 rows) |
| `folder` | yes | None on the real copy: covered by a synthetic fixture |
| `tag`, `chatidtag`, `feedback`, `memory`, `note`, `knowledge` | kept as raw JSON on the conversation or skipped when empty | None on the real copy |
| `config`, `user`, `auth`, `function`, `tool`, `model` | no | Earendel's own settings and pins; the password is never copied |
| Chroma vectors (`vector_db/`) | no | Rebuilt by the host's document index from the attachment bytes |
