# What the native Swift app does (0.5.0 inventory)

Written 2026-12-04 by session 7 on `claude/pensive-bardeen-6c2eec` from the sources: every
non-test file of `packaging/*.swift` (66 files, the `*Check.swift` test files left out), plus the
scripts the app injects into the chat page (`composer.js`, `chat-cards.js`, `heavy-discovery.js`,
`loader.js`). The inventory was written from reading the code, not from memory. Nothing in it was tried
live in this session.

Founder decisions (2026-12-04, ROADMAP «Founder decisions»): Earendel's own web chat and the Tauri shell
ship in **0.6.0** (0.5.0 is speed only, in the Swift app), and 0.6.0 is a **complete port**: everything a
person can see or use today comes over, nothing is dropped and nothing is up for approval. This list is a
checklist so nothing is missed, beside session 2's
[open-webui-inventory.md](open-webui-inventory.md) (rows `1.1`…`9.x`, which cover the chat page itself).
No new app replaces the Swift one until every row below has been tried live and works (founder rule: no
control ships untested). Where a function is already a row of session 2's list, the row here says so
(`= OW 1.7`) and the two are tested once. A function found later that is not here is added here.

Words used:
- **keep**: the function as it is today, rebuilt in the new app.
- **replace**: the function stays, its mechanism changes (the "Needs" column says how).
- **Who** (the 0.6.0 sessions, `docs/prompts/0.6.0/ui-common.md`): the web UI in `chat-ui/`, so it
  also works on Windows, is built by **6a** (frame, sidebar, conversation, cards, composer, palette,
  shortcuts with S7), **6b** (Settings, model library, providers and cloud, connectors, capabilities,
  voice), **6c** (panels Files, Changes, Terminal, Browser; editor; review and undo; layout) and **6d**
  (memory, routines, artifacts, onboarding and setup page, agents, Arc's activity, help). **S7** is the
  Tauri shell: menus, global hotkey, notifications, dictation, windows, the native browser web view and
  whatever only the OS can do. "6x + S7" means the page draws it and the shell lends one native piece
  through the bridge (`shell/bridge.d.ts`, one typed module). **S2** in "Needs" means a host route that
  does not exist in contract v1 (1.3.0) yet.
- **Today** and **0.6.0 live**: the parity check (founder rule 2026-12-04: 0.6.0 loses no feature or
  option; icons and some placement may change). **Today** is the function tried live in the current
  Swift app (b17 or later; the coordinating session drives it), **0.6.0 live** the same function tried
  live in the Tauri build with the new UI. Each cell is `ok <date> <build>` or what is missing or
  different. A row is done only when both cells are `ok` and the two match in function. Never filled
  from reading code; an empty cell is not yet tried.
- **Route today**: `/earendel/…` is the host's legacy route (port 47321), `/api/v1/…` is Open WebUI's,
  `/v1/audio/…` is the engine's, `local` means no route: UserDefaults (key named), a file the app reads or
  writes itself, or a bundled program it runs.

Where: `File.swift:name` names the type, function or settings id (`SettingsSections.swift:"id"`) that
holds the function today.

## 1. The application, its menus and shortcuts

| # | Function | Where today | Route today | Who | State | Needs | Today | 0.6.0 live |
|---|---|---|---|---|---|---|---|---|
| N1.1 | Earendel › Settings… (⌘,) opens Settings | `EarendelWindow.swift:showSettings` | local | S7 menu, 6b page | keep | menu command `settings` (done in the shell) |  |  |
| N1.2 | Earendel menu: one entry per Settings section (General … Advanced) | `EarendelWindow.swift:showSettingsSection`, `settingsMenuEntries` | local | S7 menu, 6b page | keep | done in the shell (`settings` with the section as argument) |  |  |
| N1.3 | Hide Earendel (⌘H), Hide Others, Show All | `EarendelWindow.swift:installMenus` | — | S7 | keep | done in the shell |  |  |
| N1.4 | Quit (⌘Q), from the menu, the Dock or logout | `EarendelWindow.swift:applicationShouldTerminate` | `/earendel/jobs` | S7 | keep | done (quit sequence) |  |  |
| N1.5 | Quit while Arc works: «Arc sta ancora lavorando.» Quit and stop / Cancel | `EarendelWindow.swift:applicationShouldTerminate` | `/earendel/stop` | S7 | keep | done (sheet; v1 `POST /conversations/{id}/stop`); core `quit::needs_question` and `quit::question`: the Swift words in both languages, and Restart now does not ask (it asked before, a bug fixed 2026-12-04) |  | tried with a stand-in job: the sheet in English and Italian with Swift's words (`dev-quit-question-swift-words-*.jpg`); Cancel keeps everything running; relaunch with the job running asks nothing, stops the job (200) and restarts the app |
| N1.6 | Edit menu: Undo ⌘Z, Redo ⇧⌘Z, Cut, Copy, Paste, Select All | `EarendelWindow.swift:installMenus` | — | S7 | keep | done |  |  |
| N1.7 | Edit menu: editor Find ⌘F, Find Next ⌘G, Find Previous ⇧⌘G, Go to Line ⌘L (on only while the editor has focus) | `CodeEditor.swift:EditorCommands` | — | S7 menu, 6c editor | keep | done in the shell: `find` (the page decides by focus: conversation or editor), `editor-find-next`, `editor-find-previous`, `editor-go-to-line` |  |  |
| N1.8 | View › New Session (⌘N) | `EarendelWindow.swift:newConversation` | `/api/v1/chats/…` | S7 menu, 6a | keep | = OW 1.2; done (`new-chat`) |  |  |
| N1.9 | View › Close Tab (⌘W) | `EarendelWindow.swift:closeTab` | local | S7 menu, 6a | keep | done (`close-tab`) |  |  |
| N1.10 | View › Rename Session…, Delete Session… | `EarendelWindow.swift:renameShownSession`, `deleteShownSession` | `/api/v1/chats/{id}` | S7 menu, 6a | keep | = OW 1.4, 1.5; commands `rename-session`, `delete-session` done in the shell (File menu) |  |  |
| N1.11 | View › Next Tab ⌃⇥, Previous Tab ⌃⇧⇥ | `EarendelWindow.swift:nextTab`, `previousTab` | local | S7 menu, 6a | keep | commands `next-tab`, `previous-tab` done in the shell (Window menu) |  |  |
| N1.12 | View › Simple view ⌘1, Advanced view ⌘2 («changes what you see, not what Arc can do») | `EarendelWindow.swift:useSimpleView`, `useAdvancedView`; `Workspace.swift:ViewMode` | local `EarendelViewMode` | S7 menu, 6a | keep | commands `simple-view`, `advanced-view` done in the shell; the choice stored by the UI |  |  |
| N1.13 | View › Show or hide sessions ⌃⌘S | `EarendelWindow.swift:toggleSessions` | local `EarendelSessionsHidden` | S7 menu, 6a | keep | done (`toggle-sidebar`) |  |  |
| N1.14 | View › Show or hide the side panel ⌥⌘B | `EarendelWindow.swift:toggleRightColumn` | local `EarendelRightColumn` | S7 menu, 6c | keep | done (`toggle-panel`) |  |  |
| N1.15 | View › Show the terminal ⌃⌘T | `EarendelWindow.swift:toggleTerminal` | local `EarendelTerminalShown` | S7 menu, 6c | keep | done (`toggle-terminal`) |  |  |
| N1.16 | View › side panel sections Changes, Browser, Files, Terminal, Background activity (⌥⌘1…⌥⌘5) | `EarendelWindow.swift:openPanelSection`, `ChatPanelHost.swift:ChatPanelHost` | local `EarendelPanelSelected` | S7 menu, 6c | keep | done in the shell (`panel` with `changes` … `background` as argument) |  |  |
| N1.17 | View › Appearance › System, Light, Dark | `EarendelWindow.swift:chooseAppearance` | local `EarendelAppearance`, `/api/v1/users/user/settings`, `/api/v1/users/user/settings/update` | S7 menu, 6a | keep | = OW 7.8; v1 `settings.appearance`; the shell repaints its window colour |  |  |
| N1.18 | View › Zoom In ⌘= (and ⌘+), Zoom Out ⌘-, Actual Size ⌘0 (90–175 %) | `EarendelWindow.swift:zoomInterface`, `AppShortcuts.swift:ZoomStep` | local `EarendelInterfaceScale` | S7 | keep | done in the shell: steps 90–175 %, stored (`shell/zoom.json`), bridge `zoom()`/`setZoom()` and event `earendel:zoom` for the setting N12.8 |  |  |
| N1.19 | View › Wrap lines in the editor (⌥⌘Z) | `CodeEditor.swift:EditorCommands` (`wrapItem`) | — | S7 menu, 6c editor | keep | command `editor-wrap` done in the shell |  |  |
| N1.20 | View › Use Open WebUI's sidebar: today the only way to see chat folders | `EarendelWindow.swift:toggleWebSidebar` | local `EarendelWebSidebar` | 6a | replace | = OW 1.9: folders in the new sidebar; the toggle goes with Open WebUI |  |  |
| N1.21 | Window menu: Minimize ⌘M, Zoom, Bring All to Front, the open windows listed | `EarendelWindow.swift:installMenus` | — | S7 | keep | done |  |  |
| N1.22 | Help › Earendel Help (⌘?) and the system's Help search field | `EarendelWindow.swift:showHelp`, `HelpWindow.swift:EarendelHelp` | local (text in the app) | S7 menu, 6d page | keep | `help` command done in the shell; the help text as an offline page of the UI |  |  |
| N1.23 | Help › Replay the presentation | `EarendelWindow.swift:replayOnboarding` | local | S7 menu, 6d page | keep | command `onboarding` done in the shell |  |  |
| N1.24 | Help › Keyboard shortcuts (opens Settings › Shortcuts) | `EarendelWindow.swift:showShortcutsSettings` | local | S7 menu, 6b page | keep | done in the shell (`settings` with `shortcuts`) |  |  |
| N1.25 | Every menu shortcut remappable, saved per id; conflicts refused; reset all | `AppShortcuts.swift:AppShortcuts` | local `EarendelShortcuts` | S7 menus + 6a (keys, with S7) + 6b (Settings page) | keep | done in the shell: menus built from `shell/shortcuts.json`, bridge `shortcuts()`/`setShortcuts(map)` refuses a map with a reason code (`taken`, `no-modifier`…); reset all = `setShortcuts({})`; no host route needed |  |  |
| N1.26 | Shortcuts answer on non-US layouts by key position (⌘= on Italian) | `AppShortcuts.swift:AppShortcuts` (`byPosition`) | — | S7 | keep | test ⌘= ⌘- on the Italian layout |  |  |
| N1.27 | Project menu in the title strip: Undo this job…, Open Projects | `EarendelWindow.swift:showProjectMenu`, `undoShownJob`, `openProjects` | `/earendel/projects` | 6c | keep | see N8 |  |  |
| N1.28 | Double-click on the title bar follows the system setting (zoom or minimize) | `WindowChrome.swift:TitlebarDragArea` (`AppleActionOnDoubleClick`) | — | S7 | keep | built: the init script takes a double-click on a drag region (Tauri's own rule) before Tauri's maximize; the shell reads `AppleActionOnDoubleClick` (core `window::title_double_click`: Minimize, None, else zoom) |  | partial: tried with this Mac's setting (it reads «Maximize»): zoom to the visible area and back, logged by the shell's handler (a net change also shows Tauri's did not run too); Minimize and None only in core tests (trying them would change a system setting) |
| N1.29 | Window size and place kept between launches, fitted to the current screens | `WindowChrome.swift:fitWindowFrame`, `placeWindow` | local | S7 | keep | done (`window.json`); the fit built: core `window::fit` and `screen_for` with WorkspaceCheck's cases, applied at start-up on the work areas of the screens |  | tried: a frame saved at (3000, 2000) on no screen opened at (410, 429) 1646×900 on the main screen (2056×1329 pt, menu bar 39 pt), its edge on the screen's; a smaller screen not tried |
| N1.30 | One chat window; Settings, Projects, Verification and Help are their own windows; no Dock menu, no Dock badge today | `EarendelWindow.swift:ChatWindow` (`current`), `WindowChrome.swift:ListedPanel` | — | S7 | keep | the shell's windows for Settings, Projects, Verification (or in-window pages, agreed with 6b, 6c); more chat windows: S7 |  |  |

## 2. Sessions sidebar

| # | Function | Where today | Route today | Who | State | Needs | Today | 0.6.0 live |
|---|---|---|---|---|---|---|---|---|
| N2.1 | Session list grouped (none, by project, by day) | `Workspace.swift:SessionGrouping`, `sessionSections`; `WorkspaceViews.swift:SessionsSidebarView` | `/earendel/sessions` | 6a | keep | = OW 1.1; v1 `GET /conversations` (project per conversation) |  |  |
| N2.2 | Order: last activity or created | `Workspace.swift:SessionOrder` | local `EarendelSessionOrder` | 6a | keep | — |  |  |
| N2.3 | Filter: all, working, needs you, unread | `Workspace.swift:SessionStateFilter` | local `EarendelSessionState` | 6a | keep | state per conversation from v1 jobs and approvals |  |  |
| N2.4 | Show archived sessions in the list | `Workspace.swift:SessionFilter` | local `EarendelSessionArchived` | 6a | keep | = OW 1.7 |  |  |
| N2.5 | Search field (⌘F in the sidebar): titles and content | `Workspace.swift:sessionSearchPath`, `sessionContentMatches`; `SidebarControls.swift:SidebarSearchField` | `/earendel/sessions/search?q=` | 6a | keep | = OW 1.8; v1 `GET /search` |  |  |
| N2.6 | Row menu: Open, Pin / Unpin, Archive / Restore, Rename…, Delete… | `WorkspaceViews.swift:rowMenu` | `/api/v1/chats/{id}/pin`, `/archive`, `/api/v1/chats/{id}` | 6a | keep | = OW 1.4–1.7; v1 `PATCH`/`DELETE /conversations/{id}` |  |  |
| N2.7 | Unread dot, marked seen when opened | `Workspace.swift:unreadSessions`; `WorkspaceViews.swift:DotView` | `/earendel/sessions/{chat}/seen` | 6a | keep | = OW 1.11 |  |  |
| N2.8 | Working ring on a session while Arc runs | `SidebarControls.swift:ParticleRing` | `/earendel/sessions` | 6a | keep | v1 `job.*` / `turn.*` events |  |  |
| N2.9 | Sidebar width dragged and kept | `WorkspaceViews.swift:PaneDivider` | local `EarendelSidebarWidth` | 6a | keep | — |  |  |
| N2.10 | Rows: New Session, Agents, Artifacts, Capabilities, Routines, Memory, Arc's activity, Connectors, Settings | `WorkspaceViews.swift:SidebarActionRow`, `WorkspacePages.swift:WorkspacePages` | — | 6a | keep | see N5 |  |  |
| N2.11 | Shortcut hints in rows (keycaps) | `SidebarControls.swift:KeycapView`, `shortcutHelp` | local | 6a | keep | keys from the stored map (N1.25) |  |  |
| N2.12 | Stop a job from the sidebar, with a confirmation | `SidebarControls.swift:confirmStop` | `/earendel/stop` | 6a | keep | v1 `POST /conversations/{id}/stop` |  |  |
| N2.13 | Auto-archive of inactive chats after N days | `ArcSettings.swift:SessionSettings`, `SettingsSections.swift:"autoArchive"` | local `EarendelAutoArchiveDays`, `/api/v1/chats/{id}/archive` | 6a | keep | = OW 1.7; S2: done by the host, so it runs with the window closed |  |  |

## 3. Session tabs and the window's body

| # | Function | Where today | Route today | Who | State | Needs | Today | 0.6.0 live |
|---|---|---|---|---|---|---|---|---|
| N3.1 | Tabs of open sessions, kept between launches | `Workspace.swift:SessionTabs`; `WorkspaceViews.swift:SessionTabsBar`, `SessionTabView` | local `EarendelSessionTabs`, `EarendelSessionSelected` | 6a | keep | = OW 1.10 |  |  |
| N3.2 | Title strip of the shown chat with its project | `WorkspaceViews.swift:ChatTitleStrip` | `/earendel/projects/choices` | 6a | keep | v1 `conversation.project` |  |  |
| N3.3 | Layout presets Simple, Development, Focused (sidebar, panel, terminal at once) | `LayoutPresets.swift:LayoutPresetPicker` | local | 6c | keep | — |  |  |
| N3.4 | Side column width and terminal height dragged and kept; terminal at the bottom or beside | `WorkspaceViews.swift:PaneDivider`, `TerminalDeck` | local `EarendelPanelWidth`, `EarendelTerminalHeight`, `EarendelTerminalBottom` | 6c | keep | — |  |  |
| N3.5 | Hiding a column keeps its tabs, editor and unsaved text alive | `EarendelWindow.swift:ChatWindow` | — | 6c | keep | — |  |  |
| N3.6 | Banner when the services restart, with Restart now; the engine restarted after a crash | `EarendelWindow.swift:ServiceBanner`, `ArcActivity.swift:ServiceWatch`, `EngineWatch`, `ServiceRestart` | `/earendel/status` | 6a banner, S7 restart | keep | S7 built: core `services.rs` (`ServiceWatch`, `EngineWatch`, `ServiceRecovery`, `chat_reload_delay`, `preparation_failure`, with ArcActivityCheck's cases; `chat_probe_step` and the restore's `hold`/`release` ported and tested but not wired yet: no restore and no post-setup probe in the shell so far), polls every 5 s of `/earendel/chat/v1/system` (the chat is in the host now; Swift polled `/earendel/task-loop`, whose 503 was Open WebUI; `/system` always answers 200 and checks the engine in at most 1 s, measured 4 ms on a real host, so «chat down» cannot arise in 0.6.0: a dead chat is a dead host) and the engine's `/api/version`; restart through setup (`--engine` for the engine), reload through a fresh ticket on the same page; the banner goes to the page as `earendel:services` + `services()`, its button is `servicePressed()` (6a draws it) |  | partial: tried in the dev bundle with stand-ins (host killed → restarted by itself, chat reloaded; three failed restarts with the reason, then Try again; engine alone restarted without a page reload; host paused → «not answering» with Reload, resumed → hidden without a reload; evidence `dev-services-*.jpg`). Italian banner tried (`Riavvio i servizi di Earendel…`); after a cancelled quit the watchers go on (a bug found by review and fixed: they used to stop at the question). Not tried: the real setup, 6a's banner, a failed page load in WKWebView (Tauri reports none: only a ticket that fails counts) |
| N3.7 | Keep the Mac awake while Arc works (or always) | `EarendelWindow.swift:hold` (`beginActivity`), `SettingsSections.swift:"awake"` | local | S7 + 6b setting | keep | bridge `keepAwake(on)` built (caffeinate); the page turns it on while a job runs |  |  |
| N3.8 | Chat page typed as written: no smart dashes or quotes | `ChatTyping.swift:ChatTyping` | — | S7 | keep | done |  |  |

## 4. Status bar

| # | Function | Where today | Route today | Who | State | Needs | Today | 0.6.0 live |
|---|---|---|---|---|---|---|---|---|
| N4.1 | Engine state (ready, loading, stopped) and the models in memory, by name | `WorkspaceViews.swift:StatusBarView`; `EarendelWindow.swift:ChatWindow` (engine probe) | `/earendel/status`, engine `/api/version` | 6a | keep | v1 `GET /system`, `GET /models` |  |  |
| N4.2 | Model menu of the status bar: switch the model, cloud models with price | `WorkspaceViews.swift:StatusBarView`, `CloudModels.swift:cloudMenuItems` | `/earendel/models/use`, `/earendel/models/inspect`, `/earendel/cloud` | 6a | keep | S2: `models/use` and `inspect` have no v1 route |  |  |
| N4.3 | Download chip and popover: progress, pause, resume, ready notice | `Downloads.swift:DownloadsStatus`, `readyNotice` | `/earendel/status`, `/earendel/downloads/pause`, `/earendel/downloads/resume` | 6a | keep | v1 `models[].downloading`; S2: pause/resume |  |  |
| N4.4 | Undo of the shown project's last job from the bar | `WorkspaceViews.swift:StatusBarView` | `/earendel/projects` | 6a | keep | see N8.2 |  |  |
| N4.5 | ChatGPT plan usage, «Manage ChatGPT usage…» | `WorkspaceViews.swift:StatusBarView` (`openCloudUsage`), `CloudModels.swift:ChatGPTAccount` | `/earendel/cloud` | 6a | keep | S2: cloud state route |  |  |
| N4.6 | Cloud budget spent today against the daily budget | `CloudModels.swift:cloudBudgetText`, `cloudChipText` | `/earendel/cloud` | 6a | keep | S2: cloud state route |  |  |

## 5. Pages beside the chat

| # | Function | Where today | Route today | Who | State | Needs | Today | 0.6.0 live |
|---|---|---|---|---|---|---|---|---|
| N5.1 | Agents: Arc's job and its helpers as a live tree, Stop per row, finished ones with their outcome | `AgentsPanel.swift:AgentsView` | `/earendel/agents`, `/earendel/agents/{id}/stop` | 6d | keep | S2: agents route and stream |  |  |
| N5.2 | Artifacts: tabs Programs, Files, Images, Documents, Web pages; search | `ArtifactsPage.swift:ArtifactsPageView` | `/earendel/artifacts` | 6d | keep | S2 |  |  |
| N5.3 | Artifact preview, open, show in Finder, copy to Desktop, open its conversation | `ArtifactsPage.swift:ArtifactPreviewView`, `ArtifactRowView` | `/earendel/artifacts/{id}/content`, `/desktop` | 6d + S7 | keep | bridge `revealInFinder` (done); S2 |  |  |
| N5.4 | Artifact "what ran" badge | `ArtifactsPage.swift:VerificationBadge` | `/earendel/artifacts` | 6d | keep | facts only (founder 2026-11-25) |  |  |
| N5.5 | Capabilities: Arc's tools with an on/off switch each, installed models | `CapabilitiesPage.swift:CapabilitiesView` | `/earendel/capabilities`, `/earendel/capabilities/{id}` | 6b | keep | S2 |  |  |
| N5.6 | Routines: list, templates, new and edit (name, schedule, project, check command, notes) | `RoutinesView.swift:RoutinesView`, `RoutineEditorView` | `/earendel/routines` | 6d | keep | S2 |  |  |
| N5.7 | Routine run now, pause / resume, delete (with confirmation), history; a run opens as a chat | `RoutinesView.swift:RoutineCardView` | `/earendel/routines` | 6d | keep | S2 |  |  |
| N5.8 | Memory: entries list, add, edit, delete; confirm or refuse proposals | `MemoryPage.swift:MemoryPageView`, `MemoryRowView` | `/earendel/memory`, `/earendel/memory/entries…` | 6d | keep | S2 (v1 approvals cover the proposal cards only) |  |  |
| N5.9 | Memory: learned lessons; cloud memory toggle | `MemoryPage.swift:LearnedRowView` | `/earendel/memory/learned`, `/cloud` | 6d | keep | S2 |  |  |
| N5.10 | Arc's activity: history of commands with filters, Stop, output on request | `TerminalPage.swift:TerminalPageView`, `TerminalCard`; `WorkspaceLocal.swift:JournalReader` | local (job journals on disk), `/earendel/agents` | 6d | keep | S2: journals route (the page cannot read the disk) |  |  |
| N5.11 | Connectors: GitHub, Linear, Jira/Confluence, Sentry, Notion; token paste or OAuth; per-tool switches | `ConnectorsPage.swift:ConnectorsView`, `ConnectorRowView` | `/earendel/connectors`, `/earendel/connectors/{id}`, `/earendel/connectors/{id}/tools/{tool}` | 6b | keep | S2; OAuth opens the browser (bridge `openExternal`, done) |  |  |
| N5.12 | Connectors: apps on the Mac (Blender, Unity) installed by manifest; «In which Unity project?» | `ConnectorsPage.swift:ConnectorsView` | `/earendel/connectors` | 6b + S7 | keep | bridge `pickFiles({directory})` (done) |  |  |
| N5.13 | Connector confirmations waiting (Arc wants to change data on a service) | `ConnectorsPage.swift:ConnectorPendingView` | `/earendel/connectors/pending/{id}` | 6b | keep | = v1 approvals (`kind` connector) |  |  |

## 6. Side panel: Changes, Browser, Files, Terminal, Background activity

| # | Function | Where today | Route today | Who | State | Needs | Today | 0.6.0 live |
|---|---|---|---|---|---|---|---|---|
| N6.1 | Panel tabs (+ to add, widen, close), kept between launches | `ChatPanelHost.swift:ChatPanelHost` | local `EarendelPanelTabs` | 6c | keep | — |  |  |
| N6.2 | Changes: the files of the last job with diffs, collapse all, search, open a file | `UndoJob.swift:ChangesPanelView`, `ChangeFileRow`, `DiffLineView` | `/earendel/projects` | 6c | keep | S2: job changes route |  |  |
| N6.3 | Browser: address bar, back, forward, reload; any site | `ChatBrowser.swift:ChatBrowserView`, `browserURL` | — | S7 native web view, 6c panel frame and toolbar | replace | most sites refuse an iframe: a second native web view placed in the panel's rectangle (Tauri child web view), driven through the bridge |  |  |
| N6.4 | Browser: a delivered web page opens live by itself when the job ends | `ChatBrowser.swift:deliveredWebPage` | `/earendel/artifacts/{id}/live`, `/earendel/artifacts/live/stop` | 6c + S7 | keep | S2: live route |  |  |
| N6.5 | Browser: import cookies from Chrome or Brave (asks first) | `ChatBrowser.swift:chromiumCookies` (Keychain «Chrome Safe Storage») | local | S7 | keep | Keychain and the browsers' cookie files are native-only |  |  |
| N6.6 | Browser: its own cookies and storage kept between launches, apart from the chat | `ChatBrowser.swift:chatBrowserStore` | local | S7 | keep | a separate data store for the child web view |  |  |
| N6.7 | Browser: JavaScript alerts, confirms and file uploads of the visited page | `ChatBrowser.swift:ChatBrowser` (`runOpenPanelWith`) | — | S7 | keep | child web view's UI delegate |  |  |
| N6.8 | Files: project tree with filter | `ProjectPanel.swift:ProjectOutlineView`, `ProjectPanelView` | local (disk) | 6c | keep | S2: `GET /conversations/{id}/project/files` (named in contract §11) |  |  |
| N6.9 | Files: row menu Preview (Quick Look), Open, Show in Finder, Copy path | `ProjectPanel.swift:ProjectOutlineView` (`menu(for`) | local | 6c + S7 | keep | bridge `quickLook(path)`, `openPath(path)`, `revealInFinder` built |  |  |
| N6.10 | Files: editor (CodeMirror 6): line numbers, folding, find ⌘F ⌘G ⇧⌘G, go to line ⌘L, soft wrap ⌥⌘Z, save ⌘S | `CodeEditor.swift:CodeEditorView` | local (disk) | 6c | keep | S2: read and write a project file |  |  |
| N6.11 | Editor: «Save changes to X?» on close; read-only while Arc works; mixed line endings read-only; outside the project not saved | `CodeEditor.swift:CodeEditorView` | local | 6c | keep | S2: write refused while a job runs; S7 built the quit side: `earendel.beforeQuit({ running })` answered "quit" / "cancel" / "ask" (core `quit::quit_step`, tested), not asked on Restart now |  | quit side tried with a stand-in page: its question shown instead of the shell's, Cancel stays, «Don't save» quits with no second question and the job stopped (`dev-before-quit-page-question.jpg`); the relaunch skip only in core tests; 6c's editor dialog not built yet |
| N6.12 | Editor: file changed on disk while editing, keep mine or take the disk's | `ProjectPanel.swift:ProjectPanelView` | local | 6c | keep | S2: file change events |  |  |
| N6.13 | Editor: Open in the browser (HTML) | `CodeEditor.swift:CodeEditorView` | local | 6c | keep | — |  |  |
| N6.14 | Terminal: «Arc's commands» tab with the live output of the job | `ProjectPanel.swift:TerminalDockView` | local (journals) | 6c | keep | S2: command output stream |  |  |
| N6.15 | Terminal: shell tabs in the project folder (PTY), Stop (Ctrl-C), colours, Nerd Font | `ShellTerminal.swift:ShellSession`, `TerminalScreen.swift:TerminalScreen`, `TerminalFont.swift:TerminalFontPreview` | local (PTY) | 6c (xterm.js), S2 PTY | replace | S2: a PTY route on the host (websocket), so it also runs on Windows |  |  |
| N6.16 | Terminal font chosen and previewed | `TerminalFont.swift:TerminalFontPreview`, `SettingsSections.swift:"terminalFont"` | local `EarendelTerminalFont` | 6c (+ 6b setting) | keep | — |  |  |
| N6.17 | Background activity: the jobs running in other sessions | `ChatPanelHost.swift:ChatPanelHost`, `WorkspaceLocal.swift:activitySteps` | local (journals), `/earendel/jobs` | 6c | keep | v1 `GET /jobs?running=true` |  |  |

## 7. The chat page's native helpers

The chat page itself is session 2's list; these are what the Swift window adds to it.

| # | Function | Where today | Route today | Who | State | Needs | Today | 0.6.0 live |
|---|---|---|---|---|---|---|---|---|
| N7.1 | Question and approval cards inside the chat: Allow, Deny, Always allow; choices; text answers | `ChatCards.swift:ChatCardBoard`, `chat-cards.js`; `ArcActivity.swift:ArcActivity` | `/earendel/commands/{id}`, `/earendel/questions/{id}`, `/earendel/connectors/pending/{id}` | 6a | replace | = OW approvals; v1 `GET`/`POST /approvals` |  |  |
| N7.2 | Project picker in the composer | `EarendelWindow.swift:ComposerProjectBridge`, `composer.js` | `/earendel/projects/choices` | 6a | replace | S2: projects list route |  |  |
| N7.3 | Attachments open in the panel (documents in Files, pages in Browser) | `EarendelWindow.swift:ChatPageBridge` (`earendelAttachment`, `earendelAttachmentDocument`) | `/earendel/chat-files?chat=`, `/api/v1/files/{id}/content` | 6a | replace | v1 `/attachments/{id}/content` |  |  |
| N7.4 | «Model choice not saved» alert | `EarendelWindow.swift:ChatPageBridge` (`earendelModelChoice`) | — | 6a | replace | v1 `PATCH /conversations/{id}` `{model}` error |  |  |
| N7.5 | Links: undo link, open-page link, Agents and Heavy links inside answers | `ChatPolicy.swift:chatNavigationDecision`, `isUndoLink`, `openPageID` | `/earendel/open-undo`, `/earendel/open-page`, `/earendel/open-agents`, `/earendel/open-heavy` | 6a | replace | UI routes inside the page |  |  |
| N7.6 | Other links open in the default browser | `ChatPolicy.swift:chatNavigationDecision` | — | S7 | keep | done |  |  |
| N7.7 | Microphone permission for the chat page only | `ChatPolicy.swift:chatMicrophoneDecision` | — | S7 | keep | wry media permission on the host's origin; `NSMicrophoneUsageDescription` (in Info.plist) |  |  |
| N7.8 | Downloads from the chat saved with a unique name, failure shown | `EarendelWindow.swift:ChatWindow` (`DownloadState`) | — | S7 | keep | done (`~/Downloads`, `earendel:download`) |  |  |
| N7.9 | Upload panel for `<input type=file>` | `EarendelWindow.swift:ChatWindow` (`runOpenPanelWith`) | — | S7 | keep | done |  |  |
| N7.10 | An old link never selects a Heavy model that is not installed | `heavy-discovery.js` | `/earendel/status` | 6a | replace | v1 `models[].available` |  |  |

## 8. Projects window and undo

| # | Function | Where today | Route today | Who | State | Needs | Today | 0.6.0 live |
|---|---|---|---|---|---|---|---|---|
| N8.1 | Projects window: list, refresh, select, copy the name for the chat | `DeveloperWindow.swift:refreshProjects`, `selectProject`, `copyProjectName` | `/earendel/projects` | 6c | keep | S2: projects route |  |  |
| N8.2 | Undo this job…: «Up to which job?», diffs and files, then restore; redo | `UndoJob.swift:ChangesPanelView`; `DeveloperWindow.swift:undoLastJob` | `/earendel/projects` (review, restore) | 6c | keep | S2 |  |  |
| N8.3 | Import a folder as a project (local copy) | `DeveloperWindow.swift:importProject` | `/earendel/projects` | 6c + S7 | keep | bridge `pickFiles({directory})` (done); S2 |  |  |
| N8.4 | Recipe of a project | `DeveloperWindow.swift:showRecipe` | `/earendel/projects` | 6c | keep | S2 |  |  |
| N8.5 | Static analysis request: «Which feature do you want analysed?», copied for the chat | `DeveloperWindow.swift:copyStaticAnalysisRequest` | local | 6c | keep | — |  |  |
| N8.6 | Preview: start and stop the isolated web console of a project | `DeveloperWindow.swift:startPreview`, `stopPreview`, `WebConsoleView` | `/earendel/projects` | 6c | keep | S2 |  |  |
| N8.7 | Data: import, copy the SQLite database, inspect, restore the previous version, clear | `DeveloperWindow.swift:importData`, `inspectData`, `rollbackData`, `clearAll` | `/earendel/projects` | 6c | keep | S2 |  |  |
| N8.8 | Cloud consent per project | `DeveloperWindow.swift:toggleCloud` | `/earendel/cloud/projects` | 6c | keep | S2 |  |  |

## 9. Quick Entry, dictation and voice

| # | Function | Where today | Route today | Who | State | Needs | Today | 0.6.0 live |
|---|---|---|---|---|---|---|---|---|
| N9.1 | Quick Entry from any app with a global hotkey (⌃⌥Space by default) | `QuickEntry.swift:CarbonHotKeyRegistrar`, `QuickEntryHotKeyCenter` | local `EarendelQuickEntryEnabled`, `EarendelQuickEntryShortcut` | S7 | keep | tauri global-shortcut plugin |  |  |
| N9.2 | Quick Entry panel: session picker, type, send (new or existing session), opens the chat | `QuickEntry.swift:QuickEntryPanel`, `QuickEntrySend`, `QuickEntryTarget` | `/earendel/sessions`, chat send | S7 | keep | a small always-on-top window with a UI page; v1 send |  |  |
| N9.3 | Quick Entry shortcut chosen and checked against conflicts | `QuickEntry.swift:QuickEntryShortcutControl`, `QuickEntryConflicts` | local | S7 | keep | — |  |  |
| N9.4 | Dictation in Quick Entry with its own key | `QuickEntryDictation.swift:QuickEntryDictation` | `/v1/audio/transcriptions` | S7 | keep | v1 voice routes (contract §11) |  |  |
| N9.5 | Dictation in the chat (microphone → text) | `Dictation.swift:Dictation` | `/v1/audio/transcriptions` | S7 (+ 6a microphone button) | keep | = OW 6.1; v1 `/voice/transcribe` |  |  |
| N9.6 | Voice preview in Settings | `VoicePreview.swift:VoicePreview` | `/v1/audio/speech` | 6b | keep | v1 `/voice/speak` |  |  |
| N9.7 | Voice call log (numbers of each call) | `VoiceLog.swift:VoiceLog` | local | S7 | keep | = OW 6.1 (`voice.log`) |  |  |

## 10. Notifications

| # | Function | Where today | Route today | Who | State | Needs | Today | 0.6.0 live |
|---|---|---|---|---|---|---|---|---|
| N10.1 | System notifications when Arc finishes or needs you: Project delivered, Reply ready, Job failed, Background job finished, Approval required, Arc needs an answer. Shown also while Earendel is in front (`willPresent` → banner and sound: the chat on screen may be another one) | `ArcActivity.swift:arcJobNotice`, `askingNotice`, `ArcNotice`; `EarendelWindow.swift:ArcActivityWatcher` | `/earendel/jobs`, `/earendel/commands`, `/connectors`, `/questions`, sessions | S7 | keep | S7, accepted from 6d (2026-12-04), built: the shell follows the v1 app stream (`job.finished`, `approval.requested`/`resolved`, `settings.updated`) and posts the Swift texts in both languages (core `notices`, tests from `ArcActivityCheck`/`ArcSettingsCheck`); permission asked at the first job; to agree with S2: «Reply ready» (v1 has no `answered`) and the connector writes' v1 kind |  | partial (dev shell, stand-in host): a delivered job, a command card and «waiting for an approval» posted from the stream; the test notice reached the Notification Centre |
| N10.2 | Click on a notification opens its conversation; «Open» on a confirmation | `EarendelWindow.swift:userNotificationCenter` | — | S7 | keep | built: UNUserNotificationCenter delegate → window in front, `open-conversation` command; the confirmation category with «Open» |  | not tried live (clicking a banner needs full-screen control) |
| N10.3 | Notifications on/off and per kind (5 kinds), «Test notification» with the reason when macOS blocks them | `SettingsSections.swift:"notify"`, `ArcActivity.swift:testNoticeBlocker` | local `notifyWhenArcFinishes` | 6b + S7 | keep | bridge (built, shapes proposed to 6b): `setNotificationPrefs` (the shell keeps the switches, today's defaults), `testNotification` (shown, denied, silent, not-delivered, failed, with the Swift sentence), `notificationPermission`, `openNotificationSettings` |  | partial: switches stored, permission «granted», test «shown» (dev shell) |

## 11. Onboarding and first start

| # | Function | Where today | Route today | Who | State | Needs | Today | 0.6.0 live |
|---|---|---|---|---|---|---|---|---|
| N11.1 | First-start screen: five steps, download meter with size and time, retry, report | `SetupView.swift:SetupView`, `SetupMeter`; `SetupModel.swift:SetupState` | local (setup lines) | 6d page + S7 runner | keep | done (shell start-up screen); add the five steps and the meter's size and time |  |  |
| N11.2 | Animated sky behind setup, with a sky picker | `SetupBackdrop.swift:SetupBackdrop`, `SetupControls.swift:SkyPickerSegment` | local `EarendelSetupSky` | 6d | replace | drawn in the start-up page (canvas), same choices |  |  |
| N11.3 | Backup recovery offered when setup finds an old backup | `SetupModel.swift:legacyBackupRecovery` | local | 6d + S7 | keep | setup lines already carry it |  |  |
| N11.4 | Presentation: name, how Arc calls you, colour, theme, window layout, language, about you, projects folder, voice, summary; saved to memory | `OnboardingView.swift:OnboardingView`, `OnboardingCard`; `Onboarding.swift` | `/earendel/memory/entries` | 6d | keep | S2 memory route; settings of N12 |  |  |
| N11.5 | Presentation: scan of connected apps (MCP clients found on the Mac) | `OnboardingApps.swift:OnboardingAppsView` | `/earendel/clients` | 6d | keep | S2 |  |  |
| N11.6 | Clicks outside the presentation are held while it runs | `EarendelWindow.swift:ChatWindow` (`onboardingGuard`) | — | 6d | keep | — |  |  |
| N11.7 | Old Docker conversations offered once and imported | `EarendelWindow.swift:ChatWindow` (`docker-chats`), `Workspace.swift:dockerChatsAnswer` | local (`earendel-setup docker-chats`) | S7 | keep | = OW 8.8 |  |  |

## 12. Settings window

The window: one window with sections, search (⌘F, ⌘K) over every item, a breadcrumb, Close
(`SettingsWindow.swift:SettingsWindowController`, `SettingsKit.swift:SettingsPageView`,
`SettingsBreadcrumb`). All of it is **6b** (web page) unless a row says otherwise. Rows hold the
settings ids of `SettingsSections.swift`.

| # | Function | Where today | Route today | Who | State | Needs | Today | 0.6.0 live |
|---|---|---|---|---|---|---|---|---|
| N12.1 | Settings search (⌘F, ⌘K), results open the item | `SettingsWindow.swift:resultClicked` | local | 6b | keep | — |  |  |
| N12.2 | General: language Like the Mac / Italiano / English, Restart now | `SettingsSections.swift:"language"`, `SettingsWindow.swift:languageChanged`, `restartPressed`; `L10n.swift:AppLanguage`; `Relaunch.swift:Relaunch` | local `AppleLanguages` | 6b + S7 | keep | v1 `settings.language`; bridge `relaunch()` built; the shell's menus in that language |  |  |
| N12.3 | General: keep the Mac awake (`awake`) | `SettingsSections.swift:"awake"` | local | 6b + S7 | keep | N3.7 |  |  |
| N12.4 | General: your avatar kind, name, initials, image; Arc's avatar (`personKind`, `name`, `initials`, `image`, `arcKind`) | `SettingsSections.swift:"personKind"`, `Avatars.swift:AvatarView` | local `EarendelPersonAvatar`, `EarendelPersonName`, `EarendelPersonInitials`, `EarendelArcAvatar`; `/api/v1/auths/update/profile` | 6b | keep | v1 `settings.avatar`; S2: name, initials, Arc's avatar |  |  |
| N12.5 | General: Quick Entry on/off and its shortcut (`quickEntry`, `quickEntryShortcut`) | `SettingsSections.swift:"quickEntry"` | local | 6b + S7 | keep | N9.1 |  |  |
| N12.6 | General: redo the presentation; export, import, reset settings (`redoOnboarding`, `settingsExport`, `settingsImport`, `settingsReset`) | `SettingsWindow.swift:redoOnboardingPressed`, `exportPressed`, `importPressed`, `resetPressed` | local (file panels) | 6b | keep | S2: settings as one document the host can export and import |  |  |
| N12.7 | Appearance: preview; light or dark; theme (Indigo, Sage, Plum, Graphite, Night, Paper, Slate, Solarized, Nord…); accent (`appearancePreview`, `theme`, `palette`, `accent`) | `AppearanceSettings.swift`, `Palette.swift:EarendelPalette`, `ThemeChoice`, `AccentChoice`; `SettingsKit.swift:ThemeGallery` | local `EarendelTheme`, `EarendelAccent` | 6b | keep | S2: stored with the settings |  |  |
| N12.8 | Appearance: interface font, interface scale, chat text size, line spacing, code font and size (`interfaceFont`, `interfaceScale`, `chatText`, `lineSpacing`, `codeFont`, `codeSize`) | `SettingsSections.swift:"interfaceFont"` | local `EarendelInterfaceFont` … `EarendelCodeSize` | 6b + S7 | keep | S2: stored; bridge `fonts({monospaced})` built (Nerd Fonts first); interface scale = bridge `zoom`/`setZoom` |  |  |
| N12.9 | Appearance: density, composer style, message width, transcript view, reasoning open, tool calls view, diff view (`density`, `composerStyle`, `chatWidth`, `transcriptView`, `reasoningOpen`, `toolView`, `diffView`) | `AppearanceSettings.swift:Transcript`, `Tool`, `Diff` | local `EarendelDensity` … `EarendelDiffView` | 6b | keep | v1 `settings.tool_calls` covers one; S2: the others |  |  |
| N12.10 | Appearance: reduce motion; window layout preset (`reduceMotion`, `layoutPreset`) | `SettingsSections.swift:"reduceMotion"`, `LayoutPresets.swift:LayoutPresetPicker` | local `EarendelReduceMotion` | 6b | keep | = OW 7.8 |  |  |
| N12.11 | Notifications: on/off, test, the five kinds (`notify`, `testNotice`, `notice.approval`, `notice.needsAnswer`, `notice.replyReady`, `notice.failed`, `notice.background`) | `SettingsSections.swift:"notify"` | local | 6b + S7 | keep | N10.3 |  |  |
| N12.12 | Shortcuts: search, every shortcut remappable, reset all (`shortcutSearch`, `shortcutsReset`) | `AppShortcuts.swift:AppShortcuts`, `SettingsArcPages.swift` | local `EarendelShortcuts` | 6b + 6a + S7 | keep | N1.25; while a key is recorded the page calls `recordingShortcut(true/false)` and the menus lose their keys (built and tried live in the dev shell: ⌘1 and ⌘A reached a recorder that does not stop them, ⌘1 opened the menu again after Esc and after a reload); Quick Entry's global key pause waits for Quick Entry |  |  |
| N12.13 | Chat: Arc's personality, time zone (`personality`, `timeZone`) | `ArcSettings.swift:ArcHostSettings` | local (`arc-settings.json`) | 6b | keep | S2: Arc settings route |  |  |
| N12.14 | Sessions: auto-archive days, archived chats with restore, projects folder (`autoArchive`, `archived`, `projectsFolder`) | `SettingsArcPages.swift`, `ArcSettings.swift:SessionSettings` | local `EarendelAutoArchiveDays`, `EarendelProjectsFolder`; `/api/v1/chats/archived?page=1`, `/api/v1/chats/{id}/archive` | 6b + S7 | keep | = OW 1.7; folder choice by bridge `pickFiles({directory})` |  |  |
| N12.15 | Models: Arc's models library: filter, sort, search, roles Light / Medium / Heavy, download, cancel, remove, use as, compatibility (`localModels`) | `LocalModelLibrary.swift:LocalModelLibrary`, `ModelLibraryStore`, `LibraryRoles`, `CompatibilityNotice`; `SettingsWindow.swift:SettingsWindowController` | `/earendel/models/catalog`, `/earendel/models/download`, `/earendel/models/download/cancel`, `/earendel/models/remove`, `/earendel/models/use`, `/earendel/machine` | 6b | keep | v1 `GET /models`, `POST /models/download`; S2: catalog, cancel, remove, use, machine |  |  |
| N12.16 | Models: find more models on Hugging Face; add a local GGUF (`modelSearch`) | `ModelSearch.swift` | `/earendel/models/search?q=`, `/earendel/models/files?repo=`, `/earendel/models/found`, `/earendel/models/inspect` | 6b + S7 | keep | S2; local file by bridge `pickFiles` |  |  |
| N12.17 | Models: cloud models on/off, API keys for Anthropic, OpenAI, xAI (Keychain), custom endpoints, daily budget, spent today (`cloud`, `customEndpoint`) | `CloudSettingsView.swift:CloudSettingsView`, `ProvidersPage.swift:ProvidersPage`, `SettingsProviderCard` | `/earendel/cloud`, `/earendel/cloud/config`, `/earendel/cloud/connect`, `/earendel/cloud/key`, `/earendel/cloud/chat` | 6b | keep | S2: cloud routes; keys stay in the host's keychain store, never in the page |  |  |
| N12.18 | Models: subscription accounts, ChatGPT sign-in and sign-out, «You are using your ChatGPT plan» (`accounts`) | `ProviderAccounts.swift:ProviderAccountsView` | `/earendel/cloud/chatgpt/connect`, `/earendel/cloud/chatgpt/disconnect` | 6b + S7 | keep | S2; sign-in page in the browser (`openExternal`) |  |  |
| N12.19 | Models: helpers in parallel, how much a helper thinks, fallback model (`maxHelpers`, `helperEffort`, `fallbackModel`) | `SettingsArcPages.swift`, `ArcSettings.swift:ArcHostSettings` | local (`arc-settings.json`) | 6b | keep | S2: Arc settings route |  |  |
| N12.20 | Models: how much Arc thinks per model while working (`jobThinking.<model>`) | `SettingsSections.swift:"jobThinking."` | `/earendel/reasoning` | 6b | keep | v1 `settings.reasoning_default` is one value; S2: per model |  |  |
| N12.21 | Projects: local projects (`projects`) | `SettingsWindow.swift:openProjectsPressed` | `/earendel/projects` | 6b | keep | N8 |  |  |
| N12.22 | Workspace: work folder, repository roots, excludes, repositories found (`workFolder`, `repoRoots`, `repoExcludes`, `repoList`) | `ArcSettings.swift:WorkspaceSettings`, `SettingsWindow.swift:workSettingChanged` | local `EarendelWorkFolder`, `EarendelRepoRoots`, `EarendelRepoExcludes` | 6b + S7 | keep | S2: stored where the host reads it; folders by bridge |  |  |
| N12.23 | Workspace: terminal font, terminal variables with validation (`terminalFont`, `terminalEnv`) | `TerminalFont.swift:TerminalFontPreview`, `ArcSettings.swift:WorkspaceSettings` | local `EarendelTerminalFont`, `EarendelTerminalEnv` | 6b | keep | S2: env read by the host's terminal |  |  |
| N12.24 | Security: Arc's commands, terminal level Open / Protected / Ask, approval of commands never / risky / always, always-allowed commands, approval wait, redact secrets (`commandPolicy`, `terminalLevel`, `approvalMode`, `allowedCommands`, `approvalTimeout`, `redactSecrets`) | `SettingsArcPages.swift`, `ArcSettings.swift:ArcHostSettings` | local (`arc-settings.json`) | 6b | keep | S2: Arc settings route; loosening is N12.31 |  |  |
| N12.25 | Connections: connectors; connected apps (MCP / ACP clients) with approve and revoke (`connectors`, `apps`) | `ConnectedAppsView.swift:ConnectedAppsView`, `ConnectedApps.swift:clientPrompt`, `revokePrompt` | `/earendel/clients`, `/earendel/clients/approve`, `/earendel/clients/revoke` | 6b + S7 | keep | the page lists (`GET /earendel/clients` with the chat's session, S2 e17d56558); approve, revoke and bind stay native (the host refuses any page): bridge `manageClient` with a native sheet and the shell's key (built, tried live on S2's 901e0a199 host), and the shell's own question for each new request every 5 s (`ClientApprovals`, built and tried live) |  |  |
| N12.26 | Voice: dictation shortcut, dictation language, maximum recording, read answers aloud, voice (`dictationShortcut`, `voiceLanguage`, `voiceMax`, `readAloud`, `voiceName`) | `ArcSettings.swift:VoiceSettings` | local `EarendelVoiceDictation` … `EarendelVoiceMaxSeconds` | 6b + S7 | keep | v1 `settings.voice` covers part; the shortcut is native (N9.4) |  |  |
| N12.27 | Memory: memory; backup; restore a backup (with its key) (`memory`, `backup`, `restore`) | `SettingsWindow.swift:backupPressed`, `restorePressed`; `EarendelWindow.swift:makeBackup`, `restoreBackup` | local (`earendel-setup backup native`, `backup restore`) | 6b + S7 | keep | S7 runs `earendel-setup backup` (restore needs the host stopped); bridge `backup`, `restoreBackup` (built) |  |  |
| N12.28 | Diagnostics: Verify Earendel; export runtime diagnostics (`verify`, `export`) | `SettingsWindow.swift:verifyPressed`, `exportDiagnosticsPressed`; `EarendelWindow.swift:exportRuntimeDiagnostics` | `/earendel/verification` | 6b + S7 | keep | N13; save panel by bridge; export by bridge `exportDiagnostics` (built) |  |  |
| N12.29 | Advanced: development with one plan per round (`onePlan`) | `SettingsWindow.swift:onePlanChanged` | local (`developer-settings.json`) | 6b | keep | S2: route |  |  |
| N12.30 | Advanced: Arc's limits (turns, retries, read limit, output excerpt, helper turns) (`limit.<key>`) | `SettingsSections.swift:"limit."`, `ArcSettings.swift:ArcHostSettings` | local (`arc-settings.json`) | 6b | keep | S2: Arc settings route |  |  |
| N12.31 | New in 0.6.0, for N12.24: widening the always-allowed commands, lowering the terminal level or making approval less strict is confirmed by the person in a native dialog, never by the page alone (a page script must not loosen Arc's limits) | — | S2 applies it | 6b + S7 | replace | agreed S2 + S7 (2026-12-04). Host: comparing before and after, a loosening of Arc's settings or of the terminal level is held: `PATCH …/settings/arc` → 409 `{error:{code:"needs_confirmation"}, change_id, expires_at}` (one use, 2 min); a tightening → 200. Page: bridge `confirmChange(change_id)`. Shell: `GET …/settings/pending/{id}` with `X-Earendel-Shell-Confirm` → `{id, expires_at, title, changes:[{field,label,before,after}], text}` (403 wrong key, 404 expired or used), the host's `text` in a native sheet, on yes `POST …/settings/pending/{id}/confirm` → 200. Key: 32 random bytes made at each launch, in memory only. The shell starts the host itself (setup with `EARENDEL_SHELL_STARTS_HOST=1` prepares engine and models only), stopping an earlier host only if it is this app's, with the key on a pipe at fd 3 and `EARENDEL_SHELL_KEY_FD=3`; the host reads exactly 32 bytes only when that variable is set, closes the fd, removes the variable from its environment, and exits with the reason in its log if the read fails. A host given a key requires the confirmation from every caller, bearer included; a host with no key (the 0.5.0 Swift app, bench, tests) behaves as today. Limit: this protects against a page (a compromised UI or a page posing as Earendel's), not against the model's own commands at the open level, which can write `arc-settings.json` or restart a host without a key; the Protected level is for that. S2: host side with 6b's B1; S7: the shell side | built in the shell (S7, on S2's 1.15.0 host): the shell starts the host with a per-launch key on fd 3 (setup with `EARENDEL_SHELL_STARTS_HOST=1` prepares only engine and models), replaces a host of an earlier launch, never opens one it did not start; `confirmChange` shows the host's own title and text in a sheet (Allow / Cancel). Tried live in the dev shell on S2's debug host, isolated (port 47421, scratch support): tighten 200, loosen 409, Cancel → false and nothing applied, Allow → true and applied once, the same id again → false, a page fetch with a forged key → 403, after a services restart the new host took the same key; a host that exits 78 shows its reason on the setup page; a port held by another program is refused with its name |  |

## 13. Verification, diagnostics, backup

| # | Function | Where today | Route today | Who | State | Needs | Today | 0.6.0 live |
|---|---|---|---|---|---|---|---|---|
| N13.1 | Verify Earendel window: quick or extended, progress, cancel, report, export report | `VerificationWindow.swift:begin`, `cancel`, `showReport`, `exportReport` | `/earendel/verification` | 6b + S7 | keep | S2; = OW 8.6 (activity ping); report and export by bridge `openVerificationReport`, `exportVerification` (built, gap V.1) |  |  |
| N13.2 | Free memory (unload idle models) | `VerificationWindow.swift:freeMemoryPressed` | `/earendel/models/unload-idle` | 6b + S7 | keep | bridge `freeMemory()` built: the shell calls the engine where `<support>/engine-port` says (the page cannot reach the engine) |  |  |
| N13.3 | Export runtime diagnostics to a file | `EarendelWindow.swift:exportRuntimeDiagnostics` | local | 6b + S7 | keep | a download of a host bundle, or the bridge |  |  |
| N13.4 | Backup («Making a copy»), restore with key, result alerts | `EarendelWindow.swift:makeBackup`, `restoreBackup` | local (`earendel-setup backup`) | S7 | keep | N12.27; built in the shell (core `backup`, app `backup.rs`) |  |  |

## 14. Help

| # | Function | Where today | Route today | Who | State | Needs | Today | 0.6.0 live |
|---|---|---|---|---|---|---|---|---|
| N14.1 | Offline help: what Earendel does and where each thing is | `HelpWindow.swift:HelpWindow` | local | 6d | keep | N1.22 |  |  |

## 15. Route gaps for session 2

Functions above that today call a route with no v1 equivalent (contract 1.3.0). Each must exist on the
host before its rows can pass (or the row says why the UI keeps it to itself).

1. Agents tree and stop: `/earendel/agents`, `/earendel/agents/{id}/stop` (N5.1, N5.10).
2. Artifacts: list, content, copy to Desktop, live page and stop (N5.2–N5.4, N6.4).
3. Capabilities: list and on/off (N5.5).
4. Routines: all of `/earendel/routines` (N5.6, N5.7).
5. Memory: entries, proposals, learned, cloud toggle (N5.8, N5.9, N11.4).
6. Connectors and connected apps: `/earendel/connectors…`, `/earendel/clients…` (N5.11–N5.13, N11.5, N12.25).
7. Projects: list, choices, undo review and restore, import, recipe, preview, data, cloud consent
   (`/earendel/projects`, `/earendel/projects/choices`, `/earendel/cloud/projects`) (N6.2, N7.2, N8).
8. Project files: tree, read, write, change events (contract §11 names the tree) (N6.8–N6.12).
9. Terminal: a PTY on the host, and Arc's command output (today read from journals on disk) (N5.10, N6.14, N6.15).
10. Models beyond `GET /models` and `POST /models/download`: catalog, cancel, remove, use, inspect,
    search, files, found, machine, unload idle, pause and resume downloads (N4.2, N4.3, N12.15, N12.16, N13.2).
11. Cloud: state, config, connect, key, ChatGPT connect and disconnect (N4.5, N4.6, N12.17, N12.18).
12. Settings that live today in UserDefaults or in `arc-settings.json` / `developer-settings.json`:
    v1 `Settings` holds language, appearance, reasoning default, tool calls, avatar, voice, web search.
    Missing: the appearance set (N12.7–N12.10), names and avatars (N12.4), shortcuts (N1.25), Arc's
    settings (N12.13, N12.19, N12.24, N12.30), per-model reasoning (N12.20), workspace (N12.22,
    N12.23), sessions (N12.14), voice details (N12.26), one-plan (N12.29), export / import / reset (N12.6).
    Choice for S2 and 6b: one host document for all of them, so they survive a reinstall and the
    Windows app reads the same.
    Done for the 16 keys of `/earendel/chat/v1/preferences` (S2, protocol 1.21.0): the shell carries a
    0.5 Mac's values into it once on the first launch of 0.6.0 (S7, 5765367c2).
13. Verification: `/earendel/verification` start, cancel, report (N13.1).
14. Voice: `/voice/transcribe`, `/voice/speak` (already named in contract §11) (N9.4–N9.6).
15. Auto-archive run by the host (N2.13).

## 16. Native pieces for session 7 (shell)

Done in the shell today and tried against a test page (not yet with the new UI): menus with the Swift
shortcuts and commands, commands with arguments (settings sections, panels, appearance), menus built
from the stored shortcut map with refusal codes (N1.25), zoom stored, restored at launch and sent to
the page (N1.18), `fonts` (N12.8), quit sequence, window frame, title bar, typing, links, downloads,
upload panel, `notify`, `pickFiles` with start folder, title and `.gguf` filter (N12.14, N12.16,
N12.22), `revealInFinder`, `openPath` (and its refusal of a missing file), `quickLook` (N6.9, N5.3),
`openExternal`, `keepAwake` on and off (N3.7, a `caffeinate` assertion on the shell's pid), `relaunch`
(N12.2). `saveFile`: the panel and its cancel tried live; the write itself is not yet tried live.
Still to build (each row named), agreed with the UI session that uses it:

- shortcuts on non-US layouts tried live (N1.26);
- system double-click action and screen fit (N1.28, N1.29); more windows (N1.30);
- restart of services (N3.6) — 6a, 6b;
- the Browser panel as a native child web view with its own store and cookie import (N6.3–N6.7) — 6c;
- Quick Entry: global hotkey, panel, its dictation key; dictation (N9.1–N9.5);
- notifications, their click → conversation, permission state (N10) — 6b for the settings;
- setup runner feeding the setup page (N11.1–N11.3), Mac scan for onboarding (N11.5) — 6d;
- backup and restore through `earendel-setup backup`, diagnostics export (N12.27, N12.28, N13) — 6b;
- the native confirmation for loosening Arc's limits (N12.31): the in-memory key, the host started by the shell with the key on a pipe, `confirmChange` — 6b, S2.

## 17. Files with no function of their own

Plumbing that the rows above use, listed so every file is accounted for: `EngineAddress.swift` (the
engine's URL), `L10n.swift` (strings; its language choice is N12.2), `OnboardingAppearance.swift`
(colours of the presentation), `SettingsControls.swift`, `SettingsKit.swift`, `SettingsList.swift`
(the Settings window's controls), `SetupPreview.swift` (a developer preview of the setup screen, not in
the app), `WorkspaceLocal.swift` (journal reading behind N5.10 and N6.17), `WindowChrome.swift`
(behind N1.28, N1.29), `Workspace.swift` (the stored layout behind N2 and N3), `WorkspacePages.swift`
(page switching behind N2.10).
