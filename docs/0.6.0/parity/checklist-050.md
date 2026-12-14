# 0.5.0 → 0.6.0: the live checklist, function by function

Founder rule (2026-12-04, absolute): 0.6.0 does not lose a single function of 0.5.0. This list is what the
signed 0.6.0 trunk build is walked against, live, beside 0.5.0 (main 9cd887631, installed in /Applications).
0.5.0 has the same functions as 0.4.0 (docs/releases/0.5.0.md: «the same features as 0.4.0, faster»), so the
«today» column of [today.md](today.md) (0.4.0 RC7 b17, tried live) is 0.5.0's, plus the 0.5.0 fixes named here.

Sources: [today.md](today.md) (main window, menus, Settings, composer, pages, panels, gaps),
`pages-progress.md` (E, M, R, A, T, H, O, S rows), `settings-progress.md` (0–15), `panels-progress.md`,
`packaging/AppShortcuts.swift` (keys), `shell/app/src/menu.rs` (0.6 menus).

How each row is walked:
- **Live**: clicked in both apps. Each row is walked twice in 0.6: interface in English (every word English) and in
  Italian (every word Italian). A word in the other language is a defect.
- **Inference**: needs a model turn. One job at a time on the Mac: `curl -s "$(python3 -B scripts/engine_address.py)/api/ps"`
  before each, nothing else running.
- **Shell**: needs the Tauri shell's native part (panels, notifications, global keys, confirmations).
- **Credentials**: needs Giuseppe (cloud keys, ChatGPT sign-in, connector tokens); marked, not walked alone.

Result column: **ok** (same function; icon or place may differ), **missing**, **broken**, **differs** (with why),
**n/t** (not tried, with why). Each missing or broken row is fixed on 6c's branch with a test, or assigned to its
owner (6a trunk/conversation, 6b Settings, 6d pages, S2 chat host, host-workspace, S7 shell).

Counting unit: the control, not the row. A row is **ok** only when every control it names was used; the walk log
names each failing control. Earlier checks (WebKit on Vite with an isolated host) do not carry over: every row
starts empty on the signed app.

## Walk status, 8/12/2026 13:00 (rc.11 installed, English interface)

- About 70 of 163 rows walked live; Italian interface not walked yet (IT column n/t).
- Broken on rc.11, fixed on branch ai/rc7, **not in any build yet** (they reach the app with rc.12, then each is walked again):
  a31a81fd1 Open WebUI bridge never installed in 0.6 (4.7, 4.10); 296e13dac View › Open WebUI froze the app (11.6);
  95f8b3c28 Browser page over Settings and its «…» menu (5.10); b92ca6161 editor Find/Go to Line/Wrap keys (5.6);
  b609fbfa8 Settings close gives the keyboard back (10.1); 3d99e8fae Export saves a file (2.3); cf138c2b9 folder
  right-click (2.3); 40b8440dd a chat's own System prompt wins over Arc's defaults.
- To compare with 0.5 before calling them defects: Arc does not see the chosen project's files (4.15); ⌘F in the
  chat does nothing; the Browser opened from ⌥⌘2 stays empty (5.10).
- Not walked yet: most of section 10, sections 7 and 11 (but 11.6), 4.16–4.18 (cloud credentials, voice), part of 9.

## 0. Before the walk

- **The two apps cannot share a profile at once (read in code, trunk 6c667cd8b).** The 0.6 shell starts its host
  on 47321 (`EARENDEL_SHELL_PORT` changes it, `shell/app/src/shell.rs:123`) and keeps data in
  `~/Library/Application Support/Earendel` (`EARENDEL_SUPPORT_DIR` changes it, `platform/macos.rs:43`). A host on
  the port from another executable, as 0.5.0's, makes it refuse to open («port 47321 is used by earendel-host»,
  `shell/core/src/host.rs` `before_start`). On first launch on a profile it migrates the 0.5 preferences once
  (markers under `<support>/shell/`) and writes `<support>/chat-mode` «native». So either the apps alternate on
  the real profile (0.5.0 quit before 0.6 opens; the migration happens on the real data), or 0.6 runs beside
  0.5.0 on a copy of the profile with its own port and support folder. The coordinator decides which.
