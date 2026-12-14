# 0.6.0 · Session 6b · Settings, models, providers, connectors — progress

Session 6b ports every Settings page of today's Swift app, the local model library, the cloud providers,
the connectors, the connected apps and the Capabilities page into the web UI (`chat-ui/`). Brief:
`docs/prompts/0.6.0/ui-common.md` (on `main`). Branch `claude/060-ui-settings-e63112`, worktree
`.claude/worktrees/060-ui-settings-e63112`, started from 6a's `ef9f1b8ea`.

Resume here after a context reset: read this file and `git log --oneline` first.

## Sources read

Swift (`packaging/`): `SettingsWindow.swift`, `SettingsSections.swift` (the section list, the search
index `settingsIndex`, the settings archive), `SettingsArcPages.swift`, `ArcSettings.swift`,
`AppearanceSettings.swift`, `ProvidersPage.swift`, `ProviderAccounts.swift`, `CloudSettingsView.swift`,
`CloudModels.swift`, `ConnectorsPage.swift`, `ConnectedApps(View).swift`, `CapabilitiesPage.swift`,
`ModelSearch.swift`, `LocalModelLibrary.swift`, `Downloads.swift`, `Avatars.swift`, `L10n.swift`,
`VoicePreview.swift`, `VoiceLog.swift`, `ChatPolicy.swift`; `docs/ui-settings.md`;
`docs/0.5.0/open-webui-inventory.md` rows 1.7, 2.3–2.5, 3.20, 6.x, 7.2, 7.8; `docs/0.5.0/window-logic.md`.
Not found yet: `docs/0.5.0/native-app-inventory.md` (session 7 has not committed it on any branch as of
2026-12-04 09:30); I check it again before closing each section.

## How the routes were checked

An isolated host (a copy of session 2's debug `earendel-host`, `EARENDEL_TEST_ISOLATION=1`, its own HOME
and support folder in my scratchpad, port 47396, a scripted engine `chat-ui/dev/fake-engine.mjs` on 47399,
never the shared engine). Every route below was called on 2026-12-04 with the chat session token
(`Authorization: Bearer <support>/chat/session-token`), once plain and once with the headers a page sends
(`Origin: tauri://localhost`, `Sec-Fetch-Site: cross-site`).

Result: **every legacy `/earendel/...` route Settings uses answers 403 to the chat session, with or
without page headers.** Cause (read in `host/crates/host/src/task_loop/handle.rs`): `authenticated()`
accepts a request only when Open WebUI's `GET /api/v1/auths/` accepts its bearer, and
`capabilities::refusal()` refuses any request a browser page sends. Open WebUI is gone in 0.6.0, so these
routes have no valid caller left. `/earendel/downloads`, `/earendel/engine`, `/earendel/slots` answer 200
only because the host falls through to Open WebUI's HTML page: they are engine routes, not host routes.

Legend for the Route column:

- **v1** — chat API `/earendel/chat/v1` (contract 1.4.0 on session 2's branch); works for the page.
- **L403** — a legacy host route exists and does the work, but refuses the chat session (gap class A).
- **none** — no route: the Swift app writes the file or `UserDefaults` itself (gap class B).
- **native** — needs the shell (session 7) or the operating system (gap class C).
- **UI** — the page alone (no host state).

Status: `todo`, `wip`, `done` (works against the real host as a person uses it), `blocked` (needs a gap closed).

## Gaps sent to the coordinator (for session 2 and session 7)

Sent 2026-12-04; repeated in the shared notes folder (`s6b-settings.md`). They extend 6a's proposals
2 (origins follow the listen port) and 4 (legacy routes accept the chat session, or move into v1), not
repeat them.

**A. Legacy routes refuse the chat session (403).** Closed by session 2's `e17d56558` (checked on `c5a460eeb`, 2026-12-04: bearer and cookie from the page's own origin answer; a page whose Origin is `tauri://localhost` with `Sec-Fetch-Site: cross-site` still got 403 there; session 2's `327dd8073` (debug build 11:20, contract 1.14.1) also admits that origin with the bearer: status, connectors, clients, capabilities, verification, memory, commands, models/heavy 200, engine routes reach the engine, preflight 204 with `X-Earendel-Window` allowed, `Access-Control-Allow-Origin` on answers, another origin 403, approving a client from a page 403). Before that: still open on s2's host 1.9.0 (`b1b84102e`, debug
build on an isolated port, 2026-12-04): `/earendel/chat/v1/settings` answers 200 with the chat token, every
route below answers 403 with or without Origin, because `task_loop/handle.rs` `authenticated()` still asks
Open WebUI's `/api/v1/auths/` and `ChatService::admits` has no callers. Settings needs each of these reachable by the page
with the chat session (Bearer and cookie), or the same function in v1:
`GET /earendel/status`, `GET /earendel/machine`, `GET /earendel/models/catalog`,
`GET /earendel/models/found`, `GET /earendel/models/search?q=`, `GET /earendel/models/files?repo=`,
`POST /earendel/models/download` (by `file` and by `role`; v1 has it only by `model` id),
`POST /earendel/models/download/cancel`, `POST /earendel/models/use`, `POST /earendel/models/remove`,
`POST /earendel/models/inspect`, `POST /earendel/downloads/resume`, `POST /earendel/downloads/pause`,
`GET /earendel/reasoning`, `GET /earendel/cloud`, `POST /earendel/cloud/config`, `POST /earendel/cloud/key`,
`POST /earendel/cloud/connect`, `POST /earendel/cloud/chatgpt/connect`, `POST /earendel/cloud/chatgpt/disconnect`,
`GET /earendel/connectors`, `POST /earendel/connectors/{id}` (+ `/token`, `/install`, `/plan`),
`POST /earendel/connectors/pending/{id}`, `GET /earendel/clients`, `POST /earendel/clients/approve`,
`POST /earendel/clients/revoke`, `GET /earendel/capabilities`, `POST /earendel/capabilities/{id}`,
`GET /earendel/verification` (+ `/start`, `/stop`, `/activity`).
Credentials (cloud keys, connector tokens) must stay write-only from the page as today: the page sends
them once, the host keeps them in the Keychain, never returns them.

**B. Settings with no route (Swift writes the file itself).**
1. **Terminal level first.** `arc-settings.json` (`host/crates/host/src/arc_settings.rs`) holds the
   terminal level (open by default; Protected and Ask opt-in), approval mode, «Consenti sempre» commands,
   approval wait, personality, time zone, secret redaction, the limits, the subagent settings, job
   thinking per model and the voice choice. The page needs `GET` and a partial `PATCH` that keeps unknown
   keys, clamps numbers to `LIMITS`, and never lets a page **add** to `allow_commands` (only remove, as
   today's «Togli»); the level change to Open keeps today's one confirmation (UI side). Because this file
   decides what a job may do on the Mac, the write route needs the same gating as the other admin routes
   (chat session only, no cross-site page).
2. `developer-settings.json` `engine` («Sviluppo con un piano per giro», Avanzate): `GET`/`PATCH` of the
   one key, keeping the others. **Built by S2** (`b88823a4d`, 1.19.0, `{engine, delegate}`); wired in Advanced
   and the footer; `delegate` has no option in today's app and is not shown.
3. Language: v1 `language` takes `it`/`en`; today's choice also has «Come il Mac» (`system`), and the
   Swift app writes the host's language file (`L10n.writeHostFile`). Either v1 accepts `system` and
   resolves it, or the shell resolves it before writing.
4. **Where the person's UI preferences live.** Every `UserDefaults` key of `SettingsArchive` (avatar kind,
   name, initials, Arc's avatar, theme, palette, accent, fonts, scales, density, chat width, transcript
   view, reasoning open, tool view, diff view, composer style, reduced motion, layout, notifications per
   type, keep awake, shortcuts, auto-archive days, projects folder, work folder, repository roots and
   excludes, terminal font and variables, dictation language and limit, read aloud, voice). Proposal:
   v1 `GET/PATCH /preferences` — one JSON object with an allowlist of keys and types (the archive's own
   list), `preferences.updated` on the app stream so a second window follows. Export, import and reset
   then work on one source (`GET /settings/export`, `POST /settings/import`, `POST /settings/reset`, the
   archive format `earendel-impostazioni` v1, «Consenti sempre» and terminal variables never imported).
   Until this lands the UI keeps them in `localStorage` behind one adapter (`state/prefs.ts`); host-read
   settings (class B.1–B.3) are never kept in the browser.
   **Closed for the sixteen the shell and host read** by session 2's `a77599c5b` (protocol 1.21.0): notices
   (six), keep-awake, shortcuts, auto-archive days, work folder, repository roots and excludes, dictation (three)
   and the terminal's variables live in `GET/PATCH /chat/v1/preferences`, followed on `preferences.updated`;
   none of them stays in `localStorage` (checked live). The page locks them until the host answered and, on a
   host without the route, shows a note instead of them (no defaults shown as the person's). Import sends the
   file's in one PATCH, never the terminal's variables, counted once the host took them; reset sends each first
   choice. The look-only choices (theme, fonts, layout…) stay in this window's `localStorage`, as decided. Open:
   the first start of 0.6.0 copies today's UserDefaults values into `/preferences`: the coordinator gave it to session 7 (the shell reads them through CFPreferences and sends one PATCH, the terminal's variables in a second one); an isolated host never reads the person's preferences. Nothing more on the page: it reads `/preferences` and follows `preferences.updated`.
   **Next (B.5, 2026-12-04): nothing only in localStorage** (the coordinator). The table of every UserDefaults key
   (shared notes, `s6b-userdefaults-keys.md`) went to session 2, which adds the rest to `/preferences`; session 7
   seeds them. The page is ready: every other choice is the host's as soon as its answer carries the key, with no
   change here (written only to it from then on, followed on `preferences.updated`, reset and imported through
   it); until then, and on a host without them, it stays this window's. A copy stays in the browser's storage
   for the first paint; only `settingsLastSection` never goes to the host. The sixteen keep no copy.
   **Closed by session 2's `7f3232528` (protocol 1.24.0)**: `/preferences` keeps 57 keys, the 41 others with the
   page's names, choices and defaults (compared live: none differs, only `settingsLastSection` is the page's alone,
   which the host refuses). The page took them with no change.
