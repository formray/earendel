# Today's app, tried live: the reference for 0.6.0 parity

Founder rule (2026-12-04, absolute): 0.6.0 brings the new frontend stack without losing one feature or
option of 0.5.0. Icons and some placement may change; functions may not. The coordinating session opens
today's running app and tries every function, then compares each one with the 0.6.0 build at every
integration. This file is the "today" column; each UI session's progress file holds the "0.6.0 live"
column. Screenshots of today are in `today/`.

Build tried: 0.4.0 RC7 b17 (QA copy on the M2), 2026-12-04. "Live" means clicked in the running app;
"source" means read from the code because the control could not be opened yet (see Pending).

## Main window

| Area | Control (today) | What it does | How seen |
|---|---|---|---|
| Sidebar | New session (⌘N) | Opens a new conversation | live |
| Sidebar | Agents | Opens Arc Activity, the same page as its own row (`WorkspacePages.connect`, by design) | live + source |
| Sidebar | Artifacts | Page: search, filters All/Programs/Files/Images/Documents/Web pages with counts; each row: kind, size, time, session link, "Delivered", preview, open, reveal, more | live (`today/artifacts.jpg`) |
| Sidebar | Capabilities | Page: tools by group (Files and documents, Code and build…), each with On state and where/offline tags | live (`today/capabilities.jpg`) |
| Sidebar | Routines | Page: "New routine", empty state with "Create the first routine" | live (`today/routines.jpg`) |
| Sidebar | Memory | Page: add an entry, "In memory", "What I learned", toggle "use the memory with models outside this Mac", characters used of 1500 | live (`today/memory.jpg`) |
| Sidebar | Arc Activity | Page: every session's jobs by project, filters "All states" and "All projects", running job on top, per job steps, "Open the chat", "Back to the conversation" | live (`today/arc-activity.jpg`) |
| Sidebar | Connectors | Page: services GitHub, Linear, Jira e Confluence, Sentry, Notion (toggles); apps on the Mac Blender (install the connector v1.0.3), Unity (install in a Unity project v10.3.0), Unreal note | live (`today/connectors.jpg`) |
| Sidebar | Search sessions; "Group and filter the sessions" | Filters the session list | live (seen), menu pending |
| Sidebar | Pinned ("hold ⌥ and click a session to pin it, or use the right-click menu"); sessions by day with age | | live (seen), context menu pending |
| Sidebar | Settings (⌘,) | Opens the Settings window | live |
| Top bar | Session tabs, "+", "…", "Controls" | | live (seen), menus pending |
| Message (person) | Edit, Copy | | live (AX) |
| Message (Arc) | Model name ("Arc Heavy · Inkling 2 Mini Q8"); file chip with size and Download; Edit, Copy, Read Aloud, Good Response, Bad Response, Continue Response, Regenerate (menu), Fork chat; "What Arc did · N steps · time" link | | live (AX) |
| Composer | Send a Message; "+" (More Integrations menu); attach; Integrations menu; Voice Input; Voice mode; model picker; "Off" menu; "Auto · Project" menu | | live (seen), menus pending |
| Side panel | Tabs Changes, Terminal; "Open a section" (Browser, Files, Background activity per View menu); Close the section; Clear the terminal; Expand the panel; Hide side panel; "Arc's commands" tab, New terminal, Stop; Running; Jobs in this session with steps | | live (AX) |
| Window | Toggle sidebar, bottom terminal, side panel (top right) | | live (seen) |
| Status bar | "Arc ready · Heavy", project folder, "On the Mac" | | live (seen) |

## Menu bar (live, `app_menu`)

- **Earendel**: Settings…, Language, Backup, Arc's models…, Export runtime diagnostics (24 hours)…, Verify Earendel…, Cloud models…, Local projects…, Connected apps…, One-plan-per-round development…, Notify when Arc finishes a job…, Keep the Mac awake while Arc works…, Hide Earendel, Quit Earendel, Quit and Keep Windows.
- **Edit**: Undo, Redo, Cut, Copy, Paste, Select All, Find…, Find Next, Find Previous, Go to Line…, AutoFill, Start Dictation…, Emoji & Symbols.
- **View**: New session, Close Tab, Rename the session…, Delete the session…, Next Tab, Previous Tab, (Changes what you see, not what Arc can do) Simple View, Advanced View, Hide sidebar, Hide side panel, Show the terminal, Changes, Browser, Files, Terminal, Background activity, Appearance (System, Light, Dark), Zoom In, Zoom Out, Actual Size, Use Open WebUI's sidebar, Wrap lines, Enter Full Screen.
- **Window**: the system items plus each open session window.
- **Help**: Earendel Help, See the introduction again, Keyboard shortcuts.

## Settings window (every page opened live, nothing changed)