- Test data typed during the walk (memory entries, routines, chats, projects) is recognisable («Checklist test …»)
  and removed afterwards, only what the walk made.
- The engine is shared by both apps: one inference at a time (`/api/ps` first).
- English and Italian of the page's own words: `chat-ui/src/i18n/i18n.test.ts` and `pages/i18n.test.ts` fail on
  any `t()` string without Italian. Words that do not pass through `t()` (the host's texts, the shell's menus and
  notices, Open WebUI) are only checked by the walk.

**Rows whose 0.5.0 side was never clicked** (today.md «Pending»: read from source only); both apps are clicked:
1.11 and 1.13 (filter and context menus), 2.3 and 2.4 («…» and Controls), 3.8 (Regenerate menu), 4.2–4.7 and
4.13–4.15 (composer menus), 4.17–4.18 (voice), 5.1 (Browser, Files, Background activity), 6.11 (Local projects
window), 6.12 and 8.5 (Help, Keyboard shortcuts), 7.1 (introduction), 10.20 (cloud provider details),
10.6 and 11.5 (Quick Entry), 10.32 (backup and restore), 11.1 (notifications).

**Static comparisons already made (2026-12-05):**
- Shortcuts: all 34 ids of 0.5.0's `AppShortcuts.all` are in the shell's map (`shell/core/src/shortcuts.rs`),
  plus attachFiles, reload and stop.