5. Repositories under the chosen folders (Spazio di lavoro › Repository): the Swift app walks the disk
   itself (`WorkspaceSettings.repositories`). Needs `GET /workspace/repositories?roots=&excludes=`.
6. Auto-archive of inactive chats (Sessioni › Archiviazione): today the window archives them
   (`EarendelWindow.autoArchive`). In 0.6.0 the host should, from the saved days.
7. Voice: read aloud and its voice are in v1 `settings.voice`; dictation language and maximum length are
   not; «Ascolta» needs `POST /voice/speak` (inventory 3.10, not in v1 yet). Closed for «Listen»: v1 has
   `POST /voice/speak` since 1.14.0; Settings › Voice › Listen uses it (row 12.2).

**C.2 (new, 2026-12-04).** While a shortcut is being recorded the shell must not run menu accelerators: in the browser pane a real ⌘X never reached the recorder. Session 7: suspend the app's key equivalents while the page says it is recording (or route keys to the page first).
Built by session 7 (`8cb828e26` on `claude/pensive-bardeen-6c2eec`, bridge `recordingShortcut(on)`, counted),
tried by them in the dev shell. Settings' one recorder (Shortcuts, Quick Entry key, dictation key) calls it with
`true` when it starts listening and `false` when it stops (key taken, Esc, row left, window closed), and stops the
key it takes so no menu runs it after; 4 tests. The member is declared in `settings/shell.ts` until session 7's
bridge reaches this base. Not yet tried in the shell from this branch. ⌥⌘H and ⌃⌘F are system items and keep
their keys (session 7).

**V. Earendel check (new, 2026-12-04).**
1. Show and Export report open `LEGGIMI.txt` and run `earendel-host verification export` on the Mac.
   Session 7: shell members `openVerificationReport(runId) → bool` and
   `exportVerification(runId) → {ok, path} | null` (null = cancelled), named in `chat-ui/src/settings/shell.ts`.
   Owner: session 7 (coordinator, 2026-12-04). Built by session 7 in `f2f467965` (branch
   `claude/pensive-bardeen-6c2eec`): false = no report for that run, null = cancelled save panel, `{ok:false}` = the
   host's export failed, rejected for an id that is not 32 hex. The page says each with the app's own texts
   («Report exported. Local archive saved. …», «Export failed. Choose a writable folder …», «This run has no report
   to show yet.»); not yet tried in the shell.
2. Today the window restores the latest report from `Verification/*/report.json` after a restart; the
   host's `GET /earendel/verification` then answers only `{"state":"idle"}`. Session 2: return the latest
   saved report of this account when the runner has none (a run left `running` as partial).
   Owner: session 2, built in `70bb5f4d6` (13:17). Closed: tried live on a copy of its 13:17 binary with a report
   left `running` in the isolated home: the host answers it `cancelled`, `stop_reason: host_restarted`,
   `restored: true`, and the page shows «Last check on this Mac», «stopped: Earendel restarted during the check»,
   the cases, and Start check (earendel-check-restored-live.jpg).
3. Today the chat page posts `POST /earendel/verification/activity` when the person types in the composer
   (EarendelWindow.swift, at most once a second): a running check stops for the person's work. 6a: post it
   from the composer, with the same `X-Earendel-Window` the check page keeps in sessionStorage
   (`EarendelCheckWindow`). Closed by 6a's `6cd6ddae1`: the composer pings with `windowId()`
   (`chat-ui/src/state/windowId.ts`), and the check page now sends the same `windowId()`; 6a saw it live on
   session 2's 1.14.1 host (200, about 1 s apart). Not yet tried here with a check running (inference).
4. «Free memory» is done: the bridge's `freeMemory()` (session 7, built) sends the engine's
   `POST /earendel/models/unload-idle`.

**D. Found while adapting to 6a's foundation (2026-12-04).**
1. 6a: `ChatApi.request` keeps only the first 200 characters of a refusal without `error.message`, so a long
   body (a verification refusal with a long engine reason, a 409 with a long description) no longer parses and
   the page loses the host's reason. Proposal: `ApiError` carries the parsed body. Closed by 6a's `6cd6ddae1`:
   `ApiError.body`; Settings reads refusals from it, and the expected failure in `host.test.ts` now passes.
   The host's own routes go through 6a's `api().host()`.
2. 6d: Settings › Projects › Open… sends `runCommand("open-page", "projects")`, but `projects` is not one of
   6d's pages (`activity`, `agents`, `artifacts`, `routines`, `memory`, `help`). Where does the projects list
   open in 0.6.0? 6d (2026-12-04): not theirs; the projects list is the developer window, so session 7
   (windows) or 6c (project panels). Owner decided (coordinator, 2026-12-04): 6c. The projects list becomes a
   page of the panels area, registered as `projects` in 6d's `route.ts` with 6c's component; import keeps the
   shell's native selection (session 7). Nothing changes here: Open… already sends `open-page` `projects`.

3. 6a: mount `DownloadChip` (`chat-ui/src/settings/DownloadChip.tsx`) in the work window's status bar. Today the
   same status read also feeds the composer's model picker (`menuProgress`: «Arc Heavy · 45 %» beside a model
   still downloading) and the Arc names (`pickerRoles`); `downloads.ts` has the parsed data for both.
   6a (2026-12-04): the status bar is `frame/StatusBar.tsx`, coming; 6a names the line and 6b adds
   `<DownloadChip />` there on this branch. Closed 2026-12-04: mounted on this branch, tried live (row 16.3).
   The composer's `menuProgress` stays 6a's (the composer is theirs); `downloads.ts` has what it needs.
4. Found while porting: the engine sends the badges «Contesto 256K pieno» and «Vede le immagini», which today's
   English UI shows in Italian (neither is in `en.lproj`). The new UI translates them (`catalogText.ts`).
5. Session 2 (and 7), 2026-12-04: the host writes the texts it sends (connector descriptions, status lines,
   notices) in the language of `<support>/language`, which the Swift app wrote at launch and on a language
   change. In 0.6.0 nothing writes it when the person changes the language through v1 `PATCH /settings`, so
   with `language: "en"` the connectors page still gets «Issue, pull request e codice dei tuoi repository.».
   Proposal: the host follows v1's `language` (or writes the file itself on that PATCH). 6d's `1eebcb1e9`
   reports it met on a 1.14.1 host (the file follows `PATCH /settings` and `POST /onboarding`); not yet tried
   from Settings › Connectors here.
6. 6d: since contract 1.12.0 the person (`name`, `call_name`, `about`, `projects_folder`) is the host's. Settings
   no longer keeps `EarendelPersonName`, `EarendelCallName`, `EarendelAbout`, `EarendelProjectsFolder` as page
   preferences; the introduction reads and writes v1 `person`. Closed: 6d confirmed the introduction already
   uses v1 `person`.
7. 6d, pending its branch in 6a's base: Settings › Capabilities and Connectors are mounted with
   `registerPage("capabilities", …)` and `registerPage("connectors", …)` from `chat-ui/src/pages/route.ts`
   (branch `claude/060-ui-pages-7fc1fb`), and import 6d's `MemoryPanel`. Until then the current rows
   stay. Not `testNotice`: 6d removed it, because session 7 posts Arc's notices (the test one included)
   from the shell, and a page copy would send each twice; Settings keeps `testNotification`; `setNotificationPrefs`
   was dropped (7a7849a75): the shell reads the switches from the host itself. `keepMacAwakeWhileArcWorks` is read by 6d's `ArcKeepAwake`, which 6a wires. 6a (2026-12-04): 6b also owns the presentation's three entry points: the app opens
   `<Onboarding ports={onboardingPorts(api, lookPort(), shell)} />` when `settings.onboarding_seen` is false,
   Settings › General opens it again, and `onCommand("onboarding", …)` serves Help › Replay. The `look` port
   is built (`chat-ui/src/settings/onboardingLook.ts`: colour and layout are this window's preferences, light
   or dark is v1 `appearance`; a preview tells the host nothing, Skip puts back what was there). Closed
   2026-12-04 on 6a's `c6f1244a5` (6d's pages merged): `settings/register.tsx` registers `capabilities` and
   `connectors` through `pages/registered.ts`; `settings/OnboardingGate.tsx` opens the presentation on the first
   launch and on the `onboarding` command (Settings closes beneath it); Settings › Memory shows `MemoryPanel`.
   Tried live: onboarding-first-launch-live.jpg, connectors-page-registered-live.jpg (`#/connectors/github`,
   GitHub in focus), memory-panel-in-settings-live.jpg; Redo opened the presentation and closed Settings.
   Help › Replay is a shell menu: unit-tested through the same command, not tried in the shell.

**C.3 (2026-12-04, closed).** The presentation shows paths under the home folder as `~/…` and its voice step only
when the voice is installed. Session 7 added `home` and `voice` to `info()` (`cbc4a2f67`); the gate waits for
them before it opens (a plain browser: paths in full, the voice step shows). Escape does not close the
presentation, as in Swift (only Skip does: OnboardingView.swift has no cancel key).

