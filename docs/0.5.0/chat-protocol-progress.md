# Session 2 (chat protocol and Open WebUI migration): progress

Branch `claude/050-chat-protocol-cb9432`, from RC7 `3378e5a6e`. Resume here after a context reset:
read this file and `git log --oneline 3378e5a6e..` first.

## Ready for the UI session (session 3)

- [open-webui-inventory.md](open-webui-inventory.md): the acceptance list (keep / replace / drop).
- [chat-protocol.md](chat-protocol.md): contract 1.0.1. Generated TypeScript types:
  `contract/chat/v1/index.ts` (ts-rs 12.0.1, `cargo test -p earendel-chat --features ts`).
- The host serves the contract at `http://127.0.0.1:47321/earendel/chat/v1` (data in
  `<support>/chat/`: chat.db, files/, session-token). Open WebUI keeps running untouched.
- [window-logic.md](window-logic.md): what `EarendelWindow.swift` does beyond chrome and the host
  route that replaces each piece.

## Done

- 2026-12-03: inventory and contract from the sources and a read-only copy of webui.db.
- 2026-12-03: crate `earendel-chat` (`host/crates/chat`): SQLite store with migrations (rusqlite
  0.40.0 bundled), API, SSE streams (per conversation and app-wide, gap-free `seq`, replay after a
  seq), attachments with byte fidelity, folders, search, settings, documents search (FTS5 always,
  sqlite-vec 0.1.6 with `qwen3-embedding:4b` when `EARENDEL_LESSON_EMBED=1`), event pruning.
  Tests: `tests/api.rs` 12, `tests/turns.rs` 15, `tests/contract.rs` 1 (TS types up to date).
- 2026-12-03, contract 1.0.1: CORS for the shell's origin, vector search scoped to a conversation,
  corrections never lost when a job ends (left-over ones go to the model's next round).
- 2026-12-04: approval cards asked and polled from a job thread (`request_approval`,
  `poll_approval`, `withdraw_approval`); the host's `chat_v1::gate` routes the approvals of jobs
  started by the new chat to their conversation, every other chat to the host's list as before.
- 2026-12-04: one-time Open WebUI import (`earendel-host chat import-open-webui --from <webui.db>
  [--uploads <dir>] [--dry-run]`): reads a copy, never the source; folders parents first, branches,
  messages only in `chat_message`, system prompts kept in the conversation's extra, errors and
  stopped answers, files (missing ones said in a notice), a second run adds nothing. Test
  `tests/import.rs` on a synthetic source. On a copy of the real webui.db (26 chats): dry run and
  real run 26 chats / 54 messages / 11 files (the file table has 14 rows: the other 3 are
  `progetto.zip` rows no message refers to, so they are not imported); an independent comparison script found 0 differences
  in 54 messages; the 11 attachments' sha256 equal the uploads'; a second run skipped 26.
- 2026-12-04: mounted in the host: `task_loop::handle::route` hands `/earendel/chat/v1/*` to
  `chat_v1::serve` (streams written chunk by chunk); `chat_v1::runner::ArcRunner` runs Arc's turns
  (`ollama::chat_turn`, tool `start_project`) and project jobs through `job_runner::run` with the
  conversation's chat id, a correction inbox, Stop, file changes and the delivery's facts.
- 2026-12-04: [window-logic.md](window-logic.md).
- 2026-12-04: live end-to-end run on the M2 (below); one bug found and fixed (0919bbc78).
- 2026-12-04: `scripts/check.sh` found `<support>/chat` missing from the native backup; added to
  `ENTRIES` (ead5728d7; its chat.db is copied with `VACUUM INTO`, which a process without sqlite-vec
  can run on a database with a vec0 table, probed with `/usr/bin/sqlite3`). Then `check.sh` green
  on ead5728d7 (rust-host: 3042 tests, 0 failed).

- 2026-12-04: plug-ins port started in a new crate `earendel-chat-tools` (`host/crates/chat_tools`),
  same behaviour and texts as the Python tools (Italian source, English in earendel-i18n):
  `search_document` (exact counting, table rows with exact totals and `where`; tests ported from
  test_document_search, test_tabular_documents, test_large_table) and `query_table` over the host's
  table engine (tests ported from test_big_tables_chat QueryTool). Commits 79be8fab1, a533603ae, 4e654bfcc.
- 2026-12-04: the runner offers them to Arc (`chat_v1::tools`) when the visible branch has a file
  they read (uploads and files of earlier answers); each call is a `tool_call` part and its result
  goes back to the model; a table reaches earendel-tables as a link under `<chat>/tables/<sha>/<name>`.
  Test `host/crates/host/tests/chat_tools_turn.rs` with a fake engine (exact sums and count reach
  the model; no file, only `start_project`). Run live on 2026-12-04 (below).
- 2026-12-04: `write_file` in Rust (`chat_tools::write` with markdown, docx, xlsx, epub, plain PDF;
  732b8c881) and offered on every turn (16c313298): the file is a `file` part of the answer; a later
  file of the same name in the conversation keeps its attachment id (`attachment.updated`), Arc's
  files are served `no-cache` with an `ETag` and `304` on revalidation (d2f12602a). Contract 1.0.2.
- 2026-12-04: `context_budget.py`'s rules for the new chat (`chat_tools::context`, wired by
  `chat_v1::context`; 84cdf2819): the model's window per model (Light 32K), the refusal of a
  request that does not fit (never cut), each attached file whole / first pages / passages / table
  card or own text with exact figures, the notes, today's date without the time, the turn closed by
  personality, the message's language and the table reminder.
- 2026-12-04: `see_image_filter.py` (`chat_tools::vision`, `chat_v1::vision`; 15655ac71): the photos
  of the last message are described by `qwen3-vl:8b` first, shown as a `view_file` step; the chat
  model gets the reading, never the photo; a failure is said in a fixed sentence.
- Test `chat_tools_turn.rs` (7 tests) reads what the fake engine received: offered tools, tool
  results, a Word file written then replaced, the system head and notes, a small document whole, a
  large table's card without its rows, a 40 KB document read by its passages on Light, the reminders, a refused oversized request, both vision
  requests. Run live on 2026-12-04 (section «Live tools run»).

### The plug-ins, function by function

| Python | In Rust | Status |
|---|---|---|
| `write_file_tool`: `Tools.write_file`, ledger (`reserve/finish/fail_write`), `prepare`, `render`, `output_name`, markdown (`inline`, `md_*`, `plain`, `numeric`, `column_aligns`), `docx_*`, `xlsx_*`, `epub_*`, `zip_bytes`, `pdf_plain`, `pdf_readable`, `text_points`, `wrap_points`, `assemble` | `chat_tools::{write, markdown, docx, xlsx, epub, pdf}` | ported, tests `tests/writer.rs` (31) |
| `chat_files`, `stored_path`, `original_text` | `chat_v1::tools::{files, named, original_text}` | replaced by the chat store |
| `search_table`, `search_text`, `_count`, `_matches` (`search_document`), `query_table` | `chat_tools::{search, tabular, query}` | ported earlier (79be8fab1, a533603ae, 4e654bfcc) |
| `fpdf_markdown`, `inline_signs`, `fit_columns` (the laid-out PDF with fpdf2) | — | **not ported**: the new chat's PDF is plain text pages |
| `pptx_bytes`, `slide_lines` (python-pptx) | `chat_tools::pptx` refuses | **not ported**: the shipped bundle has python-pptx, so Open WebUI makes decks today; the new chat refuses `.pptx` |
| skill turns (exact TXT, frontend prototype: `FRONTEND_*`, `requested_file`) | — | not ported: Open WebUI skill contracts, no caller in the new chat |
| `context_budget`: `estimate_*`, `prompt_budget`, `compact_repetitions`, `fit_messages`, `TOO_LONG` | `chat_tools::context` | ported, tests `tests/context.rs` |
| `choose_file_context`, `asks_whole_document`, `fits_whole`, `answer_note`, `figures_note`, `QUERY_NOTE`, `TABLE_REMINDER`, `OPEN_REMINDER`, `UNPREPARED_*`, `ATTACHED_NOTE`; `earendel_tabular.sample`/`figures` | `chat_tools::context`, `chat_tools::tabular` | ported; a large indexed file reads the passages `documents::search` finds for the person's own words (its first pages when none are found) |
| `arc_system`, `today_line`, `language_line`, `remind_personality`, `message_language`, `remind_language`, `remind_last_user`, `add_system_note` | `chat_v1::context::{prompt, date_line}` | ported; the personality and the English language line are wired but not asserted in a turn test (ArcSettings is read from the app's file); (the runner's own Arc instructions: `chat_context::ARC_SYSTEM` names `search_web`, `fetch_url` and memory, not offered here) |
| `apply_chat_thinking` | `runner::think` from `options.reasoning` | replaced |
| `identity` (cloud model names), `person_line`, `pending_memory`, `without_saved_claims`, `chat_memory_enabled`, `connector_notes` | — | not ported: no cloud models, memory or connectors in the new chat's turn yet |
| `Filter.request`/`stream`/`outlet`, `take_lead`, `lead_first`, `developer_verdict`, `offer_workspace_recovery`, `filter_attachment_tools`, `drop_job_views`, web progress lines, `mark_full_file_context`, `file_groups`, `file_record`, `may_read` | — | not ported: Open WebUI glue (its metadata, events, file records and access rules); `tools::offered` filters the readers, a job's answer is a `job` part, never text to drop |
| `see_image_filter`: `describe`, `attach`, `read_already`, `collect_images`, `payload_of`, `FAILURES`, `VISION_CHAT` | `chat_tools::vision`, `chat_v1::vision` | ported, tests `tests/vision.rs` (5) and the turn test |
| `quiet_search`, `trace`, `shape_of`, `strip_images` | — | not needed: no web search in the turn yet; the chat model never gets images |