Frame: sidebar with search (⌘F), sections that expand into pages, breadcrumb "Settings › Section › Page",
close button; footer Export the settings…, Import the settings…, Reset to defaults…

| Section › Page | Controls today |
|---|---|
| General › Language | "Lingua / Language" picker (Same as the Mac, …); chat reloads at once, windows and menus on restart |
| General › Arc's work | Keep the Mac awake (toggle) |
| General › Your avatar | Preview; Avatar type Initials / Image; Name; Initials; Image Choose… / Remove |
| General › Arc's avatar | Preview; Earendel circle / Particles |
| General › Quick Entry | Quick Entry from any app (toggle); shortcut recorder (^⌥Space) with Reset |
| General › Introduction | Redo the introduction (Redo…) |
| Appearance › Preview | Live sample with three tabs (Build log analysis, Driver UART in Rust, Network for digits), message, code, Send |
| Appearance › Theme and color | Light or dark System / Light / Dark; Accent color picker (Earendel…); Theme gallery: Earendel, Night, Paper, Slate, Catppuccin, Solarized, Everforest, Nord, Rosé Pine, Tokyo Night, One |
| Appearance › Text | Interface font (System SF Pro…); Interface scale (100 %, ⌘+ ⌘− ⌘0); Chat text (100 %); Chat line spacing Compact / Normal / Airy |
| Appearance › Code | Code font (SF Mono…); Code size (14 pt) |
| Appearance › Density | Comfortable / Compact |
| Appearance › Chat | Project selector position Below / Above; Message width Narrow / Medium / Full; Transcript view Normal / Reasoning / Detailed; Show reasoning open (toggle); Tool calls Technical / Product; File diffs Open / Closed / Hidden |
| Appearance › Motion | Reduce animations (toggle) |
| Appearance › Window | Layout cards Simple / Develop / Focus |
| Notifications › macOS notifications | Earendel notifications (toggle); Test notification |
| Notifications › By type | Approval requested; Arc needs an answer; Answer ready; Job not completed; Background job finished (toggles) |
| Shortcuts | Search for a shortcut; Restore all; every menu command with its key combination, click to record, ⊗ to clear (Esc keeps it) |
| Chat › Personality | Arc's personality picker (As usual, …) |
| Chat › Time zone | Time zone picker (Same as the Mac (Europe/Rome), …) |
| Sessions › Archiving | Archive inactive chats after N days (Never, …), never the pinned ones |
| Sessions › Archived | List of archived chats (empty state "No archived chats.") |
| Sessions › New projects | Folder for new projects (Choose…) |
| Models › On the Mac | Light / Medium / Heavy cards (model, use, size, context, state: downloaded / to download / in memory, "Download and set up"); memory line (RAM, in use by models, free, disk, llama.cpp build); "This Mac" disclosure; swap warning; Model library (count, on disk, in memory) with tabs All / On disk / Downloading / Incompatible, Sort, Find a model; per slot table Model (ⓘ), Role ("Use as Light/Medium/Heavy", current ✓), RAM, Disk, Context, Quant., Local copy (On disk / In memory / Not downloaded / Incompatible ⓘ), download / remove; Find more models: Search Hugging Face (GGUF only); Add model file…; Your models (fits on your Mac, loaded size, context, family) Use for Light / Medium / Heavy, delete |
| Models › Cloud providers | Use cloud models (toggle); Daily budget (picker + amount + Save), spent today bar; providers ChatGPT (Plus/Pro plan, connected account), OpenAI, Anthropic, xAI (API key, Connect), Compatible endpoint (LM Studio, a proxy…, Set up); each opens its detail (›) |
| Models › Subagents | Subagents in parallel (stepper); Maximum steps of a subagent (stepper 4–40); How much a subagent thinks (Normal…); How much Arc thinks per slot (Light, Medium, Heavy pickers, Automatic (default…)) |
| Models › Fallback | On the Mac: Light / Medium / Heavy, "Use as fallback" / "Fallback model" |
| Projects | Local projects: Open… (a separate, larger window) |
| Workspace › Working folder | Choose… |
| Workspace › Repository | Look for repositories in (Add…, Clear); Exclude (comma list); Repositories found |
| Workspace › Terminal | Terminal font (JetBrainsMono Nerd Font…, live sample); Terminal variables (NAME=value lines) |
| Security › Arc's commands | Arc's terminal level Open (default) / Protected / Ask; Command approval (Never, …); Approval wait (30 minutes, …); Always-allowed commands list with remove |
| Security › Secrets | Hide secrets (toggle) |
| Connections › Services and apps Arc can use | Same page as the sidebar's Connectors |
| Connections › Apps that can use Arc | Apps connected through `earendel-host mcp` / `acp`, revoke each |
| Voice › Dictation | Dictation shortcut (⌘D, in Quick Entry); Dictation language (Automatic…); Maximum recording length (No limit…) |
| Voice › Reading aloud | Read answers aloud (toggle); Voice (Kokoro, "Heart, English"…) with Listen |
| Memory and backup › Memory | Same page as the sidebar's Memory |
| Memory and backup › Backup | Make a backup now…; Restore… (sets the current data aside); note about backup.key |
| Diagnostics › Check | Earendel check (Verify…) |
| Diagnostics › Runtime diagnostics | Export… (last 24 hours, no conversations) |
| Advanced › Project engine | One-plan-per-round development (toggle) |
| Advanced › Arc's limits | Maximum steps of a job (80); Retries if the model stops (1); Maximum file read KB (32); Command output shown to Arc bytes (16384); loosening is a native confirmation |