**D.8 (new, 2026-12-04).** 6a/6d: the sidebar has no Connectors and Capabilities rows (today's sidebar has both,
WorkspaceViews.swift `connectorsRow`); their pages open only from Settings or an address. **Sidebar part done by 6d** (`da4bd665e`
on `claude/060-ui-pages-7fc1fb`): the page rows follow today's order (Agents, Artifacts, Capabilities, Routines,
Memory, Arc's activity, Connectors), and Capabilities and Connectors show once registered; it reaches this branch
when 6a merges it into the trunk. Both branches add «Capabilities» and «Connectors» to it.ts with the same values:
the second merge keeps one entry each. Session 2: the host
names one connector «Jira e Confluence» with English on (its title is not translated). **Closed** by S2's
`7c4557954`: «Jira and Confluence» in English, live (connectors-page-frame-live.jpg). Capabilities and Connectors
now open under the app's top bar with Back and Esc, as 6d's pages (capabilities-page-frame-live.jpg; Esc back to
the chat tried live).
8. 6a and session 2, 2026-12-04, the status bar's cloud chip (N4.2, N4.5, N4.6). The chip reads the
   chat's model from v1 `Conversation.model` (a `cloud/…` id, the host's own rule), because the composer
   names the model in each request and the old per-chat map (`status.cloud.chats`, `POST /earendel/cloud/chat`,
   saved only for Open WebUI chats) never sees that choice. Three things are missing: (a) session 2: v1
   `GET /models` lists no cloud model (`chat_v1.rs` `models()` sets `cloud: false` for the three levels), so
   the composer cannot choose one, and a conversation whose `model` is `cloud/…` (the host accepts the PATCH)
   shows «Auto» in the composer while the chip says «Cloud: …»; (b) 6a: a chat not created yet keeps its
   model in the composer's own state, so the chip cannot know it and shows only «Data leaving the Mac» there
   (today it says «On the Mac» or the chosen model); (c) 6a: the chip's menu that chooses the chat's model
   (with prices) belongs with the composer's setter, so that one writer decides and the `cloud_consent`
   card still guards the send; the chip has only its help and «Manage ChatGPT usage…» until then.
   (b) and (c) closed 2026-12-04: 6a's `useShownChoice()` and `choose()` (`2b94ab246`); the chip reads a new
   chat's draft and its menu writes through `choose()`. (a) answered by S2 (1.15.4, `6725a20ce`): v1 had no
   cloud rules (no notice, no tool limits, no project consent), so a `cloud/…` turn now fails before reading
   or sending anything, and `GET /models` lists no cloud model on purpose until S2's 0.6.0 cloud path (gate
   models with `cloud: true`, notice each turn, web/time/questions as tools, local jobs, project consent card,
   local fallback shown). The chip offers only what that list offers, so nothing here changes when it lands.

**C. Native (session 7).** ⌘, and the app menu entries that open a section; Quick Entry on/off and its
global shortcut; the dictation shortcut; macOS notifications (permission state, «Prova notifica», opening
System Settings › Notifications); keep the Mac awake; «Riavvia ora» after a language change; folder pickers
(projects folder, work folder, repository roots, «Aggiungi file modello» `.gguf`); the installed font list
for the terminal font; backup and restore; «Esporta diagnostica runtime»; opening a provider's key page and
OAuth pages in the browser; save and open dialogs for settings export and import (the page can fall back
to a download and a file input).

## Features, screen by screen

The window: a left column with search (⌘F, ⌘K; Return opens the first result), the 15 sections with their
subsections, and at the bottom Esporta, Importa, Ripristina i predefiniti; on the right the breadcrumb and
the page. It opens on the last section (an old saved `providers` opens Modelli). Every section with more than
one subsection pages them. The search index is `settingsIndex`: title, detail, keywords, section, subsection;
ranking: title starts with the query, then contains it, then by words in the title, then page order;
case- and accent-insensitive.

Columns: **Today** is the live reference (`docs/0.6.0/parity/today.md` on `ai/060-parity-reference`,
section «Settings window»). **0.6.0 live** is what the new window did on 2026-12-04 against an isolated
host (`earendel-host` on 47396, its own support folder, Vite on 5181), used with clicks and typing. A row
is **done** only when both match in function. **Waits for host** (A, B) or **waits for shell** (C): the
control is built and tested, and the page says plainly it cannot reach the host or that it works in the
Earendel app; nothing is faked. **todo**: not built yet.

