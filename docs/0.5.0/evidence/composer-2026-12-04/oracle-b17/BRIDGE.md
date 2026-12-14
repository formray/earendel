# The Earendel bridge on b17 (2026-12-04)

`scripts/earendel_bridge.py`, pinned by `earendel-setup pin-chat-models` into the rig's Open WebUI
(b17, 0.11.4) as an action on no model: `earendel_bridge action True False` (active, not global).
Called with `POST /api/chat/actions/earendel_bridge` as the rig's admin, body `{model, chat_id:
"local:b1", id, session_id, op, ...}` (`oracle.sh api`). The bridge was version 1 without the
`version` field in these files; since then every answer also carries its version (2 since cases
25–27: the knowledge tools of attached knowledge).

## builtin_tools

- `reviewer` with `skill_ids: ["brevity"]` (`bridge-builtins-reviewer.json`): the names, in order, and
  every spec equal those case 12 sent the engine (`engine-12.jsonl`, `tools[].function`), checked with
  Python's `==` on the parsed JSON. Callable through the bridge: the 13 of notes, automations and calendar.
- `qwen3.5:9b` without skills (`bridge-builtins-base.json`): only `get_current_timestamp` and
  `calculate_timestamp`, as case 11 (whose `view_skill` comes from its skill). Arc's pinned rows turn
  the other built-ins off (`meta.builtinTools`).

## call_tool: a note written, then read back

- `write_note {title: "Bridge oracle", content: "Written through the bridge, 2026-12-04.", extra:
  "dropped"}` → `bridge-write.json`: success, the new note's id (`extra` is dropped, as the turn drops
  arguments the spec does not name).
- `view_note {note_id}` → `bridge-view.json`: the same title and content.
- `search_notes {query: "Bridge"}` → `bridge-search.json`: the note, with its snippet.
- `GET /api/v1/notes/` lists `Bridge oracle`: the note is the person's, in Open WebUI's Notes.
- `view_note {note_id: "nope"}` → `{"ok": true, "content": "{\"error\": \"Note not found\"}"}`: the
  model reads the tool's error, as in today's turn.
- `search_chats` → `{"ok": false, "error": "not callable through the bridge: search_chats"}`; an
  unknown op → `{"ok": false, "error": "unknown op: nonsense"}`.

## Refusals of the action route

- An action Open WebUI does not hold: `400 {"detail": "Action not found: no_such_action"}` (the host
  reads it as a missing bridge).
- A model Open WebUI does not list: `400 {"detail": "Model not found"}` (the call's failure).

## The model's row, not Open WebUI's memory (bridge after these files)

- Open WebUI's list of models in memory (`app.state.MODELS`) keeps a Workspace model as it was when
  the page last asked for the list: with `reviewer`'s `meta.builtinTools` set to `{notes: false,
  chats: false}` through `POST /api/v1/models/model/update`, `builtin_tools` still offered the notes
  and chats tools. A model made after Open WebUI started is not in it at all: the action route
  answers `400 {"detail": "Model not found"}` (`fresh`, created through `/api/v1/models/create`).
- So the host calls the route with the Workspace model's base (always listed: the route fills an
  empty list itself) and names the model in `workspace_model`; the bridge reads its row from Open
  WebUI's database (`Models.get_model_by_id`) and gives it to `get_builtin_tools` as `info`, as
  Open WebUI's own list does (`utils/models.py`: `model['info'] = custom_model.model_dump()`). With
  that, `reviewer` lost exactly the four notes tools and `search_chats`/`view_chat`, and `fresh`
  (`builtinTools: {chats: false}`) lost the chats tools.
- `__metadata__.model_id` is the Workspace model, as today's turn names it: without it
  `create_automation` answers `{"error": "Could not detect current model"}`.

## Calendar and automations

- `create_calendar_event {title: "Bridge check", start: "2026-12-10 09:00", end: "2026-12-10 10:00"}`
  → `bridge-calendar-create.json`; `search_calendar_events {query: "Bridge"}` finds it
  (`bridge-calendar-search.json`); `delete_calendar_event` → `Event "Bridge check" deleted`.
- `create_automation` with the spec's own example form (`DTSTART:20261210T090000\nRRULE:FREQ=DAILY`)
  → `{"error": "Invalid RRULE: "}` (`bridge-automation-create.json`), and the same through Open
  WebUI's own `POST /api/v1/automations/create` (400 `Invalid RRULE: `): not the bridge, and creating
  an automation fails in today's chat too (b17); a follow-up of the bundle, outside 1.37.0. Cause NOT
  verified: Open WebUI's message is empty. A likely one, reproduced only outside Open WebUI:
  `validate_rrule` evaluates the rule in a worker process (`anyio.to_process.run_sync`), and the
  bundled Open WebUI runs as `python3 -I -B serve.py <site-packages>`, which puts its packages on
  `sys.path` by hand; a probe of the same `to_process` call under `-I` with a hand-made `sys.path`
  fails with `BrokenWorkerProcess` ("Error during worker process initialization") and works with
  `PYTHONPATH`.

## Live through the new chat (debug host on the rig, 2026-12-04)

- A `reviewer` turn (`oracle.sh v1 "Review this: x = 1" '"model":"reviewer"'`): the host asked the
  bridge (`POST /api/chat/actions/earendel_bridge` 200 in Open WebUI's log) and the engine got Arc's
  tools for the base, `ask_user` in place of `ask_person`, then the 16 built-ins of case 12 that the
  new chat offers, each `function` equal to case 12's (Python `==`).
- Open WebUI's process killed: the same turn completes with Arc's tools only (`ask_person` back) and
  one notice: "This answer is without Open WebUI's tools (notes, calendar, automations): Open WebUI
  is not answering."

## «#» knowledge (case 20, retrieve)

- A knowledge base «Warehouses» (description «Warehouse codes») holding `files/codes.txt`, made on the
  rig through Open WebUI's API. `request-20.json`: case 5's question with the knowledge base as the
  page sends a «#» pick (`{...item, type: "collection"}`, the item from `GET
  /api/v1/knowledge/search?query=ware`). `engine-20.jsonl`: one embedding call (the question), then
  two chunks, each `<source id="1" name="Warehouses" resource-type="collection" resource-id="<id>">`.
  Earendel's `context_budget.py` changes only `type: "file"` items, so a knowledge base is searched.
- The bridge's `retrieve` with `items: [{type: "collection", id, name}]` (the minimal item) and the
  question: `bridge-retrieve-20.json`, the same two chunks in the same order (also with the page's
  whole item). Given a knowledge file (`{type: "file", id, name}`) the bridge's `retrieve` searches it
  alike (two chunks of `codes.txt`). That is the bridge, not b17's turn: in b17 a `type: "file"` item
  passes Earendel's `context_budget.py` first (case 22 below).
- Case 20 alone does not prove the ranking: the recording engine then answered every embedding with
  one constant vector. Case 21 does.

## «#» knowledge, ranked (case 21, retrieve)

- `record_engine.py` now logs each embedding's inputs and answers a bag of the input's words hashed
  into 64 numbers, so a search ranks the chunks that share the question's words first.
- A knowledge base «Logistics manual» holding `files/big.txt` (many sections), indexed with those
  vectors. `request-21.json`: «Which forklifts does Section 41 mention?» with it picked through «#».
- b17 embeds ONE text, the question with the tail Earendel's filter adds before Open WebUI's search
  runs: `"Which forklifts does Section 41 mention?\n\n[Earendel: answer in English.]"`
  (`embed-21.jsonl`). Its context: Sections 11, 41, 49, in that order (`engine-21.jsonl`).
- The bridge's `retrieve` with the same item and that message, tail included: the same three
  passages in the same order (`bridge-retrieve-21.json`). With the bare question: Sections 41, 11,
  47 (`bridge-retrieve-21-bare.json`). So the host passes `retrieve` the turn's messages as it sends
  them, the last user message with the tail `chat_v1::context` adds (`knowledge::sources`; test
  `the_query_is_the_question_with_its_tail_as_b17_embeds_it`).

## «#» knowledge file (case 22)

- `files/codes.txt` uploaded again as `sites.txt` into «Logistics manual» (so it is indexed with the
  vectors above), then picked through «#» as b17's menu makes a file item (`Commands/Knowledge.svelte`:
  `{...item, type: "file", name: item.filename, description: item.collection.name}`).
  `request-22.json`: «Which city is the GAMMA site in?».
- b17 made no embedding call. Its context holds one source, `<source id="1" name="sites.txt"
  resource-type="file" resource-id="<file id>">`, the whole file: `context_budget.py`'s
  `choose_file_context` treats a «#» knowledge file as an attached file and marked it `context:
  "full"` because it fits (`engine-22.jsonl`).
- Open WebUI's record of the file (`GET /api/v1/files/{id}`, `file-22.json`): `data.content` equals
  b17's source text, `data.status` `completed`. The bridge's `retrieve` with `context: "full"` on the
  item gives the same text and no embedding (`bridge-retrieve-22-full.json`); without it, two chunks
  (`bridge-retrieve-22.json`).
- So the host reads a knowledge file's record (`knowledge::file_record`) and chooses for it with the
  attachments' rule (`chat_tools::context::choose`): whole, first pages, or searched through
  `retrieve` (test `a_knowledge_file_that_fits_goes_whole_as_b17_gave_it`). A knowledge table's own
  text (b17 reads the stored CSV) is not covered yet.

## «#» knowledge file past its share (case 23)

- `big.txt` (23,081 characters, in «Logistics manual») picked through «#» as a file, with case 21's
  question (`request-23.json`). One file's share for `qwen3.5:9b` (32K) is 13,824, so b17 did not
  give it whole: one embedding, the question with its tail (`embed-23.jsonl`), then Sections 11,
  41, 49, each `<source id="1" name="big.txt" resource-type="file" resource-id="<file id>">`
  (`engine-23.jsonl`).
- The bridge's `retrieve` with `{type: "file", id, name}` and the same message: the same three
  passages in the same order (`bridge-retrieve-23.json`). The host's `choose` on the record
  (`file-23.json`) says Searched (test `a_knowledge_file_past_its_share_is_searched_as_b17_searched_it`).

## The rig's older indexes

- «Warehouses» and the uploads before case 21 were indexed while the recording engine answered 8
  numbers; it now answers 64. Searching them on this rig fails on the vector size, not in the bridge:
  case 20 cannot be run again here as it is. Live checks use «Logistics manual».

## Knowledge attached to a Workspace model (cases 25–29, bridge version 2)

- `reviewer` with «Logistics manual» attached (`meta.knowledge`, its row `model-reviewer-knowledge.json`;
  `oracle.sh knowledge` attaches it and makes `plain`), native tool calling, sent from the page as
  case 12 (`request-25.json` … `request-29.json`). b17 ends
  the system message, after `</available_skills>` and one `\n`, with
  `<attached_knowledge>\n<knowledge type="collection" id="…" name="Logistics manual" source="model"/>\n</attached_knowledge>`
  (`engine-25.jsonl`; `get_attached_knowledge`, attributes as `html.escape(…, quote=True)`), and
  its knowledge tools become `list_knowledge`, `search_knowledge_files`, `grep_knowledge_files`,
  `query_knowledge_files`, `view_file`, `view_knowledge_file`, kept to that knowledge; the three
  `*_knowledge_bases` go. `meta.builtinTools.knowledge: false` turns both off.
- Cases 26 to 29 make the recording engine call `query_knowledge_files {query: "Which forklifts does
  Section 41 mention?"}`, `list_knowledge {}`, `grep_knowledge_files {pattern: "forklift",
  case_insensitive: true}` and `view_knowledge_file {file_id: <big.txt>, start_line: 1, end_line: 3}`
  (`record_engine.py`: `[call:NAME {json}]` in the last user message); the tool messages b17 gave are
  the second request of each file.
- Bridge version 2 runs those six for a model with knowledge attached and no other knowledge tool:
  `builtin_tools` marks them callable for `reviewer` (`bridge-builtins-reviewer-knowledge.json`) and
  none for `plain`, a Workspace model without knowledge, where the same names would search all of the
  person's knowledge (`bridge-builtins-plain.json`; `call_tool search_knowledge_files` on `plain`:
  `not callable through the bridge`). `call_tool` gives case 26's and 27's tool messages byte for
  byte (`bridge-call-26.json`, `bridge-call-27.json`).
- Live through the new chat (debug host on the rig): the same sends to `reviewer` gave the engine
  b17's block as the end of the system message, the six specs of case 25, and the tool messages of
  cases 26 to 29 byte for byte (`v1-26.jsonl` … `v1-29.jsonl`); `plain` got neither block nor
  knowledge tools. Four of the six tools are compared with b17's answers; `search_knowledge_files`
  and `view_file` only by their specs. Without the bridge (missing, or still version 1 until setup
  pins it again) the turn has no knowledge tools and so no block, and its notice says so.
- Not covered: `params.function_calling: legacy` (b17 then offers no built-ins and puts the knowledge
  into the question as RAG; the new chat offers no built-ins and no block). b17 takes that setting
  from the request first (the chat's Controls, the person's own setting), then from the model
  (`main.py`, `metadata.params.function_calling`); the new chat has no such Control, so only the
  model's counts. Also not covered: knowledge a folder adds
  (`folder_knowledge`, source `folder`), and a model with `capabilities.file_context` off, whose chat
  files b17 also lists. A cloud base keeps none of the knowledge tools, so the block is not sent to it.

## «#» web page and «#» folder (cases 30, 31; S2's rig, 2026-12-05, bridge version 2)

Recorded on a fresh rig made by `oracle.sh up` with S2's paths (own data folder, same ports, the b17
bundle's Open WebUI read only, the recording engine: no model ran).

- Case 30, a typed address picked through «#» (b17 `Commands/Knowledge.svelte`: `{type: "web", data:
  url}`; `Chat.svelte` `uploadWeb`): the page asks Open WebUI to fetch it at once (`POST
  /api/v1/retrieval/process/url`, `process-url-30.json`: `type: "web"`, `name` the url, the page's
  text in `content`) and attaches `{type: "text", name: url, context: "full", url, file: {data:
  {content}, meta: {name, source}}}` (`request-30.json`). The turn (`engine-30.jsonl`): one source
  `<source id="1" name="https://example.com/" resource-type="text">` + that text whole, no embedding,
  and the attached-document note. A local page cannot be used: Open WebUI refuses a private address
  unless `ENABLE_LOCAL_WEB_FETCH`, which the host does not pass it, so the case reads
  https://example.com/ (`files/example.com.html`).
- The bridge's `retrieve` with `{type: "url", url, name}` (`bridge-retrieve-30.json`) fetches the page
  now with the same loader (`get_content_from_url`) and gives the same text, byte for byte.
- Case 31, a folder picked through «#» (`{...folder, type: "folder"}`, `request-31.json`): Open WebUI
  folder «Sites» (`folder-31.json`) whose `data.files` holds `folder-sites.txt` (`file-31.json`,
  indexed). Open WebUI expands the folder into its files and knowledge (`get_sources_from_items`,
  `get_owner_accessible_folder_files`) after Earendel's filter, so the file is searched, never given
  whole: one embedding, the question with its tail (`embed-31.jsonl`, first line), then one source
  `<source id="1" name="folder-sites.txt" resource-type="file" resource-id="<file id>">` with its
  chunk, and no attached-document note (`engine-31.jsonl`). The folder itself has no tag.
- The bridge's `retrieve` with `{type: "folder", id, name}` (`bridge-retrieve-31.json`; its
  embedding the second line of `embed-31.jsonl`) gives the folder's file as its own source (`{type:
  "file", id, name}`) with the same chunk.
- Not recorded: a YouTube address (`type: "youtube"`), an address that is a file (`process/url`
  uploads it and attaches a `file` item), a folder holding a knowledge base or several items.
