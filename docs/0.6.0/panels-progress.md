# 0.6.0 — session 6c: workspace panels, editor, terminal, browser, review and undo

Branch `claude/060-ui-panels-6d3e4e`, rebased on 6a's `claude/gallant-joliot-3610f1` at a54b802bf (the UI
foundation: `@/kit`, `@/frame`, the shell bridge; every commit checked on its own with tsc, eslint and vitest). Code in
`chat-ui/src/workspace/` (own folder: one mount line in the app frame, own API module and strings, so the
four UI sessions do not collide in `App.tsx`, `client.ts` and `it.ts`).

Parity rule (Giuseppe, 2026-12-04, absolute): 0.6.0 loses no feature or option of today's app; icons and
some placement may change. **Today**: `source` = read from the Swift code; `b17` = tried live in today's
app by the coordinator (reference notes in `docs/0.6.0/parity/`). **0.6.0 live**: **todo** · **built**
(code and vitest, not yet against the real host) · **blocked** (built, waits for a host route or the
shell bridge; tried only against a stand-in) · **done** (works against a real isolated host as a person
uses it). A row is done only when both columns match in function; screenshots are illustrations.

Sources ported: `ProjectPanel.swift`, `CodeEditor.swift` + `packaging/code-editor/editor.src.js`,
`TerminalPage.swift`, `TerminalFont.swift`, `ShellTerminal.swift` (TerminalScreen.swift is replaced by
xterm.js, not ported), `ChatBrowser.swift`, `UndoJob.swift`, `DeveloperWindow.swift`,
`VerificationWindow.swift`, `Workspace*.swift`, `LayoutPresets.swift`, `ChatPanelHost.swift`, the
attachment-document bridge of `EarendelWindow.swift` (`earendelAttachmentDocument`, `showAttachment`).
Checks read for rows and first failing tests: `ProjectPanelCheck`, `UndoJobCheck`, `ChatBrowserCheck`,
`WorkspaceCheck`, `WorkspaceExtrasCheck`, `WorkspacePagesCheck`.

## 1. Side panel frame (ChatPanelHost.swift, Workspace.swift)

| # | Feature | Host route / bridge | Today | 0.6.0 live |
|---|---|---|---|---|
| 1.1 | One panel at the right; every open section is a tab (Changes, Browser, Files, Terminal, Background activity), switched in place | — | source | **done** (five tabs switched in place) |
| 1.2 | «+» menu: every section with icon and keys (⌥⌘1…⌥⌘5); Changes shows +added −removed, Activity «N running»; open sections checked | review totals (G2), `GET /jobs?conversation=&running=true` | source | **done** (menu, icons, ⌥⌘ keys, checks); counts built |
| 1.3 | Tab ×: shown tab becomes right neighbour, else left, else panel closes; tabs and shown tab remembered across launches | local storage | source | **done** (× moves to the left neighbour; tabs and panel kept across a reload) |
| 1.4 | Unsaved dot «●» on the Files tab while the editor has an edit | — | source | **done** («Files ●» while README.md was edited, gone after Don't Save) |
| 1.5 | Bar's right end: Clear (only for a shell in Terminal), Expand/Reduce (panel over the whole width beside the sessions), Hide | — | source | **done** (Clear on a shell, Expand over the chat beside the sessions, Reduce, Hide button and ⌥⌘B) |
| 1.6 | Panel width dragged, saved, double-click resets; `fit`: panel gives way first, then sidebar; minimum kept, covers the chat when the window is too narrow | — | source | **done** (drag, double click back to 320) |
| 1.7 | Bottom terminal strip across the window (layout Develop), height dragged and saved, keeps 420 px for the columns, ⌃⌘T toggles; terminals move between bottom and the Terminal tab keeping their shells | — | source | **done** (⌃⌘T, shells move with their screen, height drag and double-click reset) |
| 1.8 | Title-bar toggles: sessions (⌃⌘S), bottom section (⌃⌘T), side panel (⌥⌘B), accent while shown | coordinate with 6a (frame) | source | **done** (⌃⌘S, ⌃⌘T, ⌥⌘B; accent while shown) |
| 1.9 | Layout presets Simple / Develop / Focus with drawn previews; a hand-made layout is none of them | Settings page is 6b's; state here | source | todo |
| 1.10 | Panel follows the shown chat's project; a chat without project says so | `Conversation.project`, project info (G1) | source | **done** (name and folder from `GET …/project`; a chat without one says so) |
| 1.11 | Panel closes when an attachment preview opens beside the chat (buffers kept) | — | source | **done, no code**: today the right column closes because the file preview takes its place (`EarendelWindow.showFile`). On the trunk a document or page opens in the panel itself (`open-attachment`, 3.10, 3.11), and images, PDF, audio and video open in 6a's viewer over the whole window (`FileCard` Preview); nothing takes the panel's place, and Files stays mounted under the viewer |

## 2. Files (ProjectPanel.swift)

| # | Feature | Host route / bridge | Today | 0.6.0 live |
|---|---|---|---|---|
| 2.1 | Header: project name (uppercase today; sentence case by the foundation rule; accent, full path tooltip), «Show folder in Finder», «Refresh» | G1 tree; B1 reveal | source | **done** (name from `GET …/project`); Finder blocked (B1) |
| 2.2 | Tree: folders first, natural order, hidden `.earendel`, `.earendel-tmp`, `.git`, `.DS_Store`; at most 2,000 per folder; links shown as files, never followed; lazy folders | G1 | source | **done** (host 1.7.0: Finder order, `.earendel*` hidden, `src` opened to `lib`, `file2.py`, `file10.py`; «more than listed» line built) |
| 2.3 | Filter field: words narrow to a flat list of relative paths, case and accent insensitive, ≤2,000 found of ≤10,000 seen | G1 (`?q=`) | source | **done** (`…/tree?q=`: «file1» → `src/file10.py`; «more match» line built) |
| 2.4 | Empty states: no project («…when Arc creates files, you see them here»), empty folder, no match, «Opened files appear here» | — | source | **done** (no project on a new chat; no match, empty folder built) |
| 2.5 | Split preview ← | → tree, 58 % default, divider dragged and saved | — | source | built |
| 2.6 | Selecting a file previews it at once: text in the editor; images, PDF, audio, video in a viewer; binary and >10 MB said so | G1 read + raw content | source | **done** for text (README.md, hello.py, mixed.txt); viewers for media built, not tried |
| 2.7 | Space / double click: Quick Look of the selected file; double click on a folder opens or closes it | B2 Quick Look (shell) or in-page viewer | source | todo (B2 or the in-page viewer); folder double click not built |
| 2.8 | Context menu: Preview, Open (allowlisted types only, checked again at the click), Show in Finder, Copy path | entry `openable` from host (G1); B1 open/reveal | source | built; Open/Show blocked (B1), Copy path built |
| 2.9 | Refresh every 10 s keeps open folders and selection; the open file follows disk (see 3.9) | G1 + `stamp` | source | built; the open file following disk **done** (3.9) |
| 2.10 | «Open» from Changes selects the file (opening its folders) and previews it | — | source | built, blocked (G1); not tried (the last test job changed nothing) |
| 2.11 | Leaving an edited file (another file, another project, Files tab closing) asks Save / Don't Save / Cancel; selection snaps back while asking | — | source | **done** for another file (dialog, Don't Save, the other file opens); closing the Files tab built with tests; another chat or project not yet (the edit is dropped when the chat changes). A page keeps it: 6d's pages keep the chat open under them (16daec659) and the hidden panel keeps Files; live on the trunk, an edit to hello.py survived Projects and Esc back, still unsaved |