| # | Feature | Today | Route | 0.6.0 live | Status |
|---|---|---|---|---|---|
| 0.1 | Window frame | Sidebar with search, sections expanding into pages, breadcrumb, close | UI | All 15 sections and 41 pages open, no console error; breadcrumb stays on top while the page scrolls (fixed); last section reopens | done |
| 0.2 | Search | ⌘F, results with place | UI | «accento» finds Accent color › Theme and color; «zzzz» says No results; Return opened Arc's commands; Esc clears the search first, then closes (was closing the window: fixed, test) | done |
| 0.3 | Export the settings… | Save dialog, `earendel-impostazioni` v1 | B.4 + native save | Export captured in the page: `earendel-settings` v1, 11 keys under today's names, no allowed commands; fed back to Import: «10 settings imported» (the voice's two keys are one v1 field) Since B.1 (2026-12-04, live on session 2's 1.15.0 host): the file carries Arc's choices that differ from the defaults (today's `ArcHostSettings.json`), never the allowed commands; captured live: `{approval_minutes, approval_mode, max_turns, personality, terminal_level}`. | done (UI); save dialog waits for shell (C) |
| 0.4 | Import the settings… | Open dialog, typed allowlist | B.4 + native open | Imported a today-format file: dark, English, Catppuccin applied, host `settings` changed; notice «3 settings imported.» now shows above the window (fixed) Since B.1: a file's `arc` is read whole as the host reads it and saved through `/arc-settings`; this Mac's allowed commands stay (a file's `rm -rf /` was not added, live). The part that loosens goes to the app's confirmation; without the app it is left and the notice says so («3 settings imported. Arc’s choices in the file that loosen its limits were not applied…», live). Since B.2 (1.19.0) a file's `one_plan_per_round` is written to `/developer-settings` when it differs and counted, as today. | done |
| 0.5 | Reset to defaults… | Confirm; keeps «Always allowed» | B.4 | Confirm dialog, host back to dark/technical/voice off, avatar back to initials (image kept, as today); the language stays, as today (`appLanguage` is not among today's reset keys; the dialog now says so) Since B.1: Arc's choices go back too, and the dialog offers today's second choice as «Also remove the N always-allowed commands» (today a second button). Loosening back to Open / Never goes to the app's confirmation; without it those two stay and the notice says so (live: personality, wait and limits reset on the host, Ask and Only risky kept, `git status` kept). The confirmation was drawn under the Settings window since the kit migration (z 41 under 50), so every confirmation in Settings was invisible: fixed by putting the window on the kit's dialog layer: footer-reset-arc-live.jpg. | done; since B.2 the engine goes back to the tools too |
| 0.6 | Menu entries open their section | native | C | `command("settings", section)` handled; menus are the shell's | waits for shell (C) |
| 1.1 | General › Language | Same as the Mac / Italiano / English; windows on restart | v1 `language` (B.3) | Italiano switches the whole window at once; host `language` saved; after an import the picker follows the host (was stuck on the old choice: fixed, component test) | done; «Same as the Mac» resolved in the page (B.3 open) |
| 1.2 | Restart now | native | C | Offered after a language change via `shell.relaunch` | waits for shell (C) |
| 1.3 | General › Arc's work › Keep the Mac awake | Toggle | C | Shown with «In the Earendel app» Since B.4 (1.21) the switch is the host's `keepMacAwakeWhileArcWorks`; keep-awake asks only once the host's choices are known, also after a reload mid-job. | waits for shell (C) |
| 1.4 | General › Your avatar | Preview; Initials / Image; Name; Initials; Choose… / Remove | v1 `avatar`; rest B.4 | Typed «Grace Hopper»: saved as `EarendelPersonName`, preview GH; picked a PNG: host stored a 256 px PNG data URL, kind switched to Image Since contract 1.12.0 the name is the host's `person.name` (v1 PATCH /settings), no longer a page preference; the archive carries it as `EarendelPersonName`. | done |
| 1.5 | General › Arc's avatar | Earendel circle / Particles | B.4 | Picked Particles and back; the choice is marked. On S2's 1.24.0 (2026-12-04) the choice is the host's: Particles reached `/preferences` as `EarendelArcAvatar: particles`, then back to the circle (arc-avatar-particles-host-1.24-live.jpg) | done, tried live |
| 1.6 | General › Quick Entry | Toggle; recorder ⌃⌥Space with Reset | C | Recorder and Reset built; on/off and the global key go through `shell.setQuickEntry` | waits for shell (C) |
| 1.7 | General › Introduction | Redo… | 6d | Sends `command("onboarding")`; `OnboardingGate` opens 6d's presentation and Settings closes beneath it; the first launch opens it while `onboarding_seen` is false. Tried live (onboarding-first-launch-live.jpg). | done, tried live |
| 2.1 | Appearance › Preview | Live sample | UI | Today's sample (Build log analysis, Driver UART in Rust, Network for digits; the ring-buffer answer, Rust code, Send), drawn with the page's choices | done (UI) |
| 2.2 | Light or dark | System / Light / Dark | v1 `appearance` | Light chosen: page turned light, host `appearance: light` | done |
| 2.3 | Theme gallery | 11 themes, light and dark | B.4 | Nord light applied (`--bg #eceff4`); every card readable | done |
| 2.4 | Accent color | Five accents, AA rule | B.4 | Sage set `--accent` #c7e6f3 → #bfe3cf (dark); readable shade per theme unit-tested | done |
| 2.5 | Interface font | System (SF Pro)… | B.4 | Serif set `--font-sans` to ui-serif, New York…; back to System | done |
| 2.6 | Interface scale | 100 %, ⌘+ ⌘− ⌘0 | B.4 | Measured: a Settings row 31 → 38 px at 125 %, the window stays on screen at 90–175 % (the scale reached only the main window before: fixed, now on body) | done; ⌘+ ⌘− ⌘0 are 6a's keys |
| 2.7 | Chat text, line spacing | 100 %; Compact / Normal / Airy | B.4 | 130 % set `--chat-text-scale 1.3`; Airy set `--chat-line-height 1.8` | done here; 6a's message view must read them |
| 2.8 | Code font and size | SF Mono…, 14 pt | B.4 | Menlo and 18 set `--font-mono` Menlo…, `--code-size 18px` | done here; 6a's code blocks must read them |
| 2.9 | Density | Comfortable / Compact | B.4 | Compact set `data-density=compact`, back to comfortable | done here; 6a reads it |
| 2.10 | Appearance › Chat | Selector position, width, transcript, reasoning open, Tool calls Technical / Product, diffs | v1 `tool_calls`; rest B.4 | Product saved as host `tool_calls: simple`; the others saved as preferences | done here; 6a's views read the preferences |
| 2.11 | Reduce animations | Toggle | B.4 | Switch set `data-reduce-motion` true, then false | done |
| 2.12 | Window layouts | Simple / Develop / Focus cards | B.4 | Picking a card writes the window state and lights it (was stuck on the first card: fixed, component test) | done here; 6a's shell reads `EarendelViewMode` etc. |
| 3.1 | Notifications › macOS | Toggle; Test notification | C | Master toggle works; permission, test and System Settings go through the shell Test notification now uses the shell's `testNotification` (today's postTest: shown, denied, silent, not-delivered, failed, with its sentence), else today's test notice text; Since B.4 (1.21) the switches are the host's (`notifyWhenArcFinishes`, `EarendelNotify.*`); the shell reads them from the host on connect and on `preferences.updated`, so the page no longer sends them (`setNotificationPrefs` dropped, S7 2026-12-04). | done (toggle); rest waits for shell (C) |
| 3.2 | Notifications › By type | Five toggles | B.4 | Every switch flips and back; switches now named by kind (were named by id: fixed) Since B.4 (1.21) kept by the host: «Job not completed» turned off live reached `/preferences`. | done |
| 4.1 | Shortcuts | Search, Restore all, record, ⊗, Esc keeps | B.4 + C | Recorded ⌃⌥R for Redo (real keys); ⌘X refused with «⌘X is already “Cut”» (synthetic event: the browser pane took the real ⌘X); Esc keeps ⇧⌘Z and the window (fixed); ⊗ leaves None; search «paste» and «⌘V» find Paste; Restore all asks, then ⇧⌘Z is back Since B.4 (1.21) the map is the host's `EarendelShortcuts`: ⌃⌥R for Redo recorded live reached the host as `control+option+15` (prefs-shortcut-recorded-live.jpg). | done; global keys and menu accelerators paused while recording (C.2, session 7's bridge; not yet tried in the shell) |
| 5.1 | Chat › Personality | Picker | B.1 | Live on session 2's host (`91042142c`, contract 1.15.0, debug binary copy, no shell key so nothing is held), 2026-12-04: Teaching saved as `didattica`, then «As always» back to `""` (that option showed nothing and could not be picked: the kit's Select refused an empty id, fixed with a test): chat-personality-live.jpg | done |
| 5.2 | Chat › Time zone | Picker | B.1 | Live on session 2's host (`91042142c`, contract 1.15.0, debug binary copy, no shell key so nothing is held), 2026-12-04: Europe/Lisbon saved, «Like the Mac (Europe/Rome)» back to `""` | done |
| 6.1 | Sessions › Archiving | Never / N days, never pinned | B.4, B.6 | Saved; the page archives after N days (unit-tested) Since B.4 (1.21) kept by the host: 30 days set live, a change from outside followed, kept across a restart. | done (UI); host-side archiving B.6 |
| 6.2 | Sessions › Archived | List, empty state | v1 | Archived chat listed; Restore put it back in the sidebar; empty state shown | done |
| 6.3 | Sessions › New projects | Choose… | B.4 + C | Folder picker through the shell Since 1.12.0 the folder is the host's `person.projects_folder`. | waits for shell (C) |
| 7.1 | Models › On the Mac › memory, This Mac | Live | A | Built (`ThisMac.tsx`, `machine.ts`): memory, models' use, free now (never more than the Mac), free disk, engine; the This Mac disclosure (budget, how «Free now» is counted, llama.cpp inside the app); swap warning. Level cards (`LevelCards.tsx`): model, purpose, size, context, state; press one to see only its models; Back to Arc’s model, Download and set up. Tests from DownloadsCheck/SettingsCheck values. Host refuses the chat session (gap A); drawn from a fixture: models-library-levels-fixture.jpg, models-this-mac-fixture.jpg Real engine data, 2026-12-04: the running engine's GET answers (machine, catalog, found, reasoning, downloads) read once and served through the isolated host (no inference, every model POST refused by the test engine). Matched the engine's own numbers: 68.7 GB, 38.8 GB in use, 0.0 free, 47.1 GB disk, llama.cpp b12649, the swap warning (15.8 of 17.2 GB); cards Gemma 4 E4B 8.1 GB · 32K · downloaded, Qwen3.8 27B 256K · to download with Download and set up, Inkling 2 Mini 27.8 GB · 256K · in memory, the hover with quant, size, context, requests and file path: models-levels-real-engine.jpg, models-this-mac-real-engine.jpg | done (real engine data, read-only) |
| 7.2 | Light / Medium / Heavy | Cards | v1 `GET /models` | Three slots with model, levels and state from v1 | done (read); «Download and set up» shown under the real engine's on-request Qwen3.8 27B (models-levels-real-engine.jpg), not pressed: no real download here |
| 7.3 | Model library | Tabs, table, use / download / remove | A | Built (`ModelLibrary.tsx`, `LibraryTable.tsx`, `useModelLibrary.ts`, `library.ts`): catalog choices joined with offers, grouped by level; All / On disk / Downloading / Incompatible, Sort (recommended, name, size), search; RAM, disk, context, quant; Assigned to, Use as (installed now, Arc's own back, other asked then downloaded and used once verified), Incompatible with its reason; In memory / On disk / Not downloaded; cancel with progress, remove (asks, says a level using it and a removal that waits), use for another level, download only; details popover with fit, pairing, badges, parameters, licence, default, rankings link; transfers banner; 2 s follow while downloading; no reply to Use as reads again. 12 component tests + 8 logic tests with every route faked. Host refuses the chat session (gap A); fixture: models-library-details-fixture.jpg, models-library-download-confirm-fixture.jpg Real engine data, 2026-12-04: the running engine's GET answers (machine, catalog, found, reasoning, downloads) read once and served through the isolated host (no inference, every model POST refused by the test engine). 23 models · 3 on disk · 1 in memory as the catalog says; On disk tab with Gemma 4 E4B, Inkling 2 Mini (in memory) and its IQ4_NL file; details popover. Found: the real catalog's newer texts stayed Italian on the English page; fixed (`d196e1542`, test first). Use as Heavy refused by the test engine said in words: models-library-on-disk-real-engine.jpg, models-library-details-real-engine.jpg, models-library-use-refused-live.jpg. No real download, use or removal ran. | done (real engine data; actions only up to the engine's refusal) |
| 7.4 | Find more models, Add model file | HF search, .gguf | A + C | Built (`FindModels.tsx`, `modelSearch.ts`): search Hugging Face (20 repositories, licence badge, «To read» when not Apache/MIT), a repository's files, Download · size with revision and SHA-256 (and the first projector); Your models: the engine's downloads plus files added from the Mac (shell `pickFiles`, .gguf only, kept in `EarendelAddedModels`), measured one at a time (a newer round stops the older), Use for only where it fits, remove (an added file only leaves the list; a downloaded one frees its GB). Tests from SettingsCheck values; no real search, download or measure ran. Fixture: models-find-more-fixture.jpg Real engine data, 2026-12-04: the running engine's GET answers (machine, catalog, found, reasoning, downloads) read once and served through the isolated host (no inference, every model POST refused by the test engine). The real engine lists no found models (`{"models":[]}`); Your models is empty as it should be. No Hugging Face search, download or measure ran (not allowed here). | built; search and measure not tried (no real POST allowed) |
| 7.5–7.8 | Cloud providers, keys, endpoints, budget | Toggle, budget, providers with detail (›) | A | Built (`CloudProviders.tsx`, `KeyProvider.tsx`, `ChatGPTAccount.tsx`): Use cloud models, daily budget (1/5/20 $ or Other with checks), spent bar; cards with the official logos for ChatGPT (sign in, reconnect, manage usage, disconnect asks, 2 s refresh while signing in, the one-time plan notice), OpenAI, Anthropic, xAI (key save/edit/remove asks, Create a key, Refresh asks the provider, offers with prices, suggested saved the first time, saved models off) and the compatible endpoint (address checked); 13 tests. Host refuses the chat session (gap A); drawn from a fixture: cloud-providers-fixture.jpg. No real key entered (credentials are the founder's) Tried live through the isolated host, 2026-12-04, with the test engine keeping the cloud state as the real one answers it (`cloud/mod.rs`: the whole status back on 200): Use cloud models off and on, a 0.50 $ budget of one's own saved (Budget saved. Cloud models: on.). Found: the switch said its state twice; fixed (`520851f9a`, test first): cloud-switch-said-once-live.jpg, cloud-budget-saved-live.jpg. Providers' keys, ChatGPT sign-in and model lists need Giuseppe's credentials: not tried. | done up to the credentials (keys and sign-in are Giuseppe's) |
| 7.9 | Models › Subagents | Parallel, steps, thinking, per-slot thinking | B.1 + A | Live on session 2's host (`91042142c`, contract 1.15.0, debug binary copy, no shell key so nothing is held), 2026-12-04: 2 in parallel saved; Arc Medium «On» saved as `job_thinking {"qwen3.8:27b": "acceso"}`, Automatic back to `{}`. The slot names come from the scripted engine: models-subagents-live.jpg | done |
| 7.10 | Models › Fallback | Use as fallback | A | Built (`FallbackModel.tsx`): the three slots titled with the engine's model names, Fallback model badge, Use as fallback only for models the engine named, the old choice kept when the engine does not answer; 4 tests. Host refuses the chat session (gap A) Real engine data, 2026-12-04: the running engine's GET answers (machine, catalog, found, reasoning, downloads) read once and served through the isolated host (no inference, every model POST refused by the test engine). The real engine names Gemma 4 E4B and Inkling 2 Mini; Arc Medium (Qwen3.8 27B not downloaded) Not available with its button off, as today. Use as fallback saved Inkling 2 Mini through the host to the engine (`cloud/config` with `fallback_model`): models-fallback-real-engine.jpg | done (real engine names; saved through the host) |
| 7.11 | Default reasoning | (6a's Models page) | v1 `reasoning_default` | Medium chosen: host `reasoning_default: medium` | done |
| 8.1 | Projects | Open… (Local projects window) | 6c/6d | Sends `open-page` `projects`; Settings closes so the page is in front, as today's window came to the front (6c's report, 2026-12-04; test first; tried live: the dialog gone after Open…, the page itself registered on 6c's branch) | done (UI); the page is 6c's |
| 9.1 | Workspace › Working folder | Choose… | B.4 + C | Picker through the shell Since B.4 (1.21) the folder is the host's `EarendelWorkFolder`. | waits for shell (C) |
| 9.2 | Workspace › Repository | Roots, Exclude, found list | B.5 | Roots and excludes saved; the list says it is not reachable Since B.4 (1.21) roots and excludes are the host's: «node_modules, dist, .venv» saved live; a file's «a/b» refused whole by the host, with its reason. The found list is built against host-workspace's `GET /workspace/repositories` (`{roots, repositories: [{name, path}], truncated}`, the coordinator 2026-12-04): «N found» as today, the 200 limit said in words, Import… per repository on `POST /projects/import` with the projects' own words, read again when the folders or exclusions change; tried live on host-workspace's `26f4e07af`: a test tree gave «2 found.» (alpha, work/beta; node_modules, hidden and too-deep left out), removing node_modules from Exclude gave «3 found.» at once, Import… on alpha answered «Copy ready. Files copied: 2. Files excluded: 1. Original preserved. Left out: version control history .git» (repositories-found-live.jpg, repository-imported-live.jpg). | done; live on today's host 1.45.5 (2026-12-05, repositories-found-1455-live.txt) |
| 9.3 | Workspace › Terminal | Font with sample; variables | B.4 + C | Variables typed live: PATH, a line without =, a key-like name each refused with its reason (Italian fixed), not saved until all pass; bundled font sample Since B.4 (1.21) the variables are the host's, saved on blur; an 18 KB text refused with the host's reason and kept in the field (prefs-terminal-env-refused-live.jpg); texts up to 16 KB are shown whole. | done; installed fonts wait for shell (C) |
| 10.1–10.4 | Security › Arc's commands | Level, approval, wait, allowed list | B.1 | Built with today's Open confirmation; page says Arc's settings are not reachable Redesigned 2026-12-04 (coordinator, N12.31): the pickers offer only the current level and stricter ones; a wider level is a request (Loosen… menu) that sends the PATCH, and the shell's `confirmChange` shows the host's own description; without the shell the button is off and says so. The page's own Open confirmation is gone (its text is the Open item's detail). 5 tests. Live on session 2's host (`91042142c`, contract 1.15.0, debug binary copy, no shell key so nothing is held), 2026-12-04: the host's Protected and Only risky shown; the terminal picker offers only Protected and Ask; Ask saved; removing `ls` left `["git status"]` on the host. The result of a removal was never shown, so a refusal was silent: fixed, with a test. The 409 hold needs session 7's shell: not tried live: security-commands-live.jpg Changes waiting for the app (S2 `c595aa93c`: «Allow always» on a card, or a request from a page, held with the shell's key; GET lists them under `held`): a «Waiting for your confirmation» group at the top of Commands says each change in the host's words and offers «Confirm in the app» (`confirmChange(change_id)`, then the settings read again); without the app it says where it is confirmed; past ones are not listed. 3 tests. Live: `held: []` on the isolated host (no shell key, so nothing is ever held there); a held change live waits for session 7's shell. | done (tighten live); loosening live waits for the shell |
| 10.5 | Security › Secrets | Toggle | B.1 | Live on session 2's host (`91042142c`, contract 1.15.0, debug binary copy, no shell key so nothing is held), 2026-12-04: off saved `redact_secrets: false`, then on again | done |
| 11.1 | Connections › Services | Connectors page | A | Built (`ConnectorsPage.tsx`, also `#/connectors` for 6d): pending writes with Allow/Decline, services and Mac apps, switch, token, Connect/Connect again, Disconnect (asks), writes without asking, per-tool switches, install official server / desktop connector (plan, asks) / Unity per project (picker, plan, asks), Uninstall (asks), 5 s refresh; 5 behaviour tests. Real host 1.9.0 refuses the chat session (403, gap A); drawn from a fixture: connectors-fixture-*.jpg Live on session 2's host (`c5a460eeb`, identity layer `e17d56558`) from the page's own origin, 2026-12-04: the five services and Blender listed from `GET /earendel/connectors`, switches off; descriptions arrive in Italian (gap D.5): connectors-live.jpg. | done (list live; connecting needs Giuseppe's credentials) |
| 11.2 | Connections › Apps that can use Arc | Approve, revoke | A + bridge `manageClient` | Built (`ConnectedApps.tsx`): list from `GET /earendel/clients` (pending, connected by last use with dates, empty-list help); Allow, Don’t allow and Revoke through the shell's `manageClient`, which asks in its own sheet (the host refuses them from any page); in a browser the rows say «In the Earendel app»; inside the page column (today's layout bug not copied); 8 tests. Host refuses the list to the chat session (gap A); drawn from a fixture: connected-apps-fixture.jpg Live on session 2's host (`c5a460eeb`, identity layer `e17d56558`) from the page's own origin, 2026-12-04: `GET /earendel/clients` empty list with its help text; Allow and Revoke stay native (`manageClient`). | done (list live); approving waits for shell (C) |
| 12.1 | Voice › Dictation | Shortcut, language, max length | B.7 + C | Language and length saved; shortcut in the app Since B.4 (1.21) language and length are the host's: English set live reached `/preferences`. | done (UI); shortcut waits for shell (C) |
| 12.2 | Voice › Reading aloud | Toggle; voice with Listen | v1 `voice`, `POST /voice/speak` | Toggle saved as host `voice.enabled`; voice saved. Listen (VoicePreview.swift): one sentence in the voice's own language, Stop on a second press, the host's reason or «The voice engine is not answering» on the row; 3 tests. Tried live 2026-12-04 on S2's 12:37 binary: 503 with «Read Aloud's voice is not installed in this app.» on the row (voice-listen-live.jpg); a real voice not tried (no Kokoro on the isolated host). | done; a real sample not heard |
| 13.1 | Memory | Same as the sidebar's | 6d | 6d's `MemoryPanel` inside Settings, as today; tried live (memory-panel-in-settings-live.jpg) | done, tried live |
| 13.2 | Backup | Make a backup…, Restore… | C | Through the shell (S7 `6a0c6d358`, `cbc4a2f67`): the shell asks in its own sheets as Swift did; the row says «Latest copy: …» / «No copy yet.» on open and after a copy, «Copying…» / «Restoring…» with both buttons off while the shell works, then the shell's title and detail (a backup) or «The copy was not restored.» / «Restored. Earendel restarts to load it.»; nothing when the person said no; «could not ask» when the shell refuses (another sheet open). The page's own restore question is gone (the shell asks; two questions would be one too many). Unit-tested | done (UI); not tried in S7's shell yet (its dev shell is busy) |
| 14.1 | Diagnostics › Check | Verify… | A, V | Built: profile, Start check, Stop, status line and progress, results per case, the start refusals (memory with the engine's reason), Free memory through the shell's `freeMemory`, Show and Export report through the shell (V.1); sends `X-Earendel-Window` kept per tab; 10 tests, no run (inference); drawn from a fixture: earendel-check-fixture.jpg Live on session 2's host (`c5a460eeb`, identity layer `e17d56558`) from the page's own origin, 2026-12-04: `GET /earendel/verification` idle, profile picker, Start check enabled, Now block ready; no check started (inference): earendel-check-live.jpg. | done (read live; a run needs an engine window); V.2 open, V.3 closed (6a) |
| 14.2 | Runtime diagnostics | Export… | C | Through the shell's `exportDiagnostics` (S7 `c2616fbf2`: `{ok, path} \| null`); says Swift's sheet texts («Diagnostics exported…», «Export failed… The previous file was not replaced.»). Unit-tested | built by S7; not tried in its shell yet |
| 15.1 | Advanced › Project engine | Toggle | B.2 | Through the host's `GET/PATCH /developer-settings` (S2 `b88823a4d`, 1.19.0): the switch shows `engine == plan`, says Swift's «On from the next project request.» / «Off: … Arc works with the tools.», goes back with the host's reason when refused; «not reachable» only on a host without the route. Tried live on S2's 13:49 binary (1.19.0): on wrote `engine: plan` in the host's file with «On from the next project request.», off put `tools` back with Swift's off line (advanced-project-engine-live.jpg) | done, tried live |
| 15.2 | Advanced › Arc's limits | Four limits, native confirm to loosen | B.1 | Live on session 2's host (`91042142c`, contract 1.15.0, debug binary copy, no shell key so nothing is held), 2026-12-04: the host's values shown, 2 retries saved: advanced-arc-limits-live.jpg | done |
| 16.1 | Capabilities page | Tools, state, switches | A | Built (`CapabilitiesPage.tsx`, `#/capabilities` for 6d): groups, place, internet, state or switch, reason, installed models; parser tests. Real host 1.9.0 refuses the chat session (403, gap A) Live on session 2's host (`c5a460eeb`, identity layer `e17d56558`) from the page's own origin, 2026-12-04: `GET /earendel/capabilities` 200 with the chat session (curl, bearer and cookie). | done (route live); 6d mounts the page |
| 16.2 | Composer model and reasoning | 6a draws it | v1 | 6a's | 6a |
| 16.3 | Download chip | Progress, pause | A | Built (`DownloadChip.tsx`, `downloads.ts`): what downloads now, speed, time, how many follow; the full list on click; pause / resume (a 404 drops the button); one notification per newly usable model through the shell, only with Notifications › Background on. Mounted first on the right of 6a's status bar (`frame/StatusBar.tsx`); it reads the status the bar follows (one reading every 3 s, one more after pause or resume) and the bar leaves out the host's «Downloading …» / «Scarico …» line while the chip says it (`repeatsChip`, as `renderDownloads` today). Tried live 2026-12-04 on the isolated host with a scripted engine serving `/earendel/downloads`: chip, list, pause (paused at 51 %), resume, activity line hidden: statusbar-downloads-live.jpg. 7 tests. | done (live) |
| 16.4 | Cloud chip on the status bar | Where the chat's messages go, budget, ChatGPT plan, data leaving the Mac | A | Built (`CloudChip.tsx`, `cloudStatus.ts`, `cloud.ts` reads `active` and `models`): «On the Mac», «Cloud: {model} · Today {spent} of {budget}», «ChatGPT: {model} · Uses your plan», «Data leaving the Mac» above everything; what it means for the data on hover and click; «Manage ChatGPT usage…» for a plan model; first on the right of the status bar. English from `en.lproj`. Tried live 2026-12-04 (scripted gate, no key, no provider call): statusbar-cloud-live.jpg; «Data leaving the Mac» followed the host within one reading. Fixed while trying it: the host puts «Data leaving the Mac for the cloud ·» before its download line, so today's prefix filter let the download line through; now only the cloud notice stays. Its menu (WorkspaceViews.swift `showCloudMenu`, CloudModels.swift `cloudMenuItems`): On the Mac, the headings, each cloud model saying it leaves the Mac, the ChatGPT plan's under its own heading, the current one ticked; it writes through 6a's `choose()`, so a new chat is created with it. Tried live 2026-12-04 on the isolated host: picked Claude Sonnet 5.5 in a new chat, sent, the host created the chat with `cloud/anthropic/claude-sonnet-5-5`; then «On the Mac» from the menu saved `model: null` (statusbar-cloud-menu-live.jpg). Since S2 1.15.4 (`6725a20ce`) a v1 turn with a `cloud/…` model fails before anything leaves the Mac, so the menu offers only the cloud models v1 `GET /models` lists as available (none today) and says «Cloud models cannot be chosen in this chat yet.»; the live try above was on the older host. 13 tests. | done; cloud choices wait for S2's v1 cloud path (B.8 a) |

## Screenshots

New window, 2026-12-04, isolated host (`docs/0.6.0/evidence/settings/`): `appearance-theme-nord-light.jpg`,
`appearance-window-develop.jpg`, `general-your-avatar-image-it.jpg`, `workspace-terminal-variables-it.jpg`,
`sessions-archived.jpg`, `footer-reset-confirm.jpg`, `models-on-the-mac.jpg`, `appearance-preview.jpg`.
Drawn from a fixture because the host refuses the route (gap A), not live: `connectors-fixture-services.jpg`,
`connectors-fixture-apps.jpg`, `connected-apps-fixture.jpg`, `cloud-providers-fixture.jpg`, `earendel-check-fixture.jpg`,
`models-library-levels-fixture.jpg`, `models-this-mac-fixture.jpg`, `models-library-details-fixture.jpg`,
`models-library-download-confirm-fixture.jpg`, `models-find-more-fixture.jpg` (every `/earendel/models/*`,
`/downloads/*`, `/machine` and `/status` call answered in the page; none reached the host). Today's screens are the
coordinator's (`docs/0.6.0/parity/` on `ai/060-parity-reference`); market references still to add.

## Log

- 2026-12-04 — read the brief and the sources, probed every route on an isolated host (all 403 to the chat
  session), wrote this list, sent the gaps.
- 2026-12-04 — built the window and every page (856a38310 and before; hashes after the rebase on 6a), then used each one live against the
  isolated host. Found and fixed: 91 texts in English with the Italian interface (the i18n test now sees
  texts kept in data, `msg()`), the path bar letting the page show above it, notices hidden under the
  window, the Window page never lighting the picked layout (React Compiler kept an argument-less store
  read), notice switches named by id. 98 tests, typecheck clean, one lint warning in 6a's
  `ConversationView.tsx`. Also fixed: the language picker kept the old choice after an import. 100 tests.
- 2026-12-04 — gap A re-measured on s2's host 1.9.0: still 403 (cause in the gaps section). Built the
  Capabilities page and the Connectors page (every action of today's ConnectorsPage.swift, Unity per
  project included); host errors now show the host's own `detail`; a refused page stops polling. 141 tests.
- 2026-12-04 — built Connections › Apps that can use Arc, Models › Cloud providers (gate, budget, ChatGPT
  plan, OpenAI, Anthropic, xAI, compatible endpoint) and Models › Fallback, then Diagnostics › Earendel check
  (gap V). Each drawn from fixtures in the browser pane, since the host refuses the routes. 173 tests,
  typecheck clean, the one lint warning in 6a's `ConversationView.tsx`.
- 2026-12-04 — rebased on 6a's `17a1bd803` (frame, kit, session 7's `bridge.d.ts`). Settings now types the shell
  from the bridge; Arc's settings use the agreed `confirmChange` (409 `needs_confirmation`), connected apps
  `manageClient`, Free memory `freeMemory`. New gaps D.1 (6a) and D.2 (6d), V.3 (6a). 186 tests, lint clean.
- 2026-12-04 — built Models › On the Mac's library (7.1, 7.3, 7.4) and the download chip (16.3): pure logic in
  `units.ts`, `catalogText.ts`, `machine.ts`, `downloads.ts`, `library.ts`, `modelSearch.ts` with today's check
  values, then the components. Found: `hostSend` sent a body with GET (fetch refuses it), fixed with a test;
  two engine badges untranslated today (D.4). Gap D.3 (6a mounts the chip). 224 tests, typecheck and lint clean.
- 2026-12-04 — rebased on 6a's `a7e4a6d2d` (kit `Select wide`, setup lines kept in order). No conflict; 225 tests
  plus the one expected failure (D.1), typecheck and lint clean with zero warnings.
- 2026-12-04 — rebased on 6a's `e8e79bd47` (contract 1.12.0). Gap A closed by session 2 (`e17d56558`): rows
  11.1, 11.2, 14.1, 16.1 used live on its host; engine-forwarded rows pass the host's gate, their data still
  from fixtures. Security: a page only tightens, a wider level is a request the shell confirms (coordinator).
  Notifications through `setNotificationPrefs` and `testNotification`. Person on the host (1.12.0). Settings
  on 6a's kit (Switch, Select, Segmented, Field, Badge, ConfirmDialog, Notice) and `shell()`. Fixed: a read the
  engine cannot answer showed raw JSON. New gaps D.5, D.6. 236 tests plus one expected failure, lint clean.
- 2026-12-04 — rebased on 6a's `2d45eea5a` (contract 1.14.0): the Settings window sits beside 6a's
  `ServiceBanner`. The i18n test reads `msg("…")` as a host text only in sources, not in a test's own
  `msg()` helper. D.2 owner asked of the coordinator, D.6 closed, D.7 recorded. 251 tests plus one expected
  failure, lint and typecheck clean.
- 2026-12-04 — rebased on 6a's `ab1c3cdc8` (contract 1.14.1). The presentation's `look` port, with tests; the
  three entry points wait for 6d's branch. 255 tests plus one expected failure, lint and typecheck clean.
- 2026-12-04 — rebased on 6a's `6cd6ddae1`. D.1 closed: refusals read from `ApiError.body` (the expected
  failure passes); host routes through `api().host()`. V.3 closed: the check page sends 6a's `windowId()`.
  D.3 waits for 6a's status bar. 259 tests, lint and typecheck clean with zero warnings.
- 2026-12-04 — C.2: the recorder pauses the shell's menu keys while it listens (session 7's `recordingShortcut`)
  and stops the key it takes. 263 tests, lint and typecheck clean with zero warnings.
- 2026-12-04 — B.1 on session 2's host (`91042142c`, contract 1.15.0): Chat, Security, Models › Subagents and
  Advanced › Arc's limits read the host and saved every change live. Held changes are read from
  `ApiError.body` (the real 409 carries a sentence in `error.message`, so reading the id from the message would
  have failed). Fixed: the kit's Select could not show or pick an empty id («As always», «Like the Mac»,
  «Automatic», «Auto»); a refused removal of an always-allowed command was silent. 265 tests, lint clean.
- 2026-12-04 — Footer export, import and reset carry Arc's choices through `/arc-settings` (today's
  SettingsArchive): non-defaults out, a file read whole in, allowed commands kept unless removed on reset,
  loosening only through the app. Open pages follow a write made elsewhere. Fixed: every kit confirmation
  opened from Settings was drawn under the window. 274 tests, lint and typecheck clean.
- 2026-12-04 — D.3: the download chip is in 6a's status bar, first on the right. It reads the bar's own status
  (no second reading) and the bar drops the host's download line while the chip shows it. Tried live with a
  scripted engine serving downloads: chip, list, pause, resume (statusbar-downloads-live.jpg). 290 tests,
  lint and typecheck clean with zero warnings.
- 2026-12-04 — Cloud chip (16.4) on the status bar, before the download chip: the chat's cloud model and today's
  budget, the ChatGPT plan, «Data leaving the Mac»; tried live with a scripted gate. The bar's download filter
  now keeps the cloud notice the host puts in front. Found: v1 lists no cloud models and a new chat's choice is
  the composer's own (gap B.8). Also found: a module `cloudChip.ts` beside `CloudChip.tsx` is the same file on
  macOS's case-insensitive disk (the component imported the module); renamed to `cloudStatus.ts`. 301 tests.
- 2026-12-04 — Security › Commands lists the changes the host holds for the app (`held`, S2 `c595aa93c`) with
  «Confirm in the app»; the route answers `held: []` live (no shell key on the isolated host). 304 tests, lint
  and typecheck clean.
- 2026-12-04 — Session 7's `confirmChange` rejects while another confirmation is open, without the host's key or
  for a malformed id: a request from a page, a waiting change and the footer's import or reset now say the app
  could not ask, instead of failing silently. Session 2's 1.15.1 refuses an out-of-range number (400); the
  page's ranges are the host's, so nothing it sends is refused. 305 tests, lint and typecheck clean.
- 2026-12-04 — Shortcuts: `useShortcutTitle(id)` (`settings/useShortcutTitle.ts`) gives the rest of the window a
  command's keys as the person set them (6a's sidebar keycaps, N2.11). The page now saves its map only after the
  shell's `setShortcuts` took it (the shell keeps its own copy in `shortcuts.json`), and says why when the shell
  refuses; before, a refused map was kept in the page and the menus disagreed silently. Added the shell's own
  commands Attach Files… ⌘O, Stop ⌘. and Reload ⌘R, so they can be changed and a conflict with them is named.
  311 tests, lint and typecheck clean.
- 2026-12-04, shortcuts from the shell. The page and 6a's keycaps now take the shell's own map
  (`earendelShell.shortcuts()`, canonical `CmdOrCtrl+Shift+/` form, S7) once per load and again when the
  Shortcuts page opens, so the keys shown are the ones the menus run, even after a change made elsewhere.
  Unknown ids and values the page cannot read are skipped; a cleared shortcut ("") stays cleared.
  317 tests, lint and typecheck clean. Not tried in a real shell yet (S7's kit).
- 2026-12-04 — Rebased on 6a `d3cf7b513` (dropped my Select fix, 6a's `0bbe4d2cc` is the same). Cloud chip's
  menu (16.4): choose the chat's model from the status bar, through 6a's `choose()`; a new chat's draft shows
  on the chip. Tried live: a new chat created with the cloud model picked there, then put back on the Mac.
  Gap B.8 (b), (c) closed; (a) open. 342 tests, lint and typecheck clean.
- 2026-12-04 — After S2 1.15.4 (a `cloud/…` model fails in a v1 chat, on purpose), the cloud chip's menu offers
  only the cloud models v1 `GET /models` lists, none today, and says so. 343 tests, lint and typecheck clean.
- 2026-12-04 — Gap A re-tried on a copy of S2's 12:37 binary (1.15.6): every host route Settings reads answers
  200 with the page's session, from the page's origin and from `tauri://localhost` (arc-settings, status,
  capabilities, clients, cloud, connectors, verification, memory, commands); the engine's machine, catalog
  and found give 502 because the scripted engine does not serve them. A sweep of all 29 Settings pages shows
  «not reachable from this window yet» only where no route exists: Project engine (B.2), the list of
  repositories (B.5). Listen was the third: v1 `POST /voice/speak` (1.14.0) now serves it (row 12.2).
  Owners recorded: V.1 session 7, V.2 session 2 (`70bb5f4d6`, to try with its next binary), V.3 and D.1 6a
  (both closed), D.2 6c. 346 tests, lint and typecheck clean.
- 2026-12-04 — V.2 closed (S2 `70bb5f4d6`): a report restored after a restart is the page's «Last check on this
  Mac», a run the restart cut says so; tried live on S2's 13:17 binary. V.1 built by S7 (`f2f467965`): the page
  uses the app's export texts and says when a run has no report. 349 tests, lint and typecheck clean.
- 2026-12-04 — Rebased on 6a `c6f1244a5` (6d's pages merged). One Italian entry per key (35 duplicates from
  both branches; the check's «interrotta» and «Mostra report» by `|check` context, as the app has them). Capabilities
  and Connectors registered as pages; the presentation's entry points mounted; Settings › Memory shows 6d's panel.
  Tried live on S2's 13:17 binary. New gaps C.3 (shell: home, voice), D.8 (sidebar rows, a host title). 558 tests,
  lint and typecheck clean.
- 2026-12-04 — Rebased on 6a `6e62cdc56`. Diagnostics › Export takes S7's new `{ok, path}` result with Swift's texts;
  Backup says the latest copy (new shell member `latestBackup`, asked of S7) and stays off while copying. 562 tests.
- 2026-12-04 — B.2 wired: Advanced's project engine and the footer's export, import and reset through
  `/developer-settings` (unit-tested; S2's binary with 1.19.0 not out yet). B.4's key list sent to S2
  (shared notes, `6b-preferences-keys.md`). 568 tests.
- 2026-12-04 — Rebased on 6a `a2f4cd50a` (708e5b4f0 merged as e8b63acdb). Backup and Restore on S7's new
  contract (the shell asks; the page says what it does and its outcome); C.3 closed (home and voice from
  `info()`). 578 tests.
- 2026-12-04 — Rebased on 6a `55582fe35` (6d's sidebar rows). Capabilities and Connectors under the app's
  top bar (Back, Esc); the project engine tried live on S2's 1.19.0 binary; the host's connector title in
  English (D.8 closed). 580 tests.
- 2026-12-04 — S7's kit (cbc4a2f67, copied into this session's scratchpad) started with this branch's build:
  the shell started its host with the key and /system answered. Clicking in the shell's window needs a
  computer-use grant that Giuseppe gives at the Mac (he was on Remote Control): backup, restore up to the
  panel, the diagnostics export and V.1 are still not tried in the shell. The kit's shell has the same bundle id
  as S7's dev shell (both `com.formray.earendel.shell.dev`), so a driver addressing it by bundle id could act on
  the wrong window: asked S7 for a kit bundle id of its own. Kit stopped (shell, host, stand-in).
- 2026-12-04 — Models against the real engine's data: its GET answers (machine, catalog, found, reasoning,
  downloads) read once from the running engine and served through the isolated host by a test engine that
  refuses every model POST and keeps the cloud as the real one answers it (whole status back on 200,
  `fallback_model` at the top). Rows 7.1, 7.3, 7.10 now done on real data, 7.5–7.8 up to the credentials.
  Two bugs found and fixed test first: the real catalog's newer texts (Inkling 2 Mini's description, the Q4
  test options, five parameter counts) stayed Italian on the English page (`d196e1542`); the cloud switch said
  its state twice (`520851f9a`). The host needs the engine's `engine-admin-key` to pass a POST on: the
  isolated support folder got a generated test one, as the real engine writes its own.
- 2026-12-04 — 6c found Settings › Projects › Open… left Settings over the Projects page. Settings now closes on
  any `open-page`, as it already did for the presentation; the page router still opens the page.
- 2026-12-04 — The coordinator's rule: the engine writes its catalog in Italian and each client translates it. The
  page's catalog table now says exactly what packaging/en.lproj says (five of my earlier English wordings
  differed) and a test reads both, plus the engine's offers.rs and cloud/prices.rs, so neither table can drift.
  The four «Prova Q4» texts the 0.5.0 engine sends are not in this trunk's en.lproj or offers.rs (only on the
  0.5.0 branches): they left the table, and the test will ask for them when that work reaches this trunk. Found
  on the way: the cloud models' descriptions («Generazione precedente di Opus.») were shown untranslated; they go
  through catalogText now, as in CloudModels.swift.
- 2026-12-04 — Rechecked on 6a's 829cde544 against the real engine's catalog: all 23 models' details opened; every
  text is English except the three Q4 test offers («Prova a 4 bit…», «Prova Q4»), which this trunk's en.lproj
  does not have yet (only the 0.5.0 branches): models-q4-texts-wait-for-050.jpg. They become English when that
  work reaches this trunk; the catalog test then asks for them.
- 2026-12-04 — B.4 wired on session 2's 1.21.x host (copy of its build 1c8496407, protocol 1.21.2, never used in
  place). Tried live: Sessions › Archiving to 30 days reached the host; a PATCH from outside (90) showed on the open
  page through `preferences.updated` (prefs-outside-change-followed-live.jpg); 90 survived a host restart and a
  reload; the terminal's variables saved on blur, and an 18 KB text was refused with the host's own reason and
  kept in the field, the host unchanged (prefs-terminal-env-refused-live.jpg); Reset to defaults sent the
  fifteen travelling first choices and kept the variables; `localStorage` held none of the sixteen keys. On the
  1.19.0 copy `/preferences` is 404 and the pages show the note instead (prefs-host-1.19-not-kept.jpg).
  Keep-awake and the shell's notice switches wait for the host's choices; the shell's shortcut map is taken once
  they are known. Tests use an in-memory host (`hostPrefsInTest.ts`).
