# 0.6.0 · Session 6d: the app's own pages in the web UI

Branch `claude/060-ui-pages-7fc1fb` (from 6a's `claude/gallant-joliot-3610f1`). Brief:
`docs/prompts/0.6.0/ui-common.md` on `main`. Scope: Memory, Routines, Artifacts, Agents and
Arc's activity, Help, the presentation (onboarding) and first-run setup, ported from the Swift app
(`packaging/`). Nothing is dropped; every row below exists today and must exist in the new UI.

Parity rule (Giuseppe, 2026-12-04): 0.6.0 loses no feature or option of today's app; icons and some
placement may change. **Today**: `source` = read from the Swift code; `b17` = tried live in today's app by
the coordinator (reference notes in `docs/0.6.0/parity/`). **0.6.0 live**: **todo** · **built** (code and
vitest against a stand-in host, not yet against the real one) · **blocked** (built, waits on a gap below or
the shell bridge) · **done** (works against a real isolated host as a person uses it). A row is done only
when both columns match in function; screenshots are illustrations.

## Host routes: met by session 2's legacy routes with the chat session

The blocker of the morning (every legacy route needed an Open WebUI login) is gone: session 2 mounted
today's routes with the chat session (e17d56558, then 4197db71f and 5d93f3228). The pages call
`/earendel/memory…`, `/earendel/routines…`, `/earendel/projects` (with `X-Earendel-Window`),
`/earendel/artifacts…` and `/earendel/agents…` with today's bodies and answers, through
`chat-ui/src/pages/host.ts` (the chat API's endpoint and token, base `/earendel`). The host refuses an
Origin other than its own (`browser_origin`), so the dev server's `EARENDEL_ORIGIN` must be the host's.
The table keeps the gaps as first sent; their state follows it.

| Gap | Needed | Proposed route (under `/earendel/chat/v1`, chat session) | Sent |
|---|---|---|---|
| G1 | Memory and what jobs learned | `GET /memory`, `POST /memory/entries`, `POST\|DELETE /memory/entries/{id}`, `POST /memory/entries/{id}/confirm`, `POST /memory/cloud`, `GET /memory/learned`, `DELETE /memory/learned/{id}`; profile = the chat's `memory_key` (s2 note 5c) | 2026-12-04 |
| G2 | Routines and their editor | `GET /routines`, `POST /routines/{create,edit,run,pause,delete,parse}`, `GET /projects` (id, name) | 2026-12-04 |
| G3 | Routine runs without a hidden Open WebUI page | the host starts the run itself: creates a v1 conversation, sends the text, records its id as the run's `session_id` (today `RoutineRunner` claims, opens `/?q=`, reports `/started`) | 2026-12-04 |
| G4 | Artifacts | `GET /artifacts`, `GET /artifacts/{id}/content`, `POST /artifacts/{id}/desktop`, `POST /artifacts/{id}/live`, `POST /artifacts/live/stop` (added 2026-12-04: the page now calls both); `chat_id` a v1 conversation id. Met in 1.15.1 (b69eb796c): delivered v1 jobs are listed, tried live on session 2's 12:04 debug host | 2026-12-04 |
| G5 | Agents | `GET /agents`, `POST /agents/{id}/stop`; job rows' `chat_id` a v1 conversation id (a job's Ferma = `POST /conversations/{id}/stop`). Met in 1.15.1 (88dfc4865): a board per v1 job, tried live on the 12:04 debug host. `model_text` names the model with the real engine («Arc Heavy · Inkling 2 Mini Q8_0», from its `/earendel/downloads`); the slot alone («Heavy», seen live) only when the engine does not answer that route, as with the scripted engine (`workspace.rs` `model_text`, read); helpers under a v1 job met in session 2's 12:12 build (256eac99e), tried live; a stopped helper's summary and the phase «running build and tests» follow the host's language since e091e1839 (12:35 build), checked live | 2026-12-04 |
| G6 | Arc's activity history | mostly met by v1 `GET /jobs` (all chats' jobs with steps, file changes, delivered commands with output and checks), which the page uses. Met since: the person's request on `Job` (1.10.0, the page heads each job with it, the chat title when absent) and `GET /turns` for the answers under way at load (1.10.0, for 6a's store). Still asked of the host: each command as it runs, with running / timed out / interrupted and its profile and path (today's «Checked main.py», «Verified the program», «Running the tests…»); the undone mark; the jobs from before v1 (today's journals on disk); step labels in the person's language at read time (they keep the language of the run: Italian steps in an English UI, seen live 2026-12-04). And for 6a/session 2: the running turns at load (`app.running` is filled only by `turn.started`, so an answer under way when the window opens is missing until its next event) | 2026-12-04 |
| G7 | Presentation answers with no host home (UserDefaults today) | met in contract 1.12.0 (a9ac681fa): `Settings.person`, `onboarding_seen`, `POST /onboarding` writes person, language, seen and the memory lines host-side (`memory_failures`); accent, theme and layout stay 6b's preferences; the page is bound (`onboarding/host.ts`, `bind.ts`) and tried live on S2's debug host at 1.14.0 (11:09, isolated) | 2026-12-04 |
| G8 | Presentation greeting | met in contract 1.13.0 (9fb31e036): `POST /onboarding/greeting {}` → `{greeting, from}`; the page shows the fixed line at once and replaces it when `from` is `model`. Live check needs a binary with the route and an engine window | 2026-12-04 |
| G9 | Setup in progress | met (7e3e7cd79): `/system` `reasons` has `setup_running` while setup-runner runs; the setup page reads the host's reason names as words (`no_chat_model`, `engine_unreachable`, `setup_running`) | 2026-12-04 |


