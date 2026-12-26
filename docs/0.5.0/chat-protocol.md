# Earendel chat protocol, version 1

Status: **1.67.0**, 2026-12-22. The contract between the Rust host and every chat client (the 0.5.0 web
chat, the Tauri shell, `curl`, tests). The host is the single source of truth: a client keeps no state
the host cannot give back. TypeScript types are generated from the Rust types and committed under
[`contract/chat/v1/`](../../contract/chat/v1/); where this text and the generated types disagree, the
types are right and this text is a bug.

Implementation: crate `earendel-chat` ([`host/crates/chat`](../../host/crates/chat/)), mounted by
`earendel-host` on its loopback port (47321).

## 0. Changing this contract

- A change that only adds (a new optional field, a new event type, a new route, a new enum value a
  client may ignore) bumps the minor version (`1.1.0`) and is noted in §12.
- Anything else (removing or renaming a field, an event or a route, changing a meaning) bumps the
  major version and the path prefix (`/earendel/chat/v2`). v1 is then served beside it until the
  clients have moved.
- Clients must ignore unknown fields and unknown event types, and must treat an unknown `status` or
  `kind` value as "other" rather than fail.
- `GET /system` and the stream's `hello` event carry `protocol` (`"1.67.0"`).

## 1. Transport

**HTTP/1.1 on loopback, JSON bodies (UTF-8), and Server-Sent Events for the stream.**

Why SSE and not WebSocket:
- The stream is one direction only: the host tells clients what happened. Everything a client asks
  for is a command, and commands are plain HTTP requests with an id, so a retry is safe and every
  command gets its own status code. A WebSocket would make the client invent request/response pairing
  and retries on top of one socket.
- The host's HTTP server is hand-rolled on tokio (no hyper, axum or WebSocket crate in the lock).
  SSE is `Content-Type: text/event-stream` and lines on the same socket: no new dependency, no
  framing or masking code, no upgrade path through the existing proxy logic.
- Resume is built in (`id:` lines and `Last-Event-ID`), works with `curl -N`, and Tauri's web view
  and every browser read it with `fetch` streaming.

Base path: **`/earendel/chat/v1`**. All paths below are relative to it.

Every request and response body is JSON except attachment bytes and the stream. Times are integers,
milliseconds since the Unix epoch (`*_at`), or durations in milliseconds (`*_ms`). Ids are strings of
1 to 64 characters from `[A-Za-z0-9_-]`; a client may choose ids it creates (§4.1).

## 2. Authentication

One person uses Earendel on one Mac. The host makes a random 256-bit session token at its first start
and keeps it in `~/Library/Application Support/Earendel/chat/session-token` (mode 0600). The shell
(the only process that starts the web view) reads it and gives it to the page; a person typing
`curl` reads the same file. There is no sign-in page, no password and no account in the chat.

Every request carries it in one of two ways:
- `Authorization: Bearer <token>` (all routes; this is how the web chat calls, including the stream
  read with `fetch`);
- the cookie `earendel_chat=<token>` (`HttpOnly`, `SameSite=Strict`, path `/earendel/`, so that it
  also reaches the host's other routes, §2.2), which
  `POST /session` sets when called with the bearer header, and which opening a ticket's address sets
  in a browser (§2.1). It lets an `EventSource`, `<img>`, `<video>` and download links, which cannot
  set headers, reach the chat. The cookie is honoured only when the request's `Host` is one of the
  chat's own host names (`127.0.0.1:<port>`, `localhost:<port>`; a request without `Host` is not a
  browser's): a page of another site whose name points at 127.0.0.1 (DNS rebinding) gets `403`.

The token never appears in a URL. A wrong or missing token is `401 {"error": {"code": "unauthorized"}}`.
`POST /session/rotate` makes a new token (old one refused at once); the shell calls it only on the
person's request.

Requests whose `Origin` header is present and is not `http://127.0.0.1:<port>`, `http://localhost:<port>`
(the port the host listens on: 47321, or another for an isolated host, `EARENDEL_TEST_TASK_LOOP_PORT`)
or the shell's own origin (`tauri://localhost`) are refused `403` (a web page in a browser must not
drive the chat).

Those allowed origins get CORS: a preflight `OPTIONS` is answered `204` without a token (methods
`GET, POST, PATCH, DELETE`; headers `Authorization, Content-Type, Last-Event-ID, Range, X-Name,
X-Conversation-Id, X-Client-Request-Id`), and every answer to them carries
`Access-Control-Allow-Origin: <origin>` and exposes `Content-Disposition, Content-Range,
Content-Length`. A preflight from any other origin, or with none, is `403`. The shell's web view
therefore calls with the bearer header (the cookie is `SameSite=Strict` and is not sent cross-origin).

### 2.1 The chat's page and the ticket