- 2026-12-04 — B.4, second pass (review before handover): the page cut texts at 1,000 characters and lists at 50
  although the host keeps 16 KB of variables, 4096-character paths and 200 entries, so a longer saved value showed
  empty; the limits are now at least the host's (test first). Keep-awake now asks when the host's choices arrive
  while Arc already works (a reload mid-job); the download notice waits for them too. On the 1.19.0 copy the note
  crushed the rows' text where it stood in a control slot: it is a chip «Needs a newer host» there, a padded note
  in place of a group's rows (prefs-host-1.19-chip-in-row.jpg). Tried live on 1.21: an import of shortcuts,
  excludes and a notice («4 settings imported.», the variables not sent), an import refused whole for «a/b»
  (prefs-import-refused-whole-live.jpg), a notice switch, the dictation language, the excludes and a recorded
  shortcut, each read back from `/preferences`. 756 tests.
- 2026-12-04 — B.5 prepared: the page's other choices (look, layout, Quick Entry…) follow the host as soon as
  its answer carries them (tests first: an answer with and without the key, the first paint from the copy, a
  choice made before the host answered, a refusal, reset and import). The notice switches are no longer sent to
  the shell (S7: it reads them from the host). The import and reset notes now say «the choices Earendel’s host
  keeps». Live on the 1.21 copy: Nord stays in this window, no PATCH, kept after a reload
  (prefs-theme-kept-here-on-1.21-after-reload.jpg); a notice switch still PATCHes the host. 762 tests.