- Menus (`shell/core/src/menus.rs` `MENUS` against today.md's menu bar): every 0.5.0 item has an entry, some moved
  (session items from View to their own menu, next/previous tab to Window); new: Attach files, Stop, Reload, Show
  logs. Not in `MENUS`, to see live (AppKit may add them itself): Earendel › Quit and Keep Windows, Edit ›
  AutoFill, Start Dictation…, Emoji & Symbols.

## 1. Window and sidebar

| # | 0.5.0 control | What it does | How | Owner | EN | IT |
|---|---|---|---|---|---|---|
| 1.1 | New session (⌘N) | a new conversation | live | 6a | | |
| 1.2 | Agents | opens the agents board (0.5: Arc Activity) | live | 6d | | |
| 1.3 | Artifacts | its page (section 6) | live | 6d | | |
| 1.4 | Capabilities | tools by group, On, where/offline tags | live | 6b | | |
| 1.5 | Routines | its page (section 6) | live | 6d | ok (rc.11 8/12) | n/t (IT not walked) |
| 1.6 | Memory | its page (section 6) | live | 6d | | |
| 1.7 | Arc Activity | its page (section 6) | live | 6d | | |
| 1.8 | Connectors | services (GitHub, Linear, Jira and Confluence, Sentry, Notion) and Mac apps (Blender, Unity, Unreal) | live; connecting: credentials | 6b | ok (rc.11 8/12: GitHub installs v2.0.3, asks for a token) | n/t (IT not walked) |
| 1.9 | One page at a time (0.5.0 fix: Memory, Connectors, Capabilities no longer under Arc Activity) | pages never stack | live | 6d | ok (rc.11 8/12) | n/t (IT not walked) |
| 1.10 | Search sessions | finds by title and message, opens at the hit | live | 6a | | |
| 1.11 | Group and filter the sessions | by day / project, order, state filter, Show archived | live | 6a | | |
| 1.12 | Pinned section, its hint, ⇧-click pins | pins and unpins | live | 6a | | |
| 1.13 | Session right-click menu | Rename, Pin/Unpin, Move to folder, Export, Archive, Delete (asks), Stop Arc… while it works | live | 6a | | |
| 1.14 | Sessions by day with age | «now», «5 min», «3 h», «2 d», date | live | 6a | | |
| 1.15 | Opening or pinning a chat keeps its place | list order unchanged by reading | live | S2, 6a | ok (rc.11 8/12) | n/t (IT not walked) |
| 1.16 | Settings (⌘,) | opens Settings | live | 6a | ok (rc.11 8/12) | n/t (IT not walked) |
| 1.17 | Toggle sidebar (⌃⌘S), bottom terminal (⌃⌘T), side panel (⌥⌘B) | | live | 6a, 6c | | |
| 1.18 | Status bar: «Arc ready · <slot>», project folder, «On the Mac» | engine state, project, cloud chip | live | 6a, 6b | | |

## 2. Top bar

| # | 0.5.0 control | What it does | How | Owner | EN | IT |
|---|---|---|---|---|---|---|
| 2.1 | Session tabs, «+», ×, next/previous (⌃Tab, ⌃⇧Tab), close (⌘W) | | live | 6a | | |
| 2.2 | A new chat's tab takes its title | | live | 6a | ok (rc.11 8/12) | n/t (IT not walked) |
| 2.3 | «…» chat actions | Rename, Pin, Move to folder, Export, Archive, Delete; each chat's transcript view | live | 6a | ok (rc.11 8/12; Export fixed 3d99e8fae (saved file), folder right-click cf138c2b9) | n/t (IT not walked) |
| 2.4 | Controls | this chat's System prompt and Advanced parameters; «n set for this chat» | live + inference (values reach the engine) | 6a, host-workspace | | |
| 2.5 | Temporary chat switch, Save Chat | | live | 6a, S2 | ok (rc.11 8/12) | n/t (IT not walked) |

## 3. Messages

| # | 0.5.0 control | What it does | How | Owner | EN | IT |
|---|---|---|---|---|---|---|
| 3.1 | Person's message: Edit (resend as version 2/2, ‹ ›), Copy | | live | 6a | | |
| 3.2 | Arc's model line «Arc Heavy · Qwen4 35B-A3B Q8» | names the model, never the caller id | live | 6a, host | | |
| 3.3 | File chip with size, Download, preview | | live | 6a | | |
| 3.4 | Copy, Edit the answer | | live | 6a | | |
| 3.5 | Read Aloud | reads the answer | inference (Kokoro) | 6a, S7 | | |
| 3.6 | Good / Bad Response | | live | 6a | | |
| 3.7 | Continue Response | | inference | 6a | | |
| 3.8 | Regenerate menu: try again, with each other model | | inference | 6a | | |
| 3.9 | Fork chat from here | | live | 6a | | |
| 3.10 | «What Arc did · N steps · time»: the job card, folded steps, time, what ran | | inference (a job) | 6a | | |
| 3.11 | Approval and question cards; memory proposal card (Remember, reword, Do not remember) | | inference | 6a | | |
| 3.12 | Citations [n], «N Sources», citation dialog | | inference (file attached) | 6a | | |
| 3.13 | Answer languages: Earendel's own words in the app's language whatever the request's (0.5.0 fix) | | inference, EN app + IT request | host | | |

## 4. Composer

| # | 0.5.0 control | What it does | How | Owner | EN | IT |
|---|---|---|---|---|---|---|
| 4.1 | Send, Enter sends, ⇧Enter new line, Stop, Esc stops | | live + inference | 6a | | |
| 4.2 | «+» › Upload files (also paste and drop) | chip, sent, Open, Download | live | 6a | | |
| 4.3 | «+» › Attach a web page | public pages only, refusal in words | live (network) | 6a | ok (rc.11 8/12: example.com read; 192.168.1.1 refused before any connection) | n/t (IT not walked) |
| 4.4 | «+» › Reference another chat | the model gets the other chat | live + inference | 6a, S2 | ok (rc.11 8/12: the model described the referenced chat) | n/t (IT not walked) |
| 4.5 | «+» › Personal memory per chat and its chip | | live | 6a | ok (rc.11 8/12: chip and «+» row toggle together) | n/t (IT not walked) |
| 4.6 | «+» › Web search toggle | | live + inference | 6a | ok (rc.11 8/12: answered b13070, checked on GitHub) | n/t (IT not walked) |
| 4.7 | «+» › Tools and Skills rows (when Open WebUI offers them) | | live | 6a, host-workspace | broken (rc.11: no Open WebUI bridge (pin-chat-models never ran in 0.6); fixed a31a81fd1, not walked live) | n/t (IT not walked) |
| 4.8 | «@» project files | chip, the file reaches the model, kept on the message | live + inference | 6a, S2 | | |
| 4.9 | «/» commands: Model, Settings, Fork, Status, Temporary; Prompts; Skills | | live | 6a | ok (rc.11 8/12: Status, Model, Settings, prompt; Fork not clicked) | n/t (IT not walked) |
| 4.10 | «#» knowledge, folders, web pages | | live + inference | 6a, host-workspace | broken (rc.11: «Manca il ponte tra la nuova chat e Open WebUI»; fixed a31a81fd1, not walked live; Arc answered without saying the read failed) | n/t (IT not walked) |
| 4.11 | «$» skills | | live | 6a | ok (rc.11 8/12) | n/t (IT not walked) |
| 4.12 | Chat variables form | | live | 6a | ok (rc.11 8/12) | n/t (IT not walked) |
| 4.13 | Model picker: Auto, the Mac's three slots by model name, cloud models, Workspace models, download from the menu | | live | 6a | ok (rc.11 8/12: local slots by name, Workspace model answers; cloud n/t (credentials)) | n/t (IT not walked) |
| 4.14 | Reasoning menu: the model's own levels (Qwen4 High by default in the chat, 0.5.0), carried to the nearest on a model change | | live | 6a | ok (rc.11 8/12: Qwen4 High → Gemma 4 E4B On) | n/t (IT not walked) |
| 4.15 | Project menu «Auto · Project»: Let Arc choose and the Mac's projects; position Below / Above | | live + inference (job uses it) | 6a, S2 | differs (rc.11 8/12: menu ok; with a project chosen Arc said it cannot see its files: compare with 0.5) | n/t (IT not walked) |
| 4.16 | Cloud-project notice and consent before a cloud job | | credentials | 6a, S2 | | |
| 4.17 | Voice Input (dictation) | words at the caret, limit, refusals in words | inference (whisper), Mac microphone | 6a, S7 | | |
| 4.18 | Voice mode | call: listen, send, speak sentence by sentence, stop when spoken over, End call / Esc | inference (whisper, Kokoro), microphone | 6a, S7 | | |
| 4.19 | Draft per chat (text, files, selections) survives a chat switch and a reload; New chat starts empty | | live | 6a | ok (rc.11 8/12) | n/t (IT not walked) |
| 4.20 | Active features shown beside «+» (personal memory, web search) (0.4.0 RC3) | | live | 6a | | |

## 5. Side panel and terminal

| # | 0.5.0 control | What it does | How | Owner | EN | IT |
|---|---|---|---|---|---|---|
| 5.1 | Sections Changes, Browser, Files, Terminal, Background activity; «Open a section»; close; ⌥⌘1–5 | | live | 6c | ok (rc.11 8/12: ⌥⌘1–5) | n/t (IT not walked) |
| 5.2 | Expand the panel, Hide side panel, width kept | | live | 6c | | |
| 5.3 | Changes: «Before Arc's last job → now», +N −M per file, diff in place, search, Collapse all | | inference (a job) | 6c | ok (rc.11 8/12) | n/t (IT not walked) |
| 5.4 | Undo this job…, several jobs, «Undo the other files» (0.5.0 fix: a file changed after the job stays), Redo; refusals in words | | inference (two jobs) | 6c | ok (rc.11 8/12: undo removed index.html, redo restored it byte-identical) | n/t (IT not walked) |
| 5.5 | Files: tree, filter, editor, ⌘S, «●» while edited, close asks, Open in browser | | live | 6c | ok (rc.11 8/12: one click selects, double click opens (compare with 0.5)) | n/t (IT not walked) |
| 5.6 | Editor: Find ⌘F, Find next ⌘G / previous ⌘⇧G, Go to line ⌘L, Wrap ⌥⌘Z | | live | 6c | broken (rc.11: ⌘F ⌘G ⇧⌘G ⌘L ⌥⌘Z did nothing in the editor; fixed b92ca6161, not walked live) | n/t (IT not walked) |
| 5.7 | Terminal: «Arc's commands» first (In progress / Arc is not working. / This session's jobs), «+» shell in the project folder, × hangs up, Clear, Stop | | live | 6c | ok (rc.11 8/12) | n/t (IT not walked) |
| 5.8 | Bottom terminal (⌃⌘T) takes the terminals from the panel | | live | 6c | ok (rc.11 8/12) | n/t (IT not walked) |
| 5.9 | Terminal font and variables from Settings › Workspace › Terminal | | live | 6c, 6b | | |
| 5.10 | Browser: the delivered page; Live preview with the console | | inference (a page job) | 6c | broken (rc.11: Open loads the page; the native view covered Settings and its «…» menu; fixed 95f8b3c28, not walked live; empty from ⌥⌘2) | n/t (IT not walked) |
| 5.11 | Background activity: Running N, Arc is not working in this chat., Finished N, Stop asks | | live + inference | 6c | ok (rc.11 8/12) | n/t (IT not walked) |
| 5.12 | An undo in another window or client refreshes Changes and Files | | live (two windows) | 6c | | |
| 5.13 | A text attachment opens in the Files editor: editable when it matches a project file, read-only otherwise; an HTML source has Open in browser (0.4.0 RC4) | | live | 6c | | |
| 5.14 | Files with no project: one empty state; with a project: search field, rows, opening a source shows the editor and Save (0.4.0 RC5) | | live | 6c | | |