State of the gaps (2026-12-04, evening; G4 and G5 met since, see the log): G1 and G2 are met by the legacy routes above, tried live on
session 2's debug host. G4 and G5 are mounted but **not met for v1 work**: a delivered v1 job that wrote
`hello.py` and delivered `progetto.zip` is missing from `GET /earendel/artifacts` (empty list), and the
agents board does not see v1 jobs (session 2's own note). In 0.6.0 every job is a v1 job, so Artifacts,
Agents and the helpers under a job stay empty until the host lists them; asked of session 2 through the
coordinator. G3 (the host runs a routine) and G9 are session 2's, not done. G6: the
journals' commands are met by contract 1.8.0 (`GET /jobs/{id}/commands`, used by the shared job list);
the request text, the undone mark, older journals and the step language remain. G7 and G8 are in
contract 1.12.0 (`Settings.person`, `onboarding_seen`, `/onboarding`), not yet bound.
New, found live and sent to the coordinator:

- **G10, language.** The host words its texts (schedule lines, the agents' empty text, job steps) in the
  language of `<support>/language`, which only today's Swift app writes. `PATCH /settings {language: "it"}`
  on session 2's host left the file at `en`: the UI's language and the host's can disagree. Met in 1.14.1
  (1a0899731): `settings.language` is the file; `PATCH /settings language` and `POST /onboarding` write it and
  `GET /settings` reads it (checked live on the isolated host: it, then en, file and GET agree). The pages take
  their language from `GET /settings` through 6a's store, so page and host agree.
- **Routines need a project, and a project needs the shell.** `POST /earendel/projects/import` answers
  403 `native_selection_required` without the shell's native key (never in the page), so a routine
  could not be saved live on this host; the editor, the host's schedule line and its refusal were.

Shell (session 7, `shell/bridge.d.ts`): the setup page receives the runner's lines through `onSetup`
(`window.earendel.setup`), then `:exit <code>` and `EARENDEL_SHELL {state, reason?}` while the shell waits
for the host, `gave-up` with its reason when it stops waiting (session 7 added it on 2026-12-04; the page
fails on it); Try again is `retrySetup()`. Open, Show in Finder and the report
use `openPath` and `revealInFinder`; the live preview uses `browser.open(url, {console: true})` in the
Browser panel (`runCommand("panel", "browser")`, 6c), and `earendel:browser-closed` stops its server.
Without a shell those actions hide.

Frame (6a's foundation, `docs/0.6.0/ui-foundation.md`): a page takes the conversation's place in
`Frame`'s main slot when the hash names it (`#/memory`, `#/routines`, `#/artifacts`, `#/agents`,
`#/activity`, `#/help`); the place rows sit under New chat, Help in the footer; commands `open-page <name>`
and `help`; ⌘? opens Help; Back and Esc (`PageFrame onBack={backToChat}`) return to the chat the pages were
opened from; a page leaves the tabs as they are. Components from `@/kit`, frame from `@/frame`.

Pages of other areas: `registerPage(name, View)` (`chat-ui/src/pages/route.ts`) shows `View` at `#/<name>` and
`#/<name>/<arg>` with the same Back, Esc and tabs; `View` gets `{arg}`. The `open-page` command takes `<name>` or
`<name>/<arg>` (`openPageCommand`). For 6b: `registerPage("capabilities", CapabilitiesPage)` and
`registerPage("connectors", ({arg}) => <ConnectorsPage focus={arg} />)` from its own module. Settings › Projects ›
Open… (D.2) is today's developer window (`EarendelWindow.openProjects` → `developerWindow`), not a page here.

Ownership questions sent to the coordinator: Attività di Arc (`TerminalPage.swift`) and Capacità
(`CapabilitiesPage.swift`); Settings › Memoria embeds this Memory page (6b); the confirmation cards
of `ArcActivity.swift` are 6a's `ApprovalCard`; notification switches 6b; service banner 6a/7.

## Features, screen by screen

Today's source in brackets; route as today (legacy) → proposed.

### Entry points
| # | Feature | Source | Today | 0.6.0 live |
|---|---|---|---|---|
| E1 | Sidebar rows Agenti, Artefatti, Routine, Memoria, Attività di Arc open their page in the chat's place, sidebar kept | `WorkspaceViews.swift:660-668`, `EarendelWindow.swift:2160` | source | done (live): all five rows open their page, the sidebar kept |
| E2 | Back to the conversation (button and Esc) from every page | `MemoryPage.swift` close | source | built |
| E3 | Help: menu Aiuto › Aiuto di Earendel, ⌘? | `EarendelWindow.swift:270` | source | built |
| E4 | Presentation at first launch, and from Settings › General › «Rifai la presentazione» | `EarendelWindow.swift:3880`, `SettingsSections.swift:262` | source | todo |

### Memory (`MemoryPage.swift`) — G1
| # | Feature | Host route / bridge | Today | 0.6.0 live |
|---|---|---|---|---|
| M1 | Title, intro (how «Save to memory that…» and «remember that…» work), back | — | source | done (live, session 2's host) |
| M2 | Loading line; host errors in words (403, empty, too_long, full, too_many_pending, not_found, unreadable, 404 old host, 500, unreachable) | `GET /memory` | source | built (vitest: every reason); live: loading, and the missing-route text on a host without it |
| M3 | Add an entry: field + Add, Enter adds, disabled when empty or over the per-entry limit (host `entry_limit`, 300), the limit said in the status line, field cleared after a save | `POST /memory/entries {text}` | source | done: live on session 2's host (add, edit with the text selected, delete after asking, cloud switch, usage, Saving…) |
| M4 | «To confirm» section: proposals with Confirm and Delete, drawn on the chip wash | `POST /memory/entries/{id}/confirm`, `DELETE …/{id}` | source | built (vitest); live only empty: no proposal on this host |
| M5 | «In memory» section: each entry with its origin («From the chat · 30 Oct», «Written here», «Proposed by Arc»), Edit → Save/Cancel in place, Enter saves, Esc cancels, unchanged text closes without a request | `POST /memory/entries/{id} {text}` | source | done (live, session 2's host) |
| M6 | Delete asks first («Delete this memory?», text quoted up to 160 chars, cannot be undone) | `DELETE /memory/entries/{id}` | source | done (live, session 2's host) |
| M7 | Empty memory text | — | source | done (live, session 2's host) |
| M8 | «What I learned» section: lessons and recipes with origin (lesson/recipe · kind · job), Delete asks first; left out when the host has no such route | `GET /memory/learned`, `DELETE /memory/learned/{id}` | source | built (vitest); live only empty: no lesson on this host |
| M9 | Switch «Use memory with models outside this Mac»; a refusal puts the switch back | `POST /memory/cloud {on}` | source | done (live, session 2's host) |
| M10 | Usage line «312 of 1500 characters used» | from `GET /memory` | source | done (live, session 2's host) |
| M11 | «Saving…» while a change is on its way; the view drawn from each answer | — | source | done (live, session 2's host) |

### Routines (`RoutinesView.swift`) — G2, G3
| # | Feature | Host route / bridge | Today | 0.6.0 live |
|---|---|---|---|---|
| R1 | Title, intro, «New routine» on the title line once the list has loaded, empty page included (hidden only while editing, RoutinesView.swift:864) | — | source | done (live; on the empty page since 2026-12-04, routines-empty-new-routine.jpg) |
| R2 | Loading line until the first answer (never «No routines» for routines that exist); first load retried 5 times, 2 s apart; 401/403 and unreachable said | `GET /routines` | source | built |
| R3 | Empty state: icon, «No routines», text, «Create the first routine» | — | source | done (live) |
| R4 | Damaged files line («The routines of N project cannot be read») | `damaged` | source | built |
| R5 | Card: name, schedule text · project · paused, request (2 lines), monitor command, «failed N times in a row: pause it?», next run (running now / queued / next: when / none), last run with outcome mark and words, history toggle (last 10) | `routines[]`, `running`, `starting` | source | built |
| R6 | Card actions: Run now (disabled while running or queued), Pause/Resume, Edit, History (N), Delete (asks; «sessions already run stay in the sidebar») | `POST /routines/{run,pause,delete}` | source | built |
| R7 | Watch every 5 s while a run waits, runs or its last outcome is running | `GET /routines` | source | built |
| R8 | Editor: New/Edit routine, «Start from a template» (6 templates, new only), name, request (sent as typed: no smart quotes or dashes), project (fixed when editing; «No project: import one from Projects»), frequency (every day, Mon–Fri, every week + weekday, every N hours 1–168 with stepper, clamped), time HH:MM 24 h («9», «9.30» accepted), preview «schedule. Next run: …» from the host, monitor command, notes, explanatory note, error line, Cancel/Save | `POST /routines/parse`, `create`, `edit` | source | built; live: editor, templates, the host's schedule line in the host's language (G10), the host's refusal «Choose an existing project.»; a save needs a project (import needs the shell) |
| R9 | Save shows the saved routine at once, then reloads | — | source | built |
| R10 | Wording: outcomes (running, verified, reserved, delivered, answered, failed, stopped, not_started, unchanged; `cancelled` from session 2's runner in the new chat), details (app_not_open, timeout, expired, baseline, monitor_failed), «today/tomorrow/yesterday at», weekday day month [year] at, manual, late; failure reasons | — | source | built |
| R11 | A due run opens as a new conversation, notified as usual | host (G3) | source | host side done by session 2 (4197db71f, with `EARENDEL_ROUTINES_RUNNER=host`, which the Tauri shell sets): `last_run.session_id` is the conversation's id, and the page's run link opens it (`#/c/<id>`, tested); outcomes delivered / answered / cancelled / failed worded. Not tried live |

### Artifacts (`ArtifactsPage.swift`) — G4
| # | Feature | Host route / bridge | Today | 0.6.0 live |
|---|---|---|---|---|
| A1 | Title, intro, search «Search artifacts…» on the title line | — | source | built; live: title, intro, search over two delivered v1 jobs |
| A2 | Tabs with counts for the current search: All, Programs, Files, Images, Documents, Web pages | — | source | built; live: tabs with their counts (two programs) |
| A3 | Search over name, relative path, project, chat title, kind words | — | source | built |
| A4 | Row: kind icon, name, «kind · size · date» (decimal units; Today, HH:MM / Yesterday / d MMM yyyy), source «project · chat» linking to its conversation (disabled with tooltip when gone), the host's verification label (filled when verified, tooltip detail) | `GET /artifacts` | source | built; live: `hello.py`, «Program · size · Today, HH:MM», chat title as source, «Delivered»; «Open the chat» opens its conversation |
| A5 | Row actions: Preview (disabled when no preview kind), Open / Open the program, Show in Finder, Copy to Desktop; click previews, double click opens | shell `open-path`, `reveal-path`; `POST /artifacts/{id}/desktop` | source | built (vitest): Open and Show in Finder through `openPath`/`revealInFinder`, hidden without a shell; not tried live (no shell on the dev server) |
| A6 | Preview panel: title, «kind · size · path», close; image, PDF, text (first 512 KB), web page as a still page (scripts off, every load blocked, no navigation); «Live preview with the console» for web pages | `GET /artifacts/{id}/content`, `POST /artifacts/{id}/live`; shell `browser.open(url, {console: true})` | source | built (vitest): open and reveal through `openPath`/`revealInFinder`, live preview in the shell's browser with its console, address checked as in Swift. the server stops (`POST /artifacts/live/stop`) when the view showing it closes (`earendel:browser-closed`), as Swift did when its window closed. Differs from today: Swift opened its own 1000×760 window; here it shows in the Browser panel (the bridge's agreed place for the preview with console) |
| A7 | Messages: loading, not there any more (404), unavailable, desktop copy results (not_found, unsafe_bundle, too_large, name_unavailable, desktop_unavailable) | — | source | built |
| A8 | Empty states: page not available (old host 404), no artifacts yet, no results | — | source | built; live: «No artifacts yet» on an empty host |
| A9 | Reload each time the page is shown; the preview closes when its row is gone | — | source | built |

### Agents (`AgentsPanel.swift`) — G5
| # | Feature | Host route / bridge | Today | 0.6.0 live |
|---|---|---|---|---|
| G-1 | Trees newest first: the job's card, its helpers hanging from a branch line, the last one ending it | `GET /agents` | source | built; live: a working v1 job's card with its «Exploring · Working» helper on the branch line, and delivered ones |
| G-2 | Row: state mark by shape (queued, working, done, failed, stopped), «role · status», goal (2 lines), «model · elapsed · last step», summary | — | source | built; live: «Arc · Working», «Heavy · 5 s · run_command · sleep 30» (the host's `model_text`: the slot alone because the scripted engine has no catalog, G5 note), then «Arc · Stopped», «Stopped by you» |
| G-3 | Ferma per row while stoppable, asks first; a job's row stops its conversation; a helper's stops only that helper (tooltip says which) | `POST /agents/{id}/stop`, `POST /conversations/{id}/stop` | source | built; live: a job's Ferma asks first, then `POST /conversations/{id}/stop` (202) stops it; a helper's Ferma asks, then `POST /agents/{helper id}/stop` (200) stops only the helper («Exploring · Stopped») while the job goes on and delivers |
| G-4 | Subtitle: live, or «… Below: this session's agents and how it went»; empty state with the host's text; «Agent state not available» | — | source | built; live: the empty text, then the populated board |
| G-5 | Poll once a second while shown | — | source | built |

### Arc's activity (`TerminalPage.swift`, `ArcActivity.swift`) — G6 (mostly met by v1)
| # | Feature | Host route / bridge | Today | 0.6.0 live |
|---|---|---|---|---|
| T1 | «In progress» on top: running jobs (with «Thinking…» or the step under way), chat answers under way (from the app stream), Ferma asking first; «Stopping…» after it; «Arc is not working.»; the module-not-answering line | v1 `GET /jobs`, app stream `turn.started`/`finished`, `POST /conversations/{id}/stop` | source | built; live on the isolated host: running job with the host's step and «Thinking…»; the cards are now the shared `JobList` (c4aa49497), page tests unchanged |
| T2 | History grouped by project (last worked first), newest job first: state mark by shape, title, «state · date · duration · N helpers · files written/changed/removed», steps in plain words as today (`activityText`/`testCounts`/`activitySteps` ported to `activity/steps.ts`: tests passed/failed, installed, built, started, a command, «did not succeed», «(N times)» folds), «command» revealing the line, exit code and output («No output.»), checks, the error; helpers under the job with their own Ferma; «Open the chat»; filters by state and project; empty and no-match texts | v1 `GET /jobs`; `GET /agents` (G5) for helpers | source | built; live: history by project, repeats folded «(5 times)», «command» shows the line and output (request text, live commands, timed out / interrupted, profile-based words, undone: G6) |
| T3 | Notice texts per result and per kind (approval, question, reply ready, failed, background): `arcJobNotice`, `askingNotice`, `ArcNotice` in ArcActivity.swift | — | source | the shell's: session 7 posts the notices natively from the host's app stream (core notices.rs, ported from ArcActivity.swift), under 6b's switches, so they arrive when the page is closed. The page's copy (a1deb08a5) was removed so nobody wires it twice |
| T4 | Pure state machines: `ArcActivity`, `ServiceWatch`, `EngineWatch`, `ServiceRecovery`, `quitNeedsQuestion`, `newArcJobs`, `sessionsAsking`, `newApprovals` in ArcActivity.swift | — | source | ServiceWatch, EngineWatch and ServiceRecovery are the shell's (session 7, core services.rs, which must restart services with the page down; 6a draws the banner). The page keeps `ArcActivity`, `quitNeedsQuestion` and `ArcKeepAwake` (keep-awake under `keepMacAwakeWhileArcWorks` through the shell's `keepAwake`) in `chat-ui/src/arc/activity.ts`, tested; wiring it to the running work is 6a's |
| T5 | One job list for the side panel's Background activity and the terminal's «Arc's commands» (6c): one chat's jobs, compact at 320 px, every command with exit, timeout, stop, host checks and its saved output, Stop as an event | v1 `GET /jobs/{id}/commands`, `…/{output_id}/output` (1.8.0) | 6c's ask | built (`JobList`, vitest), compact tried at 320 px in the browser; handed to 6c |

### Help (`HelpWindow.swift`)
| # | Feature | Today | 0.6.0 live |
|---|---|---|---|
| H1 | Seven sections (what Earendel does, getting started, projects, seeing what Arc does, files and terminal, sessions, settings), selectable text, works offline, ⌘?; plus «Your work» and a shortcuts list. The side panel's keys (⌥⌘B, ⌥⌘1…5, ⌃⌘T) are 6c's: checked when its panel lands | source | built |
| H2 | Settings paragraph as today's: the shortcuts shown are the defaults; Settings (⌘,) gathers models, appearance, shortcuts, security and voice; search a setting with ⌘F; shortcuts change in Settings › Shortcuts. Today Help › Keyboard Shortcuts led there: the page's «Change shortcuts in Settings» does | `HelpWindow.swift:26` | source | built; live: the paragraph reads as today, the button opens Settings on Shortcuts (help-settings-paragraph.jpg, help-shortcuts-settings.jpg) |

### Presentation (`Onboarding.swift`, `OnboardingView.swift`, `OnboardingApps.swift`) — G7, G8
| # | Feature | Today | 0.6.0 live |
|---|---|---|---|
| O1 | A conversation with Arc over the chat (the chat behind takes no click or key); progress «Presentation · n of N»; Skip, Back, Continue (Enter) | source | built behind ports (`chat-ui/src/onboarding/`, vitest); bound to the host (`onboardingPorts(api, look, shell)` in `bind.ts`); the app mounts it when `onboarding_seen` is false, once 6b's look port is in the base |
| O2 | Steps: name (+ how Arc calls you; Continue waits for a name and says so), accent dots (preview at once), theme (Like the Mac, Light, Dark; preview at once), window layout preset, connected apps, language (Italian, English), about (200 chars, one line), projects folder (shell picker), voice (only when the voice package exists), summary | source | built behind ports: name with the «Write your name to continue.» hint, accent dots and theme and layout with preview at once, language, about (200), folder (shell picker), voice only with the package |
| O3 | Connected apps: «Yes, take a look» / «No, show me everything»; after a yes the Mac's app and tool names (shell `scan-mac`) suggest connectors; grid «Suggested» then «All» with search; a tile opens the Connectors page and returns | source | built behind ports: asks first, nothing looked at without a yes; shell `scanMac`, suggestions (ported `ConnectorSuggestions`), «Suggested» then «All» with search, a tile opens the connector |
| O4 | Summary with Edit per row; Edit then Continue returns to the summary, Back restores the answer as it was | source | built: summary with Edit per row; Edit then Continue returns to the summary; Back restores the answer and the preview |
| O5 | Save: appearance kept, settings saved, memory entries written (edited in place on a redo, removed when cleared), language and voice applied, name applied, fixed greeting then the model's line when it comes; a failure says «find it in Settings › Memory» | source | built and tested on contract 1.13.0: look to 6b's port, then one `POST /onboarding` (the host writes the memory lines, the same texts as today, edited in place on a redo), voice by `PATCH /settings voice` when it changed, the fixed line then the model's, the Memory notice on `memory_failures` or a refused save. Live (S2's debug host 1.14.0, isolated, look port stubbed): Save sent the look, then `POST /onboarding`, then `PATCH /settings` for voice turned off; the host kept person, `it`, seen and voice; the UI switched to Italian; the Memory page shows the four Italian lines; the fixed greeting with no engine. The folder line reads the full path, because the host shortens with its own home (the isolated one) |
| O6 | Skip: appearance and layout back as saved, only «seen» kept | source | built and live: restore, `PATCH /settings {onboarding_seen: true}`, no `POST /onboarding` |
| O7 | Redo from Settings starts from the saved answers | source | built and live: a second opening starts from the saved name, call name and language (in Italian) |

### First-run setup (`SetupView.swift`, `SetupModel.swift`, `SetupControls.swift`, `SetupBackdrop.swift`) — fed by the shell

Built in `chat-ui/src/setup/`: the page at `#/setup` mounts no app (`setup/Root.tsx`: no `boot()`, no host call,
no stream; tested, and live on the dev server: 115 static files, no `/earendel/` request), because session 7's
shell serves it from the bundle at `earendel://localhost/earendel/chat/index.html#/setup` before any host runs
(d8861c76b, 03c25ecd7). The shell hands it setup-runner's lines through `window.earendel.setup` (lines sent before
the page listens are kept by 6a's receiver) and runs Try again through `earendelShell.retrySetup`. After setup a
host that answers waiting shows one line with its reason in words, then the chat opens. End to end waits on a
built app.

| # | Feature | Today | 0.6.0 live |
|---|---|---|---|
| S1 | Brand (symbol, «earendel», tagline), five steps (This Mac, AI engine, Models, Your chat, Web search) with waiting/active/done/warning/failed marks and spoken labels | source | built, live (fed lines): brand, five steps, marks, spoken labels «Step n of 5, title: state»; the palette of EAR-131-UX01 named in `src/setup/palette.ts` (039216354), computed colours unchanged |
| S2 | Eyebrow «PREPARATION · n OF 5» / «READY» / «NEEDS ANOTHER TRY», headline, detail | source | built, live: «SETUP · n OF 5» / «READY» / «ANOTHER ATTEMPT IS NEEDED», headline, detail |
| S3 | Download: «name · done of total MB», percent, meter, pace (KB/s or MB/s, measured over 20 s), remaining time, «resuming from N MB already downloaded», «Measuring speed…», stalled «stopped for N s» | source | built, live: bytes, percent from bytes, meter with its spoken value, pace over 20 s, time left, resume from disk, measuring, stalled |
| S4 | Heartbeat «Elapsed m:ss», no update for N s, hints (connection, macOS request), resume hint | source | built (vitest): heartbeat time, no update for N s, connection or macOS hint, resume hint back on the next byte |
| S5 | Failure: Try again, Show report (diagnostic, shell reveal), technical details (last 150 lines), recovery texts | source | built, live through `window.earendel.setup` (no shell): Try again shown and focused, last 150 technical lines, `:exit` and the shell's `gave-up` fail the screen with its reason; vitest only: Try again calls `retrySetup` and starts over, Show report calls `revealInFinder`; built (vitest): `:exit` other than 0 and the shell's `gave-up` fail the screen, the shell's waiting states are technical lines |
| S6 | Setup lines translated to English when the app is in English (the 100 fixed lines and 50 patterns of `setupText`) | source | built (vitest): the 94 lines and 55 patterns generated from `SetupModel.swift` with their English from `en.lproj`, values translated inside |
| S7 | Sky backdrop: Nebula and Stardust (the approved shader, WebGL), picker, pause, reduced motion (system and manual), static fallback, motion status, captions «local rendering · no remote assets», «local diagnostics · nothing sent automatically» | source | built, live: the snapshot's WebGL shader (sha256 30d14543…, without Orbite), Nebula/Stardust remembered as today's `EarendelSetupSky` preference through `settings/prefs.ts` (the host's too once its `/preferences` carries it), 0.9 s crossfade, pause, reduced motion (system and box), static fallback said once, captions |

## Screenshots

To be filled per row when live: today's screen, the new one, a market reference.

## Log

- 2026-12-04: Swift sources read; host routes traced; G1-G9 sent to the coordinator; split proposed
  to session 7; page slot asked of 6a.
- 2026-12-04: rebased on 6a's f649e5ba4 (contract 1.5.0). Built with vitest against a stand-in host:
  Help (76b292fcf), Memory (4c8bd6ada), Artifacts (176f71a83), Routines (810d945e5), Back/Esc and ⌘?.
  `ApiError` keeps a legacy `{reason}` as its code. Next: Agents, Arc's activity, presentation, setup;
  live pass when session 2 mounts G1, G2, G4.
- 2026-12-04: Agents (441f6573b) and Arc's activity built. The activity page runs on v1 `GET /jobs`, which
  exists today, so it can be tried live now; helpers wait on G5. T3/T4 are the shell's (notifications, service
  watch). Next: presentation and first-run setup.
- 2026-12-04: first live look on my isolated host (debug host copy on 47381, scripted engine 47382, dev
  server 5188; 47398 is taken by another session's engine): Arc's activity live on v1 `GET /jobs`, Help and
  Esc fine, Agents says «Agent state not available» (G5). Fixed from it: «Thinking…» on a job with no step
  yet, the host's repeated steps folded, compact filters, Back remembers the chat however the address changed.
- 2026-12-04: presentation built behind ports (0d7fee40e and before); first-run setup built (d1445ce33, 05b877f3a)
  from the approved snapshot EAR-131-UX01 (its WebGL shader copied, not re-drawn) and tried live on the dev server
  fed with setup-runner lines (screenshots in the shared notes, s6d-screens/). Next: bind the presentation to 6b's
  settings modules, the final live pass.
- 2026-12-04: moved onto 6a's foundation (5aad8357b): `@/kit`, `PageFrame onBack`, `shell()` names, `onSetup`
  with `:exit` and `EARENDEL_SHELL`; pages wired into App.tsx's main slot. Lint, typecheck and 245 tests green.
  Kit `Chips` read «All3» to screen readers: one-line fix here, sent to 6a.
- 2026-12-04: live pass on the isolated host: Memory and Routines said «entry no longer there» / «module not
  answering» for v1's 404 on a route it lacks (G1, G3); now «This version of Earendel does not have the memory
  / routines yet». Activity's and the routine editor's choices moved to the kit's Select (templates as a menu);
  project names no longer upper-cased. Host note for G6: job steps keep the language of the run (Italian steps
  in an English UI on this host).
- 2026-12-04: rebased on 6a's 17a1bd803 (Chips fix taken, session 7's bridge with `gave-up` and
  `earendel:browser-closed`); the live preview's server now stops when its view closes.
- 2026-12-04 (evening): pages on session 2's legacy routes (2f07370ad); live on its debug host: Memory add,
  edit (the text now comes selected, as a macOS field), delete, cloud switch; Routines list and editor up
  to the host's refusal without a project; Artifacts and Agents empty. Memory is one `MemoryPanel` that
  6b embeds in Settings › Memory (1c264e923). Arc's activity, the services' recovery and the notices in
  `src/arc/activity.ts` (a1deb08a5) for session 7 and 6b. Setup palette behind named tokens (039216354).
  Contract 1.12.0 taken from session 2 (01ff8271e) for the shared `JobList` (c4aa49497) given to 6c.
  Rebased on 6a's a7e4a6d2d. Found live: G10 (language file), the routines' project, G4 and G5 not met for v1
  jobs. The contract file is 1.12.0 over 6a's older host sources: the host's `tests/contract.rs` is red on this
  branch alone until session 2's host lands. Not live yet: the presentation (E4, O1-O7; binary without the
  1.12.0/1.13.0 routes), the greeting, a routine save and run (R11), populated Artifacts and Agents, shell-only
  actions. Lint,
  typecheck and 288 tests green.
- 2026-12-04 late: setup root without the app (ae4a536d7), the host's reason names in words; presentation bound to
  contract 1.13.0 (649be40f0: `POST /onboarding`, Skip as `onboarding_seen`, the greeting route; the page's own memory
  writer removed, the host writes the same lines); routine `cancelled` and job headings from `Job.request` (d0c395817).
  Then rebased on 6a's 4e43704e5 (contract 1.13.0 there; my contract commit reduced to the settings fixture) and the
  presentation tried live on S2's debug host 1.14.0: Save, the memory lines, Redo and Skip (screenshots
  onboarding-live-*.jpg). Not live: the model's greeting (needs an engine window); the routines' runner in the new chat.
- 2026-12-04: G10 met in session 2's 1.14.1 debug host, checked live by curl on my isolated host.
- 2026-12-04: pages other areas register (`registerPage`, `#/<name>/<arg>`, `open-page name/arg`) for 6b's Capabilities and
  Connectors; D.2 is the developer window, not one of these pages.
- 2026-12-04: notices and service recovery left to the shell (session 7 runs them in Rust); `arc/activity.ts` keeps
  only what the page needs: running work, the quit question and keep-awake.
- 2026-12-04: session 2's 1.15.0 debug host (11:46, 327dd8073): `/earendel/memory`, `/routines`, `/artifacts`, `/agents` answer the
  shell page's bearer alone (200; 403 without it) and the CORS preflight allows `tauri://localhost` with `Authorization` and
  `X-Earendel-Window`. The pages already send the bearer to these routes (`hostApi`), so nothing changes in the page.
- 2026-12-04: G4 and G5 met in session 2's 1.15.1 debug host (12:04; b69eb796c, 88dfc4865), tried live with its scripted
  engine: Artifacts lists both delivered `hello.py` jobs with their chat titles and «Delivered», previews the content and
  opens the chat; Agents shows a v1 job working with its last step and stops it after asking (screenshots
  artifacts-live-v1-jobs.jpg, agents-live-v1-working.jpg, agents-live-v1-stop-asks.jpg). `model_text` was the slot («Heavy»):
  session 2 explained it is the fallback when the engine has no catalog route; the real engine names the model. Not seen: helpers under a v1 job.
- 2026-12-04: helpers under a v1 job tried live on session 2's 12:12 build (256eac99e) with its delegating scripted engine:
  Agents hangs «Exploring · Working» from the job's card; its Ferma asks and stops only the helper (200), the job delivers;
  Arc's activity shows the job «· 1 helper» with the stopped helper under it (screenshots agents-live-v1-helper-working.jpg,
  agents-live-v1-helper-stopped.jpg, activity-live-v1-helper.jpg). Host texts still Italian in an English UI: the stopped
  helper's «Fermato dalla persona» and a step «Progetto: eseguo build e test.» (G6 language note).
- 2026-12-04: the two Italian texts in an English UI were host bugs in the job crate (a helper's stop summary written
  literally in `agent_board.rs`; the phase «Progetto: eseguo build e test.» missing from `en.rs`), found by reading the
  code and fixed by session 2 in e091e1839. Checked live on its 12:35 build with the language file at `en`: the stopped
  helper reads «Stopped by you», the phase «Project: running build and tests.» (screenshot activity-live-v1-helper-english.jpg).
- 2026-12-04: rebased on 6a's a807a14b5 (contract 1.15.6). Registered pages have one home, `pages/registered.ts`, imported by
  `main.tsx` before the first render: 6c (Projects, D.2) and 6b (Capabilities, Connectors) each add one import of their own
  register file there. The rebase met two words that need two Italian forms: the i18n keys take a `|context`
  («All|artifacts» Tutti beside the chats' «All» Tutte, «Finished|job» Finito beside «Finished» Concluse), English drops it.
  Lint, typecheck and 341 tests green.
- 2026-12-04: the sidebar's page rows follow today's order (WorkspaceViews.swift: Agents, Artifacts, Capabilities, Routines,
  Memory, Arc's activity, Connectors); Capabilities and Connectors, 6b's registered pages, show once registered (asked by 6b).
  Tried live on the UI trunk a2f4cd50a with 6b's real pages: the rows open Capabilities and Connectors (sidebar-rows-swift-order.jpg,
  sidebar-capabilities-live.jpg, sidebar-connectors-live.jpg).
  6b's i18n merge checked against these pages: one value changed, «Comandi di Arc» as in Swift.
- 2026-12-04: a page keeps the open chat under it (`chatOnRoute` in pages/route.ts, used by App.tsx): its stream stays,
  6c's hidden panel keeps an unsaved Files edit, and Back to that chat does not reload it. Asked by 6c (its row 2.11).
  Live: chat, Agents, Back made no conversation request; a page to another chat opens that chat as before.
- 2026-12-04: the setup sky's choice (today's `EarendelSetupSky`, SetupModel.swift) is a preference in `settings/prefs.ts`, no
  longer a key of its own in the browser's storage: the host keeps it too once its `/preferences` carries it (session 2 adds it).
  Asked by the coordinator. Live on `#/setup` without a host: Stardust chosen, kept after a reload, no request to the host
  (setup-sky-pref-stardust.jpg). The presentation and Settings offer no sky today, so neither does 0.6.0.
- 2026-12-04: Help's Settings paragraph had dropped today's two hints (⌘F, Settings › Shortcuts); found by 6b's parity
  check (docs/0.6.0/parity/today.md, 84de52ad8). Restored from HelpWindow.swift, Italian from the same string, and a
  «Change shortcuts in Settings» button beside the shortcut list. Trying it live showed every `settings <section>` command
  opened General: `targetOf` asked `settingsItem()`, which never returns nothing, so a section name became an unknown row.
  Fixed (a row only when the index has it) with a test; it also fixes the shell menu's `settings shortcuts` (menu.rs).
- 2026-12-04: from 6b's parity run (today.md «Pages and side panels», bcda33bbd). Artifacts: with the preview open a long
  «project · chat» line widened its row (516 px in a 393 px list) and the «…» menu then scrolled the list sideways; the line
  was an inline button, which `truncate` cannot cut. Now block-level: live, every row 393/393, scrollLeft 0 after the menu
  (artifacts-row-truncated.jpg). Routines: «New routine» shows on the empty page too, as today.
- 2026-12-04: motion tokens (6a, ui-foundation.md «Motion»). Every wait in these pages and the presentation (Loading…,
  Saving…, the preview, a job's output, the connectors' scan) takes `appear-late`, so a quick host never blinks
  (`pages/waits.test.tsx`). The setup sky's crossfade takes `--motion-reveal` and `--ease-out-soft` instead of its own
  0.9 s (the native value): one set of values for the app. Checked in the browser: 0.7 s on the curve, a 300 ms delay
  before a wait shows. A running job's or routine's spinner is a state, not a wait, and stays at once.