- 2026-12-04 — B.5, the window's remembered state into `PREFS` (6a and the coordinator; tests first): the chat tabs,
  the side panel's tabs, the terminal height (120–640, 220), the added model files and the ChatGPT plan notice,
  none in the settings file nor reset, as today. The added files and the notice leave their own storage keys for
  prefs.ts, so they follow the host like the rest. Two defaults matched to Swift (S7 checked): terminal shown,
  sidebar 260 (200–420); panel 320 (320–760); sizes are brought into range as today's app clamps them. 779 tests.
- 2026-12-04 — B.5 closed live on session 2's 1.24.0 copy (`7f3232528`): the page took the 41 keys as the host's with
  no code change (keys and defaults compared in the page: none differs). Nord chosen on the page reached the host;
  Carta, compact and a 300 px list sent from outside were followed at once (prefs-look-followed-from-host-1.24-live.jpg);
  Reset sent one PATCH of 43 keys, kept the terminal height, font and variables and Quick Entry, never
  `settingsLastSection`; a reload kept all of it. A browser-only choice made before is replaced by the host's on first
  contact (session 7 seeds today's values).
- 2026-12-04 — 9.2 prepared (coordinator): the found repositories against host-workspace's `GET /workspace/repositories`
  (`{roots, repositories: [{name, path}], truncated}`, today's walk). «N found» / «1 found» / none / «Add a folder…» as
  today, the 200 limit in words, Import… per repository on the projects' `POST /projects/import` (the window's id,
  the copy's counts and what was left out, the projects' refusals), read again when the roots or excludes change.
  Tests first on fixtures; until the route lands the row keeps its note. 791 tests.
- 2026-12-04 — 9.2 tried live on host-workspace's `26f4e07af` (an isolated debug copy, roots in a scratch tree):
  «2 found.» as Swift's walk, the list read again when Exclude changed («3 found.»), Import… made a project copy and
  said its counts. Done; the route reaches the app when the coordinator merges that branch.
- 2026-12-04 — Parity: every «Settings window» row of `docs/0.6.0/parity/today.md` now has its 0.6.0 outcome and
  evidence (new section there). 1.5 Arc's avatar tried live on S2's 1.24.0 (host-kept). The shell rows (C) stay
  untried. Session 7's debug shell copy ran on the isolated host, but driving it needs an access grant that went
  unanswered. Loosening also needs the shell to start the host itself, because a hand-started host has no key.
- 2026-12-04 — The person's defaults (coordinator): Settings › Chat › «System prompt» and «Advanced parameters», today's
  Settings › General System Prompt and Advanced Parameters. The 14 parameters that reach the engine, in today's order,
  with today's labels, descriptions (Italian from Open WebUI's it-IT), Default/Custom, the value Custom starts from and
  the slider ranges and steps, all re-read from Open WebUI v0.11.4 `AdvancedParams.svelte`. Default leaves the key out;
  each change patches the whole `controls` object built from what the host last answered; integers whole, steps rounded;
  stop typed with commas as today. Not kept: today's Show/Hide button (a fold, not a setting; the page is its own
  subsection now). The data and the editor (`settings/chatControls.ts`, `settings/ModelParams.tsx`) take any Controls,
  so the chat's own Controls panel (6a) can use them. Built to the shape proposed to host-workspace (`controls` on
  `/settings`, contract 1.31.0), **not yet agreed and not yet tried on a host with the field**; on today's host the pages
  say the host does not keep them. Tried in the browser through a scratch stand-in that only stores the field
  (chat-advanced-parameters.jpg, chat-system-prompt.jpg): Custom, a slider, two stop sequences and a prompt arrived as
  one object, none undoing another. 289 settings/i18n tests.