## 3. Code editor (CodeEditor.swift, editor.src.js)

| # | Feature | Host route / bridge | Today | 0.6.0 live |
|---|---|---|---|---|
| 3.1 | CodeMirror 6 at the versions today's page pins, same 18 languages and file-name map, line numbers, fold gutter, active line, bracket matching, rectangular selection, selection matches, history, indent with Tab (4 spaces) | — | source | **done** in part (CodeMirror with line numbers, folding, typing); the language list not checked one by one |
| 3.2 | Colours: one palette per appearance (light: CodeMirror default, dark: One Dark lifted to AA), mapped to 6a's tokens | — | source | built, blocked (G1: no file opens) |
| 3.3 | Find ⌘F, next ⌘G, previous ⇧⌘G, replace, go to line ⌘L, wrap ⌥⌘Z (button too, tooltip with keys), Italian phrases | — | source | built; not tried live |
| 3.4 | Save ⌘S and Save button; enabled only when edited and not locked | G1 write | source | **done** (⌘S wrote the edit to disk; Save disabled after) |
| 3.5 | Bar: «● name» while edited (tooltip «Unsaved changes»), one status line: read-only attachment / save problem (red) / Arc working / mixed line ends | — | source | **done** («●», «Mixed line ends: read only») |
| 3.6 | Line ends kept: LF, CRLF written back; mixed: read-only | G1 (`line_ends`) | source | **done** for mixed (read-only, the host's `writable` false); a CRLF file written back not tried |
| 3.7 | Locked while a job of the open chat runs («Arc is working on this project») | `Job.status` | source | built (a running job of the chat or the host's `busy`); not seen live (test jobs end in 4 s) |
| 3.8 | Save refusals in plain words: nothing open, Arc working, mixed ends, outside the project or a link; save failure message | G1 write errors | source | built (plain words for each 1.7.0 code, tests) |
| 3.9 | File changed on disk: without edit the new text shows (scroll and cursor kept); with edit «Keep my changes / Use the disk version»; deleted: an edit stays, else closed | G1 `stamp` / `If-Match` | source | **done** (changed on disk under an edit: «Keep my changes», then ⌘S wrote mine); an unchanged version that turns read-only locks without a conflict (test) |
| 3.10 | «Open in browser» for .html/.htm files and HTML attachments | → Browser 5.6 | source | «Open in browser» for HTML project files and HTML attachments: one helper (`showHtml`, a8e541722); the button shown live on a project `index.html`; the page itself not played (B5 for the shell's view) |
| 3.11 | Attachment documents: a chat attachment opens read-only in the editor beside the chat; when the current chat's project has the same path with the same bytes, Files opens that project file instead (LEARNINGS 2026-12-03) | attachment content; G1 read | source | **done** (a8e541722, 6a's `open-attachment`): a text or HTML chat file up to 10 MB opens in Files read only («Attachment, read only»), else the chat's own preview. Live: Arc's `notes.md` opened read only and typing changed nothing; an attached `index.html` with the project file's text opened the project file instead (tree selection, editable) |
| 3.12 | Quit with an edit: Save / Don't Save / Cancel; with a job running, Save stops Arc first | B3 `onBeforeQuit` | source | built (`files/saveQuestion.ts`, tests; Files stays mounted while its tab is open, so the guard lasts across tabs and a hidden panel); live: the guard answers yes without an edit; with an edit not tried (G1 not in my host build). Save after Stop does not wait for the job to end as Swift did (sessions idle): a refusal keeps the app open with its reason. S7's `beforeQuit({ running })` (bf0d92959) through 6a's three-answer `onBeforeQuit` (6cd6ddae1): Save or Don't Save answer "quit", Cancel "cancel", nothing unsaved "ask"; with `running` the question adds «Arc is still working…» as Swift's quitAlert (8e343ef1e). Live on host 4d4fc48a6 through `window.earendel.beforeQuit`: "ask" without an edit; with an edit the question (with and without the running line), Cancel → "cancel", Don't Save → "quit", Save wrote the file to disk and the next call answered "ask". Don't Save keeps the edit until the app really quits, so a later guard's cancel loses nothing |

## 4. Terminal (ShellTerminal.swift, TerminalFont.swift, TerminalPage.swift embedded)

| # | Feature | Host route / bridge | Today | 0.6.0 live |
|---|---|---|---|---|
| 4.1 | Tabs: «Arc's commands» first (not closable), then shells «zsh 1», «zsh 2»…; tab widths fit titles; «+» new shell | — | source | **done** (two shells, tab ×, «+» always shown) |
| 4.2 | Shell: person's login shell (`-zsh`) in the project folder, else Settings › Workspace › work folder, else home; env extras from Settings; venv activation typed first when `build/venv` exists | G3 PTY | source | **done** (host 1.9.0: opened with `conversation_id` alone, the host picked the project folder; venv line is the host's); env extras not sent (no Settings key yet, 6b) |
| 4.3 | xterm.js: colours (logo's Night/Paper palette), scrollback, selection + ⌘C, paste (bracketed), resize follows the panel, alternate screen, application cursor keys | G3 resize | source | **done** (palette, resize; ⌘C and paste not tried) |
| 4.4 | Stop: Ctrl-C to the shown shell; on Arc's tab stops Arc's work in the open chat after confirmation, «Stopping…» until it ends | G3; `POST /conversations/{id}/stop` | source | **done** (Stop through `POST /terminals/{id}/interrupt` cut `sleep 30`); stop Arc built (the test jobs end in 4 s) |
| 4.5 | Shell ended: «[Shell ended. Close the tab or open another with +.]», tab title «· ended» | G3 exit | source | **done** |
| 4.6 | Closing a tab or quitting hangs the shell up (SIGHUP to its group) | G3 delete | source | **done** (tab × and leaving the page; `GET /terminals` checked after each) |
| 4.7 | Clear (⌘K in the panel bar) sends form feed | G3 | source | **done** |
| 4.8 | Font: bundled JetBrains Mono Nerd Font Mono, any installed Nerd/monospaced font chosen in Settings, Nerd Font fallback for prompt glyphs | B4 installed fonts; setting key agreed with 6b | source | **done** for the bundled font; the Settings choice todo (B4, 6b) |
| 4.10 | Terminal level Protected / Ask (Settings): a fenced shell, only in a project folder | 1.11.0 `level`, 409 `no_project`, 503 `unavailable` | host 1.11.0 | **done** (shield and «· Protected level» on the tab; a chat without project says the rule in words; 503 shows the host's reason, test) |
| 4.9 | Arc's commands tab: running rows on top with Stop, the jobs of this session newest first; each job: request, state, date, duration, helpers, steps in plain words folded («3 times»), «command» opens the raw command and its output | `GET /jobs?conversation=`; G4 step output | source | **done** on the local branch `claude/060-ui-panels-joblist` (6d's shared JobList, rebuilt on cfba7b3d0, commands="all": `python3 hello.py` and its output read back from 1.8.0 on host 4d4fc48a6); this branch keeps the job steps until 6d's c4aa49497 is in the base |

## 5. Browser (ChatBrowser.swift) — native view is session 7's

| # | Feature | Host route / bridge | Today | 0.6.0 live |
|---|---|---|---|---|
| 5.1 | Chrome: ← → ↻, address/search field («Address or search»), «…» menu, ✕ | B5 browser bridge | source | **done** in a plain tab (← → ↻ ✕ «…», a page on another local port with its scripts); native view blocked (B5) |
| 5.2 | Address → URL: a URL as typed, a host gets `https://`, else DuckDuckGo search | — | source | **done** |
| 5.3 | A delivered web page opens by itself when a job of the shown chat ends (newest delivery, `index.html` first); retries 2 s→30 s backoff until the host answered six times without a page | `Delivery.open_url`; G5 live page | source | **done** on contract 1.15.3 (d3a7b2b54): `open_url` is the host's live route, so the auto-open takes 6a's `deliveredPageId`/`openDeliveredPage` (the job card's «Open» rule). Tried live on S2's 1.15.6 host with 6a's fake engine: a «page» request delivered, the Browser tab opened by itself on the served `http://127.0.0.1:<port>/` page (POST `/artifacts/{id}/live` 200); the card's «Open the delivered page» opened it again in the Browser tab; after a reload the older delivery did not open by itself. No 2 s→30 s retry: the job's own events bring the delivery |
| 5.4 | Page runs scripts and sound without a click; own data kept between launches; new-window links open in place; file inputs open the Mac's panel | B5 | source | blocked (B5) |
| 5.5 | Import cookies from Chrome or Brave (one site or all), Keychain asked by macOS | B5 | source | built, blocked (B5) |
| 5.6 | Plays a standalone HTML attachment or editor file | B5 `openHtml` | source | built, blocked (G1, B5) |
| 5.7 | ✕ closes the page and lets the host's live server stop | G5 stop | source | **done** (d3a7b2b54): ✕ posts `/earendel/artifacts/live/stop` as Swift's Browser does on close; tried live on the 1.15.6 host: ✕ sent the stop (200) and the page's port no longer answered |
| 5.8 | Plain browser tab without the shell: clear fallback (open in a new tab / say the native view is needed) | — | source | **done** |

## 6. Changes and job review / undo (UndoJob.swift)

| # | Feature | Host route / bridge | Today | 0.6.0 live |
|---|---|---|---|---|
| 6.1 | Changes: «Before Arc's last job → now», a row per file: chevron, icon, name, folder dimmer, +N −M, «open in Files» | G2 review | source | **done**: the host's review (1.21.0, **live**), else `Job.changes` on an older host; read again after an undo or redo (6b63ed158, **live**) |
| 6.2 | Row click opens its diff in place (several at once, kept on refresh); numbered old/new columns, green/red/grey bands; ≤ N lines then «N more lines not shown»; «diff cut: the file changed a lot»; deleted / non-text messages | G2 | source | **done** (also a new file's diff without a hunk header) |
| 6.3 | Search field narrows files by path; «Collapse all»; loading / no project / no changes / refusal messages | G2 | source | **done** (search, no match, Collapse all) |
| 6.4 | Undo this job: review first, sheet with files and diffs; confirm / blocked (changed outside, interrupted write, missing copy) / nothing / redo | G2 | source | **done**, **live** on the G2 host (1.21.0): one job undone, its files listed; redo plan when nothing is left to undo (as today) |
| 6.5 | Skip files changed outside Arc («Undo the other files») | G2 restore `skip_changed` | source | **done**, tried live on 1.47.0 (2026-12-05); the list now says the kept file stays (24db0e05c) |
| 6.6 | Earlier jobs…: pick the oldest to undo; the list of jobs undone newest first; stops at the first that cannot | G2 restore `through_job_id` | source | **done**, **live**: two jobs undone together, «2 jobs undone, from the most recent.» (ee293ffde) |
| 6.7 | After an undo: result in words and «Redo»; redo result | G2 redo | source | **done**, **live**: Redo from the result and from the redo plan |
| 6.8 | Every refusal code in plain words (`not_last_job`, `changed_outside_arc`, `job_interrupted_during_write`, `snapshot_missing`, `project_busy`, `nothing_to_redo`, `newer_job`, `workspace_refused`, `journal_unreadable`, `job_not_found`) | G2 | source | built (unit tests on every code); `not_last_job` **live** (the job undone from outside while the dialog was open) |
| 6.9 | Entry points: the status bar's project menu «Undo this job…» (N4.4), Projects window, Changes panel | G2 | source | Changes **done**. Status bar project **done** (16cb1b310, in 6a's bar after the engine line): the host's project for the shown chat, else its newest job's; the menu opens the review of the chat's newest job. Live on host 4d4fc48a6: the name shown; the menu opened above the bar; «Undo this job…» opened the dialog, which says the review route is missing (G2); a new chat shows none. The menu's «Open Projects» sends `open-page projects` (the Projects page, section 8). An answer's «Review or undo» link (6a's `undo-job`) opens the same review (59118a72c), live through `window.earendel.command("undo-job")`; a job card's «Review or undo…» names its job (5bf186236), live: the review asked for that job's id |

## 7. Background activity / Arc's activity (TerminalPage.swift) — overlaps 6d's activity board

| # | Feature | Host route / bridge | Today | 0.6.0 live |
|---|---|---|---|---|
| 7.1 | Side panel «Background activity»: open chat only; «Running N» cards (title, time, ■ Stop with confirm, steps folded in one line that opens them), then «Finished N · K failed» | `GET /jobs?conversation=`, job events, stop | source | **done** («Running 0», «Finished 2», steps opened); Stop built; with 6d's JobCard on `claude/060-ui-panels-joblist` (a running card with Stop seen live, then Finished) |
| 7.2 | Full page «Arc's activity»: all sessions by project, running on top, filters by state and project, «Open the chat» | G4 (jobs across conversations, `?project=`) | source | 6d owns it (coordinator, 2026-12-04) |

## 8. Projects window (DeveloperWindow.swift) and Verification (VerificationWindow.swift)

| # | Feature | Host route / bridge | Today | 0.6.0 live |
|---|---|---|---|---|
| 8.1 | Projects list, refresh, «Copy name for the chat» with an example request worded for the project's kind | G6 `/earendel/projects` | source | **done** (77465e602): the list sorted by name, Refresh, the project's line and example request worded for its kind; «Copy name for the chat». tried live on the 1.15.6 host through 6d's page registry (local integration branch); the copy is said as failed in the test browser pane, which denies the clipboard to every page |
| 8.2 | Import folder… (native picker, one folder, copy excluding secrets, deps, build output…; what was left out grouped by reason) | G6 import; B6 picker | source | **done**: the shell's folder picker (S7; disabled with a line without the shell, as the host refuses the import without the window), the copy selected after import, what was left out named in the status and in full in its tooltip. Tried live with a stand-in picker on a test folder: 2 files copied, `.env` left out and named |
| 8.3 | Recipe… (build, test, run commands; edit and save, one line ≤500 chars) | G6 recipe | source | **done**: the host's recipe text, the three commands edited in place (an empty field removes the step). Tried live: a Test command saved and read back from the host |
| 8.4 | Undo this job… (6.4) | G2 | source | **done** (236040495): the same review dialog on the project's routes (`/projects/review*`). Tried live: «no job to undo» on a project Arc has not changed |
| 8.5 | Static analysis request… (question ≤4096 bytes, copied for the chat) | — | source | **done**: the question (at most 4096 bytes) turned into the request to paste in the chat. Tried live; the copy is refused by the test pane only |
| 8.6 | Live preview start/stop, isolated page (own origin only, blocked loads logged), console under it with counts, Clear | G6 preview; B5 isolated view | source | blocked on B5: the isolated page view is the shell's (session 7); the page leaves it out until then |
| 8.7 | SQLite copy: Copy database… (closed-database confirmation), Data state, Restore previous version | G6 data/* | source | **done**: the closed-database question, Data state, Restore previous version (danger). Tried live with a test SQLite file: copy made (1 table, 2 rows), restore refused in words (no previous version) |
| 8.8 | Cloud consent per project (allow / withdraw, folder named) | G6 `/earendel/cloud/projects` | source | **done**: allow (the folder named, the budget said) and withdraw. Tried live both ways on a test project |
| 8.9 | Every refusal reason in plain words (~35 codes) | G6 | source | **done**: about 37 reasons in today's words, then HTTP status; tests for import and data refusals; seen live for rollback |
| 8.10 | Verification: Quick (≤10 min) / Extended (≤60 min) profile, Start, Stop, Show report, Export report…, Free memory after a memory refusal | G7 `/earendel/verification*`, `/earendel/models/unload-idle` | source | todo (G6/G7) |

## Host gaps — G1, G3, G4 owned by the host session «0.6.0 · Host: file del progetto, terminale PTY, job»; G2 by session 2

Since host 77ce7c51f, G1 is contract 1.7.0, G3 is 1.9.0/1.11.0 (the fenced level moved from 1.10.0 to 1.11.0 at b08f12592, unchanged) and G4 is 1.8.0, all used or tried below («Against the host…»). The proposal as first written, on 2026-12-04 (contract 1.5.0 on 6a's branch): G3 is mostly in 1.4.0 (`/terminals*`); still missing
are `conversation_id` → cwd = project dir, the env extras and the venv activation line. G1's flat list is
1.5.0's `GET …/project/files?q=`, so the one-level tree is asked as `GET …/project/tree?path=`. G2 follows
session 2's design note (66a9a272d): `GET /jobs/{id}/review`, `POST /jobs/{id}/undo {skip_changed?,
through_job_id?}`, `POST /jobs/{id}/redo`. Routes sent to the host session on 2026-12-04 for confirmation.

- **G1 Project files** (none in v1; Swift read and wrote the disk itself). Proposed, all under
  `/earendel/chat/v1/conversations/{id}/project`: `GET` → `{name, dir, exists}`; `GET …/tree?path=`
  one level `{entries:[{name, path, kind: file|folder|link, size, modified, openable}]}` (folders first,
  natural order, hidden names, ≤2,000, links not followed); `GET …/files?q=` flat matches (≤2,000 of
  ≤10,000 seen); `GET …/file?path=` → `{kind: text|media|binary|too_large, text?, line_ends: lf|crlf|mixed,
  media_type, size, stamp}` (text decoded as today's `EditorText.kind`, CRLF shown as LF); `GET
  …/file/content?path=` raw bytes with `Range` (images, PDF, audio, video); `PUT …/file?path=` `{text}`
  with `If-Match: <stamp>` → `{stamp}` | `409 changed_on_disk` | `423 project_busy` (a job of the chat
  runs) | `403 outside_project` (link on the way, outside) | `409 mixed_line_ends`; atomic, keeps
  permissions and line ends. The host decides kind, openable and writability (today's
  `ProjectFileGuard`, `EditorText`, `ProjectNode.openable`), the UI shows.
- **G2 Review / restore / redo**: `/earendel/projects/review{,/restore,/redo}` exist but require Open
  WebUI's user, the window header and `x-earendel-native` (control.rs `routes`). Ask: accept the chat
  session (bearer or cookie), or v1 `GET /conversations/{id}/project/review`, `POST …/review/restore`
  `{job_id, skip_changed?, last_job_id?}`, `POST …/review/redo` `{job_id}` with today's JSON shapes; a
  `project.changed` event (or `job.finished`) to refresh. Changes uses the review (64 KB diffs, counts,
  history), not `Job.changes` (8,000 chars, 12 files).
- **G3 Terminal PTY** (session 2 is adding it): create `{conversation_id?, cwd?, cols, rows}` → `{id,
  shell, cwd}`; output stream with replay from an offset after reconnect; input bytes; resize; interrupt;
  close = SIGHUP to the process group; exit status event. Shell as today: login shell `-zsh`, cwd =
  project dir, else the work folder setting, else home; env extras from Settings › Workspace › Terminal
  with the terminal's own variables winning; Earendel's test and engine variables removed; venv activation
  line typed first when `build/venv` exists. Bearer must work for the stream (fetch, not EventSource) or
  a WebSocket with the one-time ticket.
- **G4 Arc's commands**: per job step the raw command, exit code and saved output (Swift read
  `.earendel/journal/<job>.jsonl` and `streams/<n>.log` from disk); `Job.steps` holds only the last 60
  without output. Proposed `GET /jobs/{id}/steps?after=` (all steps) and `GET
  /jobs/{id}/steps/{seq}/output?tail=` (≤ 64 KB); `GET /jobs?project=` for the activity page.
- **G5 Delivered page live**: `POST /earendel/artifacts/{id}/live` and `…/live/stop` are native-only; v1
  route to serve a delivery's page on its private loopback port (or `Delivery.open_url` already served),
  and stop.
- **G6 Projects window**: resolved by session 2 (e17d56558, in the 1.15.6 host): `/earendel/projects*` and
  `/earendel/cloud/projects` take the chat session with the window's `X-Earendel-Window` id (without it:
  403 `native_selection_required`). They stay outside contract v1; the page types them locally with a
  strict parse. They list only the owner's copies (`progetto-<12 hex>`), as today's window does; the
  projects the chat's jobs made come from `GET /chat/v1/projects` (session 2, 217afd263, proposed 1.18.0).
- **G7 Verification**: `/earendel/verification{,/start,/stop,/activity}` and `/earendel/models/unload-idle`
  with the chat session.

## Shell bridge (session 7's `shell/bridge.d.ts`, through `@/frame/shell`)

Since the rebase the panels use 6a's `shell()`, `onCommand`, `runCommand` and `onBeforeQuit`; my own
`workspace/shell.ts` and `Confirm.tsx` are gone. Every control that needs the shell is disabled or falls
back while `shell()` is undefined (a plain browser tab).

- **B1** `revealInFinder(path)`, `openPath(path)` (the host's `openable` decides the item); a refusal
  (the file went away) is said in the app's toast. Copy path uses the web clipboard.
- **B2** `quickLook(path)` exists in the bridge; 2.7 does not use it yet.
- **B3** `onBeforeQuit`: the open file's edit holds the quit until Save / Don't Save / Cancel (3.12).
- **B4** `fonts({monospaced: true})` exists in the bridge; the terminal font setting is 6b's.
- **B5** `browser.open`, `back`, `forward`, `reload`, `close`, `openHtml`, `setBounds`, `importCookies`
  (resolves with the count, rejects on a refusal); the state comes as the `earendel:browser` event.
- **B6** `pickFiles`, `saveFile` (8.2, 8.x copy database).
- Menu commands: `panel` (arg `changes`, `browser`, `files`, `terminal`, `background`), `toggle-panel`,
  `toggle-terminal`, `toggle-sidebar`; the page's own ⌥⌘1-5, ⌥⌘B, ⌃⌘T and ⌃⌘S send the same commands.

## Live check, 2026-12-04 (isolated host on 47397, test engine, Vite on 5191)

Host from session 2's 66a9a272d built in my scratchpad, its support folder there too; one chat with two
project jobs (the first wrote `hello.py`, the second changed nothing). Tried as a person: the panel and
its five tabs, «+», tab ×, Expand, Reduce, Hide, the width and height drags with double-click reset,
⌥⌘1-5, ⌥⌘B, ⌃⌘T, ⌃⌘S; Terminal (shells in the project folder, `ls`, `python3 hello.py`, Stop = ^C on
`sleep 30`, Clear, `exit` → «· ended», two shells, tab ×, hang-up on leaving the page checked with
`GET /terminals`), the bottom strip taking the same shells; Changes with the diff, search and Collapse
all; «Undo this job…»; Background activity with the steps; Browser (← → ↻ ✕ «…», a page on another
local port running its scripts, an outside page as a link). Not tried live: anything that opens a
project file (G1), stopping Arc from the panels (the test jobs end in 4 s), «Show the file in Files».

Fixed on the way: a new file's diff without a hunk header showed no lines (test first); the host's raw
refusal text reached Files and the undo dialog (tests first); the panel's and the terminal's tab bars
hid «+» in a 320 px panel; a new shell drew its first prompt twice (made at 80×24, then narrowed): the
host's terminal is now made at the screen's size; the hang-up on reload was cancelled with the page
(now a keepalive request); a page with the chat's own origin could reach the chat from the Browser
frame (test first); CodeMirror and xterm.js made the page's main chunk 2.4 MB: Files and Terminal now
load when first shown (1.07 MB, 0.998 MB before this work).

Host findings, at host commit 05e00ab38 (`claude/060-host-workspace`) and 6a's 6d9c684eb:
- `chat_v1.rs` opens the chat with `Config::default()`, so a host on any port but 47321 refuses its own
  page («this origin may not use the chat»); `Config::for_port` exists but is not used. My check went
  through a scratch proxy rewriting Origin and Host to 47321.
- `chat_v1.rs` never sets `project_files`, so `GET …/project/files` answers 503 there: Files cannot
  list anything even with the flat fallback.
- Job text from the host is Italian with the UI in English («Progetto: verifico gli artefatti.», «parte
  dei comandi è girata nel terminale…»).
- (Fixed with 1.7.0: a 404 `not_found` now means the file is gone, `no_project` a chat without a folder.)

## After the rebase on 6a's foundation, 2026-12-04

The panels mount in 6a's `Frame` (`panel`, `bottom`), read the sidebar from `useFrame()`, take their
controls from `@/kit` and the type, radius and shadow tokens; the toggles sit in the conversation's
`TopBar` at the start of its right-hand group (beside the other window buttons, as today's toolbar).
Tried live again on the isolated host, after the token change: the real keys ⌥⌘B, ⌥⌘1, ⌥⌘2, ⌥⌘4;
the menu commands `panel` (`background`, `files`, `changes`), `toggle-panel`, `toggle-terminal` (twice
each) and ⌃⌘S twice as dispatched events; the panel edge dragged wider and reset with a double click;
«Undo this job…» on the kit's layer (plain refusal, Done); a new shell in the project folder with `ls`;
the Browser on a local page running its script; `window.earendel.beforeQuit()` without an edit (yes);
Files keeping the same tree node across another tab and a hidden panel, the hidden panel taking no room.
Not seen live: the loading spinner (Files had already loaded), the Save / Don't Save / Cancel dialogs
(they need an open file, and the host build I run predates 1.7.0), Stop Arc at quit.

### Against the host built from `claude/060-host-workspace` at 77ce7c51f (debug build, isolated on 47397)

Files and Terminal now use contract 1.7.0, 1.9.0 and 1.11.0, with the generated types from 6a's
contract 1.13.0 (only the review, undo and redo types, G2, stay local). A job's heading is the host's
`Job.request` (1.10.0) when sent. The flat
list fallback and the client-side sort are gone. Tried live as a person, in English: the tree and a
folder opened, the filter, mixed line ends read-only, an edit saved with ⌘S (checked on disk), a disk
change under an edit (keep mine, then save), leaving an edited file (Don't Save), a shell for the chat
in its project folder, Stop cutting `sleep 30`, the Protected level (arc-settings.json in the isolated
home) with its shield, and a chat without a project at that level (the rule in words; Files says it
has no project). Vite talks to the host directly: `for_port` is fixed, the origin proxy is gone.

Seen and sent to the host session, with its answers:
- `GET /jobs/{id}/commands` answered `[]` for a new job (f4021bf3…) whose `delivery.commands` lists
  `python3 hello.py`. A bug: the v1 job runner kept no journal, then no command rows. Fixed at 4d4fc48a6
  and confirmed on a new job (54e3940b…): `python3 hello.py`, exit 0, its output read back (jobs made
  before keep `[]`).
- `Conversation.project` is null for a chat whose `GET …/project` names a folder: by design, it is the
  client's own field; the panels take the folder and name from `GET …/project`, as they do now.
- In isolation the terminal level was read from `$HOME/Library/Application Support/Earendel`, not from
  `EARENDEL_SUPPORT_DIR` (the host's `ArcSettings`; passed to the coordinator). Fixed by the host session
  at b245ce416: `arc-settings.json` and `developer-settings.json` come from the support folder, so a fresh
  isolated host starts at the open level; Protected needs that file there or `PATCH /arc-settings`.

Not used: `GET /terminals?conversation=`, not needed while shells close with the page.

### 6d's shared job list (local branch `claude/060-ui-panels-joblist`)

6d's `JobList`/`JobCard` (66c1f2420 and the helpers fix cfba7b3d0 on `claude/060-ui-pages-7fc1fb`) is
not in 6a's base, so it is not merged here. The local branch is this branch plus a merge of cfba7b3d0
(one conflict, both `main` and the panels kept in `App.tsx`) plus b6cfdcd2a:
«Arc's commands» and Background activity draw their jobs with it, compact, every command and its
output; `JobRow` goes. 367 tests green. Tried live on host 4d4fc48a6: a finished job opened to
`python3 hello.py` and its output, a running job's card with Stop that moved to Finished. Rebuilt on
6d's rebased commits and tried again the same way. Since the rebase on the UI trunk (55582fe35, 6d's
job list in it) it is on this branch (51dc1e265, from b6cfdcd2a); tried live there: Background activity's
finished jobs on 6d's cards, one opened to its steps and `python_check`. Helpers under a job (JobCard's `helpers`) are not passed yet.

## Projects page, 2026-12-04 (gap D.2)

Today's Projects window becomes the page `#/projects` (`workspace/projects/`), in 6d's `PageFrame`:
the list and the working project, Recipe…, Undo this job…, the static analysis request, the SQLite
copy and cloud consent; preview (8.6) waits on B5. Compared row by row with DeveloperWindow.swift and
docs/0.5.0/native-app-inventory.md; today's window has no «remove from the list», so the page has none.
Settings › Projects › Open… and the status bar's project menu («Open Projects», as today) send
`open-page projects`. The registration is `workspace/projects/register.ts` plus its import in 6d's
`pages/registered.ts`, on this branch since the rebase on the UI trunk (55582fe35, 6d's pages and 6b's
Settings in it). While a page is shown the side panel hides without unmounting (`WorkspacePanel away`)
as when it is closed, and the terminal strip is not drawn (its shells live outside React).
Tried live in English and Italian on the 1.15.6 host (isolated, 47397), first on a local branch merged
with 6d's: every control above, Back
and Esc, the `open-page projects` menu event, and «Open Projects» from a chat's status bar (Esc back to
that chat); «Copy name for the chat» and «Copy request» say the copy failed, because the test browser
pane denies the clipboard to every page.

The chat's projects: today a chat job makes `progetto-<hash>` in the owner's folder
(`developer_runtime/owned/admission.rs`), so today's window lists them; the new chat's jobs work in
`projects/chat/<name>`. Since host 1.18.0 (session 2, a6dc79ee3) `/earendel/projects` lists them as
`chat/<name>` and its actions take that id; the page accepts exactly the host's rule (4bcf4707f). Tried
live on the 1.18.0 host: the four chat projects beside the two copies, another project picked in the
list, its recipe, Data state and «Undo this job…», which says there is no job to undo: the host's
review answers without a job for a chat project until G2 (host 1.21.0).

On the trunk (55582fe35 plus this branch, host 1.18.0): `#/projects` on a cold load, Settings › Projects
› Open… from a chat (the page opens; Settings stayed over it until Esc: 6b's c6f23e44e closes
Settings on any `open-page`, sent to 6a to merge), «Open Projects» from the status bar, Esc back to the chat; the side panel and terminal strip are
hidden on the page.

## G2 on the client, host 1.21.0 (2026-12-04)

The host session delivered G2 (claude/060-g2-job-undo, 19b276a54, contract 1.21.0): `/jobs/{id}/review`,
`undo`, `redo` on a chat's job. The client was already on that plan; two answers needed a change:
- an undo through earlier jobs answers with the oldest job undone (`through_job_id`), not the newest:
  the dialog now confirms against it (ee293ffde); before, a good undo read as «HTTP 200, not confirmed»;
- an unknown job is `404 job_not_found`, a missing route stays `404 not_found`: Changes falls back to the
  job's own changes only for the second and says the first in words (ca9cbbb2c).
Already right: the review's `job_id` (the folder's last job, maybe another or null) is the one undone;
`stopped` is optional; refusals read `error.code` and the top-level `paths`; `423 project_busy` has words;
redo sends `{}`.

Tried live on the host session's isolated G2 host (47383, debug build of d42529d85, scripted engine,
conversation «G2 live» with two jobs): Changes showed the review; one job undone and redone; two jobs
undone together and confirmed; the redo plan once nothing was left to undo; `not_last_job` in words.
Found and fixed: Changes kept the undone files until a reload (6b63ed158). Left: an undo made elsewhere
(another window) reaches Changes only on its next read, as the host sends no event for it; the state was
put back as prepared.

## The panel's state as today's preferences (2026-12-04, ce535e727)

The panel kept its tabs, width, open state and bottom strip in its own browser keys. They are now
today's keys through 6b's `usePref`/`setPref`: `EarendelRightColumn`, `EarendelPanelTabs`,
`EarendelPanelSelected`, `EarendelPanelWidth`, `EarendelTerminalBottom`, `EarendelTerminalShown` and
`EarendelTerminalHeight`, so they follow the host. ⌃⌘T hides the strip through `EarendelTerminalShown`
and keeps the terminals at the bottom, as today. Tried live on a debug host of S2's 7f3232528
(protocol 1.24.0, `/preferences` with the window's layout):
- two tabs opened in the page reached the host;
- tabs and width changed by a PATCH from outside reached the open page;
- ⌃⌘T twice wrote Bottom and Shown as today;
- Settings › Appearance › Window «Simple» closed the panel, «Develop» opened it with the strip;
- a cold load with the browser's storage cleared came back from the host.

## Arc's commands while Arc is idle (2026-12-04, 83d80c6d7)

6b compared the tab with today's (TerminalPage.swift 337–357): today always shows «IN CORSO», then
«Arc non sta lavorando.» when nothing runs, then «LAVORI DI QUESTA SESSIONE» over the job cards;
0.6.0 showed only the cards. The tab now has the two headings (uppercase, as today), the running jobs
with Stop under the first, the others newest first under the second, and the existing quiet line
when the chat has no job yet. Tried live on the isolated host (47397): a chat with one finished job
shows IN CORSO / Arc non sta lavorando. / LAVORI DI QUESTA SESSIONE / the job's card.

## An undo in another window or client (2026-12-05: 526f66f83, d51482535)

G2's undo and redo sent no event, so a second window kept showing Changes from before.
- 526f66f83: `restored()` tells the app's other windows on a `BroadcastChannel` («earendel.workspace»);
  there Changes reads its review again and Files its folder list (Files also no longer waits for its
  10 s read after an undo here). A window that hears it says nothing back.
- d51482535: the host's `job.undone {project_id, job_ids}` and `job.redone {project_id, job_id}` on the
  app stream (protocol 1.47.0 on S2's line; host-workspace numbered it 1.46.0) do the same, so an undo from the Swift app's
  review/restore or the API refreshes the panels too. The channel stays for hosts before 1.46.0.  Since
  S2's 1.47.0 reached the trunk the handler reads the contract's `JobsUndone` and `JobRedone` events.
Tests (each failed before its change): store.test.ts, useProjectTree.test.tsx, undoEvents.test.ts.
Tried live on S2's host 963a793f2 (1.47.0), isolated on 47397, fake engine, two windows of the app on
one chat with Changes open, a job of two files (README.md, hello.py):
- undo in window A: window B's Changes went from the two files to «No changes» on its own;
- redo in window A: window B showed both files again (two review reads 8 ms apart, the channel's and
  `job.redone`'s; one extra read, harmless);
- undo through the API (`POST /jobs/{id}/undo`, outside the app): `job.undone` on the app stream, and
  both windows read their review once and showed «No changes».
Delivery between Tauri webviews is for the 0.6.0 integration test.

Row 6.5 tried live on the same host: hello.py edited by hand after the job, «Undo this job…» offered
«Undo the other files»; README.md was removed and hello.py kept the edit («Job undone: 1 file is back
as it was (README.md). Left as you changed them: hello.py.»). The dialog's list said
«hello.py · created by Arc, will be removed» under a text saying it stays, as today's UndoJob.swift
does; 24db0e05c lists it as «changed after Arc's job, stays as it is». The fake engine writes the
second file when the request says «readme» (aa15761fe).

## Screenshots

Illustrations only, in the shared notes folder `s6c-screens/`: `terminal-strip.jpg`,
`changes-diff.jpg`, `panel-expanded.jpg`.