## 6. Pages

| # | 0.5.0 control | What it does | How | Owner | EN | IT |
|---|---|---|---|---|---|---|
| 6.1 | Memory: add (Enter), In memory with origin, Edit in place, Delete asks, To confirm (Confirm/Delete), What I learned (Delete asks), switch for models outside this Mac, «N of 1500», full memory in words | | live | 6d | | |
| 6.2 | Memory: a «remember that…» proposal waits under To confirm | | inference | 6d, 6a | | |
| 6.3 | Routines: New routine, empty state, editor (template, name, request, project, frequency, day, time, notes, check command), Next run text | | live | 6d | | |
| 6.4 | Routine card: Pause/Resume, Edit, History (N), Delete asks | | live | 6d | | |
| 6.5 | Routine card: Run now (a new conversation opens, notified) | | inference | 6d, S2 | | |
| 6.6 | Artifacts: search, tabs with counts, row kind · size · time, chat link, «Delivered», Preview, Live preview with console, Copy to Desktop | | live (after a job) | 6d | | |
| 6.7 | Artifacts: Open, Show in Finder, double click opens | | shell | 6d, S7 | | |
| 6.8 | Agents board: running job, model, Stop, Open the chat | | inference | 6d | | |
| 6.9 | Arc Activity: jobs by project, In progress on top, All states / All projects, steps, Open the chat, Back to the conversation | | live (after jobs) | 6d | | |
| 6.10 | Every page: Back to the conversation and Esc | | live | 6d | | |
| 6.11 | Local projects (Settings › Projects › Open…, Earendel › Local projects…): list sorted by name, Refresh, the project's line and example request, Copy name for the chat (6c 8.1) | | live | 6c | | |
| 6.11a | Import folder…: one folder, secrets, dependencies and build output left out, grouped by reason (6c 8.2) | | shell (folder picker) | 6c, S7 | | |
| 6.11b | Recipe…: build, test, run commands edited and saved, one line ≤ 500 characters (6c 8.3) | | live | 6c | | |
| 6.11c | Undo this job… on a project (6c 8.4) | | inference (a job first) | 6c | | |
| 6.11d | Static analysis request…: a question ≤ 4096 bytes copied for the chat; refused in words on an Arc-made project (6c 8.5) | | live | 6c, S2 | | |
| 6.11e | Live preview: Start, Stop, isolated page, console with counts, Clear (6c 8.6: was blocked on the shell's isolated view B5) | | shell | 6c, S7 | | |
| 6.11f | SQLite copy: Copy database… (closed-database question), Data state, Restore previous version (6c 8.7) | | live (a test SQLite file) | 6c | | |
| 6.11g | Cloud consent per project: Allow the cloud… (folder named), Withdraw (6c 8.8) | | live | 6c | | |
| 6.11h | Every refusal in plain words (6c 8.9) | | live | 6c | | |
| 6.11i | Verification: Quick / Extended, Start, Stop, Show report, Export report…, Free memory (6c 8.10, todo there; 6b's Diagnostics › Check reached the start) | | inference | 6c, 6b | | |
| 6.12 | Help page (⌘? / ⌘⇧/): seven sections, Your work, shortcuts list, Settings paragraph with ⌘F and Settings › Shortcuts | | live | 6d | | |

## 7. Introduction (presentation) and setup

| # | 0.5.0 control | What it does | How | Owner | EN | IT |
|---|---|---|---|---|---|---|
| 7.1 | Introduction at first launch and from Help › See the introduction again / Settings › General › Redo… | | live | 6d | | |
| 7.2 | Steps: name and call name, accent (preview at once), theme, window layout, connected apps, language, about, projects folder, voice; Skip, Back, Continue | | live | 6d | | |
| 7.3 | Connected apps «Yes, have a look» suggests connectors from the Mac's apps | | shell | 6d, S7 | | |
| 7.4 | Summary with Edit per row; Save writes person, language, theme and three Memory entries | | live | 6d | | |
| 7.5 | The model's greeting replaces the fixed line | | inference | 6d | | |
| 7.6 | Setup page: five steps, download meter and pace, heartbeat, failure with Try again and Show report, sky backdrop with pause and reduced motion | | live (a fresh support folder) | 6d, S7 | | |
| 7.7 | First setup proposes a local model that answers while the larger ones download; saved choices kept (0.4.0 RC5) | | live (a fresh support folder) | 6d, S4 | | |

## 8. Menu bar

| # | 0.5.0 item | How | Owner | EN | IT |
|---|---|---|---|---|---|
| 8.1 | Earendel: About, Settings…, Language, Backup, Arc's models…, Export runtime diagnostics (24 hours)…, Verify Earendel…, Cloud models…, Local projects…, Connected apps…, One-plan-per-round development…, Notify when Arc finishes a job…, Keep the Mac awake while Arc works…, Hide, Quit, Quit and Keep Windows | shell | S7 | ok (EN, rc.11 8/12) | n/t (IT not walked) |
| 8.2 | Edit: Undo, Redo, Cut, Copy, Paste, Select All, Find…, Find Next, Find Previous, Go to Line…, AutoFill, Start Dictation…, Emoji & Symbols | shell | S7 | ok (EN, rc.11 8/12) | n/t (IT not walked) |
| 8.3 | View: New session, Close Tab, Rename the session…, Delete the session…, Next Tab, Previous Tab, Simple View, Advanced View, Hide sidebar, Hide side panel, Show the terminal, Changes, Browser, Files, Terminal, Background activity, Appearance (System, Light, Dark), Zoom In, Zoom Out, Actual Size, Use Open WebUI's sidebar, Wrap lines, Enter Full Screen | shell | S7, 6a | ok (EN, rc.11 8/12: tab and session items moved to File and Window) | n/t (IT not walked) |
| 8.4 | Window: system items and each open session window | shell | S7 | ok (EN, rc.11 8/12) | n/t (IT not walked) |
| 8.5 | Help: Earendel Help, See the introduction again, Keyboard shortcuts (opens Settings › Shortcuts) | shell | S7, 6d | ok (EN, rc.11 8/12) | n/t (IT not walked) |
| 8.6 | Every menu title follows the app's language (rebuilt on a change) | shell | S7 | | |

## 9. Default keys (Settings › Shortcuts can change each)

| # | Key | Command | Owner | Result |
|---|---|---|---|---|
| 9.1 | ⌘, | Settings | S7, 6a | ok (rc.11 8/12) |
| 9.2 | ⌘H, ⌘Q | Hide, Quit | S7 | |
| 9.3 | ⌘Z, ⌘⇧Z, ⌘X, ⌘C, ⌘V, ⌘A | Undo, Redo, Cut, Copy, Paste, Select all | S7 | |
| 9.4 | ⌘F, ⌘G, ⌘⇧G, ⌘L | Find, Find next, Find previous, Go to line (Files editor) | 6c | |
| 9.5 | ⌘N, ⌘W, ⌃Tab, ⌃⇧Tab | New session, Close tab, Next tab, Previous tab | 6a | |
| 9.6 | ⌘1, ⌘2 | Simple view, Advanced view | 6a | |
| 9.7 | ⌃⌘S, ⌥⌘B, ⌃⌘T | Sessions, side panel, terminal | 6a, 6c | |
| 9.8 | ⌥⌘1 … ⌥⌘5 | Changes, Browser, Files, Terminal, Background activity | 6c | |
| 9.9 | ⌘=, ⌘−, ⌘0 | Zoom in, out, actual size (interface scale) | 6a | ok from the View menu (rc.11 8/12); keys n/t: Italian layout vs the walk tool |
| 9.10 | ⌥⌘Z | Wrap lines | 6c | |
| 9.11 | ⌘M | Minimize | S7 | |
| 9.12 | ⌘⇧/ (⌘?) | Earendel Help | 6d | |
| 9.13 | ⌘D | Dictation in Quick Entry | S7 | |
| 9.14 | ⌃⌥Space | Quick Entry from any app (global) | S7 | |
| 9.15 | ⌘K | Search chats | 6a | |

## 10. Settings (every section, both languages)

| # | Section › Page | Controls | How | Owner | EN | IT |
|---|---|---|---|---|---|---|
| 10.1 | Frame (6b 0.1–0.6) | search ⌘F (Esc clears, then closes), breadcrumb, close; footer Export…, Import…, Reset to defaults… | live; export save panel: shell | 6b, S7 | ok (rc.11 8/12: search, Esc clears then closes; keyboard back to the chat fixed b609fbfa8) | n/t (IT not walked) |
| 10.2 | General › Language (6b 1.1–1.2) | Like the Mac / Italiano / English; chat at once, menus on restart | live; Restart now: shell | 6b | | |
| 10.3 | General › Arc's work (6b 1.3) | Keep the Mac awake | shell | 6b, S7 | | |
| 10.4 | General › Your avatar (6b 1.4) | Initials / Image, Name, Initials, Choose… / Remove, Email, Bio, Gender, Birth date | live | 6b | | |
| 10.5 | General › Arc's avatar (6b 1.5) | Earendel circle / Particles | live | 6b | | |
| 10.6 | General › Quick Entry (6b 1.6) | switch, recorder ⌃⌥Space, Reset | shell | 6b, S7 | | |
| 10.7 | General › Introduction (6b 1.7) | Redo… | live | 6b, 6d | | |
| 10.8 | Appearance › Theme and color (6b 2.2–2.4) | System / Light / Dark; accents: 0.5.0's Earendel, Indigo, Sage, Plum, Graphite, plus the warm Orange, Coral, Raspberry, Gold (Italian: Indaco, Salvia, Prugna, Grafite and the warm names); 11 themes; preview pinned | live, each accent light and dark | 6b, 6c | | |
| 10.9 | Appearance › Text (6b 2.5–2.7) | interface font, scale (⌘+ ⌘− ⌘0), chat text, line spacing | live | 6b | | |
| 10.10 | Appearance › Code (6b 2.8) | code font, code size | live | 6b | | |
| 10.11 | Appearance › Density (6b 2.9) | Comfortable / Compact (detail in English in the EN app, 0.5.0 fix) | live | 6b | | |
| 10.12 | Appearance › Chat (6b 2.10) | selector Below/Above, width, transcript view, reasoning open, tool calls, file diffs: each changes the conversation | live | 6b, 6a | | |
| 10.13 | Appearance › Motion (6b 2.11) | Reduce animations | live | 6b | | |
| 10.14 | Appearance › Window (6b 2.12) | Simple / Develop / Focus | live | 6b | | |
| 10.15 | Notifications (6b 3.1–3.2) | master switch, Test notification, five by type | live; test and permission: shell | 6b, S7 | | |
| 10.16 | Shortcuts (6b 4.1) | search, Restore all, record, ⊗, Esc keeps, conflicts said | live; menus paused while recording: shell | 6b, S7 | | |
| 10.17 | Chat (6b 5.1–5.2) | Personality, Time zone, System prompt, Advanced parameters, User variables | live | 6b | | |
| 10.18 | Sessions (6b 6.1–6.3) | Archive after N days (never pinned), Archived list with Restore, New projects folder Choose… | live; folder panel: shell | 6b | | |
| 10.19 | Models › On the Mac (6b 7.1–7.4) | level cards, memory line, This Mac, swap warning, library (tabs, sort, find, ⓘ), Use as, download/remove, Q4 test options, Find more (Hugging Face), Add model file…, Your models | live; download and search: network | 6b | | |
| 10.20 | Models › Cloud providers (6b 7.5–7.8) | Use cloud models, daily budget and spent bar, ChatGPT, OpenAI, Anthropic, xAI, Compatible endpoint, detail pages | live; keys: credentials | 6b | | |
| 10.21 | Models › Subagents (6b 7.9) | parallel, steps 4–40, subagent thinking, per-slot thinking (recommended level named) | live | 6b | | |
| 10.22 | Models › Fallback (6b 7.10) | Use as fallback | live | 6b | | |
| 10.23 | Projects (6b 8.1) | Local projects: Open… | live | 6b, 6c | | |
| 10.24 | Workspace › Working folder (6b 9.1) | Choose… | shell | 6b | | |
| 10.25 | Workspace › Repository (6b 9.2) | look in (Add…, Clear), Exclude, found, Import… | live | 6b | | |
| 10.26 | Workspace › Terminal (6b 9.3) | font with sample, variables | live; installed fonts: shell | 6b | | |
| 10.27 | Security › Arc's commands (6b 10.1–10.4) | level Open / Protected / Ask, approval, wait, always-allowed list; loosening asks natively | live; loosening: shell | 6b, S7 | | |
| 10.28 | Security › Secrets (6b 10.5) | Hide secrets | live | 6b | | |
| 10.29 | Connections (6b 11.1–11.2) | Services and apps Arc can use; Apps that can use Arc (in the page column, 0.5.0 fix), Allow, Revoke | live; approve: shell | 6b | | |
| 10.30 | Voice › Dictation (6b 12.1) | shortcut, language, maximum length | live; shortcut: shell | 6b | | |
| 10.31 | Voice › Reading aloud (6b 12.2) | switch, voice, Listen | inference (Kokoro) | 6b | | |
| 10.32 | Memory and backup (6b 13.1–13.2) | Memory page; Make a backup now…, Restore… | live; backup: shell | 6b, S7 | | |
| 10.33 | Diagnostics (6b 14.1–14.2) | Earendel check (Verify…); runtime diagnostics Export… | inference; export: shell | 6b, S7 | | |
| 10.34 | Advanced (6b 15.1–15.2) | One-plan-per-round; Arc's limits (loosening asks) | live; loosening: shell | 6b, S7 | | |
| 10.35 | Every 0.5 preference migrates at first launch (UserDefaults → host) | | shell, a copy of a 0.5 profile | S7, 6b | | |

## 11. Shell and system

| # | 0.5.0 function | How | Owner | Result |
|---|---|---|---|---|
| 11.1 | Notices: approval requested, Arc needs an answer, answer ready, job not completed, background job finished; click opens the chat | inference + shell | S7 | |
| 11.2 | Keep the Mac awake while Arc works | inference + shell | S7 | |
| 11.3 | Quit asks while Arc works; Quit and Keep Windows | shell | S7 | |
| 11.4 | Several windows, each a session; Window menu lists them | shell | S7 | |
| 11.5 | Quick Entry from any app, dictation in it | shell, microphone | S7 | |
| 11.6 | Use Open WebUI's sidebar (View): Open WebUI reachable | shell | S7 | broken (rc.11): opening Open WebUI froze the app for good (set_cookie inside the event loop); fixed 296e13dac, not walked live |
| 11.7 | Engine and host recovery after a crash (the status line, restart) | shell | S7 | |

## 12. Inference walk (one job at a time)

Each from a request typed in the chat, as a person would, in English, then one in Italian. Before each:
the engine's `/api/ps` shows no other run. The basic chat cases of every gate (picture, document) included.

| # | Request kind | Checks rows | Result |
|---|---|---|---|
| 12.1 | A picture pasted, a question about it | 3.3, 3.12 | |
| 12.2 | A PDF or Word file, a fact inside | 3.12, 4.2 | |
| 12.3 | A small project job («a CLI that … with tests») | 3.10, 5.3, 5.10, 6.6, 6.8, 6.9, 11.1 | |
| 12.4 | A second job in the same chat, then undo both, redo | 5.4, 5.12 | |
| 12.5 | «Remember that I …» | 3.11, 6.2 | |
| 12.6 | Regenerate, Continue, Read Aloud | 3.5, 3.7, 3.8 | |
| 12.7 | Dictation and Voice mode | 4.17, 4.18 | |
| 12.8 | Web search question | 4.6 | |
| 12.9 | Routine Run now | 6.5 | |
| 12.10 | Introduction greeting | 7.5 | |
| 12.11 | Earendel check | 10.33 | |

## Walk log

Each walk: date, 0.6 build (commit, signature), 0.5.0 build, what was tried, the results above filled in,
defects with their commit or owner.