- 2026-12-04 — The defaults moved to the shape host-workspace confirmed: `system_prompt` (blank or `null` = none) and
  `params` (S2's `ChatParams`, `{}` = none, replaced whole) on `/settings`, the same pair as a conversation's. Today's
  max_tokens is `num_predict` (≤ 0 = the model's maximum, as today's −1/−2); typical_p is not on today's page and is kept
  when set. Protocol 1.31.0 extended or 1.32.0 (coordinator). Still not tried on a host with the field: host-workspace
  sends the binary once S2 gives it the turn's hook point. 285 settings/i18n tests.
- 2026-12-04 — The person's defaults tried live on host-workspace's 1.33.0 (`c34347d89`, an isolated debug copy, the
  scripted engine logging each chat request): the prompt, temperature 0.3 and top_k 5 typed on the page and max_tokens
  set to Custom reached a new chat's request (`num_predict` 128); the chat's own temperature 0.9 and 111 (set through
  `PATCH /conversations/{id}`, its panel is 6a's) won over them while top_k 5 and the person's prompt stayed; top_k back
  to Default and the prompt emptied on the page left both out of the next new chat; the same again on the merged `0b20f6c54` (chat-defaults-live-1.33.txt,
  chat-defaults-live-1.33.jpg). Done on the page's side; reaches the app when the coordinator merges host-workspace's branch.
- 2026-12-04 — The person's variables (6a's parity row, host proposal 1.34.0): Settings › Chat › «User variables», today's
  Settings › Account › User Variables (Account.svelte v0.11.4). The count and Add; a row per variable (key, value or
  «Empty», Edit); today's Add/Edit window (Key, Value, Delete when editing, Cancel, Done) and today's two key messages
  (lowercase snake case, unique), plus the host's limits said before sending (a value ≤ 20,000, all ≤ 100,000). Saved at
  once as the whole `variables` map (today waited for the Account page's Save); a renamed key keeps its place. Placed in
  Chat beside the system prompt they are used in; the window has no Account section. Built to the proposed shape, not
  yet confirmed by a commit and not tried on a host with the field; tried in the browser through a scratch stand-in
  that only stores the field (user-variables-bad-key.jpg, user-variables-list.jpg; one Esc closes only the small
  window). 291 settings/i18n tests.
- 2026-12-04 — The person's variables tried live on host-workspace's 1.34.0 (`b0eae8b20`, an isolated debug copy, the
  scripted engine logging each chat request): a variable added on the page, used in the person's system prompt, reached
  the engine rendered; edited, the next answer had the new value; deleted, the place was empty; the list survived a
  reload and a bad key was refused in the window (user-variables-live-1.34.txt, user-variables-live-1.34.jpg). Before
  it, the page's limits were changed to the host's count (4273eb359): the whole map as the length of Python's
  `json.dumps` of it, a value in characters (an emoji is one). Done on the page's side.
- 2026-12-04 — The rest of today's Settings › Account › Profile (Account.svelte v0.11.4): Email, Bio, Gender (Prefer not
  to say, Male, Female, Custom with its own text, under the row) and Birth date, under the name in General › Your avatar,
  on host-workspace's 8079343ae (1.34.0: `person.email`, `bio`, `gender`, `birth_date`, left out when empty, one line,
  80/200/80 characters). Each saved when left; `person` is replaced whole, so every save, the name's included, sends it
  as the host last answered it. Shown only on a host with 1.34.0 (`variables` present). Tried live on an isolated copy:
  all four kept by the host and rendered in the person's prompt ({{USER_AGE}} 36), the name changed without losing them
  (profile-live-1.34.txt). Today's email is the sign-in account's; here it is typed, since there is no account.

