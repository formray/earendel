# Attached-file cases (recorded 2026-12-04 for S2)

What b17's chat sends the engine when a question carries one uploaded `.txt` file
(`files: [item]` on the request and on `user_message`, as the page sends it), with the rig's
retrieval settings: `RAG_FULL_CONTEXT` False, `BYPASS_EMBEDDING_AND_RETRIEVAL` False, `TOP_K` 3,
`CHUNK_SIZE` 1000, `CHUNK_OVERLAP` 100. Question: «What does the file say about BETA?».

| Case | File | Setting | Request | Engine |
|---|---|---|---|---|
| a | `files/codes.txt` (2 KB, three paragraphs) | defaults | `request-5.json` | `engine-5.jsonl` |
| b | `files/codes.txt` | `RAG_FULL_CONTEXT` True | `request-6.json` | `engine-6.jsonl` |
| c | `files/long.txt` (4.6 KB, twelve sections) | defaults | `request-7.json` | `engine-7.jsonl` |
| d | `files/long.txt` | `RAG_FULL_CONTEXT` True | `request-8.json` | `engine-8.jsonl` |
| e | `files/big.txt` (23 KB, sixty sections) | defaults | `request-10.json` | `engine-10.jsonl` |

Measured: a and b give the same engine request byte for byte except `options.earendel_turn` (each
request's own message id), and so do c and d. In a to d the system message holds today's RAG
template with one `<source id="1" name="…" resource-type="file" resource-id="…">` inside
`<context>`, and that source is the file's whole text, equal byte for byte to the uploaded file
(for `long.txt` all twelve sections, not three chunks). The turn made no embedding call (checked
again for c with the recorder logging `/api/embed`: 0). Then the skills manifest follows, as in the
other cases. The user message is the question and the language line only.

Why whole: not Open WebUI's settings but Earendel's own chat filter (`scripts/context_budget.py`,
shipped in b17). It marks a file `context: "full"` when its text fits half the prompt budget of the
model (`fits_whole`) and is at most `WHOLE_FILE_CHARS` (160,000), so `RAG_FULL_CONTEXT` changes
nothing for such a file. Past that (case e: 23 KB on the rig's 32K-context model) the file is
searched: one embedding call for the question, then `TOP_K` 3 chunks, each its own
`<source id="1" …>` of the same file, about 2.6 KB of context. The recording engine answers every
embedding with the same vector, so which three chunks case e got is arbitrary; only the shape counts.

## Saved chats, tables and an index still building (recorded 2026-12-04, later, for S2)

Each case below is a saved chat, as the page makes one: `POST /api/v1/chats/new` with the question
(its `files`) and an empty answer, then the completion with that `chat_id`, the answer's `id` and
`session_id`. `saved-N.json` is what Open WebUI then kept: the question and the answer from the
chat's `history`, and both rows of its `chat_message` table (`files`, `sources`). Same question, same
retrieval settings as above; the recording engine answers «Ok.».

| Case | Files | Request | Engine | Saved |
|---|---|---|---|---|
| a, saved | `codes.txt` | `request-14.json` | `engine-14.jsonl` | `saved-14.json` |
| e, saved | `big.txt` (searched) | `request-15.json` | `engine-15.jsonl` | `saved-15.json` |
| f | `files/big.csv` (3,000 rows, 113 KB) | `request-16.json` | `engine-16.jsonl` | `saved-16.json` |
| g | `files/small.csv` (4 lines) | `request-17.json` | `engine-17.jsonl` | `saved-17.json` |
| h | `pending.txt` (`big.txt`'s text, its `data.status` set back to `pending` in the rig's own webui.db after processing, as a file still being indexed) | `request-18.json` | `engine-18.jsonl` | `saved-18.json` |
| i | `big.csv`, `small.csv`, `codes.txt` together | `request-19.json` | `engine-19.jsonl` | `saved-19.json` |

Measured:

- A saved chat adds one thing to the engine request: the user message opens with
  `<attached_files>\n<file type="file" id="…" url="…" name="…"/>\n</attached_files>\n\n`, one line
  per attached file, before the question (b17 `add_file_context`, for a saved `chat_id` only; the
  `local:` chats of cases a to e had none). Case a saved equals case a otherwise, system message
  byte for byte. Case e saved differs only in which three chunks were picked (constant embeddings).
- The saved answer's `sources`, one entry per source in the prompt, in prompt order:
  `{source, document, metadata}` (and `distances` for a searched file). For a file: `source` is the
  request's file item (`type: "file"`, `id`, `name`, … and `context: "full"` when read whole),
  `document` its texts (one: the whole file; e: three chunks), `metadata` one per text with
  `file_id` and `name` (e: the chunk's full metadata, `start_index` etc.).
- A table or an index still building is not a file to Open WebUI any more: Earendel's filter
  replaces the item with `{type: "text", name, content, context: "full", earendel_file_id}`
  (`context_budget.py` `choose_file_context`). In the system `<context>` each such text is
  `<source id="N" name="…" resource-type="text">` with no `resource-id`, and every text shares one
  number: in case i `big.csv` and `small.csv` are both `id="1"`, and `codes.txt` (a file) is
  `id="2"`. Saved, a text's `source` is that text item, its `metadata` `[{file_id: null, name}]`.
- f: the text is the host's table card (columns, types, ranges, first rows; 1,052 characters), and
  the user message ends with Earendel's note «le righe della tabella allegata non sono qui. Per ogni
  cifra chiama query_table…». `query_table` was not among the request's tools: the rig's request
  names no `tool_ids`. g: the CSV's own text, whole (81 characters). h: the first pages of the text,
  cut at the file's share of the prompt (13,824 characters on the 32K model). No embedding call in f
  to i.

## Case 24, search by meaning (prepared 2026-12-04 for S2, not recorded)

- `files/meaning.txt` (`make_meaning.py`, 24,929 characters, 37 paragraphs): paragraph 19 is «Our
  vessel departed harbour at dawn, carrying grain; its registry code is KESTREL-7.», and no paragraph
  shares a word with «When did the ship leave port?».
- `CARGO_TARGET_DIR=<target dir> case24.sh ENGINE_URL` (after `oracle.sh up`, same target dir) records it as a saved chat (`oracle_upload.py`, `oracle_saved.py`: the
  helpers of the saved cases above) with the real `qwen3-embedding:4b`: the recording engine forwards
  every embedding (`EMBED_UPSTREAM`) and logs its body. It needs an engine window.
- Dry run against a second recording engine (word-hashed vectors, no model): top_k 3, hybrid off,
  the file searched, the passage not found (as expected without a real embedder). The query embedded
  is the whole last user message of a saved chat: the `<attached_files>` block, the question, the
  language tail.