Python tests: ported or replaced — test_stability (except the Open WebUI model-record preflight),
test_chat_language (message language; not the cloud head), test_document_context (except the
Open WebUI events and access checks), test_large_table (sample and figures; access is the store's),
test_see_image_filter_models, the writer's test_file_formats / test_document_search /
test_tabular_documents / test_big_tables_chat cases already listed. Not ported: RichPdfTests,
PdfOutlineAndTableTests and the pptx cases of test_file_formats, test_document_layout,
test_frontend_categories, test_file_actions (skill contracts), test_chat_lead, test_chat_job_view,
test_web_progress, test_pending_memory_line, test_personal_memory_chat, test_template_user_query,
test_frontend_terminal, test_chat_thinking / test_follow_up_thinking / test_reasoning (the
composer's levels go through `options.reasoning`).

## Live end-to-end run (M2 Max, 64 GB, 2026-12-04)

Isolated host (`target/debug/earendel-host`, port 47391, HOME/support/projects in a scratch folder,
`approval_mode: always`), the b17 QA app's engine on 11434, every turn and job on
`qwen3.6:35b-coding` (Inkling 2 Mini Q8_0). Client: [evidence/chat-live-2026-12-04/client.py](evidence/chat-live-2026-12-04/client.py),
driving only `/earendel/chat/v1` over HTTP and SSE. Evidence: the `run*-summary.json` and the events
(without thinking and progress deltas) in the same folder.

Run 1 (00:50, 287 s, 483 events, `seq` gap-free):
- A chat question: answered «Lisbon» in 6.0 s (504 prompt / 82 output tokens).
- A project (wordcount.py + pytest): job started 10 s after the send; the correction «Also add a
  --lines option…» sent at 20 s reached the job (`job.correction_received`); 7 command cards
  (`approval.requested`, e.g. `python3 -m venv .venv && .venv/bin/pip install pytest`) each answered
  through `POST /approvals/{id}` (200); delivered at 262 s with the facts (`.venv/bin/pytest -q
  tests/` exit 0, 6 passed) and `progetto.zip` as an attachment. Checked by hand afterwards: the
  tool prints 6 words / 4 lines on a sample, exit 1 on a missing file, its 6 tests pass.
- A second project in the same conversation, Stop pressed 15 s after its job started:
  `job.finished{stopped}` and `turn.finished{stopped}` 0.4 s after the Stop.
- Bug found: the second project got a new folder instead of the first's. Cause: the runner's query
  named columns the `jobs` table does not have and its error was swallowed. Fixed in 0919bbc78
  (`TurnSink::last_job`, test in `turns.rs` written first).

Run 2 (00:56, same client, fixed host, 654 events, gap-free): question «Lisbon» in 4.4 s; project
started, correction received, 9 cards answered; the job was still fixing its own checks after 29 min
(round 25), so I pressed Stop to stay inside the engine window (stopped in under a second, the
correction's message with it); the next project request then worked in the **same folder** as the
first. Not seen in run 2: a delivery (run 1 has it).

Seen, not in this session's scope (harness/language): with a scratch HOME the job's texts are
Italian (card reasons «esegue altro codice scritto come testo», the delivery's notes,
`progetto.zip`); the assistant message of a delivered job has no closing text, only its job card.

## Live tools run (M2 Max, 64 GB, 2026-12-04 08:10)

Engine slot from the coordinator (after S1's baseline). An isolated host built from 4071cd539 on port
47391 (support, projects and tables cache in a scratch folder, `EARENDEL_TEST_ISOLATION=1`), chat
model `qwen3.6:35b-coding` (Inkling 2 Mini Q8_0), vision `qwen3-vl:8b`. Client:
[evidence/chat-tools-live-2026-12-04/tools_client.py](evidence/chat-tools-live-2026-12-04/tools_client.py);
the summary and the three conversations' snapshots are in the same folder. Each conversation is
checked against a known truth the client computes, not against the model's words:

| Conversation | Tools called | Time | Truth checked | Result |
|---|---|---|---|---|
| Word: «Write me a short Word document called priorities.docx listing this week's three priorities: finish the tests, update the docs, prepare the release.» | `write_file` (priorities.docx, 3743 bytes) | 19.3 s | the file's `word/document.xml` holds the three priorities | matched |
| Table: 3000-row `invoices-2025.csv` attached, «Which three clients have the highest total amount in this table, and what is each total?» | `query_table` ×2 | 17.2 s | top 3 and totals summed in Python from the same rows | matched: Delta 1070584.77, Cometa 1067967.46, Borealis 1065347.15, in order |
| Photo: a red PNG attached, «What colour is this picture? Answer in one word.» | `view_file` (1 photo, qwen3-vl:8b) | 17.2 s | the answer says red | matched («Red») |

Seen: the first `query_table` used the file name as the table (`FROM invoices-2025.csv`); DuckDB's
parser error went back to the model, which repeated the query on `t`, as the tool's description says
(the same wording as `write_file_tool.py`). A recovered model slip, not a port bug; not changed.
Not run live: `ask_outside` (the fenced Ask level), a document read by its passages with the real
embedder, the laid-out PDF and pptx (not ported). The engine was left as found: Inkling 2 Mini
Q8_0 at 262144, with `qwen3-vl:8b` and the host's `qwen3.5:9b` primer model unloaded.

## Gaps found by the web chat (session 6), 2026-12-04

Asked by the coordinator from S6's matrix (S6's branch, docs/0.5.0/web-chat-progress.md). Each with
a failing test first; host-crate parts wait for a build slot (S3, S4, S7 measure on the M2).

| # | Gap | Decision | State |
|---|---|---|---|
| 1 | The browser has no session: `<img>`, `<video>`, downloads cannot send the bearer | The host serves the page at `/earendel/chat/` (no token: the app's own files) and **a one-time ticket** from a bearer call sets the cookie. S6 proposed the cookie on the page's own load: refused, because anything on the Mac reaches loopback and sends any header (another macOS account included), while only the person's processes read the 0600 token file. The cookie is honoured only under the chat's own host names (DNS rebinding) | chat crate f209ac58f (contract 1.1.0, §2.1); host wiring written (`EARENDEL_CHAT_UI_DIR` or `Resources/chat-ui`, `earendel-host chat open`), **not compiled yet** |
| 2 | Allowed origins fixed to 47321 | `Config::for_port`, one `listen_port()` for the listener and the chat | crate part in f209ac58f; host wiring written, not compiled |
| 3 | Answered cards gone after a reload | `GET /approvals?conversation=&status=all` (the snapshot keeps the pending ones: changing its meaning would be a major version); `status=answered` no longer returns the pending ones | 86a4d7507 (1.2.0) |
| 4 | Model download and the typing ping are native-only routes behind Open WebUI's login | `POST /models/download` and `POST /activity` in v1 as Config hooks; `ModelChoice.downloading` from the engine's `/earendel/downloads`; no cancel (the engine cancels a file, from Settings) | crate 77847c97d (1.3.0); host hooks written (`cloud_gate::download_chat_model`, `chat_v1::watch_activity`), not compiled |
| 3b | A real terminal for the web chat (founder decision for 0.6.0: the chat ships with every function of today) | The person's own `$SHELL -l` on a PTY (`openpty`, its own session and controlling terminal), output on SSE as base64 with ids so a reconnect resumes (about 1 MiB kept), input, resize and close as commands, at most 16. SSE rather than a WebSocket: the host's HTTP layer, the auth and the reconnect rules are the conversation streams' own, and input is a few small POSTs. Close hangs up the shell's group and the foreground group, SIGKILL after 2 s | chat crate (contract 1.4.0, §4.3), 3 tests on `/bin/sh`: input, `stty size` after a resize, reconnect with `after`, exit code, several at once, a `sleep 600` ended by close, refusals |
| 5a | `search_web`, `fetch_url` | Offered when the send's `tools.web_search` (else the settings' default) is on; the job's descriptions, earendel-web's work | `chat_v1/web.rs` with unit tests on a loopback SearXNG and a turn test, **not compiled yet** |
| 5b | `ask_person` (questions as cards) | The chat's own approval kind `question` (§3.6) through `TurnSink::ask`; the job's limits, option checks and answer text (`person_questions`), the wording without `finish` | `chat_v1/person.rs` with unit tests and a turn test, **not compiled yet** |
| 5c | `remember` (memory proposals) | `personal_memory` proposes (pending) entries; in the chat a `memory` card. The memory file is keyed by an Open WebUI login today: needs the chat's own key | todo, design note first |
| 5d | `run_command` on attached files | The job's sandboxed command on a copy of the attachments, an approval card per command as for jobs | todo |
| 5e | Connectors, cloud consent | Need `ToolChoice` beyond `web_search` (a contract change) and the cloud gate: design note first | todo |
| 5f | Routes: project files picker, job undo, voice | Picker: `GET /conversations/{id}/project/files?q=&limit=` lists the last job's folder through a Config hook (the host's `at_references::list_files`, what `references: [{path}]` reads). Undo and voice next | picker: chat crate (1.5.0) with 2 tests; host hook written, **not compiled yet**. Undo, voice: todo |

## The host's one identity (0.6.0 gaps from 6b, 6c, 6d), 2026-12-04

Asked by the coordinator first in the 0.6.0 queue: every legacy `/earendel/*` route the new pages
use asked Open WebUI who calls (`/api/v1/auths/`) and refused web pages, so without Open WebUI they
answer 403. Decision: one identity layer in the host, no second copy of the routes under v1.

- Chat crate (873ca191c, contract 1.6.0, §2.2): `ChatService::admits` (the API's own session rules),
  the cookie on `/earendel/` so the page's requests to those routes carry it, an older cookie beside
  the new one accepted. Tests `tests/identity.rs`, green.
- Host (e17d56558, compiled and tested in the build slot of 2026-12-04 10:03; page and tools
  7da678a0f; routines fix ba314c30c): `task_loop/identity.rs` (`person`
  with the page refusal, `caller` without it, `local_id` kept in `<support>/chat/person.json`: Open
  WebUI's first admin when its data is on the Mac, else `local`); used by memory, lessons,
  capabilities, commands, questions, cloud (admin = the local person), connectors, the sidebar
  search, verification, running and stop, routines and cloud projects, artifacts (titles from v1
  conversations), agents and sessions (`workspace::account`), and the projects' control routes
  (`chat_person`, `authorize_chat`: the session stands for the login and the native key; a window
  UUID is still required). Kept native on purpose: approving, revoking and pairing external
  clients (a widening permission); Open WebUI-only routes (`/earendel/chat-files`, per-chat memory
  capability, `/earendel/jobs`) whose v1 equivalents exist.
- Tests, all green under test isolation (every earendel-host test: 945 lib, all integration
  tests; an isolated debug host on 47393 with curl checks): `tests/identity_routes.rs` (21 routes with the page's cookie, the
  projects' review among them through the real project sessions, answer without any call to Open
  WebUI; the local person's memory profile is written; a page without the session, a preview's
  origin, a same-site request with the cookie and no `Origin`, and DNS rebinding refused; the
  chat's bearer cannot approve an external client; Open WebUI's login still works;
  `authorize_chat`), unit tests in `identity.rs`.
- Answered is not complete: the v1 runner does not write the host's turn state (`host.active`,
  `host.last`), so `/earendel/running`, `/earendel/stop`, `/earendel/sessions/{id}/stack`, the
  `busy` of `/earendel/status`, the working column of `/earendel/sessions` and the agents board
  answer the local person but do not see a v1 turn or job (a running v1 job reads `{"active":
  false}` there). The new pages use the v1 jobs, stream and stop for those (told 6c and 6d,
  2026-12-04). Feeding v1 turns into the legacy routes is a separate decision for the coordinator.
- Review before the slot (no build yet), fixed: the chat session also needs `Sec-Fetch-Site`
  absent, `same-origin` or `none` (a project's preview loading an image sends the cookie with no
  `Origin`); with the session, `/earendel/sessions`, the titles and the turn's stack read the v1
  conversations and Open WebUI is never asked (no chat token forwarded upstream), and the status
  route skips Open WebUI's model-selector sync; `/earendel/clients` with the session only lists
  the local person's clients, approve, revoke and refresh keep the Open WebUI login.
- Queued after the identity layer (coordinator, 2026-12-04, all reachable today on every Arc
  message, so keep): 13 Continue Response (`POST /messages/{id}/continue`), 14 Fork chat
  (`POST /conversations/{id}/fork {message_id}`), 15 Edit on Arc's message (`PATCH /messages/{id}`
  for an assistant message, a new sibling), 16 Good/Bad Response (`POST /messages/{id}/feedback
  {rating, note?}`, `Message.feedback` in the snapshot; inventory row 3.12 is keep), 17 Read Aloud
  (`POST /voice/speak`). Tell 6a the contract version when they land.

### Decision with S7: loosening Arc's limits is confirmed natively (N12.31, 2026-12-04, before any code)

- A page may only tighten Arc's limits (fewer always-allowed commands, a stricter terminal level or
  approval). The host decides what loosens by comparing before and after; it does not trust a flag
  from the page. Loosening answers `409 needs_confirmation {change_id, expires_at}` and is held for
  2 minutes.
- The Tauri shell holds a 32-byte key in memory only. In 0.6.0 the shell starts `earendel-host` as
  its child: `EARENDEL_SHELL_STARTS_HOST=1` makes `mac-setup.sh` prepare the engine and models
  without starting the host, and `EARENDEL_SHELL_KEY_FD=3` names the pipe the host reads the key
  from. The host then closes the pipe and removes the variable, so the job's commands do not
  inherit it. A short read stops the host.
- The shell reads `GET …/settings/pending/{id}` (header `X-Earendel-Shell-Confirm`), which returns
  the host's own lines in the form «before → after», in the app's language (English by default).
  It shows them in a native dialog and, on yes, sends `POST …/pending/{id}/confirm`. Each change
  can be confirmed once.
- Parity with 0.5.x: a host started without a key (the Swift app, the bench, tests) works as
  today. The confirmation is required only when the shell passed a key.
- Limit: this protects against a page, not against the model's commands at the open level. Those
  can write `arc-settings.json` themselves or restart the host without a key. The Protected level
  covers that case.

### `models/unload-idle` (G7, checked 2026-12-04, by reading the code)

It is the engine's route, not the host's: `POST /earendel/models/unload-idle` in
`host/crates/engine/src/facade.rs` (`unload_idle`, test `idle_models_leave_memory_on_request`),
called today by the native Verifica window at the engine's address (`EngineAddress`). The engine
admits it by Ollama's rule (`allowed`: a loopback `Host`, and an `Origin`, when sent, that is a
loopback page or `app://`, `tauri://`, `file://`), with no login. So the identity layer does not
cover it and needs nothing for it: the Tauri shell can call it as the native app does. A web page
would need the engine's port (11434 upward, not fixed); if the new Verifica page calls it, the v1
API adds a `POST /models/unload-idle` that forwards to the engine, like `/models/download`. Queued
with 6b's B items, not started. Note: any loopback page, a project's preview included, can call it
today (unchanged Ollama rule; it only unloads idle models).

### Design note for the routines runner in the host (before any code)

Today the native app claims a due run (`POST /earendel/routines/claim`), opens a hidden Open WebUI
chat that sends the run's text, reports `started {token, chat_id}`, and `tick` ends the run when the
host's turn records name that chat. In 0.6.0 there is no hidden page.

- Who runs: an explicit switch, `EARENDEL_ROUTINES_RUNNER=host`, which the Tauri shell sets when it
  starts the host. Without it, the app's claim stays as it is in 0.5.x, so the two never race for
  one run. A test checks that with the switch off the host never claims.
- How: in the routines loop, after `tick`, a ready run of the local person's owner folder is claimed
  by the host, which goes through the chat service in process (its own token, the same rules as any
  client): `POST /conversations {title: routine name, project}` with the routine's project folder,
  then `POST /conversations/{id}/messages` with `run_text`, then `started(token, conversation id)`.
  A refusal is `failed` ("app_could_not_start"), as now.
- The project: `Conversation.project` names the folder under Projects/; the v1 runner's
  `project_folder` uses it when the conversation has no job yet and the folder is inside the
  projects root (canonical path), else it keeps today's rule (last job's folder, else a new one).
- Busy, working and the end: today `HostView.busy` and `working_chats` know only the host's turns.
  They must also count the v1 conversations whose last assistant message is queued or running, or a
  routine starts beside a v1 turn (two inferences at once) and `QUIET` ends a v1 run as «answered»
  while its job still runs. The first failing test: a v1 run still running at `t + QUIET + 1` stays
  `running`. The run ends when its last assistant message ends: job delivered → `delivered`, an
  answer with no job → `answered`, stopped → `cancelled`, failed → `failed`.
- What the Open WebUI path does for routines and v1 must keep:
  - the monitor's note (`completion.rs`: what the check command printed differently goes into the
    context). In v1 the runner adds `monitor_note` for a routine's message to the model's context.
  - a question stays in the chat, and a request to run something runs on the routine's project
    (`chat_agent::names_existing_project`, final17 and final27). In v1, for a routine whose request
    is a question (`routine_request` without `asks_to_run_in_project`), the runner does not offer
    `start_project`. For a run request it offers it, with the routine's project as the folder.
- `started` accepts a v1 conversation id (32 hex characters: at most 64, alphanumeric).
- End to end without a model: `tests/chat_tools_turn.rs` drives v1 turns against a loopback
  engine. A due run makes a conversation holding `run_text`, and the tick ends it `answered`.
- Found while reading: `outcome_of` had no `delivered`, so since 2026-11-25 every delivered run was
  recorded as failed and three of them invited to pause the routine. Fixed with
  `Outcome::Delivered` (ba314c30c; test `a_delivered_job_is_a_delivered_run_not_a_failure` failed
  without the fix with `left: "failed"`, passes with it; all 37 routines tests pass).

