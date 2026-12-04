<role>
You are the architect of Earendel's own chat backend. You design and build, inside the Rust host, the server that will replace Open WebUI, and you fix the contract that the new web chat (a later session) and the Tauri 2 shell will be built on.
</role>

<goal>
The Rust host serves conversations itself: storage, a typed event stream, documents search, and the chat plug-ins that today run in Open WebUI's Python. Every message goes to Arc as one agentic conversation. Existing Open WebUI chats migrate once without loss. Open WebUI keeps running untouched until the new chat has passed live testing of every control, so nothing in this session removes it.
</goal>

<why>
A large share of recent bugs came from forcing Open WebUI to behave like an agentic workbench: lost deliveries after a correction, Stop not arriving, previews stuck when switching chats, broken titles, `--` turned into `—`, altered CSV uploads, a few hundred lines of patches (`scripts/patch_open_webui.py`) and ~4,900 lines of injected JavaScript (`packaging/loader.js`), plus a separate Python runtime and Chroma (>1.5 GB unpacked). Tonight's RC7 trials showed it again: project work is gated on a header injected by the native window's page script. Owning the chat in the host removes that whole class of desynchronisation. Because sessions 6 (web UI) and 7 (Tauri shell) build on your contract, a stable, typed, documented contract is worth more than breadth.
</why>

<read_first>
AGENTS.md; docs/LEARNINGS.md; docs/chat.md; docs/architecture.md; `host/crates/host/src/chat_server.rs` and `task_loop/` (how the host fronts Open WebUI today, `X-Earendel-Window`, routing in `chat_agent.rs`); `packaging/EarendelWindow.swift` (sign-in, session token, injected page scripts, engine start: logic that must move into the host); `packaging/loader.js`; `scripts/patch_open_webui.py`; `scripts/write_file_tool.py`, `scripts/context_budget.py` and what they import; docs/rust-migration/python-inventory.md; `host/crates/setup` (the `docker-chats` upgrade and session tokens); the Open WebUI SQLite schema in `~/Library/Application Support/Earendel/open-webui/webui.db` (read-only).
</read_first>

<task>
1. Inventory, before code: every Open WebUI function Earendel actually uses or exposes to the person (model selector, reasoning and web-search toggles, attachments and documents/RAG, voice, folders, search, titles, pinning, export, settings pages served by Open WebUI, notes, Stop, regenerate/edit, the job cards and Download, Ask approvals as cards, previews). Write it as `docs/0.5.0/open-webui-inventory.md`, each item with where it lives today and its status: keep, drop (say why), or replace. This list is the acceptance list for the later UI session.
2. Write the contract `docs/0.5.0/chat-protocol.md`: resources (conversations, messages, attachments, documents, settings), commands (send, stop, edit, regenerate, approve/answer), and the event stream (SSE or WebSocket; choose and justify) carrying text deltas, thinking, tool calls and results, file changes and diffs, job progress, approvals, deliveries. Versioned, with the host as the single source of truth.
3. Implement it in the host (a new crate is fine): SQLite storage with migrations, the HTTP API and event stream, and TypeScript types generated from the Rust types (`specta` or `ts-rs`; choose, pinned, licence compatible with AGPL-3.0) committed under a stable path.
4. Port the chat's Python plug-ins (`write_file_tool.py`, `context_budget.py` and their imports) to Rust behind the new API, preserving behaviour; reuse the existing tests' cases.
5. Documents search in SQLite (`sqlite-vec` + FTS5, with the existing embedding model) replacing Chroma for the new path.
6. Move into the host what `EarendelWindow.swift` does that is not window chrome (session token, engine start sequencing, the logic of the injected scripts), so a shell only hosts a web view.
7. One-time import of Open WebUI chats (messages, files, folders, titles, timestamps) from its SQLite into the new store; idempotent, read-only on the source, verified on a copy of the real database.
</task>

<out_of_scope>
The web UI itself and the Tauri shell (later sessions); removing Open WebUI or its patches; harness or engine changes (sessions 3 and 4).
</out_of_scope>

<how_to_work>
Commit the inventory and the contract first, as soon as they are solid, and tell the coordinating session in your progress file that they are ready: the UI session starts from them. Change the contract afterwards only with a version bump and a note. Test the API with Rust tests and with a real conversation through the running host against the real engine (one inference at a time). Never write to the person's real Open WebUI database; work on copies.
</how_to_work>

<done_when>
- Inventory and contract committed.
- The API, event stream, storage and generated TypeScript types exist and are tested; a real multi-turn conversation including a project job, Stop, an Ask approval and a delivery runs end to end through the new API on the M2 (curl or a test client), with the evidence in your progress file.
- The plug-ins run in Rust with their tests ported.
- The import reproduces a copy of the real `webui.db` without loss (counts and spot checks recorded).
- `scripts/check.sh` is green.
</done_when>