## Findings from the live walk

1. **Bug in 0.4.0/0.5.0, fixed on `ai/050-activity-page-overlay` (8d9dd6143):** after Arc Activity or
   Agents, Memory, Connectors and Capabilities opened under Arc Activity (`today/bug-memory-under-arc-activity.jpg`).
   Arc Activity was not registered with `WorkspacePages`. 0.6.0 must show one page at a time.
2. **Good Response / Bad Response exist today** on every Arc message. `docs/0.5.0/open-webui-inventory.md`
   row 3.12 marks them "drop": wrong, they are reachable, so they are ported.
3. Continue Response, Regenerate, Fork chat and Read Aloud are reachable today: they are ported.
4. Agents and Arc Activity open the same page: 0.6.0 keeps both entries.
5. **0.5.0 bug, layout, fixed on `ai/050-activity-page-overlay` (a4c19baf3):** Connections › Apps that can
   use Arc left the page column (title cut "pps" or left of the breadcrumb, empty-list text on one long
   line). It was pinned to the detail's edges instead of the centred 860 pt column every page uses. 0.6.0:
   every Settings page, embedded ones included, sits in one column aligned with the breadcrumb.
6. **0.5.0 bug, English first (fixed in cae34d663 and, for the host's "Jira e Confluence", 916c9a55d):** Italian text in the English interface: Density's detail ("Compatta stringe
   righe…"), theme details (Catppuccin "Latte e Mocha: pastelli morbidi.", Rosé Pine "Dawn e Moon: rosa,
   viola e pino."), Interface font "Sistema (SF Pro)", the Connectors service "Jira e Confluence".
7. **Visual, fixed on `ai/050-activity-page-overlay` (21fe51c52, fcf2a8969):** embedded in Settings, Connectors
   and Memory kept their own 720 pt column (70 pt right of the breadcrumb at 1445 pt), and Appearance › Window
   shrank the whole page to its three cards and centred it. Every Settings page now starts in the breadcrumb's
   column, checked for all pages by `SettingsCheck`. Memory's "Back to the conversation" button, looked at
   again, keeps its own width at the column's right edge: not a defect. 0.6.0: one page column for every
   Settings page, embedded ones included.

## Pending (live, needs the screen free or the other display)

Composer menus ("+", Integrations, model picker, "Off", "Auto · Project"), Regenerate menu, session
context menu and filter, "…" and Controls (pop-up menus need full-screen control, held by another
session at the time), side panel Browser / Files / Background activity, Local projects window, cloud
provider detail pages, Quick Entry, notifications, dictation and voice mode, backup and restore, onboarding
("See the introduction again"), Keyboard shortcuts window, Help.

## Gaps the 0.6.0 work found against today (owner; none may ship missing)

| Today | 0.6.0 state | Owner |
|---|---|---|
| Chat › a job on a cloud model: the project's cloud consent (Local projects › cloud button) and its confirmation before the job | the new chat runs every project job on the Mac; no grant card yet | host route S2, card 6a/6c |
| Changes › review, undo several jobs, skip changed files, redo, for a chat's job | built on host-workspace's G2 (claude/060-g2-job-undo), to try live with 6c | host-workspace, 6c |
| Local projects › Preview, Data on an Arc-made project | broken today too (project_not_found); fixed for 0.5.0 on ai/050-arc-project-actions | S2 |
| Local projects › Analyze on an Arc-made project | today the button is enabled and the chat refuses with a misleading message; analysis stays for imported projects (owner receipt, admission.rs:474) and the button says so | S2 |
| Every setting a 0.5 Mac already chose (UserDefaults com.formray.earendel) | the 16 /preferences keys migrate once at first launch (S7 5765367c2, live); ~30 appearance and layout keys (EarendelAccent, Theme, ChatTextSize, InterfaceScale, PanelTabs, RightColumn…) have no home in /preferences yet | key table 6b, host keys S2, migration S7 |