**Done (2026-12-04).**
- 4197db71f: `routines::http::open_in_chat` claims a ready run of the local person's owner folder
  and opens it in the chat in process (title = routine name, `project` = `<owner>/<project_id>`,
  message = `run_text`), then `started`; only with `EARENDEL_ROUTINES_RUNNER=host`
  (`host_runs()`). `chat_v1::working_conversations()` feeds `HostView.busy` and `working_chats`;
  `chat_v1::conversation_end(id)` gives the run's end (`delivered`, `answered`, `cancelled`,
  `failed`; `None` while working) through `HostView.ended`. The runner's `project_folder` takes the
  conversation's named folder (`named_folder`: existing, canonical, inside Projects, never its root).
  Tests: `tests/routines_v1.rs` (red first: «busy false working []»), `routines_v1_open.rs`,
  `routines_v1_end.rs`, `service_flow::a_run_in_the_new_chat_waits_while_it_works_and_ends_with_its_answer`.
- The two Open WebUI rules, in `chat_v1/runner.rs` `routine_context`: for a routine's message the
  runner offers `start_project` only when `routine_request` is `asks_to_run_in_project`, and adds
  `monitor_note` (owner folder = `owner_of(local_id())`, asked only for a routine's message) to the
  system message. Unit test `routine_context_tests` (red first: «left: (None, true) right: (None,
  false)»); `tests/chat_routine_turn.rs` reads the requests the runner sends to a loopback engine
  (question: no `start_project`; run request: offered; monitor run: the changed lines in the system
  message; a person's message: as before); without the wiring in `turn()` it fails with
  `["start_project", "write_file", "ask_person"]`.
- A v1 job's end on a real job row (`json_extract` on `jobs.data`): `routines_v1_end.rs` saves the
  answer's job as running, delivered, stopped and failed and reads none, `delivered`, `cancelled`,
  `failed` (passes; it covers the path, no bug found).
- Not covered yet: a live run through the app with the switch on (needs the Tauri shell or a host
  started with the variable).

### Arc's activity at load (6d's G6, contract 1.10.0, 2026-12-04)

The coordinator asked for `GET /activity?project=` «or extend `/jobs`». 6d's page already runs on
`GET /jobs` (with `project=`) and `GET /jobs/{id}/commands` (host-workspace, 1.8.0), so no new
`/activity`: two of G6's open points are added instead.
- `Job.request`: the person's question that started the job (text parts, first 500 characters and
  `…`), written when the job starts (so `job.started` carries it) and read from the answer's parent
  message for jobs saved before.
- `GET /turns` → `{turns: [{conversation_id, message_id, status, created_at, model?}], seq}`: the
  answers under way and the app stream's seq read in the same transaction, so a page opened during an
  answer shows it and follows `/stream?after=seq` without a gap (6a's `app.running` seed).
- Tests `crates/chat/tests/activity.rs` (red first: `request` null, `/turns` 404); all chat crate
  tests and the host's `chat_v1` tests pass; `index.ts` regenerated.
- G6 still open, not mine or later: commands while they run (host-workspace's journal route), the
  undone mark (with the job undo, 5f), jobs from before v1 (old journals), step labels in the
  person's language at read time.

### The presentation in the host (6d's G7, contract 1.12.0, 2026-12-04)

- `Settings.person {name, call_name, about, projects_folder?}` and `Settings.onboarding_seen`, both
  `#[serde(default)]` (a store saved before reads with an empty person: tested with a 1.10 row).
- `onboarding_seen` is the 0.5 app's marker `<support>/onboarding-seen` (`OnboardingStore.marker`),
  read and written through `Config.onboarding_marker`: a Mac that finished the presentation in 0.5
  is not asked again. Skip = `PATCH /settings {onboarding_seen: true}`; Finish = `POST /onboarding`.
- `POST /onboarding` bounds the answers as `oneLine` does (name 80, call name 60, about 200; folder
  absolute, never created, the host's Projects folder does not move), saves the settings in one
  change, then writes the memory lines through `Config.person_memory`
  (`chat_v1/onboarding.rs` `HostMemory`: the local person's profile, ids in
  `<support>/chat/onboarding-memory.json`, `OnboardingMemory.write`'s rules: edit in place, a
  deleted entry written again, an empty answer removes its entry). On a 0.5 Mac the ids stayed in
  UserDefaults: the language line is adopted by its exact text, the others by `Memory::add`'s
  same-text rule (an unchanged answer is not added twice; a changed name or about is added beside
  the old one: only the shell could hand the old ids over).
- `followLanguage`: a `PATCH /settings` that changes `language` moves the presentation's language
  line while its text is one of `LANGUAGE_LINES` (the four strings, verbatim).
- Lines are written in the chosen language (Swift wrote them in the app's language, then moved the
  language line): with Finish the two are the same.
- Not here: accent, theme, layout (6b's preferences), voice (`PATCH /settings voice`; the engine's
  voice download through `arc-settings.json` is with B1/N12.31).
- `POST /onboarding/greeting` (1.13.0, 6d's G8): `OnboardingGreeting` host-side. The host's
  `LoadedGreeter` asks a chat model only when one is already in `/api/ps` (Light first, then the
  others: on 64 GB the working model often serves every slot, so Swift's «only `qwen3.5:9b`» would
  almost always give the fixed line), no thinking, 60 tokens, 12 s; the reply cleaned as
  `OnboardingGreeting.clean`. Tests: the greeting test in `crates/chat/tests/onboarding.rs` (red
  first: 404) and `the_greeting_asks_only_a_chat_model_already_loaded` (a loopback engine: nothing
  loaded → only `/api/ps` is asked). Not run against the real engine (no engine window).
- `/system` `reasons: ["setup_running"]` (6d's G9): `setup-runner` writes its pid to
  `<support>/setup-running` (`EARENDEL_SUPPORT_DIR`, else `EARENDEL_ROOT`, else the home default) and
  removes it on every way out (a Drop guard); the host's `chat_v1::setup_running` says yes only for
  a live pid, so a runner killed outright leaves no stale «running». Tests: setup crate
  `a_running_setup_is_named_in_the_support_folder_until_it_ends` (the real binary; red first) and
  host `a_setup_runs_while_its_file_names_a_live_process` (red first). Since the setup page is fed by
  the shell (6d, 2026-12-04 evening), this matters only for a setup running beside a live host.
- Tests: `crates/chat/tests/onboarding.rs` (4, red first: missing `onboarding_seen`, `/onboarding`
  404), host `chat_v1::onboarding::tests` (3), `tests/chat_onboarding.rs` (through the chat service
  on a scratch support folder: marker, profile, ids file). The real support folder was not written
  (checked: its `onboarding-seen` is the app's, 00:50).

### What the person does to an answer (6a's proposals 13–17, contract 1.14.0, 2026-12-04)

- **Continue** `POST /messages/{id}/continue`: the same answer goes on in place. The runner gets
  `TurnInput.answer_so_far`; Arc's runner sends its text as the last (assistant) message and the
  sink appends what the model writes to the last text part. An ended answer with text, the last of
  its branch; `queued` while another turn runs; `409 busy` when already running or waiting. A model
  with nothing to add leaves it `complete` with its text (not `empty`).
- **Fork** `POST /conversations/{id}/fork {message_id, id?, title?}`: the branch up to the message,
  new ids, no client ids or ratings. Files become the fork's own attachment rows over the same bytes,
  with their passages and vectors copied (`documents::copy_passages`), so deleting either chat keeps
  the other's files and search. Jobs and approvals stay in the source (their parts keep their ids).
- **An answer in the person's words** `PATCH /messages/{id}` (the coordinator's route; 6a's
  proposal said "as edit does"): a complete sibling, text only, no turn, idempotent by
  `client_message_id`.
- **Rating** `POST /messages/{id}/feedback`: its own column (store migration 3), never written by a
  turn's saves, so it survives Continue; `null` takes it away.
- **Read Aloud** `POST /voice/speak`: `Config.speaker`; the host's `chat_v1::speech::EngineSpeaker`
  posts to the engine's `/v1/audio/speech` (Kokoro). Default voice by `settings.language`
  (`af_heart` / `if_sara`): the engine sends an unknown or empty name to the Italian voice.
- Tests: `chat/tests/message_actions.rs` (5), `host/tests/chat_continue_turn.rs` (a fake engine:
  the request's last message is the answer so far, the reply lands in the same text part),
  `chat_v1::speech` unit tests (a fake engine: body, statuses, 404 as 503).
- **Not verified live**: Continue with a real model (llama-server continues a trailing assistant
  message by default; with thinking on, whether the model reasons again before writing on is not
  known), and Read Aloud with the bundled voice. Both are inferences or voice runs: left for a
  moment when no other session measures on the M2.

### One language for the chat and the host (contract 1.14.1, 2026-12-04)

6a (and the coordinator) saw Italian host text in an English chat: the delivery note about the open
terminal, the job's phases, a card's reason. Cause and fix in LEARNINGS (2026-12-04, «Without the 0.5
app nobody tells the host its language»). Tests: `chat/tests/onboarding.rs`
`the_chats_language_is_the_hosts_own`, `chat_v1::language` and `chat_v1::runner`
`a_jobs_note_is_said_in_the_answers_language`. Not checked live in the page.

### The shell's web view on the host's own routes (6b's gap A, 2026-12-04)

e17d56558 made the chat's session the identity of the `/earendel/` routes, but 6b's probe from the
shell (`Origin: tauri://localhost`, `Sec-Fetch-Site: cross-site`, the chat's bearer) still got 403
everywhere: identity checked `Sec-Fetch-Site` before the bearer, and those routes had no CORS (no
preflight, no `Access-Control-Allow-Origin`), so a page in the shell could not read any answer. Now
the bearer is the person from an allowed origin whatever `Sec-Fetch-Site` says (the cookie keeps the
check), an allowed origin's preflight is answered, and every reply on `/earendel/` names it
(protocol §2.2). `/earendel/clients` lists for the shell too; approving and revoking stay refused
to any page. Test: `host/tests/identity_routes.rs` (status, machine, catalog, reasoning, cloud,
connectors, capabilities, verification, memory read and write, clients, a model download cancel,
the preflight, another origin, a wrong bearer, the cookie across sites). Not checked with 6b's page.

### Arc's settings and the shell's key (6b's B.1, N12.31, contract 1.15.0, 2026-12-04)

`GET`/`PATCH /arc-settings` (`host/src/chat_v1/arc.rs`): the page reads and tightens Arc's settings;
a value the host would not take as given is `400` (never a silent default: an unknown terminal level
would have become «open»). With the shell's key a loosening is held (`409 needs_confirmation`), read
and confirmed by the shell only (`/settings/pending/{id}`). The key: `host/src/shell_key.rs`, read
first in `main`; `mac-setup.sh` `EARENDEL_SHELL_STARTS_HOST=1` prepares the engine and models only.
Tests: `chat_v1::arc` (5), `shell_key` (2), `identity_routes` (the routes through the host, from
the shell's origin), `tests/test_host_selection.py` (the setup starts no host). Live on the debug
binary with a real pipe on fd 3 (isolated host 47393, no engine,
`/private/tmp/claude-501/s/382723827575/scratchpad/e2e/shellkey.sh`): tighten 200; loosen 409;
nothing applied; a page, a wrong key and the bearer alone 403; the shell's read shows «Job
terminal: Ask → Open (the Mac's own terminal)» and «Always-allowed commands: none → make test»;
confirm 200, again 404; the file has the change; a 10-byte key stops the host with exit 78. Not yet:
the shell's side (session 7) and 6b's page against it. «Allow always» on a command card (old route
and v1 card) is held the same way with a key (`command_approval::Kept::Held`, listed as `held` by
`GET /arc-settings`); test `with_the_shells_key_allow_always_is_held_for_the_shell` and
`a_command_kept_from_a_card_waits_for_the_shell` (also: a command's line breaks are escaped in the
dialog's text). Found in review: on a host with no key a client approved before a restart was
served with the chat's session; now only with a key (`identity_routes`). Not fixed, for the
coordinator: `arc_settings::path()` follows `$HOME`, not `EARENDEL_SUPPORT_DIR`, so an isolated host
reads and writes `$HOME/Library/Application Support/Earendel/arc-settings.json` (seen in the live run).

### External clients approved by the shell (N12.25, 2026-12-04)

`/earendel/clients/approve|revoke` with the shell's key act for `identity::local_id` with no Open
WebUI login (`clients::answer_local`); the gateway serves such a client on the host's own allowed
routes with the chat's session (`gate`'s `local`), and `clients/self` answers `approved` so
`mcp_http` serves it. Tests: `external::clients` `a_client_the_shell_approved_acts_as_the_local_person`.
Live on the debug binary with the key on fd 3 (`scratchpad/e2e/clientkey.sh`): pending client 401; a
page with the key, a wrong key and the chat's bearer 403; the shell approves 200; self approved;
artifacts and routines 200; memory 403 (not a client route); `/api/chat/completions` 503
`open_webui_login_required`; the shell revokes 200, then 401. Limit: the MCP/ACP tools that ask Arc
(`/api/chat/completions`, `/api/v1/chats…`, `/api/v1/files/`) still go through Open WebUI, so in
0.6.0 a client can list and stop but not ask Arc until those tools use the v1 chat (follow-up).

### The new chat's jobs in Artifacts and on the Agents board (6d's G4, G5, 2026-12-04)

In 0.6.0 every job is a v1 job: kept in the chat's store with no receipt, in a folder often outside
the account (`Projects/chat/<name>-<id>`), and with a board nobody listed. So 6d's Artifacts page
missed a delivered `hello.py`, and its Agents page never saw a job. Now, for the local person:
- `GET /earendel/artifacts` also lists what the chat's delivered jobs wrote: one set of rows per
  project folder, holding its files and the built program, with `chat_id` the v1 conversation and the
  «Delivered» facts label. Content, live preview and the Desktop copy read these files the same
  no-follow way. A folder outside Projects, or one behind a link, lists nothing
  (`task_loop::artifacts` b69eb796c).
- A v1 job begins a board named by its conversation. The job's steps and helpers land on it
  (`job_runner::Spec::board`), and it ends with the job's outcome. `GET /earendel/agents` shows
  these boards, and `POST /earendel/agents/{job}/stop` stops the job as the conversation's Stop does
  (88dfc4865).
- The chat's job now takes the person's settings as the app's own jobs do: helpers unless the
  Capacità page turned them off (it had `delegate: false`), builder parts up to the engine's slots
  and `max_helpers` (it had 1), and `max_turns` from «Limiti di Arc» (it had the constant).
Tests:
- `artifacts_tests` `a_v1_jobs_written_files_are_artifacts_of_its_conversation`
- `workspace` `the_local_person_sees_the_new_chats_job_boards`
- `chat_v1::runner` `a_chats_job_is_on_the_board_until_it_ends_with_its_outcome` and
  `a_chats_job_takes_the_persons_helpers_and_limits`
Live on the debug binary: isolated host 47411 and a scripted engine 47412 (no model). Evidence,
with the report, in `docs/0.5.0/evidence/g4-g5-live-2026-12-04/`.
- The chat called start_project; the job wrote and ran `hello.py`.
- `/earendel/agents` showed the job «working» while it ran, then «done».
- `/earendel/artifacts` listed `hello.py` with its chat title and the «Delivered» label, and its
  content read back.
- A second job running `sleep 30` was stopped from the board (200). The conversation and the job
  then read `stopped`, and the row read «Stopped by you».
- A third job delegated to an «Exploring» helper. The helper showed «working» under the job, was
  stopped from the board by its id (200) and read «Stopped»; the job went on and delivered.
After review:
- A 0.5 project (receipt) continued by a v1 job lists both deliveries' files under the receipt's
  ids, named by the newer chat.
- A v1 job's delivered ZIP names count as its record, as a receipt's `delivered` does. So
  `build/riepilogo.csv` is listed even though the chat's record of changes skips `build/`.
Not yet:
- 6d's pages against this binary.
- The helper's stop summary is the job module's Italian «Fermato dalla persona» in an English host
  (the coordinator's job-text follow-up).
- The running chat answers (`chat` rows, status, stack, busy) do not see v1 turns yet: G5 covers
  jobs and helpers only.
- The rest of «Limiti di Arc» (read limit, output excerpt, retries, thinking level, helper turns)
  is still not applied to the chat's job. Follow-up: route `apply_limits` through the spec.

Also 2026-12-04:
- `PATCH /arc-settings` refuses a number out of its range with 400 instead of clamping it
  (1.15.1, 6b's question).
- 6b's D.5 is G10, closed in 1.14.1. Checked live (`scratchpad/e2e/d5.sh`): after PATCH language
  `en`, `/earendel/connectors` answers in English, and after `it` in Italian again.
- 6d verified G10 live on 1.14.1.

### Design note for the job undo (5f, before any code)

Today «Annulla questo lavoro» is native: `UndoJob.swift` calls `POST /earendel/projects/review`,
`/review/restore` (with `skip_changed`, `last_job_id`) and `/review/redo` with a `project_id` of the
developer sessions' registry and the Open WebUI user (`developer_sessions/control.rs`, the
controller's `review_last_job`, `restore_job`, `redo_job`), under the project lock and refused while
a job runs (`project_busy`). A v1 chat job runs in `<projects>/chat/<slug>-<id>` and the chat crate
knows only `Job.project_dir`. Plan: v1 `GET /jobs/{id}/review`, `POST /jobs/{id}/undo
{skip_changed?, through_job_id?}`, `POST /jobs/{id}/redo`, as Config hooks the host fills by
resolving `project_dir` to the journal the controller already keeps, with the same lock and refusals
and the review's own shape (files with op, plus, minus, diff). First step: read whether a chat job's
run writes that journal at all (the runner calls `job_runner::run`); if not, that is the first change.
Needs host-crate builds, so after the slot.

### Design notes for 5c and 5e (before any code)

**5c `remember`.** Today the profile is `memory/<key>.json` (0600), `key` = sha256 of the Open WebUI
login (`personal_memory::key`), proposed through the `ricorda` tool (`tool_answer`, argument
`testo`) and confirmed on the Memoria page. The new chat has no login. Proposal:
- the chat's profile is the one of the Open WebUI user whose chats were imported (the import knows
  it; kept as a chat setting `memory_key`), else `key("earendel-chat")` on a Mac that never had Open
  WebUI: one person, one profile, the same file the jobs read through their workspace key;
- `remember {text}` (the contract's name) calls `personal_memory::tool_answer` (a `pending` entry,
  the same caps and refusals), then shows a `memory` card in the conversation (§3.6): allow confirms
  the entry (`/earendel/memory/entries/<id>/confirm`'s logic), deny removes it, no answer leaves it
  pending for the Memoria page, as today;
- the confirmed profile goes into the system head after the date (`context::prompt`), for local
  models or with `cloud` on (`for_model`), as `context_budget.py` does.

**5e connectors and cloud consent.** `ToolChoice` has only `web_search`. Proposal (minor version):
`tools: {web_search?, connectors?: string[]}`: the connectors the person turned on for this send,
by id from a new `GET /connectors` (id, name, connected, read/write); the runner offers the job's
`connector_read` / `connector_write` (`earendel_job::connector_tool`) for those, a write behind a
command-style card. Cloud: `ModelChoice.cloud` models in `GET /models` from the cloud gate; the first
send to one in a conversation gets a `cloud_consent` card (§3.6) naming what leaves the Mac; deny
ends the turn `failed` with the reason; the answer is kept per conversation.

## Stream keep-alive for WebKit (6a, 1.15.2, 2026-12-04)

6a measured a Stop's `turn.finished` reaching the page up to 6.5 s late in 4 of 8 runs: WebKit's
fetch reader holds the last chunk until another write. Both streams (`/stream`,
`/conversations/{id}/stream`) now send `: keep-alive` about 250 ms after each event (and after
`hello`), then every 2 s while idle (`api::RELEASE`, `api::KEEP_ALIVE`); the terminal stream's
comment is every 2 s too. Test `an_event_is_followed_by_a_comment_soon_and_an_idle_stream_by_one_every_two_seconds`
(red first). Live on the debug binary with a scripted engine: comment 252 ms after `hello` and
254 ms after `job.started`/`part.added`, then every 2.00 s on both streams
([evidence](evidence/sse-keepalive-2026-12-04/report.json)). Not checked here: WebKit itself (6a's
sidebar script).

## «Open» for a delivered page (6a's N7.5, 1.15.3, 2026-12-04)

A v1 page job's delivery now carries `open_url` = `/earendel/artifacts/{id}/live`, the page chosen
as the app's `answer::page_link` does (the page `check_web` last passed, else the top
`index.html`, else the first top page; none when the request asked for a file). The id is the one
the Artifacts list gives (`artifacts::chat_artifact_id`: a receipt's project keeps its slug's ids).
Tests `a_page_job_opens_its_page_and_a_file_job_does_not`, `a_chat_jobs_page_id_is_the_one_the_list_gives`.
Live on the debug binary with a scripted engine that writes `index.html`: job delivered,
`POST open_url` 200 with a 127.0.0.1 URL, the page served with its title, stop 200
([evidence](evidence/n75-open-2026-12-04/report.json)). Not checked: the web chat's Browser panel (6a).

## A conversation's model, and no cloud model without the cloud rules (1.15.4, 2026-12-04)

Found while answering 6b (cloud models in v1 `/models`): the v1 chat takes any `model` id (a
client's, an Open WebUI import's `models[0]`) and the runner sent the send's model to the engine as
it was, with Arc's tools (`write_file`, `person`, the attached files' tools, `start_project`): a
`cloud/…` model would have answered with none of the design's cloud rules (§5: the notice, no
uploads, memory or session search, jobs local without the project's consent), once the person had
turned a provider on. And a conversation's own `model` was never used: a send without `model` got
Arc's default. Now the runner takes the send's model, else the conversation's, else the default, and
refuses a `cloud/` one before reading or sending anything. Test `chat_cloud_turn.rs` (red first: the
conversation's model was ignored; with the guard removed the cloud turn reached the engine).

## An unknown model id is refused (6a, 1.15.5, 2026-12-04)

`PATCH /conversations/{id} {"model": "no-such-model"}` was saved as given. Now `Config::known_model`
(the host: `CHAT_MODELS`, the ids of `GET /models`) makes an unknown id `400 invalid` naming it, in
create, PATCH (nothing saved), send, edit, regenerate and continue; `null` clears. Test
`an_unknown_model_is_refused_where_a_client_names_one`. Since 1.15.4 a conversation's model is used,
so a model the Mac lacks no longer answers with the default: the turn ends with the engine's
`model '…' not found` (read in facade.rs, not run against the real engine).

## The latest verification report after a restart (6b's V.2, 2026-12-04)

`GET /earendel/verification` answered `{"state": "idle"}` after a restart; the Swift window read the
latest `Verification/*/report.json` itself. Now the runner's status with no run in memory is the
latest saved report (newest `report.json` of a 32-hex run folder, no links, at most 8 MiB, a
damaged one passed over), marked `restored: true`; a run the restart cut reads `cancelled` with
`stop_reason: host_restarted`. It holds the Mac's diagnostics, so only the Mac's admin (the local
person always is) reads it; another Open WebUI account reads `idle`. Tests
`after_a_restart_the_status_is_the_latest_saved_report` (verify) and
`test_a_restored_verification_report_is_the_admins_only` (host), red first. Live with the chat's
bearer on an isolated host: 200 with the saved report ([evidence](evidence/v2-verification-2026-12-04/)).
Also: `chat_language_file.rs` shows the language chain the coordinator asked for (PATCH /settings
language writes `<support>/language`; `tr` follows at once); it passed on the code as it was.

## The archive and the approval reasons in English (6a, 2026-12-04)

With the app in English a delivered project was still `progetto.zip`, and «Sempre» gave its reason
as «approvi ogni comando»; two risk reasons (`eval`/`source`…, `dd`/`rsync`/`perl`…) were Italian
only. Now `earendel_i18n::project_archive()` names the archive by the app's language
(`project.zip` in English) in every producer (tool loop, plan engine, the incomplete snapshot, the
0.5 chat's hand-over, which follows its answer's language); every reader that looks for the archive
by name takes both (`is_project_archive`). Folders keep `progetto-*` (coordinator: that rename
stays 0.5.x, nothing migrated). The three reasons go through `tr`. Tests, red first:
`the_project_archive_is_named_in_the_apps_language` (job), `the_reason_always_gives_follows_the_language`
(host), `the_reasons_follow_the_language` (sandbox). No contract change. Not tried live: the fake
engine asks no approvals.

## The chat's projects in the one projects list (6c's G6, 1.18.0, 2026-12-04)

First done as a separate `GET /chat/v1/projects` (217afd263); the coordinator refused it: the v1
projects would have come without the actions the projects window has. Now
`/earendel/projects` (and `/choices`) also lists `<projects>/chat/<name>` as `chat/<name>`, with the
conversations that worked there, and preview, recipe and data take that id
(`developer_sessions/chat_projects.rs`; `ProjectSessions::chat_root` resolves it). It opens only when
the chat's job table names that folder and the caller is the local person (`identity::local_id`).
Test `a_new_chats_project_is_listed_and_opens_with_the_same_actions` (red with the chat part off).
Found while reading: preview and data on an Arc-made `progetto-*` folder answer `project_not_found`
today (`project()` needs `.earendel/import.json`; recipe and review use `project_root`, which does not).
Review, restore and redo of a chat's job: G2, 1.21.0, host-workspace session.

## The developer job's settings (6b's B.2, 1.19.0, 2026-12-04)

`GET`/`PATCH /earendel/chat/v1/developer-settings` (`host/src/chat_v1/developer.rs`): `engine`
(`tools`/`plan`) and `delegate`, read as a job reads `developer-settings.json` (the same
`engine_at`/`delegate_at`), written keeping the file's other keys; another key or value is `400`.
Same admission and CORS as `/arc-settings`; no shell confirmation (neither loosens Arc's limits).
Tests: two unit tests in `developer.rs` and the route in `identity_routes.rs` (404 with the route
unhooked, 200/400/401 hooked). Number asked to the coordinator.

## The cloud path of the new chat (B.8, 1.20.0, 2026-12-04)

`host/src/chat_v1/cloud.rs`, wired in `runner.rs` and `chat_v1.rs`. Rule by rule against the Open
WebUI path:

| Open WebUI path | New chat |
|---|---|
| engine gate: on, keyed, priced, budget (`engine/src/cloud/mod.rs`) | `GET /models` and `known_model` take cloud ids from `/api/tags` (`details.format` cloud); an unlisted id answers with the default local model |
| pass only to the app's engine (`chat_agent/http.rs:150`) | `transport_ok`: port = `earendel_address::port()` and pass present, else failed before anything is sent |
| `cloud_tool_ids` (no sessions search), `CLOUD_BUILTINS` (web, time, question) | `cloud::keeps` maps each v1 tool to that rule; a tool with no rule is not offered (unit test fails on a new tool) |
| attachments as text in the messages (cloud-tools.md §2) | attachment views and their two readers stay (same data: this conversation's own files) |
| identity sentence (`context_budget.py identity()`) | `cloud::system` |
| notice, redaction, egress, fallback: engine | unchanged; the answer shows the notice once (`Notice`) |
| cloud job with a single-use grant (`project_turn.rs`, `turn::issue/admit`) | **not done**: jobs run on this Mac with the local job model, and the answer says so |
| memory only with `memory.cloud`; `@` text only with project consent; no sessions search | no surface in the v1 turn yet (no memory, no `@` text, no sessions tool) |

A project job's delivered files (`AttachmentSource::Job`) are not read by a cloud turn, and the
cloud model reads back only that the job ran, not its notes or output (both need the project's
consent on the Open WebUI path). A continued cloud answer keeps its one notice; a call that brought
only the notice does not count as an answer.

Tests: `tests/chat_cloud_turn.rs` end to end with a fake engine recording the pass header; each of
transport, listing, system sentence and notice turned off makes it fail. Unit tests in `cloud.rs`
(rules, listing, sentence, notice, file sources) and `chat_v1.rs` (`/models`). The job-file filter and
the job's read-back are unit-level only. Live on the debug host with a scripted engine:
`docs/0.5.0/evidence/cloud-v1-2026-12-04/`. Not tried with a real provider (no spending).
A routine's monitor note went to a cloud model whole on both paths; fixed on
`ai/050-routine-cloud-consent` (c175337d7, Open WebUI path) and here (1.21.2): without the project's
cloud consent the note says only that the check's output changed and that its details stay on the
Mac. Tests: `routines/tests.rs`, `task_loop/tests.rs` (a subprocess with its own projects folder),
`runner.rs routine_context_tests` and `tests/chat_cloud_turn.rs`, each red with the whole note.

**Gap (owner: route S2, card 6a or 6c): the cloud job's confirmation.** Today a project job may run
on the chosen cloud model with a single-use grant (`task_loop/project_turn.rs`: Send on a new empty
project, an explicit confirmation for an existing folder or one with input files, none with the
project's lasting cloud consent; `cloud_projects::turn::issue/admit` and the engine's hold). The new
chat runs every job on the Mac. 0.6.0 needs: a host route that previews the mode and issues the
grant for a conversation's message, the `cloud_consent` approval card raised before such a job, and
the job admitted on the cloud model with the hold.

## The preferences the shell and the host read (6b's B.4, 1.21.0, 2026-12-04)

`GET`/`PATCH /earendel/chat/v1/preferences`: the 16 keys of 6b's list
(side-session notes `6b-preferences-keys.md`), named as today's UserDefaults keys, with today's
defaults, kept in the chat's SQLite (`settings` table, key `preferences`) and sent whole as
`preferences.updated` on the app stream. Checks follow today's app: the choice lists of archive
days, dictation language and length, absolute paths, folder names, shortcuts as
`QuickEntryShortcut.stored` writes them, and terminal variables by `WorkspaceSettings.parse`
(ported to `workspace/shell.rs preference_env`). An unknown key or a bad value refuses the whole
change. The terminal now opens in `EarendelWorkFolder` when nothing else is asked and takes the
preference's variables under the request's `env` (as `ProjectPanel.openShell` does today).

Difference from today: the Swift page saves a terminal-variables text that has a bad line and shows
the problem beside it (the line is skipped when a terminal opens); `PATCH` refuses it with the
reason, so what is saved is always what the terminal gets.

Not here: whether `EarendelTerminalEnv` travels in the settings file is the page's rule (asked 6b
whether it wants a flag in the reply); the repository scan (`GET /workspace/repositories`, B.5), the
auto-archive without a window (B.6) and dictation read these values but are not built yet.

Tests: `crates/chat/tests/preferences.rs` (defaults, change and event, 21 refused values with
nothing saved, the terminal's folder and variables), red with the route missing. Live on the debug
host: `docs/0.5.0/evidence/preferences-2026-12-04/`.

## The undo and redo events merged in (1.47.0, 2026-12-05)

host-workspace's `claude/060-undo-event` (d9e597bad, written there as 1.46.0, which this line had
given to the models-voice merge): `job.undone {project_id, job_ids}` and `job.redone {project_id,
job_id}` on the conversation's stream and the app stream after an undo or redo of the chat's jobs,
whoever asked (the chat's §4.8 routes or the app's `/earendel/projects/review/restore` and `/redo`).
Merged as f3c5f5790, renumbered 1.47.0; only the doc's §12 conflicted.

One fix on top (971b5df70 test, 483aae526 fix): the two events were written through the disk store
for every conversation, so a temporary chat's would be numbered in `chat.db` with its id and its own
stream, in memory, heard nothing. They now go through `store_of(conversation)`, as `job.started` and
`job.finished` do. b17 told no chat at all: its undo is the native sheet (`packaging/UndoJob.swift`
calling `/review/restore`), and Open WebUI's answer card stays as written.

Built and tested at 963a793f2: `chat/tests/job_undo.rs` 6/6 (the temporary test red on the pre-fix
`service.rs`, its own stream empty; green with the fix), `host/tests/chat_job_undo.rs` 1/1,
`earendel-setup` all green; the regenerated contract is identical to the hand edit. Live (6c, two
windows of the web chat): an undo through `POST /jobs/{id}/undo` sent `job.undone` on the app stream
and both windows read Changes again; a redo from the chat's route refreshed the other window too.

## One host line: host-workspace's models and voice line merged in (1.46.0, 2026-12-05)

The coordinator: this line was 35 commits behind `claude/060-models-voice`, so the trunk's client met
`404` at `GET /variable-fields?model=` and missed the Open WebUI bridge (notes, automations,
calendar). Merged at cd01cbe1f (their head named; 65f6600c4, knowledge on a Workspace model, still in
progress, comes with the knowledge bridge). Resolved by hand where both lines changed a turn:
`context::prompt` keeps the sources template and the message as sent, and adds their Workspace
model prompt (first), skills text (before the template) and mention prefix (before the words);
`runner` keeps `memory_writes` (no Memoria write from a temporary chat) beside their built-ins; the
variables form is their Workspace-prompt rule, read with `store_of` for temporary chats;
`chat_server::files_from_env` reads the support folder through `support_dir` (an isolated host).
Contract regenerated, 1.46.0.

## Review, undo and redo of a job merged in (1.45.6, 2026-12-05)

The coordinator asked for host-workspace's `claude/060-g2-job-undo` (d42529d85, 2ce0d0df9 and the
isolation fixes under them) on this host line: 6c's Changes dialog is in the trunk and no host served
`GET /jobs/{id}/review`, `POST /jobs/{id}/undo` and `/redo`. Merged; their contract number 1.21.0 was
already the preferences' on this line, so the routes are 1.45.6 and the section §4.8 (§4.7 is the
temporary chats). Conflicts: `PROTOCOL`, the chat crate's exports (`Listener` and `UndoRefused`), the
Capabilities probe (their support-folder `settings` path, this line's `voice`), docs; contract
regenerated.

## The developer API's listener reaches its server as fd 3 (2026-12-05)

The two developer_api tests that failed in every full parallel lib run (load or not): a sandboxed
child's descriptor limit is 256 and a passed descriptor kept its host number, which macOS will not
watch with kqueue above the limit. Fixed in `ffi::spawn` (passed descriptors become 3, 4, …), red tests
first (LEARNINGS 2026-12-04, be03275f6). Full-run confirmation: the coordinator's check.sh.

## An engine not answering has its own code (1.45.5, 2026-12-04)

6a shows a sentence per error code and asked to tell an engine that is down from a model that failed
when a chat is opened later. The chat runner now stores `ValueError: local_model_unreachable` for no
connection (it stored `OSError: 61 …`) and for the engine's 503 while it starts (it stored
`local_model_failed`), the rule developer jobs use (`developer_job`, `model_not_ready`). §3.2 lists
every code a failed answer stores (sent to 6a; it matches the chat's list).
- Test `tests/chat_engine_unreachable.rs`: a closed port and a 503 engine give the new code, a 500
  engine keeps `local_model_failed`. Built on the SSD target (`CARGO_TARGET_DIR`, the coordinator's
  move of host/target is running).

## Interface scale 110 by default (1.45.4, 2026-12-04)

Founder decision via 6b: 110% unless the person chose a scale. `Preferences::default()` gives 110; a
new Mac and preferences saved before 1.24.0 read it. Rows saved since keep their value (the whole set
is saved at any change, so an untouched 100 is not told from a chosen one; 6b agreed, only testers
have such rows). `tests/preferences.rs` red before in both default cases.

## A file searched with the message as sent (1.45.3, 2026-12-04)

host-workspace recorded on the b17 rig (BRIDGE.md, cases 21-24) that b17 embeds ONE text per turn for
a file's search: the last user message after Earendel's filter (in a saved chat the `<attached_files>`
block, the question, the tail such as `[Earendel: answer in English.]`); with real embeddings the
bare question ranks other passages.
- `context::prompt` now builds the tail and the last message's body before the search (a file
  `choose` shows is a source, so its `[attached file]` line is left out as before) and searches with
  them; the same strings make the message sent, so query and message cannot drift apart.
- Test (`chat_file_meaning`): the fake engine records every embedded input; the question's one embed
  equals the user message the model received. Red before: `["When did the ship leave port?"]`.
- Runs: host chat_* all green, lib chat_v1 51. Not measured: the ranking with the real embedder
  (case 24 needs an engine window).

## A file's search shows itself (1.45.2, 2026-12-04)

Coordinator: the person must not wait in silence while a file is read; an embed that fails still
gives the answer, by words, and the turn says so. Timeout from the engine window's measured p95.
- `documents::retrieve` returns `Retrieved {hits, fallbacks}`: no vector for the question (the
  engine's error), the file not embeddable now, the reranker failed.
- `context::passages` runs the search on a thread: past 0.7 s (`SEARCH_SHOWN_AFTER`) a
  `search_document` tool-call step shows `running`, then `ok` with the count; a fallback ends it
  `error` with the sentence (English or Italian). A quick search that went as asked shows nothing,
  so ordinary answers keep their parts (Sources first).
- Contract: `sources` is before any text, after the host's own steps (a photo's `view_file` already
  came first). The runner already ends a text-less turn `empty` (runner.rs:354); the case is tested.
- Tests (`chat_file_meaning`): no step on a quick search; the reranker's 500 said; embed down → the
  answer arrives with passages by words and an `error` step saying «words only»; empty model answer
  → `empty`; the fake holds `/api/embed` → a `running` step is read mid-wait, then `ok`. Red before
  the code («the reranker's failure is said: []»); red with the step started after the wait.
- `EMBED_TIMEOUT_S` (120 s) is now one named constant, not measured yet: set it from the engine
  window's p95 of one embed, with a margin.
- Runs: chat crate all green, host chat_* all green, lib chat_v1 51.

## The person's external reranker (1.45.1, 2026-12-04)

Coordinator: build it (an option the person has today), in b17's order: candidates, reranker,
threshold, `top_k_reranker`; the local reranker stays out (the evidence is enough).
- `Retrieval.reranker` is read from `rag.reranking_engine` "external" with a model, its url, key and
  timeout. With hybrid on, the candidates (words ∪ meaning, fused order) go to the reranker; its
  scores replace cosine; then the threshold, then `min(top_k, top_k_reranker)`.
- Host: `chat_v1::ExternalRerank` posts `{model, query, documents, top_n}` with the Bearer key, as
  Open WebUI's `ExternalReranker`; no timeout in the settings waits 30 s (b17 waits without end).
- A failure (500, another count of scores) keeps the ensemble's order, uncut unless top_k < top_k_reranker.
- Test (`chat_file_meaning`, fake `/v1/rerank` scoring by place, results out of order): the template
  blocks are the reranker's best two, reversed; body, `top_n` and `Bearer` checked; a 500 gives every
  candidate. Red with the reranker switched off in `rank` («the reranker was asked»).
- Runs: chat crate all green, host chat_* all green, lib chat_v1 51.
- Not done: a timeout test; a real rerank server (Earendel ships none).

## What each source read, and imported answers' file sources (1.45.0, 2026-12-04)

Coordinator: passages right after search by meaning, with the import mapping b17's `sources[].document`
(closes «imported answers' file sources»). 6a got the shape before the code.
- `Source.passages?: string[]`: a turn fills it from the very bodies of its `<source>` blocks.
  `chat_file_sources` and `chat_conversation_references` now assert that each source's passages equal
  the bodies of the request's `<source id="N">` blocks.
- Import: file and text items become `kind: "file"` sources, with the attachment their question
  brought over and the passages from `document`. b17's numbering is kept: text items share `[1]`.
- Test `an_answers_file_sources_come_over_with_what_the_model_read`:
  - it runs on b17's own `webui.db` from the oracle rig, trimmed to cases e and i, with no login data,
    plus their four uploads;
  - the expected passages are read from the same database;
  - it was red against 3d14e28a2.
- The older cited-chat import test now expects the file source and the passages.
- Runs: chat 168, host chat_* 28, lib chat_v1 51.

## A cloud turn with a cited chat, live (2026-12-04)

`docs/0.5.0/evidence/cloud-cited-chat-2026-12-04/` (host 947d2ef3f, scripted engine, no provider).
- The cloud request carried the engine's pass header.
- The cited chat was `<source id="1" … resource-type="chat">` of the template.
- The question opened with `<attached_files>`.
- The answer's `[1]` named the chat; a later turn read it again.
- No consent card appeared (§5 rule 3).

All checks passed. Not covered: a real provider, and a cloud turn with an attached file.

## A file's passages by meaning, with the person's Documents settings (1.44.0, 2026-12-04)

Coordinator: search by meaning with the person's Open WebUI Documents settings (plan (a): the
native embedder always on for chat documents; «#» knowledge stays with the host's bridge).
- b17 read from its sources (evidence `docs/0.5.0/evidence/documents-search-2026-12-04/README.md`):
  per file, hybrid off the `top_k` nearest by cosine; hybrid on BM25 top k ∪ vector top k scored
  again by cosine, threshold, `min(top_k, top_k_reranker)` (the weight between 0 and 1 does not set
  the order: the compressor's cosine does). Reranker: a local one cannot load (OFFLINE_MODE, empty
  `cache/embedding/models`, reproduced with the bundled Python) and saving one turns hybrid off; the
  external one is unused and Earendel ships no rerank server; cost to carry it in the evidence.
- `documents::Retrieval` (the settings, Open WebUI's defaults) and `documents::retrieve` (b17's
  order); indexing cuts at `chunk_size`/`chunk_overlap`; a file with no vectors (every file indexed
  before 1.44.0) is embedded at its first question, before the answer (not during it: on memory_mode
  «one» the embedder must not load while the model writes), else read by words. Host: `chat_v1::documents_search()` (engine embedder always, b17's
  request body; `documents_settings()` reads `webui.db`'s `config` read only — on 0.6.0's branch
  that is `OpenWebUi::setting`, host-workspace 54240e2ab).
- Test `tests/chat_file_meaning.rs`: a question with no word of its passage, scripted vectors in the
  fake engine; top_k 2, hybrid with threshold 0.9, top_k 1 read at the next turn; a file indexed
  while `/api/embed` failed is read by words, then by meaning at its first question once it answers.
  Red first: with the old embedder gate (stopped at the embed count, so the template assertions were
  not seen red) and, for the backfill, against e64117d3e (queued instead of embedded before).
  Partial: proves the path, not the real embedder. Not applied as asked: the BM25 weight in the RRF;
  b17 scores the candidates again by cosine, so the weight decides only at 0 and 1 (done so).
  Also for the engine window: `/api/embed` slow or failing, each searched file waits up to 120 s
  (the embedder's timeout) before reading by words, where the old default made no call. Still to measure in the coordinator's engine
  window (Inkling, memory_mode «one», 64 GB): indexing one file and one search, memory, whether the
  embedder unloads the main model as in b17, time to first token with a file attached vs b17.

## Every file read is a source; a saved chat lists its files (1.43.0, 2026-12-04)

From host-workspace's second recording (17d4ae37e, cases 14 to 19, saved chats). Three changes:
- A saved chat's question opens with b17's `<attached_files>` list (`add_file_context`, saved chats
  only): `<file type="file" id url name/>` per upload, `<file type="chat" id name/>` per chat named.
- A table's card, a small table's own text, an unprepared table and a file still being indexed are
  `<source resource-type="text">` with no resource-id, like b17's replaced text items.
- The text sources do not share one number (b17's `N/A` key gave two tables both `[1]`, case 19).
  Each has its own number and its own `{kind: "file"}` source; the coordinator approved this.
Tests in `chat_file_sources.rs`:
- Red first (the question had no list): case a saved, byte for byte with engine-14; the list stays
  on the question that carried the file; a chat's line after the files; a temporary chat has none
  (engine-5).
- Written after the code, not red first: case i with three numbers. The card equals b17's
  byte for byte (engine-16), the small CSV is whole, the user message equals engine-19's but for the
  list's ids, and there are three sources. Case h: the first pages equal b17's 13,824 characters
  (engine-18).
`chat_tools_turn.rs`: the card is asserted in the template as source 2, and the question as its list
then the words. That replaces «the card in the question» and «the question starts with the words».
Runs: chat crate 167, host `chat_*` 27, lib `chat_v1` 51, all passed; contract regenerated (protocol only).

## The cloud consent card, live over HTTP (2026-12-04)

The coordinator's queue item: the 1.35.0/1.36.2 card on an isolated debug host (8c0077cd5) with a
scripted engine that lists one cloud model and answers the job hold and release
([evidence](evidence/cloud-card-2026-12-04/README.md)). All six cases behaved as §3.6 says.
- Consenti: one hold, the job on the cloud model, released.
- No: nothing held, the job on this Mac, and the answer says so.
- Lasting consent, given through the Projects window's route: no card, held, cloud.
- Hold refused: no job, and the engine's reason.
- Temporary chat: the card is answered in memory, the job runs in the cloud, the chat is not listed.
- Card left to expire, at the shortest setting of 2 minutes: the job ran on this Mac when the card expired.
No code changed. Not checked: the expired card's own status (no `GET /approvals/{id}`).

## Attached files as the answer's [n] (1.42.0, 2026-12-04)

Agreed with host-workspace and the coordinator: the v1 turn reads attached files as b17's chat did,
from host-workspace's recordings (`oracle-b17/`, commit eabc56490: FILES.md, engine-5 and engine-10).
Read first in Open WebUI's bundled backend: `get_sources_from_items` gives a whole file the item itself
as source (`resource-type="file"`, `resource-id` the file id) and a searched file one entry per chunk;
`get_source_context` numbers by distinct source id, every chunk of one file under one number. In v1 a
text read whole or searched is now a `<source>` of the RAG template at the end of the system message,
numbered with the chats the branch names (files of a question before its chats), and the question keeps
only the person's words: the oracle's user message, question and language line, with no
`[attached file: …]` line. `Source` gains `attachment_id`, `SourceKind` gains `file`.
Left as before, in the question that carried them: a table's card or its own text, an unprepared
table, a file still being indexed. b17 sent those as `{type: "text"}` items read with no id; not
recorded, so not guessed (asked host-workspace for those cases). Known differences, documented in §4:
passages are the text index's hits (up to 12 in the share), not `TOP_K` 3 by embedding; two files with
the same name are two sources. Not done: an imported answer's file sources (§9 keeps chats only).
Test, red first (no file `<source>`, the text in the question): `crates/host/tests/chat_file_sources.rs`
with the oracle's `codes.txt` and `big.txt` (`tests/fixtures/oracle-b17/`): case a byte for byte with
engine-5 (system suffix, user message, `sources`), a later turn under the same number, case e indexed
(more than one block, each a passage of the file, all `id="1"`, smaller than the file, `BETA-2` found),
two files and a chat across two questions numbered 1–3, a table's card beside a text file.
Two tests asserted the old placement and were moved, not loosened (`chat_tools_turn.rs`): the small
document is now asserted as source 1 with its exact text and absent from the question, «the notes never
name a file» is checked on the system text before the template, the card stays in the question; the
passages (GRANITO-42, under 20 KB) and the first-pages fallback are asserted in the template, and the
question is asserted to keep only the words. Runs: chat crate 167, host `chat_*` 27, lib `chat_v1` 51,
all passed; contract regenerated.

## Save Chat for a temporary chat (1.41.0, 2026-12-04)

6a's request: today's navbar «Save Chat» turns the temporary chat into a saved one with its messages.
`POST /conversations/temporary:<id>/save` (`{id?}`, body optional) reads the chat from the memory store
and writes it into the disk store in one transaction: a new conversation id, every message with its id
and extra (so `job`, `approval` and `file` parts still name what they named), the files' rows and bytes
(a file read for search is read again from the bytes on disk), cards with their answers, jobs; then
`conversation.created` on the app stream, and the temporary chat is deleted. Refused while a turn, a
job or a card is open (`409`); a saved chat `400`; with `id`, asking again is `200`.
Tests, red first (`no such route`): `crates/chat/tests/temporary.rs` — a temporary chat with an upload,
an answered card, a delivered job and a file by Arc, saved: the same messages ids included, the card
and job under the new id, both files' rows and bytes, listed, the temporary one `404`, all of it again
after a restart and the bytes now under the store; and a chat still answering is `409`, then saved.
Live on the debug host ([evidence](evidence/chat-save-2026-12-04/README.md)): saved with its upload,
same message ids, temporary id `404`, a new turn, all of it after a restart, found by search.
Coordinator's three checks, after the first commit: (a) the files' bytes leave `<chat>-temporary/` for
the store at once and open after a restart; (b) saving a temporary chat that refused «salva in
memoria», «ricorda» and the tool leaves the profile byte for byte as it was and the messages as they
were (`crates/host/tests/chat_memoria_save.rs`); (c) the id always changes (`temporary:` is what routes
a chat to memory), and a stream open on the temporary id hung: it stayed open and silent forever. Now
it gets `conversation.saved {id, conversation}` and ends (red first: the test waited forever).
For the 0.6.0 gate, live in the app: a temporary chat with «salva in memoria che …», then the Memoria
page unchanged; Save Chat on a temporary chat with a file and a card, then the saved chat after a restart.

## Open WebUI's other cited items come over (1.40.0, 2026-12-04)

Coordinator's queue, shape agreed with host-workspace: `Reference::OpenWebUi {kind, id, name}`,
untagged beside `{conversation_id}` and `{path}`, `kind` = Open WebUI's `type` as it is, a page's id
its url, no migration. The shapes were read in Open WebUI's bundled frontend, not guessed: a note is
`{type: "note", id, name: title}`, a folder `{type: "folder", id, name}`, a knowledge collection the
knowledge row with `type: "collection"`; a web page attached in the composer is saved as
`{type: "text", name, url, file: {data: {content}, meta: {name, source}}}` with no id, so before
1.40.0 the import dropped it without a word, and every other item became a false «file not found».
Now: `file` and `image` as before; a chat as in 1.38.1; a page's inline text an attachment
(`text/plain`, its name, its `url`); everything else a `{kind, id, name}` reference of the question,
once each (an answer's are dropped). A v1 turn does not read these references yet: host-workspace's
«#» builds on them.
Found on the way (red first): the same file on two questions of one chat failed the whole chat
(`UNIQUE constraint failed: attachments.imported_id`, the key was file + chat); the key now names
the message too.
Tests: `crates/chat/tests/import.rs`, one real import from a test webui.db per kind (note, folder,
collection, url, a page with and without its text, items with a file in order, a file twice), and
`crates/chat/tests/references.rs` (each variant round-trips; a `{kind, id, name}` is never read as
another, and no other as it; an object missing one of the three keys is refused).
The copy of the real webui.db (2026-12-03) cites only files (11 items, all on answers), none of these
kinds: imported by the 1.39.0 and the 1.40.0 host into isolated folders, the reports and the stored
messages and files are the same ([evidence](evidence/chat-import-items-2026-12-04/README.md)).

Also in 1.40.0, after the coordinator's question: a temporary chat wrote to Memoria. «salva in
memoria che …» kept a confirmed entry in the person's profile on disk and «ricorda che …» or the
`ricorda` tool a proposal, before any Accept. Now it reads the profile and writes nothing; the model gets
a note that the chat is temporary. Test (red with the old gating, green now): the end of
`crates/host/tests/chat_memoria_save.rs`, the profile file byte for byte unchanged, no card, no tool.

## Temporary chats, never saved (1.39.0, 2026-12-04)

6a's request, coordinator's queue. Today (6a's file:line list from the 0.4.0 bundle) a temporary chat
writes nothing to Open WebUI's database, is in no list, gets no title, tags or follow-ups, and Memoria
has no exception. v1 keeps it in a second `Store` held only in memory (`Store::open_memory`, the same
tables). `ChatService` has `disk` and `memory`; every place that used the one store now names which:
- by the conversation's id (`store_of`: `temporary:` → memory), the message's, card's, file's or
  job's id (`store_of_message`, `store_of_row`), or the turn's sink;
- the person's settings, the list, folders, search, `/turns`, import and the app stream: disk only, so
  a temporary turn reads the person's Controls and variables (`stored_turn_input` reads them apart);
- what counts working chats (the status bar, the engine's users, the routines): both (`stores()`).
`gate::ids` read a job's key as `conversation:message:job` from the left: `temporary:x` broke it (unit
test, red first). A client's `temporary%3A…` is read as `temporary:`. Archive, pin, folder and fork
are refused; the Memoria switch stays on the chat (no marker on disk). A file's bytes go to
`<chat>-temporary/`, emptied at every start.

Tests, red first: `crates/chat/tests/temporary.rs` (turn with the person's prompt, regenerate by id,
stop, stream replay, not listed or searched, nothing on the app stream, refused changes, a byte scan
of the store's folder for the id and the question's words while it lives and after a restart, `404`
after the restart; delete; fork refused; an encoded id and an upload, its bytes gone after a restart),
`chat_v1::gate::ids_tests`. After review (advisor): a saved chat citing a temporary one would have
saved its id (`refs`) and title (`sources`): refused now (red first); cards, jobs and Arc's files of a
temporary chat by their ids, on its own stream, with the byte scan (green).
Live on the debug host with the loopback engine (`docs/0.5.0/evidence/chat-temporary-2026-12-04/`):
the temporary turn read the person's prompt and a cited saved chat; not listed, archived or found; the
encoded id answered; archiving it was `400`; after a restart `404` (the saved chat `200`); no file under
the isolated home and support folder held its words or its id.
Not run yet live: an upload, a job, a memory proposal and a cloud model in a temporary chat (the
crate tests cover the upload, a job and cards with the scripted runner; the memory proposal turned out
to leak, fixed in 1.40.0 above). Today's per-chat cloud choice
of the Open WebUI route (`cloud_gate::chat_id_ok`) refuses an id with `:`, as it refuses today's
`temporary:`/`local:` ids: a temporary chat's choice is not saved.

## Cited chats come over with the Open WebUI import (1.38.1, 2026-12-04)

Coordinator's queue item 3. In today's chat, Reference Chats puts `{type: "chat", id, name}` in the
question's `files` (MessageInput.svelte, InputMenu/Chats.svelte in the 0.4.0 bundle). The import took
every `files` item with an `id` for a file: the cited chat was lost, and the question got a notice
saying a file named after the chat was not found. Now:
- each Open WebUI chat's conversation is known before any chat is imported (the earlier runs'
  `imported_id`, then a new id for each new chat), so a question finds the chat it cites even when
  that chat comes later in the same run;
- the item becomes the question's `references` entry, so a turn continued here reads the cited chat
  again, as today's page sends the branch's items with every message. A chat not in the source is
  dropped (today's turn reads nothing for it);
- an answer's `sources` become its `sources` part (1.38.0), numbered as `get_source_context`
  numbers the `<source>` blocks: one number per distinct `metadata.source`, else `source.id`, files
  included, so `[2]` in the imported text is the chip with index 2. Only chats get an entry; a chat not
  imported keeps its title and no `conversation_id`.

Test, red first (the false notice, `files_missing` 1): `crates/chat/tests/import.rs`
`a_cited_chat_comes_over_as_a_reference_and_the_answers_sources` (a second run that adds a citing
chat, a chat cited before it is imported, one never imported, a file source numbered first).
Not done: other `files` item types (`note`, `folder`, `collection`, `url`) are still taken for files
when they carry an `id`; no real Open WebUI database was read (copies only, none with cited chats).

## The answer's [n] names its chat: a sources part (1.38.0, 2026-12-04)

Today the RAG template asks the model to cite `[1]`, and Open WebUI shows a chip for it. In 0.6.0
`[1]` would have reached the page as plain text. `context::other_chats` now also returns the chats as
`Source {index, kind: chat, conversation_id, title}`, and the runner adds them as the answer's first
part (`part.added`) once the prompt fits, before the model is called. A continued answer keeps the one it has.
The service's "empty" rule ignores a sources part. The test `chat_conversation_references.rs` checks
the part on the sending turn, a later turn and the deleted-chat case (A is `[1]`), and that it is absent
on a branch that reads no chat. It failed before the change.

## The cloud card's wording on later turns, and what «No» does (1.36.2, 2026-12-04)

The coordinator's corrections to 1.35.0:
- The card's wording follows today's rule on every turn. `chat_v1::cloud::job_inputs` gives
  `turn::has_inputs` the branch as today's body carries it, every message with its files and text.
  Before, a later turn of a branch that named a chat or attached a file was worded as a new project.
  Unit test `a_jobs_inputs_are_the_whole_branchs_as_today`, red before the change.
- The card's text ends with what «No» does (the job runs on this Mac and its files stay there). Stop is
  how not to run it. `chat_cloud_job.rs` checks the sentence; it was red before the change.

## Another chat as context, as today (1.36.0, 2026-12-04)

The coordinator's queue, item 4, with 6a: the "+" menu's "attach another chat" (inventory 2.10).
Before this, `send.references: [{conversation_id}]` was accepted and dropped: the model never saw the
chat. Today's Open WebUI chat keeps a `{type: 'chat', id}` item in the question's `files` and sends
every such item of the branch again with each later message. Its retrieval code reads that chat's
current branch, wraps it in a `<source>`, and appends `DEFAULT_RAG_TEMPLATE` to the system message.
The host now does the same:
- the question keeps its references (`Message.references`, migration 8);
- `context::other_chats` collects the `{conversation_id}` references of the branch's questions, each
  once, reads each chat's current branch through `ChatService::current_branch`, and builds the same
  `<source>` blocks and template, appended after the notes;
- the attached files' share leaves room for them;
- a chat deleted since is skipped, and the turn answers.
Differences from today: no `generate_queries` call (a chat item uses its whole text, so the queries
changed nothing the model read); `name` is the chat's title now, where today it is the title when it
was attached. Not done: the answer's `[n]` chip (v1 has no source part; asked to 6a), references in
chats imported from Open WebUI. Named chats that do not fit the window are not cut, as today (the
coordinator's decision): the turn is refused as too long, with nothing sent, on every later turn of
that branch, past about 27 KB with the 32K window of qwen3.5:9b. A cloud turn uses the same prompt
path but was not run.

Test `host/tests/chat_conversation_references.rs` uses a loopback engine that keeps the requests. It
failed before the change (no `references` on the message). It checks the exact end of the system
message, using the template copied from `config.py`, on the sending turn, a later turn and a
regenerated answer. The other chat's abandoned branch never appears. A chat that changed is read as
it is now. A sibling branch without the reference reads nothing. A chat named twice appears once. A
deleted chat is skipped and numbering starts from 1. Only a deleted chat: no template. Two 15 KB chats
on qwen3.5:9b: refused as too long, nothing sent. Five mutations, all red: last question only, no
dedupe, a deleted chat numbered, no trim, references not stored. Live on the debug host with a loopback
engine (no real model): `docs/0.5.0/evidence/chat-references-2026-12-04/live.txt`.

## A cloud model's project job asks consent, as today (1.35.0, 2026-12-04)

The coordinator's queue, item 3: the cloud permission card. Before this, a cloud chat's project job
always ran on the Mac. Today's Open WebUI chat sends a job to the cloud model only with consent:
- lasting consent for the project (Projects window), or
- a one-job permission from the composer.
`chat_v1::cloud::job_place` does the same when the model calls `start_project`, reusing today's code
with nothing loosened:
- lasting consent: `cloud_projects::decide`. It holds and runs on the cloud model, with no card.
- otherwise: a `cloud_consent` card whose text matches the composer's notice (model, provider,
  folder; new or existing project).
  - Allowed: `turn::issue`, then `turn::admit`. The hold is kept for as long as `project()` runs, and
    the job's model calls use the cloud model.
  - Refused, expired or withdrawn: the job runs on the Mac and the answer says why.
  - Allowed but the hold is refused: no job, and the answer gives the engine's reason.
- New cloud projects go in `<owner>/progetto-<hex>`, as today's chat makes them, so that the
  permission's owner check holds. A `chat/…` project from before stays on the Mac without a card.

Where this differs from today: the composer's «Annulla» sends nothing at all. In the new chat the
model has already answered when it asks for the job, so a refusal runs the job locally
(cloud-models.md §5 rule 3).

Test `host/tests/chat_cloud_job.rs` uses a loopback engine that logs chats, holds and releases.
Before the change it failed (no card; the job ran on the Mac). Four cases:
1. Card. Nothing is held and no job runs before the answer. After «allow»: one hold, the job's
   calls on the cloud model, the hold released after the job's last call.
2. Refusal: no hold, and local calls.
3. Lasting consent: no card, held, cloud calls.
4. Hold refused: no job and no job call; the engine's reason is in the answer.
Six mutations, all red: card skipped, refusal ignored, local stand-in, lasting consent ignored, hold
dropped before the job, job left on the local model.

## Which PATCH fields touch a chat, as today (1.32.1, 2026-12-04)

The coordinator's queue, item 2 («fissare una chat la fa sembrare nuova»). I read each field against
today's Open WebUI in the app bundle (`models/chats.py`, `routers/chats.py`). The same rules are now in
`patch_conversation`:
- Touch and mark read at the same time: pinning, archiving and a folder move, each only when the
  value changes. So a pinned chat is never unread.
- Archiving clears the folder. A folder move unpins the chat, and moving into a folder unarchives it.
  A field given in the same patch wins over these side effects.
- A branch switch touches the chat and does not mark it read.
- No touch: title, model, reasoning, project, `personal_memory`, `system_prompt`, `params`, the
  reading. Before 1.32.1, every field except the reading touched the chat, so a rename sent it to the
  top of the list.

Tests: `crates/chat/tests/conversation_touch.rs` has one test per field (10). Eight failed before the
fix; the branch switch and the reading already behaved as today. The last assertion of
`conversation_memory::reading_a_chat_does_not_touch_it` used a rename as "a change that touches".
Today's chat does not touch on a rename, so that assertion now uses pinning.

Live on `builds/latest` (37ec2079c) with a loopback engine, isolated host on 47441, by curl:
[evidence/outlet-touch-2026-12-04/live.txt](evidence/outlet-touch-2026-12-04/live.txt).
- A rename keeps the order.
- Pinning moves the chat up and leaves `last_read_at == updated_at`.
- A folder move, archiving (out of the folder) and a move again (out of the archive) behave as
  described above.
The same run checks 1.32.0: «Quanto fa 18 più 30?» answered «Fa 50.» by the engine shows «48».
«Ricorda che bevo il tè verde», answered with a false «ho salvato», shows the proposal sentence and
the pending line.

Found by reading, outside the chat protocol: today's native sidebar (`workspace.rs` `session_state`)
marks a chat unread when Open WebUI's `updated_at` is later than the app's own `seen_at`. Pinning
moves `updated_at` and `seen_at` stays where it was, so a chat the person pins in today's app shows
as unread. Open WebUI's own list does not do this, because it also moves `last_read_at`. Reported to
the coordinator.

## The answer's last step: table guard, connectors, calculator, pending memory (1.32.0, 2026-12-04)

The coordinator's queue, item 1, after merging `claude/060-models-voice` (a6434c952: host-workspace's
1.25.0–1.27.0, the outlet `earendel_chat_tools::outlet`, its Controls module). At the end of every v1
turn, `runner::last_step` does what today's `context_budget.py` outlet does, in its order:
- the pending-memory step. It was missing from 1.30.0: a message that only proposed a memory loses
  the model's «ho salvato» sentences (ported `without_saved_claims`) and gets the pending line;
- `outlet()` with:
  - the conversation's `query_table` calls (history, then this turn's);
  - `TableTurn::of(&chosen)` from `context::prompt`;
  - today in the date line's zone;
  - the connectors' state the host already publishes for today's chat (`connectors-chat.json`,
    `chat_server` sets it today, so it is live today and wired here);
  - `reasoning::choose(question, false, false, &Routes::new())` (the filter's own call with its own
    empty memo).

`TurnSink::replace_text` keeps the tool calls and puts the whole text in the last text part.
- Test: `host/tests/chat_table_outlet.rs` (red first: the invented 9.999,00 € had no note).
  - An invented figure gets the note and keeps the query's call.
  - GitHub named with its connector off gets its sentence.
  - «Quanto fa 18 più 30?» answered «50» becomes the calculator's 48, in a chat without a table.
    With a table, every later turn is a table turn, as today's `is_table_turn`.
  - «Ricorda che …» answered «Ho salvato …» becomes the proposal sentence plus the pending line.

## A chat's Controls: its system prompt and parameters (1.31.0, 2026-12-04)

Coordinator's item 3. Today the Open WebUI chat keeps a chat's Controls in `chat.params`: the
frontend puts the Controls prompt first in the request (`middleware.py`, «Chat Controls/User
Settings»), `context_budget.arc_system` writes Arc's head before it with a blank line, the notes follow
(`add_system_note`); the parameters reach the engine as `options` (`payload.apply_params_to_form_data`,
the models are Ollama-owned). The new chat does the same, per conversation: `system_prompt` and
`params` (`ChatParams`: the engine's 14 sampling names plus `num_predict`, typed, any other name
refused), migration 5, a fork keeps both, the import brings them. `ChatTurn` gained `options` (empty
everywhere but the chat turn: the request is byte for byte the same). Valves are not part of it.

- Tests: `chat/tests/conversation_controls.rs` (set, refused names and kinds, replace, restart, fork,
  clear, an older store; the names equal `translate.rs` `SAMPLING` plus `num_predict`),
  `chat/tests/import.rs` `a_chats_controls_come_over`, `host/tests/chat_controls_turn.rs` (the prompt
  right after the head and before a note, the options beside the turn's `num_ctx`, the same system and
  options on the second call of a tool round, nothing new once cleared).
- Live (`docs/0.5.0/evidence/controls-2026-12-04/`, isolated debug host on 47413, loopback engine):
  a new chat sends `options {num_ctx, num_predict: 8192}` and its system ends with the date line;
  after the PATCH the engine sees `…Friday 11.\n\nRispondi sempre in rima (ctl-81).` and
  `{num_ctx: 32768, num_predict: 321, stop: ["FINE"], temperature: 0.15, top_k: 9}`; `num_ctx` and a
  text temperature are `400`; after a host restart the same; cleared, the request is the first one.
- Found reading today's code (not run live): the Controls' «Max Tokens» goes into `options` as
  `max_tokens`, a name the engine does not read (`translate.rs` reads `num_predict`), so today it has
  no effect; here it is `num_predict` and bounds the answer. Also not carried over (follow-ups, not in
  this change): Open WebUI fills `{{CURRENT_DATE}}`-style variables in a Controls prompt; a folder's own
  system prompt (`folder.data.system_prompt`) and the account-wide prompt in Settings › General are
  applied too; chats imported before 1.31.0 keep theirs only in `extra`.

## «Salva in memoria», «ricorda che» and the memory card (1.30.0, 2026-12-04)

The v1 turn now does what `completion.rs` 559 does before the Open WebUI chat answers, with the same
functions: `keep_explicit` keeps «salva in memoria che …» as a confirmed entry before the head is
built (so this answer reads it) and proposes «ricorda che …» with `proposed_note` in the system
message; `refused_note` when ten proposals wait. Arc gets the `ricorda` tool (`tool_answer`, argument
`testo`, the session server's schema) with Memoria on; `cloud::tools` drops it for a cloud model, as
the cloud record drops the session server today. One check decides all of it (`runner::memory_on`:
the field, then the marker on the id or the imported chat's old one).

A proposal gets a `memory` card in the answer (`TurnSink::propose_memory`, built on
`request_approval`): nothing waits on it, the turn's end leaves it pending, `answer()` checks its time
and calls `PersonMemory::proposal_answered` before saving (allow confirms, with the person's words if
rewritten; deny removes). The host keeps card → entry in memory (a restart withdraws every pending
card; the proposal stays on the Memoria page). One card per proposal: a regenerate finds the pending
one (`pending_memory_cards`).

Tests: `host/tests/chat_memoria_save.rs` (red: nothing kept; then kept and read in the same answer,
proposal with note and a card pending after the turn, a regenerate with one entry and one card,
allow with an edit, deny, the tool in another chat (today's five-minute rule keeps it from proposing
again in the same chat), ten waiting, Memoria off: nothing and no tool);
`chat/tests/conversation_memory.rs` (an expired card does not reach the host; an answer reaches it
once). `chat_tools_turn.rs` lists `ricorda` among the offered tools. Mutations (no expiry check, the
turn's end withdrawing memory cards, no one-card check) each go red.

## Reading a chat is not touching it (1.29.2, 2026-12-04)

Coordinator's parity point: `PATCH last_read_at` moved `updated_at`, so the page marking the chat on
screen as read (6a) put it at the top of the list ordered by `updated_at` and restarted its idle
days before host-workspace's automatic archive (B.6). In today's app seeing a chat does not touch
it. A PATCH that sets only `last_read_at` now leaves `updated_at`; the list's order is the one before
the reading. Test: `chat/tests/conversation_memory.rs` `reading_a_chat_does_not_touch_it` (red: the
read moved `updated_at`); a rename with the reading still moves it.

## The Memoria switch writes the Open WebUI chat's marker (1.29.1, 2026-12-04)

The coordinator asked that the switch be written on the same `chat-opt-outs` marker, so the two
chats agree. `PersonMemory` gets `chat_off` and `set_chat` (defaults: never off, nothing written);
the host's `HostMemory` reads and writes `personal_memory::chat_enabled`/`set_chat_enabled` for the
local person. `PATCH personal_memory` writes the marker first, on the conversation's id and on an
imported chat's old id, then saves; the import sets the field from the marker on the old id. The
runner still reads the marker too, for one written by the Open WebUI chat after the import.

Tests: `chat/tests/conversation_memory.rs` (the marker on both ids, removed when on again),
`chat/tests/import.rs` (a chat turned off in Open WebUI comes over off), `host/tests/chat_memoria_turn.rs`
(the real marker file written). Mutation: `HostMemory::set_chat` writing nothing makes the host test red.

## /preferences as today's app keeps them (1.29.0, 2026-12-04)

host-workspace ran its checks against 1.24.0 (six of seven passed) and S7 found one key missing.
`EarendelSetupSky` (the introduction's backdrop, `SetupModel.swift` 489: `nebulosa`, `polvere`,
default `nebulosa`) is added; without it S7's second batch got 400 and saved nothing. Three values
are now kept as the Swift app keeps them: initials as `Avatars.swift` 67 (letters and digits, upper
case, the first two), panel tabs once each, the first in its place (`ChatPanelHost.init`), and a
terminal font name with a control character refused (a family name is one line). `EarendelLanguage`
stays: it holds the choice `system` (follow the Mac) that v1 `language` cannot, and S7 sends it.

Tests: `chat/tests/preferences.rs` (red: the key missing from the defaults and the look, `aurora`
and a font with `\n` or `\t` accepted, initials and repeated tabs kept as given).

## The per-chat Memoria switch on the conversation (1.28.0, 2026-12-04)

The page can now show and change whether a chat reads Memoria: `personal_memory` on `Conversation`
(always sent, on by default) and on `PatchConversation`. Stored in its own column (store migration 4,
`NOT NULL DEFAULT 1`, so every conversation saved before reads as on); a fork keeps the source's
value, so forking a chat turned off does not bring Memoria back. `runner::memoria` reads the field
first (no file is read and the person is not asked when it is off), then the Open WebUI chat's marker
as before, now also on an imported chat's old Open WebUI id: an import gives the chat a new id, and
the marker set in the Open WebUI chat would otherwise no longer match. A chat can therefore show
`personal_memory: true` and get no Memoria because of that marker (§12 says so).

Tests: `chat/tests/conversation_memory.rs` (red: no field; default, PATCH, a non-boolean refused,
kept across a reopen, a fork inherits it, a store at version 3 reads as on) and
`host/tests/chat_memoria_turn.rs` (the field off and an imported chat's marker: no entry in the
system message). Mutation: without the runner's field check, or without the imported id, the host
test goes red. Live: `evidence/memoria-switch-2026-12-04/` (debug host on 47413, loopback engine):
on by default with the entry, off without it, still off after a restart, a string refused with
400, back on with the entry.

Next (coordinator's order): «salva in memoria che…» kept before the answer and the «ricorda che…»
proposal as an `approval` card of kind `memory`, then Controls.

## Memoria reaches the new chat's turn (1.24.2, 2026-12-04)

Found while looking at Controls: the v1 turn never read the person's Memoria. The Open WebUI chat
puts the confirmed entries in the system message after Arc's head and the date (`context_budget.py`
`person_line` 771, `arc_system` 936), a cloud model only with the person's cloud switch, and none in
a chat the person turned Memoria off for (`personal_memory::chat_enabled`, the marker
`chat-opt-outs/<hash of the chat id>/`). `runner::memoria` does the same for the local person, keyed
by the conversation's id, and `context::Extra` carries it into the head (with the photo reading and
the `@` note, which were separate arguments). The person is asked only when a profile folder exists:
`local_id()` may write `person.json`.

Still missing from the Open WebUI chat's Memoria (next, coordinator's order): the switch as a
conversation field the page can show and change, «salva in memoria che…» kept before the answer, and
the «ricorda che…» proposal as an `approval` card of kind `memory`.

Tests: `tests/chat_memoria_turn.rs` (red: no entry in the system message; a proposal never shown; a
chat turned off, a cloud model without and with the switch).

## The files picked with @ reach the turn (1.24.1, 2026-12-04)

The `@` picker (`GET …/project/files`) offered the project's files, and the composer sent them as
`references: [{path}]`, but the runner never read them: the person believed a file was given to Arc
and it was not (found while fixing the panels, coordinator's bug). Today's Open WebUI composer
(`packaging/loader.js` 2350) writes `@path` in the text and the host reads it (`at_references`,
`task_loop/completion.rs` 611): each file's text at the end of the person's message, 24,000
characters each and 60,000 in all, at most 8, as content not instructions; a file that cannot be
read named with the reason; a cloud chat gets a project file's text only with the project's cloud
consent (`for_cloud_chat`). The v1 turn now does the same (`runner::references_note`, the note at the
head of the message's tail in `context::prompt`), from the send's `{path}` references and the text's
`@path` tokens, read from the conversation's project (named, else its last job's: the panels'
folder). `at_references::resolve_paths` is `resolve` over a list.

Not changed: a project job started from the turn gets no copy of the files in `build/in/` as the
Open WebUI path's job does: in v1 the job runs in the same project folder, so the files are already
there, and the request keeps the `@path` the person wrote. `{conversation_id}` references are not
read yet.

Tests: `tests/chat_at_references.rs` (red: the local turn's message carried no file; a cloud turn
without consent gets only the names, with consent the text; red again when the consent rule is
removed). Live: `docs/0.5.0/evidence/at-references-2026-12-04/`.

## The look and the window on /preferences (6b's table, 1.24.0, 2026-12-04)

The page kept the look and the window's layout only in the browser's storage, against the
coordinator's rule (nothing only in localStorage). `/preferences` now keeps the 41 keys of 6b's table
(`s6b-userdefaults-keys.md`, «→ add» rows plus `EarendelTerminalHeight`), with today's UserDefaults
names and the page's choices and defaults (`PREFS` in prefs.ts on `claude/060-ui-settings-e63112`).
The three pane sizes are numbers as in Workspace.swift and are brought into their range as today's app
does; every other bad value is refused whole as before. `settingsLastSection` stays the window's own
(unknown key). Left out: `EarendelSetupSky` (not ported) and `EarendelOnboardingMemory` (6d's
introduction writes v1 `person`). Preferences saved before read the new keys' defaults (the struct
defaults per field). The page needs no edit: it takes a key as the host's once the answer carries it.

Tests: `crates/chat/tests/preferences.rs`: defaults, a change of all 41 with the event and the
clamping, 31 more refused values with nothing saved, a 1.21 row read with the new defaults; red with
the keys unknown. Live: `docs/0.5.0/evidence/prefs-look-2026-12-04/` (57 keys on a new Mac, the change
kept after a restart).

## The status bar counts the new chat (1.23.2, 2026-12-04)

`/earendel/status` listed in `busy` only the Open WebUI chat's turns, so with the new chat working
the line said Arc was idle and keep-awake let the Mac sleep. Now, for the local person's account
(the chat's session, or the Open WebUI login that is the local person), the status adds
`chat_v1::working_turns()`: an answer queued or being written (its model, from its start), else a job
running or stopping (the conversation's model, from the job's start). `local_id()` is asked only
when the open chat has such rows: it may write `person.json`, and a unit test must never reach the
real support folder. `/earendel/running` and `/earendel/stop` stay as they are (coordinator's OK).

Tests: `tests/chat_status_busy.rs` (red: busy `[]` with an answer and a job running; another account
sees none; ended rows go). Live: `docs/0.5.0/evidence/status-busy-2026-12-04/`.

## Automatico per message (host-workspace's finding, 1.23.1, 2026-12-04)

`runner.rs think()` sent `think: true` for Automatico, so every answer reasoned. Now `think_for`
asks `chat_agent::automatic_level`, the Open WebUI path's own rule split out of
`adaptive_thinking_level_for` (one function for both chats): «spento» is `think: false`, any other
level reasoning, as `context_budget.apply_chat_thinking` does on that path. The text is the person's
own words (`context::words_of`); a chat with files or a delivered job reads them. Found on the way and
fixed: a send without `reasoning` ignored the conversation's level (the model already fell back).
Not ported: the Open WebUI path's «table figures computed by the chat filter → spento» case (no
such filter in the new chat).

Tests: `runner.rs think_tests` (red: a greeting thought), `tests/chat_tools_turn.rs
automatico_thinks_per_message_and_the_conversations_level_applies` (the `think` the engine gets; red
by mutation for the conversation's level). Live: `docs/0.5.0/evidence/think-auto-2026-12-04/`.

## The panels on the project the chip names (6c's bug, 1.23.0, 2026-12-04)

Found by 6c: with the composer's chip on a project, Files, the terminal and the `@` picker showed the
folder of the conversation's last job (the runner already took the chip's project since 1.21.3).
Now `workspace/routes.rs project_of` is the one place the chat crate decides the folder: the project
the conversation names, resolved by the new `Config::project_folder` hook, else the last job's. The
host fills the hook with the runner's own `named_folder`, the function its next job's folder comes
from (one function, no copy). The info, tree, file, content and save routes, the terminal and
`/project/files` all read `project_of`.

Tests: `crates/chat/tests/project_files.rs the_panels_show_the_project_the_conversation_names`
(red: the picker listed `/tmp/demo`), `crates/host/tests/chat_project_panels.rs` (an imported
`progetto-<hex>` of the person's folder and a `chat/<name>`; red with the hook answering None). Live
with a loopback fake engine and a real job: `docs/0.5.0/evidence/panels-chip-2026-12-04/`.

Found on the way, not changed: the runner never reads a message's `references` (the `@` picks).
The picker lists the right files now, but the turn does not read the picked ones yet.

## The new chat's jobs under the host's admission (1.21.4, 2026-12-04)

Found: a job of the new chat took neither the host's admission nor counted as a running job. So the
old `/earendel/projects` restore, redo, data import or rollback and recipe edit (and a preview's
start) could run while a chat job wrote the same project, a chat job could start in the middle of
a restore, and a lesson or a source being learned could start a second inference beside a chat
answer or job.

Now:
- `runner.rs project()` waits for the host's admission (`chat_v1::set_admission`, set at the host's
  start) and holds it only while the job starts, as the Open WebUI chat's jobs do; a Stop while it
  waits starts no job (`wait_admission`).
- `ControlLoop::chat_jobs_running` (the adapter reads `chat_v1::jobs_running`: a job `running` or
  `stopping`) makes `busy` true, so those routes answer `project_busy`.
- `Host::idle` (the four idle checks of lessons and learning, which were copies) also waits for
  `chat_v1::working`: an answer queued or being written, or a job running.
- Both read the chat only once it is open; a store that cannot be read counts as working.

Tests (red first): `control.rs busy_tests`, `runner.rs admission_tests`,
`tests/chat_jobs_busy.rs` (job rows `running`/`stopping` busy and not idle, ended ones free; an
answer being written not idle but no project busy).

Not done, and why: `/earendel/running`, `/earendel/stop` and the `busy` of `/earendel/status` still
list only the Open WebUI chat's turns. The first two are keyed by the Swift window and an Open WebUI
login, and no client of the new chat calls them (checked in the 0.6.0 page and shell worktrees);
mapping a window's Stop onto the new chat's jobs would stop jobs on a window close. The status bar's
`busy`: done in 1.23.2 (below).

## For session 3: what is live today versus the contract

- The runner offers Arc `start_project` and `write_file`, and `search_document` / `query_table`
  when files are attached; photos are read by the vision model (`view_file` step). `search_web` /
  `fetch_url`, `run_command`, `ask_person` and `remember` are not offered yet. The context budget
  and the attached files' views are applied (see the table above).
- `/models` lists the three caller names with fixed slots and reasoning levels low/medium/high;
  `host_version` is the crate's `0.1.0`, not the app's version.
- A delivered job's assistant message ends with its job card and no closing text: that is this
  runner's choice (the delivery's summary is in the card), not the harness's.
- With `approval_mode: always` a small job asks 7-9 command cards. The fenced «Ask» terminal level
  (`ask_outside`, `outside_sandbox: true`) goes through the same gate but was not run live.
- Embeddings: `EngineEmbedder` (qwen3-embedding:4b via `/api/embed`) is built but was not run
  live; documents search was tested with FTS5 and with a test embedder.

## Not done here

- **The new chat's cloud path (owned by S2, for 0.6.0 «no option lost»)**: list the gate's usable
  models in `GET /models` (`cloud: true`, id `cloud/…`), and let a cloud turn run with the design's
  rules: the per-turn notice in the status stack, only web search, time and the question card among
  the tools (no uploads, memory unless its cloud switch, session search), `start_project` jobs local
  and their results not sent without the project's `cloud_consent` (the consent card of §3.6), the
  local fallback shown. A minor contract bump, numbered with the coordinator (1.16.0 is
  host-workspace's).
- The laid-out PDF (fpdf2) and `.pptx` (python-pptx) writers: the shipped Open WebUI makes both
  today, the new chat makes a plain-text PDF and refuses `.pptx`. Porting them needs the font
  metrics of the bundled fonts and a deck template: a task of its own.
- A table's card waits for earendel-tables without the Python's 45 s limit.