- 2026-12-04, the Appearance preview (coordinator, from Giuseppe: «I didn't understand what it is»). The «Preview» page is
  gone; `AppearancePreview.tsx` draws one message from Arc with two lines of code, pinned under the breadcrumb on
  Theme and color, Text, Code, Density and Chat, with the caption «Preview: this is how the chat looks with these
  settings». A picture: role img with a label, `inert`, no pointer events, no Send, no sample chats. Search «preview» /
  «anteprima» opens Theme and color. Tests: AppearancePreview.test.tsx (pages, inert, theme/dark/scale, search). Live in
  WebKit and Chromium, light and dark, 100/110/125 %: pinned while the page scrolls, 0 of 60 Tabs inside it
  (evidence/parity-6b/appearance-preview-live.txt).
- 2026-12-05 — 9.2 live on today's host: a copy of the 1.45.5 debug build 6a's preview runs (S2's branch, which now
  carries host-workspace's `GET /workspace/repositories`), isolated, no engine. A root set from outside reached the open
  page («2 found.»); Exclude edited in the page reached the host and the list was read again («3 found.»); Import… on
  alpha made the copy and said its counts, the original kept its .git (repositories-found-1455-live.txt). Job Undo/Redo
  (Changes, today.md) is not on this host: G2 (`/jobs/{id}/review`, claude/060-g2-job-undo) is in no host branch yet.
- 2026-12-05 — Job Undo/Redo live on S2's 06193a2cc (1.46.0, G2 merged), isolated, host-workspace's scripted engine
  (no model). Two jobs from typed requests in one chat; from the answer's «Review or undo…»: one undone and redone,
  both undone through «Earlier jobs…», the redo plan; from Changes: Undo this job…, then «No changes» at once. Every step
  checked on disk (job-undo-146-live.txt). Left: another window's view (job.undone event, not in this build) and 6.5.
- 2026-12-05 — The undo seen by another window, on S2's 963a793f2 (1.47.0, job.undone / job.redone): two windows on one
  chat with Changes open; undo and redo in one, the other's Changes followed each at once with no reload or click
  (job-undo-147-other-window.txt). Only 6.5 (a file changed outside Arc) is still untried live.
- 2026-12-05 — Models › Subagents › How much Arc thinks while it works: «Automatic» now says what it means per model,
  from the engine's own row (`GET /earendel/reasoning`, `job_default`, S2's d595790c4, founder decision: jobs at
  «medium» on Inkling 2 Mini and Qwen3.8): «Automatic (default: medium)» / «Automatico (predefinito: medio)», Gemma 4's
  «(default: off)», plain «Automatic (default)» when the engine sets none or has not answered; level names are the row's
  own, never a fixed string (`settings/jobDefault.ts`, tests in jobDefault.test.tsx; 313 settings/i18n tests). Not yet
  seen live: the table comes only from the bundled engine reading the model files, which S3's trial holds; an isolated
  host on an outside engine answers `{}`.
- 2026-12-05 — Same row, Giuseppe's correction (as 0.5.0's 55cf7e7f2): a recommended level is named, «Medium (recommended)» /
  «Medio (consigliato)», not «Automatic (default: medium)»; off and on stay «Automatic (default: off)» as in the native app.