The host serves the built web chat at **`/earendel/chat/`** (outside the API's base), from the
folder the app ships it in (`EARENDEL_CHAT_UI_DIR` for a development build). No token is needed for
its files, which are the app's own code: `index.html` for `/earendel/chat/` and for every path of the
app's own routes without a file extension (`/earendel/chat/c/<id>`), `Cache-Control: no-cache`;
files under `assets/` `public, max-age=31536000, immutable` (their names carry the build's hash);
every file `X-Content-Type-Options: nosniff` and `Content-Security-Policy: frame-ancestors 'none'`.
A path leaving the folder is `400`, a missing file with an extension `404`, a host without a built
page `404`. `/earendel/chat` redirects `308` to `/earendel/chat/`. The client's build uses the base
`/earendel/chat/`.

Loading the page never hands out the session: anything on the Mac can connect to loopback and send
any header (another macOS account included), while only the person's processes can read the token
file. So the cookie comes from a **ticket**:

- `POST /session/ticket` with the bearer header (the cookie alone is refused `401`) →
  `200 {"ticket", "path", "expires_in_ms"}`. The ticket is 256 random bits, works **once**, for
  60 seconds.
- Opening `path` (`GET /session/open?ticket=<t>[&to=<page path>]`, no token) under one of the chat's
  host names sets the cookie and redirects `303` to `to` when it is a path of the page
  (`/earendel/chat/…`), else to `/earendel/chat/`. A used, expired or unknown ticket is `401`;
  another host name is `403` and sets nothing.

The shell asks for a ticket and loads `http://127.0.0.1:<port><path>` in its web view; then the
page, the API, previews, media `Range` requests and downloads all share one origin and the cookie.
A person with a browser does the same with `curl -X POST -H "Authorization: Bearer $(cat <token
file>)" http://127.0.0.1:47321/earendel/chat/v1/session/ticket` and opens the address.

Cookies ignore ports: the cookie also reaches other servers on 127.0.0.1 (a project's preview) and
a page there could send it. The `Origin` check refuses such a page's requests that carry an
`Origin` (every `fetch` across ports, every non-GET); this is why every route that changes anything
is a non-GET one (the ticket's address excepted: it needs the one-time ticket, not the cookie).

### 2.2 The chat's session is the host's identity

Earendel has one person per Mac and the chat's session is how that person is recognised everywhere:
the host's other routes under `/earendel/` (memory, lessons, routines, artifacts, agents and sessions,
projects and their review, models, machine, catalog, cloud, connectors, clients, capabilities,
reasoning, verification) take a request that carries the session by §2's rules (the bearer; or the
cookie under the chat's host names, with an allowed `Origin` when there is one) as **the local
person**, with no other login, and answer it as they answer the native app today. There is no
second copy of those routes under `/earendel/chat/v1`: their paths and answers stay theirs, and
their own documentation says them.

- The local person's id is decided once and kept in `<support>/chat/person.json`: the id of Open
  WebUI's admin when this Mac has Open WebUI's data (its memory profile, routines, projects folder and
  cloud keys stay the same person's), else `local`. The local person is the admin.
- A request without the chat's session is answered as before: the native app with its Open WebUI
  login, while the 0.5.x releases ship Open WebUI; a web page without the session is refused.
- A bearer that is not the chat's token is tried as an Open WebUI login, as today; a request whose
  only credential is a wrong cookie is refused.
- The shell's web view (`tauri://localhost`) calls these routes across origins with the chat's
  bearer, as it calls the chat: the bearer is the person whatever `Sec-Fetch-Site` says (a browser
  never sends it on its own), while the cookie counts only from the chat's own page or with no
  `Sec-Fetch-Site`, `same-origin` or `none`. An allowed origin gets its preflight (`204`, methods
  GET/POST/PUT/PATCH/DELETE, headers `Authorization`, `Content-Type`, `Last-Event-ID` and the
  page's `X-Earendel-Window`, `-Chat`, `-Project`, `-Thinking`, `-Stop-Response`; never
  `X-Earendel-Shell-Confirm`, which only the shell itself sends, with no origin) and
  `Access-Control-Allow-Origin` on every reply. Another origin gets neither.

## 3. Resources

The shapes below are summaries; the generated types are exact.

### 3.1 Conversation

```
Conversation {
  id, title, created_at,
  updated_at,                  // the last change that touches the chat, as today's Open WebUI chat
                               // (§12 1.32.1): a turn, a branch switch, pinning, archiving, a folder
                               // move; never a rename, the model, the reasoning, the project, Memoria,
                               // the Controls or the reading. The list's order, the unread mark
                               // (updated_at > last_read_at) and the automatic archive's idle days
  pinned: bool, archived: bool, folder_id?: string,
  project?: string,            // the project this chat works on: an id as `/earendel/projects/choices`
                               // lists it (`progetto-<hex>`, `chat/<name>`) or a routine's `<owner>/<id>`;
                               // the next project job runs there (before the last job's folder)
  model?: string,              // the chosen model id (§3.8); absent = Arc chooses
  reasoning?: string,          // the chosen reasoning level id; absent = automatic
  current_message_id?: string, // the leaf of the branch the person sees
  last_read_at?: int,
  personal_memory: bool,       // Memoria in this chat's answers; on by default, a fork keeps the
                               // source's value. Kept in agreement with the Open WebUI chat's per-chat
                               // marker: a PATCH writes or removes it (on the imported chat's old id
                               // too), an import reads it (§12 1.28.0, 1.29.1)
  system_prompt?: string,      // the person's own prompt for this chat (Controls), right after Arc's
                               // head in every answer of it; absent = none
  params: ChatParams,          // the person's model parameters for this chat (Controls); {} = none
  variables: { [key]: any },   // this chat's values for its prompt's {{chat.variables.…}} (the form
                               // above the composer), as given; {} = none (1.34.0)
  imported_from?: { source: "open-webui", id: string, imported_at: int },
  seq: int                     // the last event seq of this conversation (§5)
}

ChatParams {                   // every field optional; the engine's own names (§12 1.31.0)
  temperature, top_p, min_p, typical_p, repeat_penalty, presence_penalty, frequency_penalty,
  mirostat_tau, mirostat_eta: number,
  top_k, repeat_last_n, seed, mirostat, num_predict: int,   // num_predict = «Max Tokens»
  stop: string[]
}
```

### 3.2 Message tree

A conversation is a tree: every message has `parent_id` (none for the first). Editing a question or
regenerating an answer adds a sibling; nothing is overwritten. `current_message_id` names the visible
branch's leaf; the visible branch is that message and its ancestors.

```
Message {
  id, conversation_id, parent_id?, role: "user" | "assistant",
  status: MessageStatus, created_at, updated_at,
  model?: string,             // for assistant messages: the model that answered
  parts: Part[],
  attachments: AttachmentRef[],
  references?: Reference[],   // what a question named with send or edit (1.36.0; §4, left out when none)
  skills?: string[],          // Open WebUI skills named with «$» on send or edit (1.37.0; left out when none)
  usage?: Usage, error?: string,
  client_message_id?: string  // the id the client sent with the command that made it
  feedback?: { rating: "good" | "bad", note?: string, at }  // an answer's rating (1.14.0)
  reasoning?: { chosen: string | null, used: string }     // an answer's reasoning (1.52.0)
}
MessageStatus = "queued" | "running" | "complete" | "stopped" | "failed" | "empty"
```

- `queued`: accepted, waiting for an earlier turn of this conversation (never refused as busy).
- `running`: Arc is working on it (the assistant message of the current turn).
- `complete`, `stopped`, `failed` (with `error`), `empty` (the model closed with no answer; `error`
  says how many tools ran): final.

A failed answer's `error` is `Kind: code` when the engine or the model failed (`TimeoutError:
local_model_timeout`; `ValueError:` `local_model_failed`, `local_model_truncated`,
`local_model_incomplete`, `local_model_invalid`, `invalid_upstream_response`, `model_output_too_large`,
`model_repeating`, `engine_silent`, `thinking_budget`, `project_context_too_large`), and since 1.45.5
`ValueError: local_model_unreachable` when the engine was not answering (no connection, or its 503
while it starts or loads a model), as a developer job reads it; rarer raw texts (`UnicodeEncodeError:
…`, `object: …`, `turn: …`, `the turn ended unexpectedly: …`) are for a «Details» line. Otherwise it is a
sentence to show as it is (Earendel restarted, a cloud model without the engine, a request too long
for the context).

User messages are created `complete`. An assistant message's `parts` grow while it is `running`.

```
Part =
  | { type: "text", text }
  | { type: "thinking", text, duration_ms? }
  | { type: "tool_call", call_id, name, arguments: json, status: "running"|"ok"|"error", output?: string, started_at, finished_at? }
  | { type: "file", attachment_id }                   // a file Arc made or returned
  | { type: "job", job_id }                           // a project job this turn started (§3.5)
  | { type: "approval", approval_id }                 // a card in the answer (§3.6)
  | { type: "notice", level: "info"|"warning"|"error", text }
  | { type: "sources", sources: Source[] }            // what the answer's [n] names (1.38.0)
Source = { index, kind: "chat"|"file"|"knowledge"|"web", conversation_id?, attachment_id?, knowledge_kind?: "collection"|"file", knowledge_id?, url?, title, passages? }   // kind: an unknown one is "other"
```

`sources` is added (`part.added`) before any `text.delta`, at most once, when its turn read
other chats (§4, `Reference`) or attached files (§4, 1.42.0, 1.43.0): each as the model read
it, `index` the `n` of its `<source id>`; a chat with `conversation_id` and its title at that turn, a
file with `attachment_id` and its name. A client shows `[n]` in the text as a link to that chat or
file, as today's Open WebUI shows a citation chip. A continued answer keeps the one it has; an answer with only
its sources is `empty`. Only host steps may come before it: a photo's `view_file` and a file
search's `search_document` (1.45.2).

While a large attached file is searched (§4), a search that runs longer than 0.7 s (the engine
embedding the question or the file, a reranker) shows a `tool_call` part `search_document`,
`arguments: {file}`, `call_id` `search-document-<attachment_id>`, `running` until the search ends,
then `ok` with how many passages it found; as Open WebUI shows its status while it reads a file. A
search that went without what the person's settings ask says so in a step that ended `error`, the
answer still coming: the engine gave no vector for the question or could not embed the file
(passages found by words only), the reranker failed (passages in the search's own order). A quick
search that went as asked shows no step (1.45.2).

`text` is stored and returned exactly as written (no whitespace collapse, no HTML escaping, no
typographic substitution). The host never rewrites Markdown for a particular renderer.

### 3.3 Attachment

```
Attachment {
  id, name, media_type, size, sha256, created_at,
  source: "upload" | "url" | "arc" | "job" | "import",
  conversation_id?, message_id?, project_path?: string,  // set when it is a file of the chat's project
  url?: string,                                          // source "url"
  text_status: "none" | "pending" | "ready" | "failed"  // whether it is readable for documents search
}
AttachmentRef { attachment_id, name, media_type, size }
```

Bytes are stored as received and served as stored (`sha256` is of those bytes). Content is served with
`Content-Security-Policy: sandbox` and `X-Content-Type-Options: nosniff`: a stored page or SVG opened
inline runs without scripts and without the chat's origin.

A file Arc wrote (`source: "arc"`) keeps its id when Arc writes a file of the same name again in the
same conversation (`write_file`): its bytes, `sha256`, `size` and `media_type` change in place and
`attachment.updated` is sent. Its content is therefore served with `Cache-Control: private, no-cache`
and an `ETag` of its `sha256` (a request with `If-None-Match` naming it gets `304` and no bytes); every
other file never changes and is served `immutable`. Uploads,
pages, jobs' and imported files are never replaced.

### 3.4 Folder

`Folder { id, name, parent_id?, created_at, updated_at, expanded: bool }`.

### 3.5 Job (a project job started from a chat)

A job is a typed view of what the job runner already reports (`earendel_job::job_runner`): its
progress snapshot (`developer_jobs::clean_job_progress`), its notify lines, its journal rows and its
result. No field judges the result (founder decision 2026-11-25): a delivery lists what ran.

```
Job {
  id, conversation_id, message_id, project: string, project_dir: string,
  request?: string,            // the person's question that started it, first 500 characters + "…"
  status: "running" | "stopping" | "delivered" | "stopped" | "failed",
  started_at, finished_at?,
  progress?: JobProgress,
  updates?: JobUpdate[],       // explicit chat replies, independent of the last 60 steps
  steps: JobStep[],            // the last 60 (LIVE_ROWS), oldest first
  changes: FileChange[],       // per file, bounded as today
  delivery?: Delivery, error?: string,
  undone?: true                // undone in its folder (§4.8), until its redo (1.56.0)
}
JobProgress {                  // the runner's bounded snapshot, same keys
  phase: "preparing"|"brief"|"checking_brief"|"first_action"|"preparing_file"|"preparing_edit"|"generation"|"generating_content"|"check"|"review"|"export",
  round?, round_limit?, output_bytes?, thinking_bytes?,
  checks_started?, checks_completed?, checks_passed?, checks_failed?,
  phase_elapsed_ms?, last_event_age_ms?, last_fragment_age_ms?
}
JobUpdate { at, after_message_id: string, text: string }
JobStep { seq, at, kind: "tool"|"command"|"check"|"note"|"plan"|"thinking", title, detail?, status: "running"|"ok"|"error", exit_code? }
FileChange { path, change: "added"|"modified"|"deleted", diff?: string, diff_truncated: bool, plus?: int, minus?: int }
Delivery {
  headline?: string,                       // the host's first sentence: what happened and what was made
  summary: string,                         // Arc's own words about what it did
  files: AttachmentRef[],                  // delivered files, the project ZIP first when there is one
  commands: { command, exit_code?, output_tail? }[],   // what ran, as it ran
  checks: { name, ok: bool, detail? }[],   // facts: built, tests passed/failed, page ran without JS error
  how_to_run?: string, open_url?: string,
  limit?: string,                          // the limit the job stopped at before finishing (1.58.0)
  run?: { command, output }                // the program's run the details quote, all it printed (1.59.0)
  runs?: { command, output, exit_code? }[] // each distinct command run after the last edit, its last 12 lines (1.61.0)
}
```

`headline` (1.54.0) is the first sentence of 0.5's delivered answer, written by the host in the
app's language at delivery: what happened («Done.», or the limit the job stopped at, or that nothing
changed) and what was made, with how to open or run it («Done. It's a project in Node.»). A run-only
job's is the first part, a blank line and Arc's answer (its finish summary), as 0.5's
`run_only_text` put it in view: a question asked of a project is answered on the card, not in the
folded account (C4, 2026-12-09). A client shows it above the summary, which stays Arc's own account,
and does not repeat in the account what the headline already holds. Absent from a host before 1.54.0.

`limit` (1.58.0) is set when the job stopped at a limit before finishing and delivered its files as
they were: `turn_limit`, `time_limit`, `no_progress`, `no_tool_calls`, `model_failed`, `cut_off` or
`error`, the same limit the headline names. A client shows the job as stopped, never as finished.
Absent when the job called finish, and when it stopped quietly after its checks passed (a delivery like
any other).

`run` (1.59.0) is the run of the delivered program that the details quote («During the checks `…`
printed …»): `command` as the person runs it, and `output` all that the job's run of it printed, as it
printed it (that sentence quotes only its first line). A client shows it on the card's face, the
first lines and the rest on request, not only inside «What Arc did». Absent when the run printed
nothing, or the delivery quotes no run (a page, a service, a project with no command).

`runs` (1.61.0, founder 2026-12-10) are the commands the job ran after its last change to a file,
each distinct command once (its latest run), in the order they first ran: `command` as typed,
`exit_code` when the run reported one, and `output` the last 12 lines it printed, stdout then stderr
(the order between the two streams is not kept). At most 20. A client shows the first five open on
the card's face and the rest under one closed row («What ran», «Cosa è stato eseguito»), and does not
repeat the run `run` already quotes. Facts of what ran, never a verdict. Absent when nothing ran after
the last edit.

`open_url` is set when the job delivered a web page and the request did not ask for a file: the
host route `/earendel/artifacts/{id}/live` of that page (the one `check_web` last passed, else the
top `index.html`, else the first top-level page). `POST` it as the person (§2) and the answer
`{"url"}` is the page served live on a private `127.0.0.1` port, for the Browser panel; the page's
row on the Artifacts page has the same `id`.

Bounds kept from today: a change's diff at most 8,000 characters, at most 12 changes with a diff and
40,000 diff characters per job (the rest have `diff_truncated: true` and are in the project's review). `plus` and `minus` are the lines the whole change added and removed, from the project's journal
when the job ends (as the review counts them): the card's totals, whatever the diffs kept; absent while
the job runs and when the job has no journal.

### 3.6 Approval (cards: command approval, Arc's questions, cloud consent, memory)

```
Approval {
  id, conversation_id?, message_id?, job_id?,
  kind: "command" | "question" | "cloud_consent" | "memory",
  status: "pending" | "answered" | "expired" | "withdrawn",
  created_at, expires_at,
  command?: string, reason?: string, outside_sandbox?: bool,  // kind command
  question?: string, options?: string[],                      // kind question
  text?: string,                                              // kind cloud_consent, memory
  answer?: ApprovalAnswer
}
ApprovalAnswer { allow?: bool, always?: bool, choice?: int|null, text?: string, answered_at }
```

These are the host's existing `command_approval` and `person_questions` requests with their existing
rules (wait 2–30 minutes from Settings, unanswered means no / «Decidi tu», `answer_id` makes a repeat
safe).

A `memory` card (1.30.0) is different: it proposes an entry of the person's Memoria (`text`), from
«ricorda che …» or Arc's `ricorda` tool, and nothing waits on it. It stays `pending` after
`turn.finished`, for the same wait; `allow` confirms the entry (as `text` when the answer carries the
person's rewording), `allow: false` removes it, and no answer (or `expired`, or `withdrawn` at a
restart) leaves it pending on the Memoria page, as today. One card per proposal in a conversation:
a regenerate says it again without a second card.

### 3.7 Documents

The documents of a conversation are its readable attachments (and, later, project files). Search
returns passages:

```
DocumentHit { attachment_id, name, passage: string, start: int, end: int, score: number, match: "text"|"vector"|"both" }
```

### 3.8 Models and settings

```
ModelChoice {
  id,                          // what `send.model` takes: "qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding", "cloud/<provider>/<model>"
  slot?: "light"|"medium"|"heavy", name: string,   // "Inkling 2 Mini": the model, never the slot alone, never the id
  label?: string,              // "Arc Heavy": the level's words, present when `name` is the model it holds
  quant?: string,              // "Q8_0": the model file's quantization, as the engine names it
  available: bool, reason?: string, downloading?: { done, total }, state?: string,
  reasoning: { id, name, hint? }[], vision: bool, cloud: bool,
  base?: id,                   // a Workspace model of the person's (1.37.0): the model it runs on
  description?: string,        // a Workspace model's description
  defaults?: { tools?: string[], skills: string[], filters?: string[], web_search?: boolean }   // what the composer selects on choosing it
}
```

The person's Workspace models (1.37.0) follow the host's in `GET /models`: each one Open WebUI's
selector lists (a `base_model_id`, on, not hidden) whose base the host serves, with its base's
`reasoning`, `available` and `reason`, its own `name`, `description` and `vision` (else the base's),
and `defaults` as today's page (`Chat.svelte`, on a model change) fills the composer on choosing it,
each id once in Open WebUI's order: `tools` its `meta.toolIds` (absent: the composer keeps the
person's own default tools; the page, and so the composer, keeps only tools the person can see in
Tools), `skills` those of `meta.skillIds` that are on (none when it names none), `filters` its
`meta.defaultFilterIds` among the filters it has (absent: the filters stay as they are), `web_search`
whether `meta.defaultFeatureIds` holds `web_search`, given only for a model whose capabilities allow
web search and that names default features (absent: as it is). Earendel's own tools (`write_file`,
`server:mcp:earendel-sessioni`) are never in `tools`: the new chat offers them itself. Arc's own
models carry their pinned rows' `defaults` the same way (today `qwen3.5:9b`'s: no other tools, web
search on); a model with no row in Open WebUI, or Open WebUI not answering, has none.
Open WebUI not answering: the host's models alone. Its id (a hidden one's too: hiding takes it off
the selector, not out of a chat) is taken wherever a model id is (create, PATCH, send, edit,
regenerate, continue); the host reads it from Open WebUI's database, so it is taken and runs while
Open WebUI's server is down; when even that cannot be read the id is taken and the turn says why it
cannot run.

An Arc level is named by the model it holds now, which changes with the Mac's memory and with
«Usa per» (the engine's `GET /earendel/downloads`: `title`, `quant`, `label`): a client writes
«Arc Heavy · Inkling 2 Mini Q8» (`label · name` and the quant shortened, `Q8_0` → `Q8`), as the
selector of today's page does. While the engine names no model for the level, `name` is the level's
words («Arc Heavy») and `label` and `quant` are absent.

`reasoning` is the model's own levels, ids verbatim and in order, words in the app's language: the
engine's table (`GET /earendel/reasoning`, earendel_core::thinking), what the template of the file the
level holds really reads. Today: Qwen3.8 27B `spento`, `low`, `medium`, `xhigh`; Inkling 2 Mini
`spento` (its lowest effort, `none`: it still reasons a little), `low`, `medium`, `high`, `max`; a
model with only a switch (Qwen3.5, Qwen3.6, Gemma 4) `spento`, `acceso`. Automatic is no row: no
`reasoning` in the send is automatic: the turn holds the person's `Settings.reasoning_default`, else
the model's `chat_default` in the engine's table (Qwen4: `high`), else decides per message (1.51.3). A model the table does not list (not on disk, the engine not
answering) has `spento` and `acceso`, which the engine maps for every model. The ids are per model: a
level stored for a conversation may not exist on the model chosen next; the nearest one is
`thinking::nearest`'s rule (the same id, else the one at the same share of the way, else automatic).

A turn answers with the send's `model`, else the conversation's `model`, else Arc's default; a name
that is no chat model's id (an Open WebUI import's old model) answers with the default, and the
answer's `model` names the default. Arc's default (Auto, and `ModelList.default`) is the engine's
working level (`GET /earendel/downloads` `working`), as 0.5.0's chat had it, else `qwen3.5:9b`:
Light's name in a person's turn is their pick to an engine that keeps one model, which sent the
working level away for it (6a, trunk build 9b9198f22). A job's answer names the model the job ran
on (`model`), and so does its status row.

`GET /models` lists, after the three chat models, each cloud model the engine lists now (`cloud:
true`, `name` its label, no `slot`; reasoning levels only where the engine's table has them, the ChatGPT plan): cloud on, the provider keyed and priced, or
the ChatGPT plan signed in. A `cloud/…` id is accepted only while it is listed. Its turn keeps the
Open WebUI path's rules (docs/design/cloud-models.md §5, `host/src/chat_v1/cloud.rs`):
- it goes only to the app's own engine, with the engine's cloud pass; another port, or no pass,
  ends the turn `failed` before anything is read or sent;
- a cloud id the engine no longer lists answers with the default local model, named in `model`;
- the tools are those the Open WebUI path gives a cloud model: `write_file`, the person's question,
  web search when on, the readers of the conversation's own attachments (their text travels as Open
  WebUI sends it) and `start_project`; a tool with no such rule is not offered;
- the system head names the model and its provider instead of «offline on this Mac»;
- the engine writes the notice that the conversation left the Mac, redacts secrets, keeps the budget
  and the egress record and falls back to local; the answer shows the notice once;
- a project job goes to the cloud only with the person's consent, as in the Open WebUI chat (§12
  1.35.0): a project the person already lets the cloud read (Projects › «Consenti il cloud») runs on
  the cloud model with the engine's hold, no card; any other asks a `cloud_consent` card (`text`
  names the model, its provider and the folder) before anything is held or run. Allowed: the job
  runs on the cloud model for this job only. Refused, expired or withdrawn: it runs on this Mac and
  the answer says so. Allowed but the engine refuses the hold: no job, and the answer gives the
  engine's reason. `always` gives nothing more. Either way the chat's cloud model never reads a
  job's delivered files or its output, only that it ran.

A model id that is not one of `GET /models`' ids is `400 invalid` (its message names the id) where
a client names one: `POST /conversations`, `PATCH /conversations/{id}` (nothing is saved), send,
edit, regenerate and continue. `null` in a `PATCH` clears the choice. A model the Mac lacks
(`available: false`) is a known id and is taken; a turn on it ends `failed` with the engine's
reason (`model '…' not found`) until it is downloaded, never with another model. An Open WebUI import keeps the model it carried; its turns follow the rules above.

The composer's tools menu (1.53.0) is `GET /tools`: `{tools: ToolEntry[]}`, each
`{id, name, description, kind: "tool" | "server", default_on, local_only}`, named in the person's
language. The host lists 0.5's three, in this order: `write_file` (on), `earendel-connettori`
(Connectors, off; a cloud model has them too, as in 0.5) and `earendel-sessioni` (Past sessions, on, `local_only`). A send, edit,
regenerate or continue carries the menu's state as `tools: {web_search?, ids?}`: `ids` null or
absent is the entries with `default_on`, `[]` is none; on a continue each field of `tools` left
out or null keeps what the answer ran with. The turn offers the model only the chosen ones: Past sessions gives the
sessions search and `ricorda` (both only while Memoria is on for the chat), Connectors gives
`cerca_strumenti` and `usa_strumento` once a service is connected (a write waits for the person's
yes on the Connectors page, as in 0.5). A `local_only` tool is never offered to a cloud model. An
id `GET /tools` does not list is `400 invalid` (its message names it), as an unknown model is:
`tools.ids` takes only these ids, not the Open WebUI tool ids of a model's `defaults.tools`
(`server:mcp:earendel-connettori` there is `earendel-connettori` here; a Workspace tool of Open WebUI
is not run by the new chat's turn).

```
Settings {
  language: "en" | "it",       // the host's own language (<support>/language), 1.14.1
  appearance: "system"|"light"|"dark",
  reasoning_default?: string, tool_calls: "technical"|"simple"|"transcript",
  avatar?: string,             // data URL of a PNG, JPEG, GIF or WebP
  voice: { enabled: bool, voice?: string, interruption: bool },
  web_search_default: bool,
  person: Person,              // empty on a store saved before 1.12.0
  onboarding_seen: bool,       // the presentation was finished or skipped: <support>/onboarding-seen
  system_prompt?: string,      // the person's default System Prompt (Settings › General), 1.33.0;
                               // a chat with no prompt of its own reads it; absent = none
  params: ChatParams,          // the person's default model parameters (Advanced Parameters), 1.33.0;
                               // a chat's own win name by name; {} = none
  variables: { [key]: string } // the person's {{user.variables.…}} (Settings › Account › User
                               // Variables), 1.34.0; {} = none
}
Person {                       // one line each; longer is cut and ends in "…"
  name: string (80), call_name: string (60, empty: the name), about: string (200),
  projects_folder?: string     // absolute; where the person's own projects are (the picker opens there)
  email?: string (80), bio?: string (200), gender?: string (80),
  birth_date?: string          // 1.34.0, Settings › Account's profile for {{USER_EMAIL}}, {{USER_BIO}},
                               // {{USER_GENDER}}, {{USER_BIRTH_DATE}}, {{USER_AGE}}; left out when empty;
                               // birth_date a real calendar day, "YYYY-MM-DD"
}
```

## 4. Commands

### 4.1 Idempotency and the client

Every command that creates something takes a client-chosen id (`client_message_id`,
`client_request_id`, or the new resource's `id`). Sending the same command again with the same id
returns the first result (`200` with the same body) and does nothing else; the same id with a
different body is `409 {"error": {"code": "id_reused"}}`.

Every command may carry `client_id` (one per window or tab, chosen by the client, 1–64 characters).
It replaces the `X-Earendel-Window` header: the host records it on the turns and jobs the command
starts, `GET /jobs?client_id=` lists them, and nothing else depends on it (a Stop from any client of
the same person stops the conversation's work).

### 4.2 Routes

| Method and path | Body | Answer |
|---|---|---|
| `GET /import` | — | `{import: ImportStatus \| null}` (1.51.0): the import of a 0.5 install's chats at the first start (§9), running or how it ended; `null` when none ran. A window opened after `import.updated` reads it here |
| `GET /system` | — | `{protocol, host_version, ready: {host, engine, models}, reasons[], voice: {dictation, speech}}`. `voice` (1.26.0) is what the app ships, from the engine's voice manifest (`voice/voice.json` beside the engine, never Open WebUI's folder): `dictation` for `POST /voice/transcribe` and a call's listening, `speech` for `POST /voice/speak`; the client shows the microphone, the call and Read Aloud only where they are. A side whose weights still download is listed: its refusal says how far it is. The host's reasons: `engine_unreachable`, `no_chat_model`, and `setup_running` while `earendel-setup setup-runner` runs (its pid in `<support>/setup-running`) |
| `POST /session` | — | `204`, sets the cookie (§2) |
| `GET /conversations?archived=&pinned=&folder=&q=&limit=&before=` | — | `{conversations: Conversation[], next?: before}` newest `updated_at` first |
| `POST /conversations` | `{id?, title?, project?, model?, reasoning?, folder_id?, temporary?}` | `201 Conversation` (`200` when `id` exists with the same fields). `temporary: true` (1.39.0): a temporary chat, §4.7; its `id` is `temporary:<id>` (made by the host when not given), `folder_id` is `400` |
| `GET /conversations/{id}` | — | `{conversation, messages: Message[] (whole tree), jobs: Job[], approvals: Approval[] (pending), seq}`: the snapshot |
| `PATCH /conversations/{id}` | any of `{title, pinned, archived, folder_id, project, model, reasoning, current_message_id, last_read_at, personal_memory, system_prompt, params, variables}` (`params` replaces the whole set; a name not in `ChatParams` or a value of the wrong kind is `400`; `variables` replaces the whole map, saved as given, and is `400` with `error.field` only when it is not an object). Archiving and a folder move also set `last_read_at` to the new `updated_at`; pinning and unpinning do not move `updated_at` (1.51.1); archiving clears `folder_id`; a folder move unpins, and into a folder unarchives; a field the patch gives wins (§12 1.32.1) | `200 Conversation` |
| `DELETE /conversations/{id}` | — | `204` (its attachments go; projects on disk never) |
| `POST /conversations/{id}/messages` | **send**: `{client_message_id, text, parent_id?, attachments?: id[], references?: Reference[], skills?: string[], model?, reasoning?, tools?: {web_search?: bool, ids?: string[] \| null}, client_id?}` | `202 {user: Message, assistant: Message}`. `skills` (1.37.0): Open WebUI skill ids (`[a-z0-9_-]+`, at most 50, each kept once in order), else `400 invalid`; the text carries no `<$id|label>` tag |
| `POST /conversations/{id}/stop` | `{client_id?}` | `202 {stopping: {message_ids: [], job_ids: []}}` |
| `POST /messages/{id}/edit` | `{client_message_id, text, attachments?, references?, skills?, model?, reasoning?, tools?, client_id?}` | `202 {user, assistant}`: a new sibling of the edited user message and its answer |
| `POST /messages/{id}/regenerate` | `{client_message_id, model?, reasoning?, tools?, client_id?}` | `202 {assistant}`: a new sibling of the assistant message `id` |
| `POST /messages/{id}/continue` | `{model?, reasoning?, tools?, client_id?}` (or no body) | `202 {assistant}`: the same answer goes on in place (its text is the model's last message; what it writes is appended to the last text part) and becomes the conversation's `current_message_id`. Only an ended answer (`complete`, `stopped`, `failed`) with text, the last of its branch: else `400`. While another turn runs in the conversation it is `queued`; an answer being written or already waiting is `409 busy`. No client id: the status is the double-click guard |
| `PATCH /messages/{id}` | `{client_message_id, text}` | `201 {assistant}` (`200` for the same command again): the person's own words as a new sibling of the answer `id`, `complete` at once, no turn runs, text only (the original's steps, files and cards are not carried over); the original stays. A question is `400` (edit it with `POST /messages/{id}/edit`); an answer being written is `409 busy` |
| `POST /messages/{id}/feedback` | `{rating: "good" \| "bad" \| null, note?}` | `200 Message` with `feedback {rating, note?, at}` (`note` one line, 1000 characters and `…`); `null` takes the rating away. Only an ended answer: a question is `400`, an answer being written `409 busy`. `message.updated` follows. Kept when the answer is continued; not copied by a fork |
| `POST /conversations/{id}/save` | `{id?}` (body optional) | `201 Conversation` (`200` for the same command again with `id`): a temporary chat saved whole (§4.7, 1.41.0); the temporary one is then `404`. A saved chat `400`; still answering, a job running or a card waiting `409 busy` |
| `POST /conversations/{id}/fork` | `{message_id, id?, title?}` | `201 Conversation` (`200` for the same command again with `id`): a new conversation with the branch from the first message to `message_id` (not its siblings, nor what came after), new message ids, no client ids or ratings, `current_message_id` the copy of `message_id`; title, folder, project, model and reasoning of the source unless `title` is given. Files are the fork's own rows over the same bytes, with their passages and vectors (searchable at once; either conversation can be deleted). Jobs and approvals stay in the source: a `job` or `approval` part keeps its id (`GET /jobs/{id}` answers) and the fork's snapshot lists none. A branch still being written is `409 busy`; a message of another conversation `404`. `conversation.created` on the app stream |
| `GET /conversations/{id}/export?format=json\|md` | — | the conversation as a file |
| `GET /conversations/{id}/project/files?q=&limit=` | — | `ProjectFiles {project_dir?, files: string[], truncated}` for the `@` picker: the files of the conversation's project folder (§4.4), `/`-separated, sorted, those `references: [{path}]` can read (no hidden entry, no link, at most 1 MB). `q` keeps the paths that contain it (any case), `limit` 1–500 (default 50); `truncated` when more match. No project yet: `files: []` without `project_dir`. A folder that cannot be read is `404`; a host that does not list is `503 unavailable` |
| `GET /conversations/{id}/stream` | header `Last-Event-ID` or `?after=` | SSE (§5) |
| `GET /stream` | header `Last-Event-ID` or `?after=` | SSE, app-wide events (§5) |
| `POST /attachments` | the file's bytes; headers `X-Name` (percent-encoded), `Content-Type`, optional `X-Conversation-Id`, `X-Client-Request-Id` | `201 Attachment` |
| `POST /attachments/url` | `{url, conversation_id?, client_request_id}` | `201 Attachment`: the page read once, now, and kept as plain text with its `url` (1.50.0: by Open WebUI's loader as b17's composer, `process/url` with `process=false`; without Open WebUI, or for an address that is a file, by the host's reader). Named by the address's host |
| `GET /attachments/{id}` | — | `Attachment` |
| `GET /attachments/{id}/content?download=1` | `Range` allowed | the bytes, `Content-Type` as stored, `Content-Disposition: inline` or `attachment` |
| `GET /documents/search?q=&conversation=&limit=` | — | `{hits: DocumentHit[]}` |
| `GET /folders`, `POST /folders`, `PATCH /folders/{id}`, `DELETE /folders/{id}` | `{id?, name, parent_id?, expanded?}` | `Folder` / `{folders}` (deleting a folder moves its chats to no folder) |
| `GET /jobs?conversation=&running=&client_id=&project=` | — | `{jobs: Job[]}`; `project` keeps one project's jobs (by `Job.project`) |
| `GET /jobs/{id}` | — | `Job` |
| `POST /voice/speak` | `{text, voice?, speed?}` | `200 audio/wav` (`Cache-Control: no-store`): Read Aloud through the Mac's voice (the engine's speech server; Markdown marks and emoji are not read). `text` at most 4000 characters (a sentence or a paragraph at a time), `speed` 0.5–2 (1); `voice` else `settings.voice.voice`, else `af_heart` in English and `if_sara` in Italian. No voice in the app: `503 voice_unavailable`; a refusal of the voice keeps its status, `voice_failed` with its words |
| `POST /voice/transcribe` | the recording's bytes as made (WebKit's `audio/webm` with opus, or WAV, M4A, CAF); `Content-Type`; `?language=it\|en\|auto` | `200 {text}` (1.26.0): dictation on the Mac (the engine's whisper.cpp, no network). No `language`: the person's `EarendelVoiceLanguage`; `auto` lets whisper recognise Italian or English. Nothing is sent to the conversation: the client puts the text in the composer, or sends it in a call. An empty body or another language: `400 invalid`. No dictation in the app, or its weights still downloading: `503 voice_unavailable` with the engine's words; any other refusal (`415` a format it cannot read, `502`) keeps its status, `voice_failed` with its words |
| `POST /voice/log` | `{event, …}`: `event` one of `open`, `retry`, `dead`, `level`, `stop`, `out`; numbers `rms`, `peak`, `floor`, `gain`, `sent`, `after`, `channels`, `rate`, `context`, `code`, `volume`, `ready`; flags `plain`, `open`, `dead`, `speaking`, `running`, `refused`, `muted`, `paused`; `label` (the input's name), `what` (`play`, `playing`, `ended`, `pause`, `error`, `rejected`, `stalled`), `name` | `204` (1.26.0): one line of a call's numbers in `<support>/voice.log` (moved to `voice.log.1` past 512 KiB), as the 0.5 app's bridge wrote it (VoiceLog.swift). Only those keys are written, numbers as numbers, flags 1/0, the input's name cut to 80 characters: never what the person said. Another event or no object: `400 invalid` |
| `GET /turns` | — | `TurnList {turns: RunningTurn[], seq}`: the answers under way (`RunningTurn {conversation_id, message_id, status: "queued" \| "running", created_at, model?}`), oldest first, and the app stream's `seq` they were read at. A client that opens while an answer runs reads this, then follows `GET /stream?after=seq`: no turn event is lost or seen twice |
| `GET /approvals?status=…&conversation=…` | — | `{approvals}`, oldest first. `status`: `pending` (the default), `answered`, `expired`, `withdrawn` or `all`; `conversation`: one conversation's only. A reload draws a conversation's answered cards again with `?conversation=<id>&status=all` (the snapshot keeps only the pending ones). Another `status` is `400` |
| `POST /approvals/{id}` | `{answer_id, allow?, always?, choice?, text?}` | `200 Approval` (a repeat with the same `answer_id` returns the same answer). A `memory` card the person's memory refuses stays pending and answers as the Memoria page does (1.47.1): `409 full` or `409 too_many_pending`, `404 not_found`, `400 too_long` or `400 empty`; `500 storage` only when the memory cannot be read or written |
| `GET /search?q=&limit=` | — | `{hits: {conversation_id, message_id?, title, snippet, at}[]}` across titles, questions, answers |
| `GET /models` | — | `{models: ModelChoice[], default?: id}`; a model whose download is under way (or queued) carries `downloading: {done, total}` in bytes (`total` 0 while unknown): read it again every few seconds while one does |
| `GET /tools` | — | `{tools: ToolEntry[]}`: the composer's tools menu (§3.8, 1.53.0) |
| `POST /models/download` | `{model}` | `200 {model, …}` with the engine's answer (`started`); `models.updated` follows. The engine's refusal: `400 invalid` (unknown model), `403 forbidden`, `503 unavailable` (engine unreachable), each with its reason. A download is cancelled or paused from the app's Settings, not here |
| `POST /activity` | — | `204`: the person is typing; the app's own check («Verifica Earendel»), if running, stops and gives the engine back. A client sends it at most once a second while the person types |
| `GET /settings`, `PATCH /settings` | partial `Settings` | `Settings`. A key `Settings` does not have is `400 invalid` naming it, and nothing of the change is saved (1.36.1). `person` is replaced whole and bounded as below (a relative `projects_folder` is `400`; a `birth_date` that is not a real `YYYY-MM-DD` day is `400` with `error.field: "birth_date"`; an empty text clears a field). `onboarding_seen: true` is Skip (seen, nothing else saved), `false` shows the presentation at the next start; both write the app's marker. A changed `language` moves the presentation's own language line in the person's memory while its text is still one of the four the presentation writes. `system_prompt` (`null` or blank clears it) and `params` (replaces the whole set, `{}` clears it) are the person's Controls defaults (1.33.0); a parameter name not in `ChatParams` or a value of the wrong kind is `400` with `error.field`. `variables` (1.34.0) replaces the whole map; as today's Settings › Account saves them, keys are lowercase snake case (`^[a-z][a-z0-9_]*$`), values text of at most 20,000 characters (`\r\n` kept as `\n`), the whole at most 100,000 characters as JSON, else `400` with `error.field: "variables"` |
| `GET /conversations/{id}/variable-fields` | none | `200 VariableFields {fields}` (1.34.0): the chat-variables form's fields, as today: only a Workspace model's own System Prompt defines them (`info.meta.chat_variables_schema`, today's Chat.svelte 640-689), read as `get_chat_variables_schema` reads it: each `{key, type, required}` and any of `label`, `placeholder`, `default`, `options`, `min`, `max`, `step`, `minlength`, `maxlength` its `{{chat.variables.key \| type:prop=value…}}` gives; `[]` when the chat's model has no prompt of its own (every engine model, and every model until Workspace models arrive in 1.37.0) or its definitions are refused (a key not in snake case, a `select` without options, one key defined two ways). The person's prompt and the chat's own prompt open no form: their `{{chat.variables.…}}` are rendered with the stored values and inline defaults. `404` for an unknown conversation |
| `GET /variable-fields?model=<id>` | none | `200 VariableFields {fields}` (1.34.0): the same for a new chat before it exists, for the model it will use |
| `GET /prompts` | none | `200 PromptList {prompts: [{command, name, content}]}` (1.37.0, in progress): the person's prompts from Open WebUI's Workspace, the one place they are kept while it stays: what today's «/» lists (Open WebUI's `GET /api/v1/prompts/`, the active ones, newest first). `command` has no leading `/`; the page filters by what is typed, as today. `503 open_webui_unavailable` when this host runs no Open WebUI or it does not answer (starting, stopped) |
| `GET /skills?q=` | none | `200 SkillList {skills: [{id, name, description?, active}]}` (1.37.0, in progress): what today's «$» lists for the typed text (Open WebUI's `GET /api/v1/skills/list?query=`: its first page of 30, newest first, matching name, description, id or author; a blank `q` gives the whole first page). An inactive skill is listed as today, `active: false`: a turn does not use it. `503 open_webui_unavailable` as above |
| `GET /knowledge?q=` | none | `200 KnowledgeList {items: [{kind: "collection" \| "file", id, name, description?}]}` (1.37.0, in progress): what today's «#» lists of Open WebUI's knowledge for the typed text (b17 `Commands/Knowledge.svelte`): the knowledge bases whose name or description has it (`GET /api/v1/knowledge/search?query=`, `description` theirs), then the files of the person's knowledge (`/api/v1/knowledge/search/files?query=`, `description` the name of their knowledge base); blank `q`: all. Folders and a typed URL, which the same menu lists, are the new chat's own. `503 open_webui_unavailable` as above |
| `GET /workspace/repositories` | — | `RepositoryList {roots, repositories: [{name, path}], truncated}` (1.27.0): the git repositories under the saved `EarendelRepoRoots`, found as today's Settings › Spazio di lavoro finds them: each folder searched at most 3 folders down, hidden folders, links and the `EarendelRepoExcludes` names (in any case) skipped, a folder with `.git` (a folder, or a worktree's file) listed and not searched further, folder by folder and then by name, at most 200 (`truncated`: there were more). A folder that is gone gives none. Importing one stays the host's `POST /earendel/projects/import {path}`, as today. The same list is served at the host's `GET /earendel/workspace/repositories` with the other `/earendel` routes' sign-in, for a page that talks to the host client (Settings › Workspace) |
| `GET /preferences`, `PATCH /preferences` | partial `Preferences` (`PatchPreferences`) | `Preferences`: what the shell and the host read without the page that set them (6b's B.4 list), named as the app's UserDefaults keys so a settings file goes both ways unchanged: `notifyWhenArcFinishes`, `EarendelNotify.approval`, `.needsAnswer`, `.replyReady`, `.failed`, `.background`, `keepMacAwakeWhileArcWorks`, `EarendelShortcuts` (command id → `""` or the app's stored key, `control+option+shift+command+<key code below 128>`; replaced whole), `EarendelAutoArchiveDays` (0, 7, 14, 30, 60, 90; not 0: the host archives every chat untouched for that many days, at start, every 10 minutes and right after the days are chosen, except a pinned one, one with a turn, a job or a card running or waiting, and one read in the last 10 minutes (a window marks the chat it shows read on open and on focus), each with `conversation.updated`; 1.26.1), `EarendelWorkFolder` (absolute or `""`), `EarendelRepoRoots` (absolute paths), `EarendelRepoExcludes` (folder names), `EarendelVoiceDictation`, `EarendelVoiceLanguage` (`auto`, `it`, `en`), `EarendelVoiceMaxSeconds` (0, 30, 60, 120, 300), `EarendelTerminalEnv` (`NAME=value` lines, §4.3). Since 1.24.0 also the look and the window's layout the page kept only in the browser (6b's table): `EarendelLanguage` (`system`, `it`, `en`), `EarendelPersonAvatar` (`initials`, `image`), `EarendelPersonInitials` (kept as today's app keeps them: letters and digits, upper case, the first two), `EarendelArcAvatar` (`circle`, `particles`), `EarendelSetupSky` (`nebulosa`, `polvere`; since 1.29.0), `EarendelTheme`, `EarendelAccent`, `EarendelInterfaceFont`, `EarendelInterfaceScale` (90, 100, 110, 125, 150, 175; 110 unless the person chose one, since 1.45.4), `EarendelChatTextSize` (85, 100, 115, 130, 150), `EarendelLineSpacing`, `EarendelCodeFont`, `EarendelCodeSize` (12–16, 18), `EarendelDensity`, `EarendelComposerStyle`, `EarendelChatWidth`, `EarendelTranscriptView` (`normal`, `reasoning`, `detailed`; `reasoning` unless the person chose one, since 1.51.2), `EarendelReasoningOpen`, `EarendelDiffView`, `EarendelReduceMotion`, `EarendelViewMode`, `EarendelTerminalFont` (one line), `EarendelRightColumn`, `EarendelWebSidebar`, `EarendelSessionsHidden`, `EarendelSidebarWidth` (200–420), `EarendelPanelWidth` (320–760), `EarendelTerminalHeight` (120–640; a size outside is brought inside, as today's app does), `EarendelSessionGrouping`, `EarendelSessionOrder`, `EarendelSessionState`, `EarendelSessionArchived`, `EarendelTerminalBottom`, `EarendelTerminalShown`, `EarendelSessionTabs` (conversation ids, `""` a new session's), `EarendelSessionSelected` (0–199), `EarendelPanelTabs` and `EarendelPanelSelected` (`changes`, `browser`, `files`, `terminal`, `activity`; `""` none; a repeated tab is kept once, the first in its place), `EarendelQuickEntryEnabled`, `EarendelQuickEntryShortcut` (as a shortcut above; `""` the default ⌃⌥Space), `EarendelAddedModels` (absolute paths), `EarendelChatGPTPlanWelcomed`; the choices and defaults are the page's (`PREFS` in prefs.ts). `settingsLastSection` stays the Settings window's own. Since 1.60.0 also the sidebar's projects: `EarendelProjectOrder` (project ids as `Conversation.project` names them, in the person's order), `EarendelProjectNames` (project id → the name the person gave it; replaced whole; ids and names at most 64 UTF-16 units, at most 200), `EarendelProjectsFolded` (the ids whose section is folded), `EarendelProjectsShowAll` (every project lists all its chats, else its first few; default `false`); lists at most 200 ids of at most 4096 units. `EarendelSessionGrouping` defaults to `project` since 1.60.0 (a row saved before holds `date` and keeps it). A new Mac reads today's defaults; preferences saved before a key existed read its default. An unknown key or a bad value is `400 invalid` and nothing of the change is saved; lists keep their order. `preferences.updated` follows a change. `EarendelTerminalEnv` is never exported, imported or reset by the page (a file from elsewhere must not choose what the person's shell runs) |
| `GET /arc-settings`, `PATCH /arc-settings` | some of Arc's settings: `personality`, `time_zone`, `redact_secrets`, `approval_minutes`, `approval_mode` (`never` \| `risky` \| `always`), `allow_commands` (string[]), `terminal_level` (`open` \| `protected` \| `ask`), `helper_effort` (`off` \| `normal` \| `deep`), `job_thinking` ({model: level}), `prewarm_documents`, and the limits `max_turns`, `generation_retries`, `read_limit_kb`, `output_excerpt_bytes`, `max_helpers`, `helper_turns` | `200` the whole of them as the host reads `arc-settings.json` (a damaged value at its default, numbers clamped to their range); `PATCH` keeps the file's other keys and writes each given key as read. A key or value the host would not take as given (an unknown level, a string for a list, a number out of its range: `max_turns` 20–200, `generation_retries` 0–3, `read_limit_kb` 8–128, `output_excerpt_bytes` 1024–32768, `max_helpers` 1–4, `helper_turns` 4–40, `approval_minutes` 2–30) is `400`, never a default or a clamp. A change that **loosens** Arc's limits (a more open terminal, a less strict approval, a command added to `allow_commands`) on a host the shell started with its key (§4.6): `409 {error: {code: "needs_confirmation"}, change_id, expires_at}` (ms), held two minutes, nothing applied. Tightening, and every change on a host with no key, applies at once. `GET` also lists `held` (§4.6) |
| `GET /developer-settings`, `PATCH /developer-settings` | `{engine?: "tools" \| "plan", delegate?: boolean}` | `200 {engine, delegate}` as a developer job reads `developer-settings.json`: `engine` is `tools` unless the file says `plan`, `delegate` (Arc's helpers) is on unless it says `false`. `PATCH` keeps the file's other keys; another key or value is `400 invalid`. Neither gives Arc more room, so nothing waits for the shell (§4.6) |
| `GET /settings/pending/{id}` | none; `X-Earendel-Shell-Confirm` (the shell's key, 64 hex characters), no `Origin`, no `Sec-Fetch-Site`; no session needed | `200 {id, expires_at, title, changes: [{field, label, before, after}], text}` in the app's language, for the shell's own dialog. A page or a wrong key: `403`; an unknown, expired or used id, or a host with no key: `404` |
| `POST /settings/pending/{id}/confirm` | as above | `200` the settings after the held change was applied to the file as it is now; once (then `404`) |
| `POST /onboarding` | `OnboardingAnswers {name, call_name?, about?, projects_folder?, language: "en" \| "it"}` | `200 OnboardingResult {settings, memory_failures: string[]}`: Finish. Saves `person`, `language` and `onboarding_seen: true` in one settings change (`settings.updated` follows), then the person's memory, one confirmed line per subject in the chosen language (name and how to call them, the answer language, about, the projects folder), each replacing the line the presentation wrote before; an empty answer removes its line. A line the memory refuses is listed as `"<key>: <reason>"` and the rest is saved. An empty `name`, another `language` or a relative folder is `400` |
| `POST /onboarding/greeting` | `GreetingRequest {name?, call_name?, language?}` (absent: the saved `person` and `language`) | `200 Greeting {greeting, from: "model" \| "fixed"}`: the presentation's last line. A chat model already loaded in the engine (Light first) says one short warm line, told only the name and the language; no model is ever loaded for it (2 s to list, 12 s to answer). Otherwise, or when the reply is not one line of 4–160 characters without markup, the fixed line. Another `language` is `400` |

`Reference = { conversation_id } | { path } | { kind, id, name }`
(another chat as context; a file of the chat's project; an item of Open WebUI's composer, 1.40.0 on S2's
branch, whose kind `collection` or `file` is the knowledge «#» names, 1.37.0, as `GET /knowledge` lists it). As today (oracle-b17 cases 20-22): a knowledge base is searched in
Open WebUI itself through the Earendel bridge (`retrieve`: today's files handler and the person's
Documents settings), the query being the person's message with the tail the turn adds to it (the
language reminder and the rest); a knowledge file is chosen for like an attached file (whole when it
fits, its text from Open WebUI's record; else its first pages, or searched the same way). A cloud
model gets none, and Open WebUI is not asked for it. Since 1.48.0 the turn applies them: each named
knowledge is a source of the RAG template, numbered in the order the branch first names it (a
message's files first, then its references in order), `<source id="N" name="…"
resource-type="collection"|"file" resource-id="<Open WebUI id>">` once per passage, or a `text` item
with no id for a knowledge file's first pages, as an attached file's; the answer's `[n]` names it as
`{kind: "knowledge", knowledge_kind, knowledge_id, title, passages}`. A knowledge file counts in the
files' share and brings the attached-document note, as b17's filter treats it; a knowledge base does
not. All the knowledge to search goes in one `retrieve`. A search that runs longer than a moment
shows a `search_knowledge` step (`arguments {knowledge: [names]}`); one that cannot run (no Open
WebUI, no bridge, its error) shows that step `error`, naming what was not read, and the turn answers
without it; a knowledge file the search gave nothing for goes as its first pages, as an attached
file. Since 1.49.0 a folder is read too, in the same `retrieve`: `{kind: "folder", id, name}` (the
host's folder id is sent to Open WebUI as the Open WebUI folder it was imported from, any other id as
given) is expanded by Open WebUI into its files and searched; each file found is a source after every
other one, as b17 appends a folder's files to the turn's items, `{kind: "knowledge", knowledge_kind:
"file", knowledge_id, title, passages}`, with no attached-document note. A web page named with «#»
is attached by its address (`POST /attachments/url`, 1.50.0), as b17's composer did: its text is read
once, then, and kept with the chat; no turn fetches it again. Every turn gives a page attachment (one
attached by its address, or imported from an Open WebUI question that kept a page's text) whole, as
b17's page item `<source id="N" name="<address>" resource-type="text">`, outside the files' share
(b17's filter chose only for `file` items), with the attached-document note; the answer's `[n]` names
it `{kind: "web", attachment_id, url, title, passages}`. A `url` reference and any other item of Open
WebUI's composer with no text kept (a note) are stored with the question and not read. Compared with b17 byte for byte (template and query): cases 20, 22, 23, 30 (web page: the text kept at attach, at the first and a later turn, and in a chat imported from b17), 31 (folder). Not compared for a page: a saved chat's attached-files list (b17's case ran in a temporary chat), a page past the prompt's room, `search_document` on it (here it is indexed as any attachment), an address that is a file or a video. Not compared:
knowledge mixed with attached files or other chats, a knowledge table's own text (its record's text
is used), a knowledge file whose record cannot be read (searched here; b17 asked Open WebUI for it
whole), the attached-files list of a saved chat's question (b17's cases ran in temporary chats; the
list names files and chats only), an imported answer's knowledge sources (left out, §9).
Since 1.24.1 the turn reads the `{path}` references and the `@path` tokens of the message's text (the
picker writes `@path`, a path with spaces in backticks), each once, at most 8, from the conversation's
project (the one it names, else its last job's: the panels' folder), as the Open WebUI chat does
today (`at_references`): each file's text (24,000 characters each, 60,000 in all, the start when
longer) at the end of the person's message as content, not instructions; a file that cannot be read
(missing, outside the project, hidden, a link, over 1 MB, not text, no project yet) named with the
reason. A cloud model gets a project file's text only with the project's cloud consent; without it
the file is named and not sent. The note is for that turn only.

Since 1.36.0 a question keeps the references it was sent with (`Message.references`), and a
`{conversation_id}` stays context for every later turn of its branch, as the Open WebUI chat's
"Reference Chats" item does today (the frontend sends every such item of the branch again with each
message). At each turn the host takes the `{conversation_id}` references of the visible branch's
questions, each once in the order first named. It reads each chat's current branch as it is now, as
`get_sources_from_items` does: one `#### User` or `#### Assistant` line per message, then its text,
then a blank line. It numbers the chats from 1 and wraps each in `<source id="N" name="title"
resource-type="chat" resource-id="id">…</source>` (`get_source_context`). It puts them in Open WebUI's
`DEFAULT_RAG_TEMPLATE` and appends that to the system message after a newline, after the notes
(`apply_source_context_to_messages` with Earendel's `RAG_SYSTEM_CONTEXT=true`). Their room is taken
from the attached files' share before the files are chosen. A chat deleted since, or one with no
message, is left out, and the turn goes on; with none left, no template is added. A cloud model reads
them like the rest of the conversation (cloud-models.md §5 rule 3: no project consent for chat; the
same prompt path as a local turn, run live on a cloud turn with a scripted engine:
`docs/0.5.0/evidence/cloud-cited-chat-2026-12-04/`). A regenerated answer reads its
question's. An edit replaces the question's references as it replaces its attachments: a client keeps
them by sending them again, as today's edit keeps the message's files; a branch whose questions name
no chat reads none. The answer's `[n]` names its chat with a `sources` part (1.38.0); a chat imported
from Open WebUI keeps the chats its questions cited and its answers' sources (§9, 1.38.1). Named
chats that do not fit the model's window are never cut, as today: the turn is refused as too long
(the same message), with nothing sent, on every later turn of that branch (coordinator, 2026-12-04:
a cut would be a new behaviour, a separate decision). With a 32K window (qwen3.5:9b) that is past
about 27 KB of named chats.

Since 1.42.0 the branch's attached files go in the same template, as b17's chat sends them (recorded
in `docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/`, FILES.md, cases a and e). A text that fits
its share goes whole, byte for byte, as one `<source id="N" name="file name" resource-type="file"
resource-id="attachment id">`; a larger indexed one as the passages its question finds, each its own
`<source>` with the same `N` (its first pages as one, when its words find none). Since 1.43.0 the other
views are sources too, as b17 sent them (cases f to i): a table's card, a small table's own text, a
table the host could not prepare (the reason) and a file still being indexed (its first pages, cut at
its share) are `<source id="N" name="file name" resource-type="text">`, with no `resource-id`, as
`get_sources_from_items` writes b17's replaced `{type: "text"}` items. Files and chats share one
numbering from 1 in the order the branch's questions first carry them; within one question its files
come before the chats it names (v1 keeps them in two lists, so the order within one message that
b17's frontend kept is not known). Each file read is a `{kind: "file", attachment_id}` source of the
answer. In a saved chat (not a temporary one), each question that carries files or names chats opens
with b17's list (`add_file_context`): `<attached_files>\n` then one line per file, `<file type="file"
id="…" url="…" name="…"/>` (an upload's url is its id), then per chat `<file type="chat" id="…"
name="title"/>`, then `</attached_files>\n\n`, then the words. A photo is not listed (b17's photos
were not recorded). The question no longer carries a file's text nor its `[attached file: …]` line.
Differences from b17:
- on purpose: b17 gave every `text` item one shared number (their key is `N/A`: in case i two
  tables are both `[1]`), so `[1]` could not say which; here each has its own (coordinator,
  2026-12-04);
- a chat's line carries its title now, where b17 kept the title of when it was named;
- since 1.44.0 a searched file's passages are found as b17 finds a file's chunks, with the person's
  Documents settings (View › Admin › Documents, Open WebUI's `config` table, read at each turn and
  each indexing; Open WebUI's defaults without one): hybrid off, the `rag.top_k` passages nearest the
  question by meaning (cosine, the engine's `qwen3-embedding:4b`, the body b17 sends; since 1.45.3
  the question searched, by meaning, by words and by the reranker, is the person's last message as
  the model receives it, as b17 searches after Earendel's filter: a saved chat's `<attached_files>`,
  the words, the tail such as `[Earendel: answer in English.]`); hybrid on,
  the `top_k` by words and the `top_k` by meaning (`rag.hybrid_bm25_weight` 0 or 1: one side alone),
  scored again by cosine, those under `rag.relevance_threshold` dropped, the best
  `min(top_k, top_k_reranker)` kept; a file is cut at `rag.chunk_size` / `rag.chunk_overlap`
  characters when indexed (evidence: `docs/0.5.0/evidence/documents-search-2026-12-04/`). What
  remains different: the words side is FTS5's bm25 over the words a passage has, where b17's
  BM25Okapi always returned `k` chunks, matching or not (with hybrid on and weight 1 a question with
  no shared word gives no passage here, so the file's first pages); the cut is at whitespace, not
  Open WebUI's splitter (nor its Markdown headers); a file indexed with no vectors (the engine failed,
  or before 1.44.0) is embedded at its first question, before the answer, when the engine gives the
  question's vector (b17 embedded it at upload), else read by words; a changed chunk size
  applies to files indexed after it (b17 too, until a reindex); since 1.45.1 the person's external
  reranker (`rag.reranking_engine` "external" with a model, hybrid on) scores the candidates as b17's
  `ExternalReranker` does (`POST rag.external_reranker_url`, `{model, query, documents, top_n}`,
  `Authorization: Bearer rag.external_reranker_api_key`, the `results`' `relevance_score` by `index`),
  in place of cosine, then the threshold and `top_k_reranker`; a reranker that fails or gives another
  count of scores leaves the ensemble's order (uncut but for `top_k` under `top_k_reranker`), as
  b17's compressor does; with no `rag.external_reranker_timeout` it waits 30 s, where b17 waits
  without end (a b17 bug: a reranker that never answers held the turn; coordinator, 2026-12-04); b17's local reranker is not carried (offline it cannot load its model, and saving it
  turns hybrid off); a file read by words only (no vectors) is not reranked;
- two files with the same name are two sources, where b17 numbered a whole file by its name (to
  check against b17's chips).

Errors are `{"error": {"code": string, "message": string, field?: string}}` (`field` since 1.33.0: the
key a Controls patch got wrong, `system_prompt`, `params` or a parameter's name) with `400` (invalid), `401`, `403`, `404`,
`405` (a known path with another method), `409` (`id_reused`, also when a `client_message_id`
was already used by another command of the same conversation; since 1.14.0 `busy` when a command acts
on an answer still being written: continue, an answer's edit, a rating, a fork), `413` (too large),
`416` (a `Range` outside the file), `502`/`503` (Read Aloud's voice), `500`. **A send is never
refused as busy**: a send while a turn runs is accepted and `queued`, or given to the running job as a
correction (§6).

### 4.3 Terminals

The chat's terminal is the person's own shell on a pseudo-terminal on this Mac, as Terminal.app would
run it (the job's terminal is the Mac's own, founder 2026-11-30), with the Swift panel's rules
(ShellTerminal.swift):

- **Shell**: the account's login shell (else `$SHELL`, else `/bin/zsh`) started as a login shell
  (`-zsh`, as Terminal does), with its own session and controlling terminal.
- **Folder**: the project folder of `conversation_id` when it has one (§4.4), else
  `cwd`, else the preference `EarendelWorkFolder` when it is a folder (1.21.0), else the home folder.
- **Environment**: the host's, without Earendel's own variables (`EARENDEL_*`) and `OLDPWD`; then the
  person's variables: the preference `EarendelTerminalEnv` (1.21.0; `PATCH /preferences` refuses a line
  with a bad name, a reserved or Earendel's one, one that makes the shell run code such as `DYLD_*`,
  `NODE_*`, `EDITOR`, or one that looks like a secret's such as `*_KEY`, as today's app does) under the
  request's `env`, which wins (Settings › Workspace › Terminal), never `PATH`, `HOME`, `SHELL`, `PWD`, `OLDPWD`,
  `TERM`, `TERM_PROGRAM`, `USER`, `LOGNAME`, `TMPDIR` or `EARENDEL_*`; then `TERM=xterm-256color`,
  `COLORTERM=truecolor`, `TERM_PROGRAM=Earendel`, `SHELL`, `PWD`, `LANG` (default `it_IT.UTF-8`),
  `HOME`.
- **The project's Python**: when the folder has `build/venv` (where Arc's jobs install libraries), the
  shell is given `. build/venv/bin/activate` (fish: `source build/venv/bin/activate.fish`) as its first
  typed line, after its profile, so `python3 main.py` runs as it ran in the job.
- **Level** (`TerminalInfo.level`): the person's terminal level (Settings › Security, Arc's
  `terminal_level`), read when the terminal starts, as a job's commands run. «Open», the default, is
  the shell above (`level: "open"`). «Protected» and «Ask» are one fenced level for a terminal, since
  the person typing is the one «Ask» would ask (`level: "protected"`): the shell runs inside the
  project folder's sandbox exactly as a job's command at «Protected» (the project writable, the Mac's
  programs and the host's with the project's Python first, no network but its leased ports and the
  package registries through the host's proxy, nothing read or written outside the project and the
  tool folders, the Mac's apps not opened), with the PTY's own device and no other terminal. It is
  interactive but not a login shell (the system profile would put `/usr/bin` before the project's
  Python), its home is private (no dotfiles), and what it leaves running is ended when it ends, as
  after a job's command. It opens only in a conversation's project folder: otherwise `409
  no_project`. A shell that cannot be fenced is `503 unavailable`, never an unfenced one. «Strict» is
  not a setting (only the chat's own sandbox and tests use it).

Several run at once (at most 16); each lives until it is closed or the host stops. Nothing is stored:
a host that starts again has none. Whoever holds the session (§2) can type in it, which is no more
than the session already allows.

**Why SSE and `POST`, not a WebSocket**: output already resumes after a reconnect by `Last-Event-ID`
(one ordered byte stream, numbered), with the same session and origin rules as every other stream
(§2, §5), and the keys are small commands that need no ordering beyond the PTY's own. No new
dependency or protocol; the PTY is the system's own (`openpty`, libc).

| Method and path | Body | Answer |
|---|---|---|
| `POST /terminals` | `{conversation_id?, cwd?, env?, cols?, rows?}` (`CreateTerminal`) | `201 TerminalInfo` `{id, shell, cwd, cols, rows, created_at, conversation_id?, level, exit_code?}`. `cwd` an absolute folder, `env` `{name: value}`, `cols` and `rows` 1–1000 (default 80×24); otherwise `400 invalid`. An unknown `conversation_id` is `404`. A 17th is `409 too_many`. At a fenced level (above): `409 no_project` without a conversation's project folder, `503 unavailable` when the fence cannot be made |
| `GET /terminals?conversation=` | — | `{terminals: TerminalInfo[]}`, oldest first, ended ones included until closed; with `conversation`, only those opened for it |
| `GET /terminals/{id}` | — | `TerminalInfo`; `exit_code` once the shell has ended (128 + the signal when a signal ended it) |
| `GET /terminals/{id}/stream` | header `Last-Event-ID` or `?after=` | SSE: `event: output`, `data: {"data": base64}` (`TerminalOutput`, the PTY's bytes as they came: decode them, then feed a terminal emulator such as xterm.js), each with its `id`; the last frame is `event: exit`, `data: {"code": n}` (`TerminalExit`), then the stream ends. Comments every 2 s keep it open. About the last 1 MiB of output is kept: a client that reconnects with the last `id` it drew gets only what came after it; a new client gets what is kept |
| `POST /terminals/{id}/input` | `{data}` (`TerminalInput`): the keys as text, control characters included (`"\r"`, `"\u0003"` for Ctrl-C) | `204`; `400` without `data`; `409 ended` once the shell has ended |
| `POST /terminals/{id}/interrupt` | — | `204`: what runs in the foreground gets Ctrl-C (`SIGINT` through the PTY); `409 ended` once the shell has ended |
| `POST /terminals/{id}/resize` | `{cols, rows}` (`TerminalSize`), 1–1000 | `204`; the shell gets `SIGWINCH` |
| `DELETE /terminals/{id}` | — | `204`: the shell and what runs in its foreground are hung up (`SIGHUP`, then `SIGKILL` after 2 s) and the terminal is forgotten; its stream ends with `exit` |

An unknown `id` is `404`, another method on a known path `405`.

### 4.4 Project files (the workspace's Files panel)

The panel's tree, editor and previews, the terminal and the `@` picker read the conversation's
project folder, the one its next job works in (1.23.0): the project the conversation names
(`Conversation.project`, the composer's chip) when it is a project folder of this Mac, else its last
job's, as the host recorded it (`Job.project_dir`). A client never names a folder, only `path`: relative,
`/`-separated, without `.`, `..`, empty pieces or NUL (`400 invalid_path`). Every folder on the way is
opened from the project folder without following links, and a file is opened no-follow with one hard
link, so a link (to a file or a folder, on the way or at the end) is `403 outside_project`; it shows in
the tree as `kind: "link"` and is never listed through. `.earendel`, `.earendel-tmp`, `.git` and
`.DS_Store` are not part of the files: never listed, `403 restricted` when named. A conversation
without a job has no folder: `404 no_project` on every route below but the first. The rules are the
Swift panel's (ProjectPanel.swift, CodeEditor.swift); the host decides kind, line ends, «Open» and
writability, the client shows them.

| Method and path | Body | Answer |
|---|---|---|
| `GET /conversations/{id}/project` | — | `ProjectInfo {name?, dir?, exists, busy}`: `busy` while a job of the conversation runs (files are read-only then). `name` and `dir` are the named project's when it is one (§4.4). No project yet: `{exists: false, busy: false}` |
| `GET /conversations/{id}/project/tree?path=` | — | `ProjectTree {path, entries: ProjectEntry[], truncated}`: one folder (default the project folder). `ProjectEntry {name, path, kind: file\|folder\|link, size?, modified?, openable}`, folders first, then Finder's order (case ignored, numbers as numbers), at most 2,000. `openable`: a document the Mac may open in its app (text and source, images but SVG, PDF, JSON, CSV, RTF, audio, video), never a link, a script or an executable. `400 not_a_folder` for a file |
| `GET /conversations/{id}/project/tree?q=` | — | The same shape with `path: ""`: every entry whose path holds `q` (case and accents ignored), breadth first as the tree shows them, at most 2,000 of the first 10,000 seen; `truncated` when either limit stopped it |
| `GET /conversations/{id}/project/file?path=` | — | `ProjectFile {path, kind: text\|media\|binary\|too_large, text?, line_ends?: lf\|crlf\|mixed, media_type, size, modified, stamp, writable}` and `ETag: "<stamp>"`. `text`: UTF-8 without NUL, at most 10 MB, a BOM kept; CR LF on every line is shown as LF (`crlf`); mixed ends are shown as they are and read-only. `media`: images but SVG, PDF, audio, video, by name (read them from `content`). `writable`: text, not mixed, no job running. `400 not_a_file` for a folder |
| `GET /conversations/{id}/project/file/content?path=` | header `Range` (one span) | The raw bytes, `Content-Type` by name, `Accept-Ranges: bytes`, `ETag`, `Content-Security-Policy: sandbox`, `X-Content-Type-Options: nosniff`. `206` with `Content-Range` for a range; an open range gets at most 8 MiB (ask again from where it ended); `416` with `Content-Range: bytes */<size>` outside the file. A file over 8 MiB without `Range` is `413 too_large` |
| `PUT /conversations/{id}/project/file?path=` | `{text, line_ends?}` (`SaveProjectFile`); header `If-Match: "<stamp>"`, or `If-None-Match: *` to create a missing file | `200 ProjectFileSaved {path, stamp, size}` (`201` when created) and the new `ETag`. Written atomically (temporary, fsync, rename), with the file's own permissions and line ends (`text` comes with LF); `line_ends` (default `lf`) only for a created file. Never creates a folder (`404 not_found`). Refused: `428 precondition_required` without either header; `409 changed_on_disk` when the stamp is not the file's now (or the file went away); `409 exists` for `If-None-Match: *` on an existing file; `409 mixed_line_ends`; `409 not_text`; `413 too_large` over 10 MB; `423 project_busy` while a job of the conversation runs |

A `stamp` is opaque: compare it, never parse it. A client keeps the stamp it read and sends it back;
on `409 changed_on_disk` it reads the file again and lets the person choose (keep theirs: save with the
new stamp; take the disk's). Another method on these paths is `405`.

### 4.5 Arc's commands in a job

What the Terminal panel's «Arc's commands» shows: every command a job ran and its saved output, read
from the job's journal (`<project>/.earendel/journal/`, the journals whose `job_start` names the job)
on request, never in the stream. `Job.steps` stays what the conversation draws (the last 60, no output).

| Method and path | Body | Answer |
|---|---|---|
| `GET /jobs/{id}/commands` | — | `JobCommands {job_id, commands: JobCommand[]}`, oldest first, those still running last. `JobCommand {call_id, command, check_passed?, cwd?, profile?, path?, started_at?, ended_at?, exit_code?, timed_out, cancelled, running, output_id?}`: `command` as run (empty for a host check, which `profile` and `path` name); `output_id` once its output is saved. A journal already pruned gives none. A host that does not read journals is `503 unavailable` |
| `GET /jobs/{id}/commands/{output_id}/output?tail=` | — | `JobCommandOutput {output_id, text, size, truncated}`: the last `tail` bytes (default 16384, 1–262144) of the saved output, from a whole character, invalid UTF-8 replaced. The saved output is what the journal keeps: `$ <command>`, its output (the first 64 KB and the last 192 KB), `[stderr]` and its error output, `[exit N]`. An `output_id` that is not one of this job's is `404` |

### 4.6 The shell's key (N12.31, 1.15.0)

A page may tighten Arc's limits but never loosen them alone: the person confirms that in the
shell's own dialog. The Tauri shell makes 32 random bytes at each launch, keeps them in memory, and
starts `earendel-host` itself with them on a pipe: `EARENDEL_SHELL_KEY_FD` names the descriptor
(3). The host reads exactly 32 bytes before anything else, closes the descriptor and removes the
variable (no job command inherits either); a short or failed read stops it with exit code 78 and
the reason in its log. `mac-setup.sh` with `EARENDEL_SHELL_STARTS_HOST=1` prepares only the engine
and the models and starts no host. A host started with no key (the 0.5.x Swift app, the bench,
tests) holds nothing and applies every change, as before.

The shell sends the key back as 64 lowercase hex characters in `X-Earendel-Shell-Confirm`, with no
`Origin` and no `Sec-Fetch-Site`, compared in constant time; the header is never among those an
allowed origin's preflight accepts. Flow: the page's `PATCH /arc-settings` answers `409
needs_confirmation` with `change_id`; the page calls the shell's `confirmChange(change_id)`; the shell
reads `GET /settings/pending/{id}`, shows `title` and `text` (the host's words, never the page's) and
on yes sends `POST …/confirm`; the page reads `GET /arc-settings` again.

«Allow always» on a command card is the same loosening: with the key, the command runs this once
and its addition to `allow_commands` is held. The old `POST /earendel/commands/{id}` answers
`{allowed: true, always: false, change_id, expires_at}`; a v1 card's answer cannot carry it, so
`GET /arc-settings` lists every held change under `held: [{change_id, expires_at, changes}]` for
the page to offer the app's confirmation. On the shell's yes the command is added to the list as it
is then. The dialog's `text` shows page-chosen values with their control characters escaped, so a
command's own line breaks never make a line of the dialog.

The same key manages external clients (N12.25): `POST /earendel/clients/approve` and `/revoke`
`{client_id}` with `X-Earendel-Shell-Confirm` (no `Origin`, no `Sec-Fetch-Site`; a wrong key `403
{"reason": "shell_key"}`) approve or revoke for the local person, with no Open WebUI login. Such a
client's calls to the host's own allowed routes (sessions, artifacts, routines, agents) go as the
local person with the chat's session, inside the host; `/earendel/clients/self` says `approved`.
Open WebUI's routes (`/api/…`) answer it `503 {"reason": "open_webui_login_required"}` unless the
0.5 Swift app has bound its login. A page lists clients (`GET /earendel/clients` with the chat's
session) but never approves or revokes them. This guards against a page,
not against a job's own commands at the open terminal level, which can write `arc-settings.json` or
start a host without a key: the Protected level is for that.

### 4.7 Temporary chats (1.39.0)

Today's «Temporary chat» (the composer's `/temporary`, `?temporary-chat=true`) is never saved: Open
WebUI writes nothing of it to its database, lists it nowhere, makes no title, tags or follow-ups for it,
and it is gone when the page goes. v1's temporary chat is a conversation the host keeps only in its
memory:
- `POST /conversations {temporary: true}` gives `Conversation {id: "temporary:<id>", temporary: true}`.
  Every route of a conversation works on it as on a saved one: `GET`, its stream (replay included),
  sends, stop, edit, regenerate, continue, answer edits, ratings, cards, jobs, `DELETE`. A client may
  send the id encoded (`temporary%3A…`).
- It is never in `GET /conversations` (archived or not), `GET /search`, `GET /turns` or the app stream
  (`/stream`); `chat.db` and the store's folder never hold it. While it works it counts where the host
  counts working chats (the status bar's rows, the engine's users, the routines' waits).
  `PATCH` with `archived`, `pinned` or `folder_id`, and `POST …/fork` (it would save it), are `400`.
- Its turns read the person's settings (Controls, variables, language) and may cite saved chats, as a
  saved chat's turns do. A saved chat cannot cite it (`400`): the saved question would keep its id and
  the saved answer its title. Memoria is read as in any chat, and nothing is written to it (since 1.40.0):
  «salva in memoria», «ricorda» and the `ricorda` tool keep and propose nothing, no card, and the model
  is told the chat is temporary (before, they wrote to the person's profile on disk); its own switch
  stays on the chat, with no marker on disk.
- A file for it is uploaded with `X-Conversation-Id: temporary:<id>` (a file uploaded without one is
  the person's, and a temporary chat's send does not find it). Its bytes are kept beside the store's
  folder (`<chat folder>-temporary/`), emptied at every start.
- It ends with `DELETE` (the page sends it when it closes or opens a saved chat, as today's page drops
  it) or when the host stops: after a restart `GET` is `404` and the client starts a new chat.
- «Save Chat» (1.41.0): `POST /conversations/temporary:<id>/save` with `{id?}` (or no body) makes it a
  saved chat, whole: a new conversation id (the given one, else the host's), every message with its id,
  its files with their bytes (read again for search), its cards and jobs; `201 Conversation`, and
  `conversation.created` on the app stream. The id always changes: `temporary:` is what keeps a chat in
  memory, so a saved chat never carries it. A stream still open on the temporary id gets
  `conversation.saved {id, conversation}` (the temporary id and the saved chat) and then ends. Nothing
  the temporary chat refused is written when it is saved (Memoria), and its messages are copied as they
  are. The temporary chat is then gone (`404`), its files' bytes out of `<chat folder>-temporary/`. Asked again with
  the same `id`, `200` with the saved chat. While it answers, or a job runs, or a card waits: `409 busy`.
  A saved chat is `400`.
- A job of it runs as a saved chat's does (not run yet on a temporary chat); what the host writes for
  any job (its journal and run folder) is written for it too, as for today's temporary chat's job.
- Cards, jobs, Arc's files and the conversation's own stream work by their ids as in a saved chat; its
  events reach only that stream (the app stream says nothing of it), so a client follows it there.
- A client shows `/temporary` when the host speaks 1.39.0 or later (there is no other flag) and reads
  `Conversation.temporary`.

### 4.8 Review, undo and redo of a job (1.45.6)

What the Changes panel's Undo does: the review of a job's project folder and the undo and redo of its
jobs, by the same controller and journal as `/earendel/projects/review{,/restore,/redo}` (the job's
project is `chat/<name>`, checked as there: a folder the chat's jobs made, the local person's). The
journal names its jobs by its own ids; these routes name them by the chat's job ids (each journal's
`job_start.chat_id`).

| Method and path | Body | Answer |
|---|---|---|
| `GET /jobs/{id}/review` | — | `JobReview {project_id, job_id, started?, ended?, outcome?, request?, files: ReviewFile[], changed_outside, open_intents, restorable, restorable_skipping, history: ReviewJob[], redo: ReviewJob \| null}` for the job's folder: `job_id` is the last job that changed files there (null when none did), which may be another job than `{id}`; `history` the jobs that can still be undone, newest first (at most 20); `redo` the last undo when it can be redone. `ReviewFile {path, op (added, deleted, modified), before_sha256?, after_sha256?, current_sha256?, changed_outside, plus, minus, diff, diff_truncated}`: the diff from before the job to the file now (null when the copy from before is missing). Times in ms |
| `POST /jobs/{id}/undo` | `UndoJob {skip_changed?, through_job_id?}` | `{id}` is the newest job the review showed. Alone: `JobUndo {project_id, job_id, restored: [{path, op (removed, recreated, reverted)}], skipped}`. With `through_job_id` (a job of `history`): that job and every newer one are undone, newest first, `JobUndo {project_id, job_id, undone: [{job_id, restored, skipped}], stopped?: {job_id, reason, paths}}`; the jobs undone before a stop stay undone. `job_id` is always the oldest job undone (`through_job_id`, else `{id}`), as `/earendel/projects/review/restore` answers. `skip_changed`: files changed outside Arc stay and are listed in `skipped` |
| `POST /jobs/{id}/redo` | `{}` | `JobRedo {project_id, job_id, redone: [path]}`: `{id}` is the review's `redo.job_id`; its files go back as the job left them |

Refusals touch nothing. An unknown job is `404 job_not_found` (a missing route stays `404 not_found`).
A body with another field or a wrong type is `400 invalid`. While a job of the chat runs in the same
folder, undo and redo are `423 project_busy` (the review still answers). The journal's refusals are
`409` with `error.code` = the reason and `paths` (top level) = the files that blocked it:
`not_last_job` (the screen is stale, or `through_job_id` is not in this folder), `changed_outside_arc`,
`job_interrupted_during_write`, `snapshot_missing`, `nothing_to_redo`, `newer_job`, `workspace_refused`
(also: the job's folder is gone or is not one of the chat's projects) and `journal_unreadable`. A host
that does not read journals answers `503 unavailable`.

Every undo and redo that changed files is told on the streams (1.47.0), whoever asked: these routes,
or another client on the same controller (the app's `/earendel/projects/review/restore` and `/redo`,
which name journal ids). `job.undone {project_id, job_ids}` names the chat's jobs undone, newest
first; `job.redone {project_id, job_id}` the job redone. Each goes to the conversation of its jobs and
to the app stream, so a view that shows them (the chat, the Changes panel, another window) reads them
again; a temporary chat's go to its own stream only, as all its events (§4.7). A refusal, an undo
that stopped before undoing any job, and jobs the chat did not start send nothing.

The store keeps it too (1.56.0): each job of `job.undone` gets `Job.undone: true`, and `job.redone`
clears it, before the event is sent, so a view loaded later shows the job «Undone» (0.5's Activity:
undone wins over delivered). The undo also puts the project's ARC.md back to its version from before
the job (none: it goes), keeping the person's current «## Your notes»; the redo puts the job's
version back, notes kept as well. ARC.md is never one of the job's files and never refuses an undo.

### 4.9 Git in the project folders (1.61.0)

Repositories, branches and worktree lanes as Hermes' desktop has them (docs/design/git-worktrees.md).
A lane is a linked worktree at `<main checkout>/.worktrees/<slug>` on its own branch; its project id
is its path under the projects folder (`chat/<name>/.worktrees/<slug>`), so a chat works in a lane by
naming that id in `Conversation.project`. The host never fetches, pulls or pushes. A read names
`?project=<id>` or `?conversation=<id>` (the folder its next job works in); a change names `project`.

| Method and path | Body | Answer |
|---|---|---|
| `GET /git/status` | — | `GitStatus` (`repo: false` for a folder that is not a repository, `git_missing` without git on this Mac) |
| `GET /git/worktrees` | — | `GitWorktrees {worktrees: GitWorktree[]}`, the main checkout first |
| `GET /git/branches` | — | `GitBranches`: local heads, then remote-tracking refs with no local branch, newest first |
| `GET /git/base-branches` | — | `GitBaseBranches`: local and remote-tracking refs, newest first, the default flagged |
| `POST /git/worktree` | `AddWorktree {project, branch?, base?, existing_branch?}` | `WorktreeOpened {project, path, branch}`. A folder that is not a repository is made one first (`git init`; the first commit holds its files, what jobs generate left out). A taken branch name opens that branch. In a person's own repository (a project added in place) every branch Earendel makes starts with `earendel/`, and their own branches are bases only (`409 not_earendel_branch`); one without a commit is `409 no_commits` |
| `POST /git/worktree/remove` | `RemoveWorktree {project, force?}` | `GitDone`; the branch stays. A dirty lane without `force`: `409 worktree_dirty`; anything that is not a lane: `409 main_worktree` |
| `POST /git/merge` | `MergeWorktree {project}` | Earendel's own (Hermes has none), offline: the lane's branch into the branch of the folder it came from (a project made in a person's own repository: into the branch checked out there). `GitDone {branch, commit}`. Nothing is touched when the lane has uncommitted changes, a new untracked file included (`409 uncommitted`), has nothing the target lacks (`409 nothing_to_merge`), the target has (`409 target_dirty`) or the merge would conflict (`409 merge_conflict`, the files in `error.paths`) |
| `POST /git/switch` | `SwitchBranch {project, branch}` | `GitDone {branch}`; git's refusal (uncommitted changes in the way) is `409 git_refused` with git's words |
| `POST /git/commit` | `GitCommit {project, message}` | `GitDone {commit}`; everything is committed when nothing is staged |

A change while a job works in the folder (or a lane inside it) is `423 project_busy`; no git: `503 git_missing`.

## 5. The event stream

Two streams, the same format:
- `GET /conversations/{id}/stream`: every event of that conversation.
- `GET /stream`: app-wide events (the conversation list, approvals, jobs, turns started and finished
  in any conversation), so a sidebar or a notification needs one connection.

Each event is:

```
id: <seq>
event: <type>
data: {"seq":<seq>,"type":"<type>","conversation_id":"…","at":<ms>,"data":{…}}

```

- **`seq` is per stream, persisted, gap-free and strictly increasing**: the conversation stream
  numbers its conversation's events 1, 2, 3…; the app stream has its own numbering. A client that
  sees `seq` jump by more than one has missed events and must reload the snapshot.
- **Snapshot then replay.** `GET /conversations/{id}` returns the state and its `seq`. Opening the
  stream with `after=seq` (or `Last-Event-ID: seq`) delivers exactly the events after it, then live
  ones. Switching chats is: snapshot, stream after its seq. Reconnecting is: stream after the last
  seq seen.
- The host keeps a conversation's events at least until its turns end and 24 hours have passed; it
  may then drop a prefix. A stream opened after a dropped seq starts with `snapshot_required` and the
  client reloads the snapshot.
- The first event of every connection is `hello` (`{protocol, seq}`, not numbered: no `id:` line),
  and the host sends a comment line (`: keep-alive`) about 250 ms after each event (and after
  `hello`) and then every 2 s without events. A page's fetch reader (WebKit) may hold the last chunk
  until another write arrives; the comment releases it, so a lone event (a Stop's `turn.finished`)
  is not left waiting. Clients ignore lines that start with `:`.

### 5.1 Conversation stream events

| type | data | when |
|---|---|---|
| `conversation.updated` | `Conversation` | title, pin, archive, folder, project, model, current branch changed |
| `message.created` | `Message` | a user message, or an assistant message (status `queued` or `running`) |
| `message.updated` | `Message` | status, resolved model or attachments changed, and once when it reaches a final status (complete content) |
| `part.added` | `{message_id, index, part}` | a new part (a tool call starts, a file, a job card, an approval card, a notice) |
| `part.updated` | `{message_id, index, part}` | a part changed (tool call finished with its output, thinking duration set) |
| `text.delta` | `{message_id, index, text}` | text appended to the text part `index` |
| `thinking.delta` | `{message_id, index, text}` | text appended to the thinking part `index` |
| `turn.started` | `{message_id, model, path?}` | Arc starts on an assistant message; `path` is informative only (`"chat"`, `"project"`, `"file"`, `"command"`) and clients must not depend on it |
| `turn.activity` | `{message_id, preparing_file: boolean}` | A transient hint for a direct attachment. No arguments. Clear on false or when the turn ends. |
| `turn.finished` | `{message_id, status, error?, usage?}` | always exactly once per started turn, also after Stop (`status: "stopped"`) |
| `job.started` | `Job` | a project job began |
| `job.progress` | `{job_id, progress: JobProgress}` | Changed counters at most once per second. Transitions into or out of file preparation arrive immediately. |
| `job.update` | `{job_id, update: JobUpdate}` | append an interim reply in the current project chat |
| `job.step` | `{job_id, step: JobStep}` | a journal row (tool call, command, check, note) began or ended |
| `job.file_changed` | `{job_id, change: FileChange}` | a project file changed |
| `job.correction_received` | `{job_id, message_id}` | a message sent while the job ran was given to the job |
| `job.finished` | `Job` | the job ended: `delivered`, `stopped` or `failed`, with `delivery` |
| `job.undone` | `{project_id, job_ids}` | jobs of the conversation were undone (§4.8), by this chat or another client; the chat's job ids, newest first (1.47.0) |
| `job.redone` | `{project_id, job_id}` | the last undo of the job's folder was redone (§4.8, 1.47.0) |
| `approval.requested` | `Approval` | a card waits for the person |
| `approval.resolved` | `Approval` | answered, expired or withdrawn |
| `attachment.updated` | `Attachment` | its text became readable for search (`text_status`), or Arc replaced the file it wrote (§3.3) |
| `conversation.saved` | `{id, conversation: Conversation}` | the temporary chat `id` was saved as `conversation` (1.41.0): its stream's last event, then the stream ends |
| `snapshot_required` | `{reason}` | the stream cannot replay from the asked seq |

### 5.2 App stream events

`conversation.created`, `conversation.updated`, `conversation.deleted` (`{id}`), `turn.started`,
`turn.finished`, `job.started`, `job.finished`, `job.undone`, `job.redone`, `approval.requested`,
`approval.resolved`, `settings.updated`, `models.updated`, `snapshot_required`: the same `data` as above, each carrying
its `conversation_id` when it has one. `preferences.updated` (1.21.0): the whole `Preferences` after a
change, on the app stream only. `import.updated` (1.51.0): the whole `ImportStatus` (§9) once the
source's chats are counted, after each chat and when the import ends, on the app stream only.

## 6. Turn rules (testable)

1. **One turn at a time per conversation.** A send while a turn runs makes the user message and a
   `queued` assistant message; it starts when the earlier turn finishes. Exception: when the running
   turn is a project job, the message goes to the job as a correction (`job.correction_received`),
   and successive follow-ups remain on one branch. The model may call `send_message_to_user`
   between operations. The host anchors public text to the last message the model received
   or to the original assistant card before any follow-ups. A later question can arrive during
   generation. A reply leaves both the turn and the job running. Clients display it as plain
   text after `after_message_id` and restore the list from a snapshot. Only an explicit call
   writes an update. Reasoning, tool output and journal notes stay in their own channels.
2. **Stop always ends in an event.** `POST …/stop` answers `202` at once. Every running and queued
   turn of the conversation then gets `turn.finished{status:"stopped"}` (queued ones without having
   started), every running job `job.finished{status:"stopped"}`. Text written before the Stop stays.
   A Stop with nothing running answers `202` with empty lists and emits nothing.
3. **A send right after a Stop is never refused**: it is queued behind the turn that is ending.
4. **Regenerate and edit add siblings**; `current_message_id` moves to the new branch; nothing is
   deleted.
5. **Fidelity**: the bytes of a message's text and of every attachment are stored and returned
   unchanged (`--`, `"`, `'`, tabs, CRLF and a CSV's separators and decimal commas included).
6. **Delivery shows facts.** No field says "verified" or judges the result.
7. **The path does not leak into the contract.** Whether a turn was routed by rules, a classifier or
   one agentic loop, the client sees the same events; `turn.started.path` is a hint for display only.

## 7. Agentic turn

Every message goes to Arc as one conversation: the host builds the model's messages from the
visible branch (with the context budget and attachment cards), offers Arc its tools, and runs the
loop until Arc answers. Tools in v1: `start_project` (a project job, §3.5), `write_file` (a file to
download), `run_command` (a command on attached files), `search_document`, `query_table`, `view_file`
(images to a vision model), `search_web` and `fetch_url` (when web search is on), `ask_person`,
`remember` (memory proposal), connector tools. Each tool call is a `tool_call` part; a tool's own
cards are approvals; a job is a `job` part. In the model call that starts a job, the model's text is
not the answer: the job decides what it makes and reports it, so the host writes what 0.5's chat wrote
before a job («Preparo il progetto locale.», in the app's language) after what earlier calls of the
turn said. A new job's folder is named from the person's request (what the job's brief is made of),
not from `start_project`'s `task` (0.6.0-rc.1: the model, thinking off, promised «Orbital Dash» in
mixed languages and named the folder after it; the job made «Monete dal Cielo»).

## 8. Files the host keeps

`~/Library/Application Support/Earendel/chat/`:
- `chat.db`: SQLite (WAL) with `PRAGMA user_version` migrations; conversations, messages, parts,
  attachments metadata, folders, jobs, approvals, events, the FTS5 and `sqlite-vec` indexes.
- `files/<sha256[0:2]>/<sha256>`: attachment bytes, one copy per content.
- `session-token`.

The backup (`earendel-setup backup`) includes `chat.db` and `files/`.

## 9. Import from Open WebUI

`earendel-host chat import-open-webui --from <webui.db> [--uploads <dir>] [--dry-run]` (and at the
first start of 0.5.0) reads Open WebUI's database **read-only** (SQLite backup API into a private
copy) and writes every chat (whole tree), its files' bytes, folders, titles, pins, archive state and
timestamps into the new store. It is idempotent: a chat already imported (by its Open WebUI id) is
skipped unless `--update`; a second run adds nothing. It reports counts per kind and every item it
could not carry with the reason. Open WebUI's database and uploads are never written.
At the host's start (`chat_v1::start`), when the support folder's `open-webui/webui.db` exists
(`EARENDEL_OPENWEBUI_DATA` when set) and the chat folder's `open-webui-import.json` does not say
`done`, the host runs the import in the background with `open-webui/uploads`
(`import::open_webui_once`); each chat appears in the list as it comes (`conversation.created`).
The app sees it (1.51.0): `ImportStatus` — `state` (`running`, `done`, `failed`), `chats_done` of
`chats_in_source` while it runs, then `chats_imported`, `chats_skipped`, `messages_imported`,
`files_imported`, `files_missing`, `failed` (`{chat_id, title, reason}` per chat not carried) and
`error` (why the source could not be read) — as `import.updated` on the app stream and from
`GET /import`. How it ended is written as `open-webui-import.json` and read back at the next start.
`done` (every chat here) is never run again by a start; `failed` is shown with its cause and run again
at the next start, which adds only what is missing. Open WebUI runs beside the host and may be writing
its database, checkpoints included: the import reads a snapshot SQLite's `VACUUM INTO` writes from a
read-only connection (`mode=ro`: the database stays byte for byte as it was; SQLite may create the empty
`-wal` and `-shm` a WAL database needs when nothing holds it open, 1.51.3), one consistent state of it; a snapshot whose chats the source did not hold before or
after it is taken again (5 times; then `failed`, code `busy`). A chat counts only once read back: its
files' bytes are written and read back first, then its rows in one transaction, read back before it
commits; at the end every chat of the snapshot is in the chat or in `failed` with its cause. A stopped
run loses and duplicates nothing and leaves no row naming a missing file: a chat already here is
skipped, and a chat gets the same conversation id in every run, so a reference to a chat cited before
the stop opens it after. Tests: `host/crates/chat/tests/import.rs` (progress, count and failure; a chat
that could not be written; a stopped run; a source written while read, against an invariant of its
writer) and `host/crates/host/tests/chat_first_start_import.rs` (the host's start
on a 0.5-shaped support folder; 6c, rc.1 row 10.35).
A chat cited with Reference Chats (a `{type: "chat", id}` item in the question's `files`) becomes the
question's `references` entry for the conversation that chat was imported as, by an earlier run or
later in the same one; a cited chat that is not in the source is dropped, as today's turn reads
nothing for it. An answer's `sources` become its `sources` part, numbered as Open WebUI numbered the
`<source>` blocks (one number per distinct source id, files included), a chat not imported with its
title and no id (1.38.1). Since 1.45.0 its files too: a file (`type: "file"`) and a file b17 replaced
with a card or text (`type: "text"`, `earendel_file_id`) become `kind: "file"` sources with the
attachment their question brought over (none when that file was missing); each source's `passages` are
its `document` entries, what b17's model read. b17's text items share one number (`N/A`): two such
sources of one answer keep it, so one `index` can name two files there (test: b17's own database of
the oracle rig, cases e and i, `host/crates/chat/tests/fixtures/b17-cited/`). A web search's results
and other kinds are left out.
Every other item of a question's `files` that is neither a file nor an image (a note, a folder, a
knowledge collection, a web page by its url, and any later kind) becomes a `{kind, id, name}` reference,
once per question; an answer's such items are dropped. A web page attached in Open WebUI is saved as a
`{type: "text"}` item with its text inline and no file id: that text comes over as the question's
attachment (`text/plain`, the page's name, its `url`); without text it is a reference by its url. The
same file on two questions of one chat is an attachment of each (before 1.40.0 the chat failed) (1.40.0).

## 10. Versions of the generated types

`contract/chat/v1/index.ts` exports every type and `PROTOCOL_VERSION`. A test fails when the
committed files differ from what the Rust types generate; regenerate with
`cargo run -p earendel-chat --features ts --bin chat-contract`.

## 11. What v1 does not cover yet

`POST /jobs/{id}/undo` is named in the inventory and will be added as a minor version (the voice:
`POST /voice/speak` is in 1.14.0, `POST /voice/transcribe` and `POST /voice/log` in 1.26.0). A voice
call is the client's: it records, sends the text with an ordinary send, reads the answer a sentence
at a time with `POST /voice/speak` and stops reading when the person speaks over it
(`settings.voice.interruption`).

## 12. Changes

- 1.67.0 (2026-12-22) adds optional `tools.project_job` to an initial message send.
  True starts work in the conversation’s project, creating one if none is selected.
  It stages only local uploads on this message. Workspace, temporary and busy chats do
  not support this action. Existing project permissions, cloud approval and terminal
  settings still apply. The flag is not replayed for subsequent sends, edits, retries
  or automatic restart. Older clients omit it and retain normal chat routing.
- 1.66.0 (2026-12-21) adds the optional `Job.updates` and `job.update` for replies during
  native project jobs. The event and snapshot represent the same ordered list.

- 1.65.0 (2026-12-15) adds `helix` and `caldera` to `EarendelTheme` and `custom` to
  `EarendelAccent`. `Preferences` and `PatchPreferences` include `EarendelCustomAccent`
  (six sRGB hex digits preceded by `#`, default `#7C5CFC`) and `EarendelHighContrast`
  (boolean, default `false`). The client adjusts the visible shade and keeps the original value.
  An opening answer can replace its provisional title through the existing
  `conversation.updated` event. An explicit title takes precedence.
- 1.64.0 (2026-12-15) adds optional `Usage.cached_tokens` (the prefix reused in addition
  to newly evaluated `prompt_tokens`) and `Usage.first_token_ms` (elapsed from the first
  model request to the first streamed reasoning, text or tool chunk). Counts reflect
  the last model call, including after tool use. The timer belongs to the first output
  of the turn. It excludes later project execution and client rendering.
- 1.63.0 (2026-12-14) adds optional `check_passed` to job commands. It is true only
  for a current-file `run_check` with a successful command and a matching successful
  tool result. Older hosts and incomplete checks omit it. Exit zero alone is insufficient.
- 1.62.0 (2026-12-14) introduces the conversation-only `turn.activity` event during a streamed
  file call, and `preparing_file` and `preparing_edit` phases for jobs. These are transient hints
  that an actor is preparing arguments. Execution, files and changes remain separate observations.
  A fresh snapshot can omit an in-progress chat hint. A client must clear it on completion, failure,
  cancellation or a conversation change. A model that supplies only completed calls can omit it.

- 1.0.0 (2026-12-03): first version.
- 1.0.1 (2026-12-04): CORS for the allowed origins (§2); `405`, `416` and the reused
  `client_message_id` case listed (§4.2); content served sandboxed (§3.3);
  `conversation.created` is on the app stream only, as §5.2 already listed (a conversation's own
  stream starts with its first change). No type changed.
- 1.54.0 (2026-12-06): `Delivery.headline` (§3), the host's first sentence of a delivery as 0.5's
  answer began (what happened, then what was made and how to open or run it), in the app's
  language when the job delivered. Optional; nothing else changed.
- 1.56.0 (2026-12-09): `Job.undone` (§3.5, §4.8): `true` from an undo of the job until its redo,
  kept in the store, so a job card and the Activity page say «Undone» after a reload; the undo and
  redo also put the project's ARC.md back, keeping the person's notes. Optional. Also, no type
  changed: a run-only job's `Delivery.headline` carries Arc's answer after its first sentence (§3).
- 1.55.0 (2026-12-08): `ModelChoice.state` (§3), an Arc level's state in the engine (`loaded`,
  `downloaded`, `downloading`, `queued`, `on_request`…), so the picker says which level is in memory,
  which loads when used and which is still to download, as 0.5's Settings › Models did. A level kept
  for a download on request is `available: false`. Optional; nothing else changed.
- 1.61.0 (2026-12-10): `Delivery.runs` (§3): each distinct command the job ran after its last edit,
  with its last 12 lines and exit code; `DeliveredRun.exit_code`, set in `runs` only. Optional; nothing
  else changed.
- 1.60.0 (2026-12-10): `/preferences` keeps the sidebar's projects (§4.2): `EarendelProjectOrder`,
  `EarendelProjectNames`, `EarendelProjectsFolded` and `EarendelProjectsShowAll`, added to `Preferences`
  and `PatchPreferences` (preferences saved before read them empty and `false`). `EarendelSessionGrouping`'s default is `project`: a saved
  row without the key reads it; a row saved by any earlier change holds `date` and keeps it. Also, no
  type changed: a folder a chat job makes keeps the person's first words as its name
  (`.earendel/project.json`), which the host's `/earendel/projects` and `/earendel/projects/choices` show
  for `chat/` projects instead of the folder's slug.
- 1.59.0 (2026-12-10): `Delivery.run` (§3): the delivered program's run the details quote, with all
  it printed, so the card shows the output on its face (rc.18 gate: «mostrami l'output» showed the
  table only inside «What Arc did»). Optional; nothing else changed.
- 1.58.0 (2026-12-10): `Delivery.limit` (§3): the limit a job stopped at before finishing, so its card
  says «Stopped at the turn limit» and not «Delivered». Optional; nothing else changed.
- 1.57.0 (2026-12-09): `FileChange.plus` and `minus` (§3): the lines the whole change added and removed,
  from the job's journal when it ends, so «Changed N files +X −Y» is true beyond the 12 diffs kept for
  display, as 0.5's answer line «N files · +X −Y». Optional; nothing else changed.
- 1.56.0 (2026-12-09): `JobStep.kind` `thinking` (§3): one model turn of a project job reasoning, `title`
  its first sentence, `detail` the reasoning (its last 12,000 characters), `running` while the model
  thinks; the step grows in place (same `seq`), written at most once a second. 0.5's live job answer
  showed each turn's reasoning; the 0.6 card showed only the steps. Over the 60 rows a job keeps, a finished
  turn's reasoning goes first, the oldest first, so it never pushes out a step that ran. A new enum value.
- 1.53.0 (2026-12-06): the composer's tools menu as 0.5 had it (§3.8): `GET /tools` lists the
  file tool, Connectors and Past sessions with their defaults; send, edit, regenerate and continue
  carry `tools.ids`, and the turn offers only the chosen ones. Connectors and the sessions search
  now run in the native turn (before, only Open WebUI's MCP client reached them). An unknown id is
  `400 invalid`. Edit, regenerate and continue also take `tools.web_search`.
- 1.52.0 (2026-12-06): an answer says the reasoning it ran with: `Message.reasoning` (type
  `ReasoningUsed`), `chosen` the level the send or the chat named (`null` for Automatic) and `used`
  what the turn applied: `off`, `on` for a plain switch, else the level's id. Set when the turn
  starts, so a running answer has it; absent on questions and on every answer saved before.
- 1.51.3 (2026-12-06): Automatico holds the level the composer shows for it: the person's
  `reasoning_default` in Settings, else the model's `chat_default` in the engine's table
  (`GET /earendel/reasoning`; Qwen4 `high`), and only without either decides per message (1.23.1).
  Before, the host always decided per message, so under «Auto · Qwen4 · High» a short sum went out
  with thinking off (6a's live loop). 0.5's page sent this level itself. The import reads a 0.5
  database nothing holds open (no `-wal`, no `-shm`): its read-only connection no longer forbids the
  shared-memory index (`readonly_shm`), which made it «unable to open database file» (rc.4). No type
  changed.
- 1.51.2 (2026-12-05): `EarendelTranscriptView` defaults to `reasoning` (6a, rc.4): a new Mac and
  preferences saved before 1.24.0 read it. Preferences saved since 1.24.0 keep the value they hold,
  as for 1.45.4. No type changed.
- 1.51.1 (2026-12-05): pinning and unpinning no longer touch a chat: `updated_at` and `last_read_at`
  stay, so it keeps its place in the list and its age (6c's rc.1 row 1.15, «Opening or pinning a chat
  keeps its place»). This departs from 0.5's Open WebUI, whose toggle_chat_pinned_by_id set both to
  now (an unpinned chat jumped to the top as «now»). Archiving and folder moves still touch it. No type
  changed.
- 1.51.0 (2026-12-05): the import of a 0.5 install's chats at the first start is shown to the app:
  `GET /import` and `import.updated` (types `ImportStatus`, `ImportState`, `ImportFailure`); it runs
  again at each start until `done`, the source is read through a `VACUUM INTO` snapshot, each chat is
  read back before it counts, and a stopped run keeps references to the chats it had not reached (§9). `Report.failed` is `ImportFailure[]`.
- 1.50.0 (2026-12-05): a «#» web page is read once, when attached, and kept with the chat, as b17
  (oracle case 30): `POST /attachments/url` reads it with Open WebUI's loader (`process/url`,
  `process=false`), else the host's reader; a page attachment goes whole as b17's page item and its
  `[n]` is `{kind: "web", attachment_id, url}`. A `url` reference is no longer fetched at each turn: it
  is not read. The web chat attaches a typed address with `POST /attachments/url`.
- 1.49.0 (2026-12-05): «#» web pages and folders read in a turn (§4, `Reference`): `SourceKind`
  gains `web`, `Source` gains `url`. A web page is fetched by Open WebUI and given whole; a folder is
  expanded by Open WebUI into its files, searched, each file its own `knowledge` source after the
  others. The web chat may offer «#» for folders and typed addresses too.
- 1.48.0 (2026-12-05): «#» knowledge applied in a turn (§4, `Reference`): `SourceKind` gains
  `knowledge`, `Source` gains `knowledge_kind` and `knowledge_id`. A knowledge base is searched in
  Open WebUI through the bridge with the person's message as the turn sends it; a knowledge file is
  chosen for like an attached file (whole from Open WebUI's record, else first pages or searched).
  A cloud model gets none. The `search_knowledge` step. The web chat may offer «#» for knowledge
  bases and knowledge files only: folders and web pages are not read yet.
- 1.47.1 (2026-12-05): a `memory` card the person's memory refuses answers with the memory's
  reason, as its own route does: `409 full` (6a found a full memory answered `500 storage`, whose
  sentence told the person to try again), `409 too_many_pending`, `404 not_found`, `400 too_long`,
  `400 empty`; `500 storage` stays for a memory that cannot be read or written. No type changed.
- 1.47.0 (2026-12-05): `job.undone {project_id, job_ids}` and `job.redone {project_id, job_id}` on
  the conversation's stream and the app stream after an undo or redo of the chat's jobs (§4.8,
  §5.1, §5.2), whoever asked: the chat's routes or the app's `/earendel/projects` on the same
  controller (host-workspace's `claude/060-undo-event` at d9e597bad, written there as 1.46.0).
  Before this, an undo from another client left the other views stale (6c). New types `JobsUndone`,
  `JobRedone`.
- 1.46.0 (2026-12-05): host-workspace's line merged in (`claude/060-models-voice` at cd01cbe1f, asked
  by the coordinator: one host line for the trunk's clients). It brings what its 1.37.0 entry below
  lists, in progress: `GET /variable-fields?model=` (a new chat's variables form, which the trunk's
  client asks at every load: `404` before), `GET /prompts`, `GET /skills?q=`, `GET /knowledge?q=`,
  `Message.skills` and a send's `skills`, the person's Workspace models, the Open WebUI bridge for
  notes, automations and the calendar. In a turn the two lines meet as follows: a Workspace model's
  prompt first in the system message, the skills' text after the notes and before the sources
  template (§4), a skill's mentions before a question's words (inside a saved chat's
  `<attached_files>` list, so a file is searched with the message as sent, 1.45.3). The variables
  form is the Workspace model's prompt's (their later decision, Chat.svelte), read for a temporary
  chat too. «#» knowledge is still not applied in a turn.
- 1.45.6 (2026-12-05): review, undo and redo of a job (§4.8; 6c's G2, host-workspace's
  `claude/060-g2-job-undo`, written there as 1.21.0): `GET /jobs/{id}/review`, `POST /jobs/{id}/undo`
  and `/redo`, on the `/earendel/projects` controller and journal; new types `JobReview`,
  `ReviewFile`, `ReviewJob`, `UndoJob`, `JobUndo`, `RestoredFile`, `UndoneJob`, `UndoStopped`,
  `JobRedo`; new codes `job_not_found` and the journal's reasons.
- 1.45.5 (2026-12-04): an answer failed because the engine was not answering stores `ValueError:
  local_model_unreachable` (before: `OSError: 61 Connect call failed …` with no connection,
  `ValueError: local_model_failed` for the engine's 503 while it starts), so a chat opened later still
  tells an engine down from a model that failed (§3.2, 6a). No type changed.
- 1.45.4 (2026-12-04): `EarendelInterfaceScale` defaults to 110 (founder, 2026-12-04): a new Mac and
  preferences saved before 1.24.0 read 110. Preferences saved since 1.24.0 keep the value they hold:
  the whole set is saved at any change, so a 100 nobody chose cannot be told from a chosen one, and
  a chosen 100 stays. No type changed.
- 1.45.3 (2026-12-04): a file is searched with the person's last message as the model receives it
  (a saved chat's `<attached_files>`, the words, Earendel's tail), not the bare words, as b17 does
  (host-workspace's oracle cases 21-24): the passages found can differ (§4). No type changed.
- 1.45.2 (2026-12-04): a file's search shows itself (§3.2): a `search_document` step while it runs
  longer than 0.7 s, and a step ended `error` that says what it went without (no vector for the
  question or the file: by words only; the reranker failed: the search's own order); the answer
  comes all the same. `sources` is no longer said to be the first part: before any text, after the
  host's own steps (a photo's `view_file` already came first). No type changed.
- 1.45.1 (2026-12-04): with hybrid search on and the person's external reranker set (Admin ›
  Documents, `rag.reranking_engine` "external"), a searched file's candidates (by words and by
  meaning) are scored by it, in b17's order: candidates, reranker, threshold, `top_k_reranker` (§4).
  A reranker that fails leaves the candidates in their fused order, as b17. No type changed.
- 1.45.0 (2026-12-04): `Source.passages?: string[]`, what the model read of each source, in order, as
  b17's `sources[].document` (the modal of an answer's `[n]`): a file's whole text or its passages, a
  card or table text, a chat's text; absent on answers from before. The Open WebUI import fills it from
  `document` and brings an answer's file sources over with their attachment (§9).
- 1.44.0 (2026-12-04): a searched file's passages are found by meaning, with the person's Documents
  settings, as b17's chat finds them (§4): `rag.top_k`, hybrid search with its weight, threshold and
  `top_k_reranker`, chunk size and overlap; the chat's documents are embedded through the engine
  always (before only with `EARENDEL_LESSON_EMBED=1`). So `GET /documents/search` (its own ranking,
  words and meaning fused, unchanged) now embeds each query through the engine and can answer
  `matched: "vector"` or `"both"`, and files indexed from now on are cut at the person's chunk size
  (1000/100 by default, before 1200/200). No type changed.
- 1.43.0 (2026-12-04): every attached file the turn reads is a source (§4): a table's card or own text,
  a table not prepared and a file still being indexed go in the RAG template as `resource-type="text"`
  sources, each with its own number (b17 shared one), instead of the question that carried them. A
  saved chat's question opens with b17's `<attached_files>` list. No type changed.
- 1.42.0 (2026-12-04): attached files as the answer's `[n]` (§4): `SourceKind` gains `file`, `Source`
  gains `attachment_id`. A file read whole or searched goes in the RAG template at the end of the
  system message, numbered with the chats, as b17's chat sends it, and the question keeps only the
  person's words; before, the file's text was appended to the question that carried it. Tables, cards
  and files still being indexed stay in the question. An imported answer's file sources are still left
  out (§9).
- 1.41.0 (2026-12-04): «Save Chat» for a temporary chat (§4.7): `POST /conversations/{id}/save`,
  `SaveConversation {id?}`; the event `conversation.saved` (`Saved {id, conversation}`) ends the
  temporary chat's own stream (§5.1).
- 1.40.0 (2026-12-04): `Reference` gains `{kind, id, name}`, an item cited in Open WebUI's composer
  (§4, §9). The import brings notes, folders, knowledge collections and pages by url as such
  references, a web page's inline text as an attachment with its url, and a file attached to two
  questions of one chat (that chat failed before). No migration: earlier references are unchanged.
  A temporary chat writes nothing to Memoria (§4.7): before, «salva in memoria», «ricorda» and the
  `ricorda` tool wrote to the person's profile on disk.
- 1.39.0 (2026-12-04): temporary chats (§4.7): `CreateConversation.temporary`,
  `Conversation.temporary`; the host keeps them in a second store held only in memory, read by every
  route of a conversation and by nothing that lists chats.
- 1.38.1 (2026-12-04): the Open WebUI import (§9) brings the chats a question cited with Reference
  Chats as its `references` (before, the item was taken for a file and the question got a false
  «file not found» notice) and an answer's chat sources as its `sources` part. No type changed.
- 1.38.0 (2026-12-04): `Part` `{type: "sources", sources: Source[]}` (types `Source`, `SourceKind`):
  what an answer's `[n]` names, as today's citation chips. Added as the answer's first part, before
  any text, when the turn read other chats (1.36.0), numbered as the model read them. Agreed with 6a
  (a part rather than a `Message` field: it arrives with the first event and is saved with the parts,
  with no new store migration). `kind` is `chat` only for now: v1 does not send files with a
  `<source id>`, so the model never cites them.
- 1.36.2 (2026-12-04): the cloud consent card (1.35.0), as today's composer, on every turn:
  - its wording is the "existing project or attachments" one whenever the branch carries inputs, as
    `turn::has_inputs` reads today's body: the send's references, or any message of the branch with
    files (a chat or file a question named, an attachment, a file in an answer) or an `@path` in a
    question's text. Before, only the send's own references and the last question's files counted,
    so a later turn of a branch that named a chat was worded as a new project;
  - its `text` says what «No» does before the person chooses: «Se rispondi No, il lavoro gira su questo
    Mac e i suoi file non escono dal Mac.» / «If you answer No, the job runs on this Mac and its files do
    not leave it.» Stop is the way not to run the job at all. No type changed.
- 1.37.0 (in progress, 2026-12-04): the native composer's Workspace items, read from Open WebUI
  while it stays their one source (founder decision 2026-12-04): `GET /prompts` («/») and
  `GET /skills?q=` («$»), `GET /knowledge?q=` («#»); `PromptList`, `PromptItem`, `SkillList`,
  `SkillItem`, `KnowledgeList`, `KnowledgeItem`, `KnowledgeKind` added; «#» sends
  `Reference` `{kind: "collection" | "file", id, name}`, the shape S2's 1.40.0 gives every Open WebUI item. A send or
  an edit takes `skills: [id]`, kept on the question as `Message.skills` (store migration 9, the
  messages' `skills` column). The
  host reads Open WebUI's own REST API on loopback with the session of the account `.env` names.
  A turn applies the skills as today's chat does (b17, recorded in
  `evidence/composer-2026-12-04/oracle-b17`): every active skill is either mentioned on a question
  of the branch (its text as `<skill name="…">` in the system message, its name before that
  question's words) or listed in `<available_skills>` with the `view_skill` tool, which answers as
  Open WebUI's does; these come after Arc's head and notes and before the chats the turn reads. A
  skill switched off or gone adds nothing. Open WebUI not answering leaves a turn that names no skill
  as it was and fails one that names a skill, saying why. A cloud model gets the same. Each turn
  reads a mark of Open WebUI's skills from its database (rows, latest `updated_at`, how many are
  on, text lengths) and asks its API again only when the mark moved, so an edit applies at the next
  turn (measured in the rig, debug build under load: p95 1.0 ms unchanged, 12 ms after an edit).
  Every turn also keeps Open WebUI's «time» tools, `get_current_timestamp` and
  `calculate_timestamp`, with today's specs and answers (the person's zone as the user's), and the
  date line ends pointing at the first as today's does: Arc has no time tool of its own. A cloud
  model keeps them, as its `time` built-in today.
  `search_web` takes today's `count`: Open WebUI's saved `web.search.result_count` is its default
  and its most (never saved: 3, Open WebUI's default; saved empty: 5), a count asked for is kept
  between 1 and that, and without Open WebUI a search gives the job's 6. `fetch_url` gives a page
  of up to 40,000 characters whole on the first call, as today's (`web.fetch.max_content_length`;
  oracle-b17 engine-9, example.com); a longer page, which today's cut there, comes in parts of
  40,000 (`from`/`next_from`).
  The person's Workspace models (§3.8: `ModelChoice.base`, `description`, `defaults`). A turn on one
  runs as b17 runs it (oracle-b17 MODELS.md): the engine gets the base; the model's System Prompt, its
  variables filled in as the Controls prompt's, comes first in the system message, then `\n`; each of
  its parameters the Controls know fills the options only where the chat sets none (the chat's
  temperature over the model's; Max Tokens is `num_predict`, a stop text a list, as the Controls read
  Open WebUI's). The rest of the turn is the base's own: its tools, context and
  keep-alive. Today's b17 differs there by accident and the new chat does not copy it: 262144 of
  context (Earendel's filter keys its table on the Workspace id) and no keep-alive (a parameter of
  Arc's pinned rows). Open WebUI's built-in tools are the model's, as today: Open WebUI names them
  for the turn (`get_builtin_tools` through the Earendel bridge, an action setup pins on no model,
  `scripts/earendel_bridge.py`), so the model's `builtinTools`, capabilities, saved settings and
  permissions decide, from its row as the database holds it; their specs are b17's (case 12, byte for
  byte). Arc's own of the same name stay (the time, `view_skill`, web search); `ask_user` is the
  question card, in place of `ask_person`, one card per question, with b17's answers
  (`{"status": "answered", "answers": {id: {"type": "option", …} | {"type": "other", "text"}}}`,
  `cancelled` when one is left); `search_chats` and `view_chat` run over the host's conversations,
  imported ones too, with b17's answers (dates in seconds); notes, automations and the calendar run
  in Open WebUI through the bridge, the model reading what Open WebUI answers; the knowledge tools
  run there too, only for knowledge attached to the model (below), otherwise they are not offered
  (the knowledge comes with «#»); others Open WebUI may name (memories, the chat's
  files, tasks, channels, images, code) are not offered. A cloud base keeps only `ask_user`. Open
  WebUI not answering or without the bridge: the turn runs with the base's tools and one notice
  says so (oracle-b17 BRIDGE.md). Creating an automation fails in today's chat as here (`Invalid RRULE: `
  with an empty reason; the cause is not verified, BRIDGE.md names a likely one). `ask_user` as a
  card differs from b17 in two ways: its `timeout_ms` is not used (the card waits as every question
  card does), and the card offers «Decidi tu» and a free answer even when `allow_other` is false;
  either one cancels the set (`cancelled`). Arc's own models are not asked: their rows turn the built-ins off. Model
  parameters the Controls do not have (`num_ctx`, `keep_alive`, `think`,
  `format`) are the base's. One switched off, on a model the host does not serve, or Open WebUI not
  answering: the turn fails saying so, never runs as its bare base; an id Open WebUI does not have (an
  old import's) answers with the default as before. The answer's `model` is the Workspace id. The
  variables form (`variable-fields`) is the Workspace model's prompt's, as today. Knowledge attached
  to a Workspace model (`meta.knowledge`), as b17 with native tool calling (oracle-b17 BRIDGE.md,
  cases 25–27): b17's `<attached_knowledge>` block, one `<knowledge type id name source="model"/>`
  per item, ends the system message, and b17's knowledge tools kept to that knowledge
  (`list_knowledge`, `search_knowledge_files`, `grep_knowledge_files`, `query_knowledge_files`,
  `view_file`, `view_knowledge_file`) run in Open WebUI through the bridge (version 2), their
  answers byte for byte b17's; `builtinTools.knowledge` off turns both off. A model whose
  capabilities turn the built-ins off, or that calls tools the legacy way (`params.function_calling`),
  gets no built-ins and no block, as b17 (b17's legacy RAG of the attached knowledge is not covered,
  nor folder knowledge, nor the person's own Function Calling setting, which b17 reads before the
  model's); the block goes only with those tools: not to a cloud base, which keeps none of them, nor
  in a turn without the bridge (its notice names the model's knowledge too).
  `PROTOCOL` moves to 1.37.0 when the composer's host side is complete.
- 1.36.1 (2026-12-04): `PATCH /settings` refuses a key `Settings` does not have (`400 invalid`,
  the message naming it, nothing saved), as `PATCH /preferences` does. Before this, a misspelled
  key was answered `200` and dropped without a word (6a). Every `Settings` field can be patched, so
  sending back what `GET` gave is still taken. No type changed.
- 1.36.0 (2026-12-04): another chat as context, as the Open WebUI chat's "Reference Chats" (§4,
  `Reference`; inventory 2.10). `Message.references?: Reference[]` keeps what a question was sent or
  edited with (store migration 8, the messages' `refs` column). A `{conversation_id}` stays context
  for every later turn of the branch, regenerated answers included. Each turn reads that chat's
  current branch as it is now, in Open WebUI's RAG template with one `<source>` per chat, at the end
  of the system message. A deleted chat is left out without failing the turn. `{path}` references are
  read for their own turn only, as before.
- 1.35.0 (2026-12-04): a cloud model's project job asks the person's consent, with the Open WebUI
  chat's rules (cloud-models.md §5 rule 3; `cloud_projects`, `cloud_projects::turn`; `loader.js`
  «Cloud project consent before sending»), when the model calls `start_project`:
  - a project with lasting consent (`.earendel/cloud.json` naming its folder) runs on the cloud model
    with the engine's hold and no card (`cloud_projects::decide`: a refused hold keeps it on the Mac
    with the reason, as today);
  - any other project in the person's Projects folder asks a `cloud_consent` card, before anything
    is held or run. Its `text` names the model, its provider and the folder, worded as the composer's
    notice: a new project, or an existing one or a send with attachments or `@` files;
  - a new cloud project is made as the Open WebUI chat makes it, `<owner>/progetto-<12 hex>`, so the
    Projects window lists it with its consent switch;
  - allowed: the one-job permission is issued and consumed at once (`turn::issue`, then `turn::admit`
    with the same text and inputs, so every recheck is kept). The engine holds the job's estimate,
    the job's model calls use the cloud model, the answer carries the authorization note, and the
    hold is released when the job ends, however it ends;
  - refused, expired or withdrawn (Stop, a restart): nothing is held, the job runs on this Mac with
    the local job model, and the answer says why. Today's composer «Annulla» sends nothing at all.
    Here the chat's own model has already answered when the job is asked, so the job runs locally,
    as cloud-models.md §5 rule 3 says;
  - allowed but the permission or the engine's hold is refused: no job at all, and the answer says
    the reason (no local stand-in for a job the person sent to the cloud, as `turn::admit` requires);
  - `always` does not write lasting consent: that is given only in Projects;
  - a folder the permission cannot name (a `chat/…` project from before) stays on this Mac without
    a card, as before.
  No type changed (`cloud_consent` was already a kind).
- 1.34.0 (2026-12-04): the variables a System Prompt reads, kept as today's Open WebUI keeps them.
  `Conversation.variables` (the form above the composer, `chat.variables`) and `Settings.variables`
  (Settings › Account › User Variables, `user.variables`), each replaced whole by `PATCH`; a chat's
  saved as given and without moving `updated_at`, kept by a fork; the person's checked as today's page
  saves them. `GET /conversations/{id}/variable-fields` gives the form's fields (`GET /variable-fields?model=` a new chat's; corrected the same day: as today, only a Workspace model's own prompt defines fields, so none until 1.37.0; the person's and the chat's prompts open no form). At the turn `{{chat.variables.key}}` is the chat's value,
  else its definition's `default`, else empty; any refused definition or value (a key not in snake
  case, conflicting definitions, a `select` value outside its options, a value over 20,000 characters)
  empties them all, as `render_chat_variables(required=False)`; then `{{user.variables.key}}` is the
  person's text or empty; then the other variables (1.33.0), so a value holding one is filled too.
  The Open WebUI import brings `chat.variables` and the account's `user.variables` (text values under
  snake-case keys), never over values set here, and fills a chat imported before 1.34.0 at the next
  import. Store migration 7 adds the conversations' `variables` column. `Person` gains `email`, `bio`,
  `gender` and `birth_date` (Settings › Account's profile), read at the turn by `{{USER_EMAIL}}`,
  `{{USER_BIO}}`, `{{USER_GENDER}}`, `{{USER_BIRTH_DATE}}` and `{{USER_AGE}}` («Unknown» or «None» when
  empty, as today); `POST /onboarding` keeps them; the import brings the account's, field by field
  where none is set, except the `<slug>@earendel.local` address Earendel's setup made for the login.
- 1.33.0 (2026-12-04): the person's defaults under the chat's Controls, as today's Settings › General
  keeps them: `system_prompt` and `params` on `Settings` and `PatchSettings` (`null` or a blank prompt
  clears it, `params` replaces the whole set). A turn uses the chat's prompt, else the person's, and
  the person's parameters with the chat's over them name by name (`params.system ?? settings.system`,
  `{...settings.params, ...chat params}`); a chat value left unset takes the person's, a blank chat
  prompt is none. The prompt's variables are rendered at the turn with the date line's clock and time
  zone: `{{CURRENT_DATE}}`, `{{CURRENT_TIME}}`, `{{CURRENT_DATETIME}}`, `{{CURRENT_WEEKDAY}}`,
  `{{CURRENT_TIMEZONE}}`, `{{USER_LANGUAGE}}`, `{{USER_NAME}}` (the person's name, «Unknown» when
  empty); the others as Open WebUI renders an empty profile field (`{{USER_EMAIL}}` and
  `{{USER_LOCATION}}` «Unknown», `{{USER_BIO}}`, `{{USER_GENDER}}`, `{{USER_BIRTH_DATE}}`,
  `{{USER_AGE}}` «None», `{{USER_GROUPS}}` and `{{chat.variables.…}}`/`{{user.variables.…}}` empty).
  A refused Controls patch (`PATCH /settings`, `PATCH /conversations/{id}`) names the key in
  `error.field`. The Open WebUI import reads a chat's own prompt from `params.system` only (the chat
  record's top-level `system` is the person's default copied at creation) and brings the person's
  defaults from the account's `ui` settings (the admin's first), never over ones already set here;
  store migration 6 fills the Controls of chats imported before 1.31.0 from their `extra` once.
- 1.32.1 (2026-12-04): which `PATCH /conversations/{id}` fields touch a chat, field by field as
  today's Open WebUI chat (`models/chats.py` toggle_chat_pinned_by_id, toggle_chat_archive_by_id,
  update_chat_folder_id_by_id_and_user_id, update_chat_title_by_id; `routers/chats.py`
  update_chat_by_id touches only for `history`/`messages`). Pinning, archiving and a folder move
  (each only when the value changes) move `updated_at` and set `last_read_at` to it, so pinning no
  longer makes a chat look unread; archiving (and taking out of the archive) clears `folder_id`; a
  folder move unpins, and into a folder unarchives; a field given in the same patch wins over these
  side effects. A branch switch (`current_message_id`) moves `updated_at` only. The title, model,
  reasoning, project, `personal_memory`, `system_prompt` and `params` no longer move it (before 1.32.1
  every field but `last_read_at` did: a rename sent the chat to the top). The automatic archive
  goes through the same rule, as today's app archives through Open WebUI's endpoint. No type changed.
- 1.32.0 (2026-12-04): the answer's last step, as the Open WebUI chat's outlet does it
  (`context_budget.py` 1435-1500, ported by host-workspace as `earendel_chat_tools::outlet`), on the
  answer's whole text before `turn.finished`:
  - a message that only proposed a memory («ricorda che …») loses the model's sentences claiming it
    was kept («L'ho proposto: confermalo nella pagina Memoria.» once) and ends with
    «_Ricordo in attesa di conferma nella pagina Memoria._»;
  - a question naming a connector the chat cannot use gets that connector's sentence
    (`connectors-chat.json`, as today);
  - in a chat with a table, a figure no `query_table` call, card or exact figures gave gets the note
    «Attenzione: queste cifre non vengono da una query …» (no query answered at all: the refusal);
  - the weekday note;
  - outside a table chat, a value the calculator verified replaces the answer.

  The text changes in place: the tool calls stay, the last text part holds the whole text and the
  text parts before it are emptied, each as `part.updated` (a new text part, `part.added`, when the
  answer had none). A client shows `part.updated` text as it shows the streamed one. No type changed.
- 1.31.0 (2026-12-04): a chat's Controls, as the Open WebUI chat's Controls panel keeps them per
  chat: `system_prompt` and `params` (`ChatParams`) on `Conversation` and `PatchConversation`. In
  every model call of the turn the prompt follows Arc's head in the first system message, after a
  blank line and before the turn's notes (where `context_budget.arc_system` leaves the Controls
  prompt today); the parameters go in the request's `options` over the model's own, `num_predict`
  replacing the turn's bound, `num_ctx` always the turn's. `params` holds the engine's 14 sampling
  names plus `num_predict` and nothing else (`num_ctx` is refused: the context is never the
  person's). `null` or a blank prompt clears it; `params: {}` clears the parameters; a fork keeps
  both; an Open WebUI import brings them (`chat.params`, the prompt in `params.system` (since 1.33.0 only
  there); `max_tokens` read as `num_predict`, a stop list kept as text split at the
  commas, Open WebUI's own settings left in the conversation's `extra`). Valves are not part of it:
  today they have no effect.
- 1.30.0 (2026-12-04): what the person asks Arc to remember, as the Open WebUI chat does it
  (`completion.rs`, `personal_memory`): «salva in memoria che …» keeps a confirmed entry before the
  answer, which reads it; «ricorda che …» and Arc's `ricorda` tool (offered with Memoria on, never to
  a cloud model) only propose one, the model is told so, and the answer carries a `memory` card
  (§3.6). **A `memory` card stays pending after `turn.finished`, and unanswered does not mean no**
  (§3.6). Ten proposals waiting: nothing is proposed and the model says why. A chat with Memoria off
  keeps and proposes nothing and has no `ricorda`. No type changed.
- 1.29.2 (2026-12-04): reading a chat is not touching it, as in today's app: a `PATCH` that sets
  only `last_read_at` leaves `updated_at`. Before, marking a chat read moved it to the top of the
  list and restarted its idle days before the automatic archive. Any other field still moves it.
  No type changed.
- 1.29.1 (2026-12-04): `personal_memory` and the Open WebUI chat's per-chat marker agree: a PATCH
  writes the marker (off) or removes it (on), on the conversation's id and on an imported chat's old
  Open WebUI id, before saving (a failure saves nothing, `500 storage`); an import reads it, so a
  chat turned off in the Open WebUI chat comes over off. Left: a marker the Open WebUI chat writes
  after the import still turns Memoria off while the field reads true. No type changed.
- 1.29.0 (2026-12-04): `/preferences` as today's app keeps them (host-workspace's and S7's checks
  against 1.24.0): `EarendelSetupSky` added (`nebulosa`, `polvere`, default `nebulosa`, as
  `SetupModel.swift`); `EarendelPersonInitials` kept as `Avatars.swift` keeps them (letters and
  digits, upper case, two at most); a repeated `EarendelPanelTabs` entry kept once
  (`ChatPanelHost`); `EarendelTerminalFont` with a control character (a line break) refused.
  `EarendelLanguage` stays: it is the person's choice (`system` follows the Mac), which v1
  `language`, the resolved one, cannot hold, and the shell sends it.
- 1.28.0 (2026-12-04): the per-chat Memoria switch is a field of the conversation:
  `personal_memory` on `Conversation` (always sent, on by default) and on `PatchConversation`. Off,
  the chat's answers get no Memoria; a fork keeps the source's value; conversations saved before
  read as on (store migration 4). The Open WebUI chat's marker still turns Memoria off as well, on
  the conversation's id or, for an imported chat, on its old Open WebUI id: a chat can show
  `personal_memory: true` and get none because of a marker set in the Open WebUI chat.
- 1.27.0 (2026-12-04): `GET /workspace/repositories` (gap B.5, §4.2; types `RepositoryList`,
  `Repository`): the git repositories under the person's folders, as today's Settings find them.
- 1.26.1 (2026-12-04): automatic archiving without a window (gap B.6, §4.2): with
  `EarendelAutoArchiveDays` chosen the host itself archives the chats untouched for that many days,
  as today's app did from its sidebar (never a pinned one, one with a turn, job or card running or
  waiting, or one read in the last 10 minutes). No type changed.
- 1.26.0 (2026-12-04): the voice of the new chat (6a's parity rows 2.14, 6.1, 6.2): `POST
  /voice/transcribe` (dictation, type `Transcription`), `GET /system`'s `voice` (type
  `VoiceAvailability`, from the engine's voice manifest) and `POST /voice/log` (a call's numbers in
  `<support>/voice.log`).
- 1.25.0 (2026-12-04): `ModelChoice.name` is the model an Arc level holds now («Inkling 2 Mini»),
  never the caller id, with the new `label` («Arc Heavy») and `quant` («Q8_0»); `reasoning` is each
  model's own levels from the engine's table, not low/medium/high for all (§3.8).
- 1.24.2 (2026-12-04): the turn reads the person's Memoria as the Open WebUI chat does: the
  confirmed entries in the system message after the date line (at most 2,000 characters); a cloud
  model only with the person's cloud switch; none in a conversation whose Memoria the person turned
  off (the Open WebUI chat's per-chat marker, keyed by the conversation's id). Before, the new chat
  never read Memoria. The switch's field on the conversation comes in a minor. No type changed.
- 1.24.1 (2026-12-04): the turn reads the files picked with `@` (§4.2 `Reference`): before, the
  runner ignored `references` and the picker's `@path`, so a file seemed given to Arc and was not.
  The cloud consent rule of the Open WebUI chat applies. No type changed.
- 1.24.0 (2026-12-04): `/preferences` keeps the look and the window's layout too (§4.2, 6b's table
  of the keys the page kept only in the browser): 41 keys added to `Preferences` and
  `PatchPreferences` with today's names, choices and defaults; the three pane sizes are brought into
  their range as today's app does. `settingsLastSection` is not among them. Preferences saved before
  read the new keys' defaults.
- 1.23.2 (2026-12-04): the status bar of the local person (`GET /earendel/status`, with the chat's
  session or the local person's Open WebUI login) lists in `busy` this chat's conversations with an
  answer queued or being written, or a job running: `{chat_id, model, elapsed_ms}`, so «Arc is
  working» and keep-awake see them. Another account does not. No type changed.
- 1.23.1 (2026-12-04): Automatico (no `reasoning`, or `auto`) is decided per message as in the
  Open WebUI chat: no reasoning for a greeting or a short plain question, reasoning for one that asks
  for it, for code, maths or several steps, and for a short question over the chat's files or a
  delivered job. Before, it was always on. A send without `reasoning` takes the conversation's, as it
  takes its model. No type changed.
- 1.23.0 (2026-12-04): Files (the project's info, tree, files and saves), the terminal and the `@`
  picker read the folder of the project the conversation names (`Conversation.project`), found as the
  runner finds the next job's (§4.4); a name that is no project folder leaves the last job's. Before,
  they read the last job's folder while the chip named another project. (1.22.0 is unused: `/models`
  came as 1.25.0.) No type changed.
- 1.21.4 (2026-12-04): a project job starts under the host's admission, as the Open WebUI chat's
  jobs do: while a restore, a redo, a data change or a recipe edit of `/earendel/projects` writes a
  project it waits (a Stop meanwhile starts no job), and while it runs or stops those routes answer
  `project_busy`. Background model work (a lesson, learning a source) waits while this chat writes an
  answer or runs a job. No type changed.
- 1.21.3 (2026-12-04): a project job runs in the project the conversation names
  (`Conversation.project`, the composer's project menu) before the folder of the conversation's last
  job, which is used with no project named (Auto) or with one that is gone; an id the projects menu
  lists (`progetto-<hex>`, in the person's own folder) is found. Before, a chat that had a job kept
  its old folder, and an imported project started a new one. No type changed.
- 1.21.2 (2026-12-04): a routine's monitor note reaches a cloud model without the check's command
  and lines unless the routine's project has cloud consent (§3.8); it says only that the output
  changed and that the details stay on the Mac. A local model, or a project with consent: as
  before. The Open WebUI path does the same. No type changed.
- 1.21.1 (2026-12-04): the rows of `GET /earendel/projects` say where each project comes from,
  `imported: true` for an import and `false` for a project Arc made (the chat's `chat/<name>` too);
  static analysis, which reads an import's owner receipt, is offered only on imported ones. No v1
  type changed.
- 1.21.0 (2026-12-04): the preferences the shell and the host read without the page (§4.2, 6b's
  B.4): `GET`/`PATCH /preferences` (types `Preferences`, `PatchPreferences`), the app-stream event
  `preferences.updated`; a terminal opens in `EarendelWorkFolder` when nothing else is asked and
  takes the variables of `EarendelTerminalEnv` (§4.3).
- 1.20.1 (2026-12-04): preview and the copied data (`/earendel/projects` preview, data import,
  inspect, rollback) work on a project Arc made, which has no import metadata; they answered
  `project_not_found` (a 0.4.0 bug, fixed on `ai/050-arc-project-actions` and carried here). The
  analysis still needs an imported project. No type changed.
- 1.20.0 (2026-12-04): cloud models in the new chat (§3.8, B.8): `GET /models` lists the cloud
  models the engine lists now (`cloud: true`), a `cloud/…` id is accepted while listed, and its turn
  keeps the Open WebUI path's rules (only through the app's engine, the same tools, the model named
  in the system head, the engine's notice once, no project job files or output to the provider).
  Project jobs stay on the Mac: the cloud job's confirmation card is a gap. No type changed.
- 1.19.0 (2026-12-04): `GET`/`PATCH /developer-settings` (6b's gap B.2): the developer job's
  engine and helpers, which the Swift app wrote into `developer-settings.json` itself. No type in
  `index.ts` (the page types its two keys).
- 1.18.0 (2026-12-04): one projects list for both kinds (coordinator, 6c's G6). The host's
  `GET /earendel/projects` (and `/choices`) also lists the projects the chat's jobs made
  (`<projects>/chat/<name>`) with the id `chat/<name>` and `conversations` (the chats that worked
  there, each once). Preview, recipe and data (`/earendel/projects/preview`, `/recipe`, `/data/*`)
  take that id too: it opens only when the chat's job table names that folder and the caller is the
  local person, else `project_not_found`; a malformed id (`..`, `/`, a hidden or upper-case name) is
  `invalid_project`. Review, restore and redo of a chat's job are 1.21.0 (G2). No type in `index.ts`.
- 1.15.6 (2026-12-04): a stored model name that is no chat model's id answers with the default
  instead of being sent to the engine as is (6a: an import's old model name, a client that sends no
  `model`). No type changed.
- 1.15.5 (2026-12-04): an unknown model id is `400 invalid` where a client names one (§3.8), not
  saved as given (6a: the page could not tell the person a choice was refused). No type changed.
- 1.15.4 (2026-12-04): a turn uses the conversation's `model` when the send names none (it used
  Arc's default), and a turn on a `cloud/…` model fails before anything leaves the Mac (§3.8): the
  new chat has no cloud path with the notice, the tool limits and the project consent yet. No type
  changed.
- 1.15.3 (2026-12-04): a delivered page job's `Delivery.open_url` (§3): the Artifacts route that
  serves the page live (6a's N7.5: a v1 page job had no «Open»). No type changed.
- 1.15.2 (2026-12-04): the streams' comment line (§5) comes about 250 ms after each event and then
  every 2 s while idle, instead of every 15 s (6a: WebKit held a Stop's `turn.finished` until the
  next write, up to 6.5 s). No type changed.
- 1.15.1 (2026-12-04): `PATCH /arc-settings` refuses a number out of its range with `400` instead of
  clamping it (6b: a settings import would have been cut down without a word). `GET` still reads a
  damaged file clamped. No type changed.
- 1.15.0 (2026-12-04): Arc's settings for the new Settings page (6b's B.1) and the shell's
  confirmation of a change that loosens them (N12.31, §4.6): `GET`/`PATCH /arc-settings`,
  `GET /settings/pending/{id}`, `POST /settings/pending/{id}/confirm`. No type generated (the body is
  `arc-settings.json`'s, typed by the page). The host's own `/earendel/` routes answer the shell's
  web view (§2.2).
- 1.14.1 (2026-12-04): `settings.language` is the language the host speaks (`<support>/language`,
  which the 0.5 app writes at every start): `GET /settings` reads it there, `PATCH /settings
  language` and `POST /onboarding` write it, and a Mac with no such file gets the chat's. The host's
  job phases, cards and notes follow it; a delivery's notes follow the request's language, as the
  answer does. No type changed.
- 1.14.0 (2026-12-04): what the person does to an answer (§4.2, 6a's proposals 13–17): `POST
  /messages/{id}/continue` (type `ContinueAnswer`), `PATCH /messages/{id}` on an answer (type
  `EditAnswer`), `POST /messages/{id}/feedback` (types `RateAnswer`, `Rating`, `Feedback`;
  `Message.feedback`, absent on every message saved before), `POST /conversations/{id}/fork` (type
  `ForkConversation`) and `POST /voice/speak` (type `SpeakRequest`). The error code `busy` (`409`).
  A runner's `TurnInput.answer_so_far` carries the parts of an answer being continued.
- 1.13.0 (2026-12-04): `POST /onboarding/greeting` (§4.2, types `GreetingRequest`, `Greeting`);
  `/system` lists the host's reasons, `setup_running` added. No other type changed.
- 1.12.0 (2026-12-04): the presentation in the host (§4.2): `Settings.person` (type `Person`) and
  `Settings.onboarding_seen` (the 0.5 app's `<support>/onboarding-seen` marker), `PatchSettings`
  takes both, `POST /onboarding` (types `OnboardingAnswers`, `OnboardingResult`) writes the person's
  memory lines host-side and keeps their ids. Accent, theme, layout and voice are not here: they are
  the page's preferences (6b) and `PATCH /settings voice`.
- 1.11.0 (2026-12-04): a terminal at the «Protected» or «Ask» level runs fenced in the project
  folder's sandbox (§4.3), as a job's commands at that level, instead of being refused; outside a
  conversation's project folder it is `409 no_project`. No type changed.
- 1.10.0 (2026-12-04): what Arc's activity page reads at load (§4.2): `Job.request` (the person's
  question that started the job, the first 500 characters and `…`; written when the job starts,
  read from its question for older jobs) and `GET /turns` (types `RunningTurn`, `TurnList`).
- 1.9.0 (2026-12-04): the Terminal panel's shell (§4.3): `CreateTerminal` takes `conversation_id`
  (its project folder) and `env`; `TerminalInfo` has `conversation_id` and `level` (type
  `TerminalLevel`); `GET /terminals?conversation=`; `POST /terminals/{id}/interrupt`; the shell
  starts with the Swift panel's environment, login shell and venv line; a fenced terminal level is
  refused rather than run open.
- 1.8.0 (2026-12-04): Arc's commands in a job (§4.5): `GET /jobs/{id}/commands` and `GET
  /jobs/{id}/commands/{output_id}/output` (types `JobCommand`, `JobCommands`, `JobCommandOutput`);
  `GET /jobs` takes `project`.
- 1.7.0 (2026-12-04): project files for the workspace's Files panel (§4.4): `GET …/project`,
  `GET …/project/tree`, `GET …/project/file`, `GET …/project/file/content` with `Range`, `PUT
  …/project/file` with `If-Match` (types `ProjectInfo`, `ProjectEntryKind`, `ProjectEntry`,
  `ProjectTree`, `ProjectFileKind`, `LineEnds`, `ProjectFile`, `SaveProjectFile`,
  `ProjectFileSaved`). CORS allows `PUT`, `If-Match` and `If-None-Match` and exposes `ETag`.
- 1.6.0 (2026-12-04): the cookie's path is `/earendel/` (was `/earendel/chat/`) and the chat's
  session is the host's identity for its other `/earendel/` routes (§2.2); several `earendel_chat`
  cookies in one request (one of the old path beside the new) are accepted when one is right. No
  type changed.
- 1.5.0 (2026-12-04): `GET /conversations/{id}/project/files` for the `@` picker (§4.2, type
  `ProjectFiles`).
- 1.4.0 (2026-12-04): terminals (§4.3): the person's shell on a PTY, output on SSE, input, resize
  and close as commands, several at once (types `TerminalInfo`, `CreateTerminal`, `TerminalInput`,
  `TerminalSize`, `TerminalList`, `TerminalOutput`, `TerminalExit`). The web chat's terminal panel
  needs nothing else from the host.
- 1.3.0 (2026-12-04): `POST /models/download` (type `ModelDownload`) and `POST /activity` (§4.2):
  the selector's download and the typing ping move from the native-only routes behind Open WebUI's
  login into v1; `ModelChoice.downloading` is filled; `models.updated` is sent after a download
  starts.
- 1.2.0 (2026-12-04): `GET /approvals` takes `conversation` and `status` `answered`, `expired`,
  `withdrawn` or `all`, oldest first (§4.2): a reload draws the answered cards again. Before,
  `status=answered` returned every card, pending ones included. No type changed.
- 1.1.0 (2026-12-04): the host serves the web chat's page at `/earendel/chat/` and a bearer call
  makes a one-time ticket whose address sets the cookie (§2.1, type `SessionTicket`); the cookie is
  honoured only under the chat's own host names (§2); the allowed origins and host names follow the
  port the host listens on (§2).
- 1.0.2 (2026-12-04): a file Arc wrote is replaced in place by a later file of the same name, with
  `attachment.updated`; Arc's files are served `no-cache` with an `ETag`, `304` to a matching `If-None-Match` (§3.3). No
  type changed.
- 1.61.0 (2026-12-10): git in the project folders (§4.9): `/git/status`, `/git/worktrees`,
  `/git/branches`, `/git/base-branches`, `POST /git/worktree`, `/git/worktree/remove`, `/git/merge`, `/git/switch`,
  `/git/commit`, and their types. Only adds.
