# 0.5.0 session 7 — Tauri 2 shell: progress

Branch `claude/pensive-bardeen-6c2eec` (started from session 2's `claude/050-chat-protocol-cb9432`,
0e0384bc1). Brief: build a Tauri 2 shell beside the Swift app that runs setup, starts the host, waits on
`/system`, loads the web chat with the session token and quits cleanly through the contract.
Resume from this file and `git log`.

**2026-12-04, founder:** the shell ships in **0.6.0**, with the web UI built by sessions 6a–6d, and
only when every function of today's app works in it (a complete port, nothing dropped). Its checklist
is [native-app-inventory.md](native-app-inventory.md) (rows `N…`, owner 6a–6d or S7); the bridge with
the UI is one typed module, [shell/bridge.d.ts](../../shell/bridge.d.ts), whose members not yet built
are agreed with the session that uses them. No hurry to notarize for 0.5.0.

## Layout

| Path | What |
|---|---|
| `shell/Cargo.toml` | A cargo workspace of its own (own `Cargo.lock`, own `shell/target`), so `host/Cargo.lock` and the host's `--locked` release build never change because of the shell |
| `shell/core` | `earendel-shell-core`: no Tauri. Loopback HTTP client, session token, `/system` → one state per reason, setup-runner lines, quit sequence. 25 tests (fake loopback host included) |
| `shell/app` | `earendel-shell`: tauri 2.11.5, tauri-plugin-dialog 2.7.1, tauri-plugin-notification 2.3.3 (exact pins). `shell.rs` (sequence), `bridge.rs` (commands), `menu.rs`, `platform/` (`Platform` trait; `macos.rs` only) |
| `shell/app/ui` | The shell's own pages: start-up screen (`index.html`, `start.js`) and the placeholder chat (`placeholder.*`) |
| `shell/bridge.d.ts` | The typed bridge the web chat may use (`window.earendelShell`, `earendel:*` events) |
| `shell/build-app.sh` | Release: Tauri binary + the Swift build's own `Contents/Resources` → `<dist>/Earendel.app`, signed |
| `shell/dev-app.sh` | Development: the debug binary in a small `.app` (`com.formray.earendel.shell.dev`), no Resources |

## How it works

- Start: `earendel-setup setup-runner Resources/mac-setup.sh` with the Swift window's environment
  (`EARENDEL_WINDOW=1`, `EARENDEL_APP_VERSION`, bundled Python on PATH, `EARENDEL_ROOT`). Setup starts the
  engine and the host (detached, `EARENDEL_HOST_FOLLOW=Earendel`); the shell never starts a second host.
  Its `EARENDEL_SETUP` lines drive the start-up screen (step, detail, download bar); a `phase: error`
  line or a non-zero exit shows the reason with Retry.
- Readiness: every second the token is read again from `<support>/chat/session-token` and
  `GET /earendel/chat/v1/system` is asked with `Authorization: Bearer`. States: host down, host not
  answering, no token yet, token refused (re-read), no chat protocol (older host), waiting with each
  reason the host names (`engine_unreachable`, `no_chat_model`, `setup_running`, unknown names kept),
  ready. Host-side states are waited 20 s after setup, then "not ready" with Retry; named reasons are
  waited without limit, with "Open the chat anyway".
- Chat (contract 1.1.0 §2.1, S2's f209ac58f): `GET /earendel/chat/` must answer 200, then
  `POST /earendel/chat/v1/session/ticket` with the bearer header gives a one-time ticket (60 s) whose
  `path` (`/earendel/chat/v1/session/open?ticket=…`) the web view opens; the host sets the cookie and
  redirects `303` to the page. From then on page, API, previews, media and downloads share one origin.
  A host that answers the page but makes no ticket (before 1.1.0 its catch-all proxy answered every
  path with Open WebUI's page) or serves no page gets the placeholder (tauri://localhost), labelled as
  such, with the reason in Details. Tests: `shell/core/tests/fake_host.rs` (five cases).
- Token: never in a URL; the shell uses it only for the ticket. An init script defines
  `window.earendelShell` only on the host's origin and tauri://localhost (optional extras for the page).
- Bridge permissions: `capabilities/local.json` (shell pages: everything) and a capability made at
  start-up for the host's origins on the port it listens on (the contract's origins follow the port):
  the bridge and window dragging only, never Retry or Quit. Tauri 2.11 refuses custom commands from a
  remote origin unless the app manifest declares them (`build.rs`).
- Window (founder, 2026-12-04: market standard, as Claude, ChatGPT or Codex desktop): no system title
  bar (`TitleBarStyle::Overlay`, hidden title), traffic lights inset and centred in a 52-point bar that
  the pages draw and drag by (`data-tauri-drag-region`); the window is created hidden on the start-up
  page's colour for the system appearance and shown when the first page has loaded (no white flash);
  frame kept between runs; standard Mac menus (Window menu with Bring All to Front registered as the
  app's windows menu, Help menu with the system's search field).
- Typing: `WebAutomaticDashSubstitutionEnabled` and `...QuoteSubstitutionEnabled` registered false
  before the first web view, as the Swift app's `ChatTyping.swift` (unit test; `--` stayed `--` live).
- Links: any navigation off the host's origin and any `window.open`/`target=_blank` open in the default
  browser (only http, https, mailto); the web view never leaves the chat.
- Drag-and-drop: Tauri's native handler is off, so the page gets HTML5 `File` objects (same code as in a
  browser). Downloads go to `~/Downloads` (unique names), `earendel:download` tells the page.
- Menus: the Swift app's shortcuts (⌘N, ⌘. stop, ⌘W close tab, ⌘, settings, ⌘F, ⌃⌘S, ⌥⌘B, ⌃⌘T,
  ⌘= ⌘- ⌘0, ⌘R, ⌘?); chat commands reach the page through `window.earendel.command(id)` (session 6's
  API) or, without it, as `earendel:menu` events; Edit and Window items are the system's.
- Window frame kept in `<support>/shell/window.json` (the shell's only file besides `last-quit.txt`).
- Quit: menu Quit (custom item), the red button, Dock → Quit and logout all go through one sequence.
  tao 0.35's app delegate has no `applicationShouldTerminate:`, so the system's `terminate:` would end the
  app at once; `platform/macos.rs` adds that method to tao's delegate class (answers Cancel, runs the
  sequence, then lets the next terminate through). Sequence: `GET /jobs?running=true`; if any, a sheet
  «Arc is still working.» (Quit and Stop the Work / Cancel); `POST /conversations/{id}/stop` for each
  conversation; wait up to 10 s until none runs; SIGTERM to setup if it still runs; SIGTERM to the host
  named by `<support>/task-loop.pid` only if its executable is this bundle's `Resources/earendel-host`,
  wait up to 15 s. The engine and the resident monitor follow the app (`app_watch`) and end by themselves.
  The report is written to `<support>/shell/last-quit.txt`.

## Agreement with session 6 (web chat) and session 2 (host)

1. The host serves the built chat at `/earendel/chat/` and the session comes from the ticket (S2's
   contract 1.1.0, which settles S6's cookie proposal); the shell loads the ticket's address and handles
   no other token. No marker in the page is needed any more: a host older than 1.1.0 makes no ticket.
2. Menu commands: `window.earendel.command(id)` (S6), ids in `shell/bridge.d.ts` (`stop` added, ⌘.).
3. The page draws the 52-point title bar (`data-tauri-drag-region`, first 92 points free).
4. Smart dashes and quotes off (S6's inventory 2.2); `window.open`/`target=_blank` to the browser.
5. File panel not needed by the UI (`<input type=file>` works); the bridge keeps `pickFiles` for ⌘O.
6. Quit needs nothing from the UI.

## Verified (2026-12-04, M2 Max)

Development bundle (`shell/dev-app.sh`) against an isolated host (session 2's release host,
`EARENDEL_TEST_TASK_LOOP_PORT=47417`, support/HOME in this session's scratchpad) and a fake host
(Python, port 47418, one fake running job). Screenshots in [evidence/tauri-shell/](evidence/tauri-shell/):
- `dev-readiness-engine-unreachable.jpg`, `dev-readiness-no-chat-model.jpg`: the reason the host named,
  then the switch to the chat by itself when the host became ready.
- `dev-readiness-host-down.jpg`: nothing on the port, "not ready" after 20 s; Retry with the host up
  then opened the chat.
- `dev-placeholder-menus.jpg`: the placeholder with the isolated host's `/system` (protocol 1.0.2) and a
  conversation created through the API; View → Reload, File → New Session and View → Show or Hide
  Sessions reached the page.
- `dev-placeholder-bridge.jpg`: notification sent; the link to tauri.app left the web view unchanged
  (opened outside).
- `dev-quit-confirm-sheet.jpg`: Quit with a running job asks; Cancel kept the app; Quit and Stop the Work
  sent `POST /conversations/c1/stop` (202), waited for `/jobs` to be empty, exited.
- Quit through the system's quit event (`osascript … to quit`, as Dock → Quit): cancelled by the hook
  (-128), the sequence ran, the app exited in about 1 s.
- The native open panel opens as a sheet; Cancel returns `[]` to the page.

Second round (contract 1.1.0, market-standard window), dev bundle against a fake 1.1.0 host (page,
ticket, open with cookie and 303, cookie only under the chat's host names; `scratchpad/fake_chat_host.py`):
- `dev-chat-through-ticket-commands.jpg`: the ticket's address opened the page on the host's origin;
  `GET /system` and an `<img>` worked with the cookie alone; File → Stop and File → New Session reached
  `window.earendel.command` (taken before the traffic lights were moved 4 points down to the bar's centre).
- `dev-startup-integrated-titlebar.jpg`: start-up screen with the integrated title bar.
- `dev-placeholder-older-host-titlebar.jpg`: the isolated host from before 1.1.0 answers
  `/earendel/chat/` with 200 but makes no ticket: the placeholder, as it should.
- Typing: `--h` stayed `--h` in the page; quotes not seen (background typing into a covered web view is
  not reliable here): partial, the unit test covers the registration.

Third round (bridge members, e597b8440; dev bundle against the fake 1.1.0 host, test page with one
button per member):
- `dev-menu-commands-zoom.jpg`: View › Panel: Files, View › Appearance › Dark, Earendel › Appearance,
  View › Zoom In and File › New Session reached the page with their argument (`panel files`,
  `appearance dark`, `settings appearance`, `earendel:zoom 125`, `new-chat`); `fonts` listed 18
  fixed-pitch families, Nerd Fonts first; `setShortcuts` stored a map and refused a key used twice.
- `dev-bridge-members.jpg`: after a restart the refusal reads `{"id":"closeTab","other":"newSession",
  "reason":"taken"}` and the stored zoom came back; `keepAwake(true)` held a `caffeinate -i -w <shell
  pid>` assertion (`pmset -g assertions`), `keepAwake(false)` ended it; `openPath` opened the PNG in
  Preview (`lsof`), a missing path was refused with its message; `quickLook` showed the Quick Look panel
  (its window on screen); `pickFiles` with start, title and a `.gguf` filter opened in that folder with
  only the model selectable (`dev-pick-gguf-filter.jpg`) and returned its absolute path; `saveFile`
  showed the panel with title and default name, Cancel returned null; `relaunch` ended the app through
  the quit sequence and a new process loaded the chat again through the ticket.
- Not tried live: the write of `saveFile` (background control refuses to press Save; the write is one
  `std::fs::write`), the shortcuts with the Italian layout (N1.26).

Fourth round (setup page; a test page stands in for 6d's `#/setup`, a stand-in script for setup-runner
through the development-only `EARENDEL_SHELL_SETUP_CMD`, chat build named by `EARENDEL_SHELL_SETUP_UI`):
- the window opened on `earendel://localhost/earendel/chat/index.html#/setup`; the build's absolute asset
  path loaded; `earendelShell` and `info()` worked from that origin;
- every stdout line reached `window.earendel.setup` in order, also those sent before the page's receiver
  existed (the init script's queue); stderr went to the log only; View › Reload replayed the run;
- no host: `:exit 0`, `host-down`, then after 20 s `gave-up` with its reason (`dev-setup-page-gave-up.jpg`);
  Try again (`retrySetup`) with a host up: a new run, then the chat through the ticket; exit 3: `:exit 3`
  and the shell stopped (`dev-setup-page-exit-3.jpg`).
- a host answering «no chat model» (`/system` ready false, reasons `no_chat_model`): the chat opened
  through the ticket at once, as the Swift app does once the chat answers (`dev-setup-no-model-opens-chat.jpg`);
- File › New Session on the setup page did not reach it (the test page logs any command; none came,
  `dev-setup-page-command-dropped.jpg`); when the host came up the chat opened by itself within the
  grace and received no stale command; on the chat the same item arrived as `new-chat`;
- the replay keeps the steps and the end and drops heartbeats (core test only); an `EARENDEL_DOCKER_CHATS`
  line from the stand-in setup did not reach the page (`dev-setup-page-docker-line-withheld.jpg`; the shell
  keeps it for N11.7, whose offer is not built); `retrySetup` from the chat page was refused with «retrySetup
  is for the setup page» (`dev-retry-setup-refused-from-chat.jpg`).
- Not seen: the `ready` line on the page (the window leaves at once), 6d's real screen (its build is not
  in a bundle yet), setup killed by a signal and a failing spawn (core table test only).

Fifth round (notifications, N10; dev bundle `com.formray.earendel.shell.dev`, stand-in host with a v1 app
stream and an emit hook):
- after the chat opened the shell read `/settings` and opened `GET /earendel/chat/v1/stream`;
  `setNotificationPrefs` stored `<support>/shell/notifications.json`; `notificationPermission` answered
  «granted» (this dev bundle was already allowed: the not-determined and denied paths are not tried);
- a `job.finished` (delivered) and a command `approval.requested` from the stream posted three notices:
  «Project delivered», the command card, «waiting for an approval» with the conversation's title;
- `testNotification` answered `shown` with the Swift sentence: the notice was in the Notification Centre
  1.5 s later (`dev-test-notification-shown.jpg`);
- Not tried: clicking a banner (N10.2: needs full-screen control, Giuseppe was on Remote Control), the
  silent / not-delivered verdicts, the Italian texts on screen (core tests only), «Reply ready» and connector
  writes (their v1 source is asked of session 2).

Sixth round, the services behind the open chat (N3.6, 2026-12-04, dev bundle on port 47421 with stand-ins:
a fake host, a fake engine on 47431 and a setup stand-in that starts whichever of them is down, or fails with
a reason when told to). Core `services.rs` ports `ServiceWatch`, `EngineWatch`, `ServiceRecovery` and their
helpers with ArcActivityCheck's cases (8 tests); `quit::needs_question` and `quit::question` port
`quitNeedsQuestion` and the Swift words. The app polls every 5 s `GET /earendel/chat/v1/system` (the chat is
in the host now; Swift's `/earendel/task-loop` checked Open WebUI) and the engine's `/api/version`.
- the host killed: after three refused polls «Restarting Earendel's services…», setup ran again, the host came
  back, the banner went and the chat page loaded again through a fresh ticket;
- setup failing: the banner said «Earendel's services could not be restarted: Port 47421 is used by another
  process. Earendel tries again by itself in a moment.» with Try again (`dev-services-restart-failed-banner.jpg`);
  after the third failure «Press Try again, or quit and reopen Earendel.», no fourth restart; Try again, with
  setup working again, restarted and hid the banner;
- the engine killed: «The model engine stopped. Restarting it…», `setup --engine` ran, the banner went and the
  page was not reloaded;
- the host paused (SIGSTOP): «Earendel's service is not answering: it may only be busy…» with Reload the chat,
  nothing restarted (`dev-services-host-silent-banner.jpg`); resumed: hidden, the page not reloaded (two page
  loads before and after).
- Bug found and fixed: Settings › Restart now asked «Arc is still working» like a quit (Swift does not ask on
  a relaunch); the question was in English only and with other words than Swift's. Now core decides and the
  words are Swift's in both languages (not tried live: the stand-in never has running jobs).
- Review found, reproduced live and fixed: after a quit question answered Cancel, both watchers (services and
  notifications) had ended, because they stopped on the flag set before the question; a host killed then was
  never restarted. Now they stop only when the quit goes ahead (`leaving`). Tried again: question open 10 s,
  Cancel, host killed → restarted, and a job event → notice posted.
- Also from review: «Open the chat anyway» now starts both watchers (they started only on the normal path);
  a reload after a restart follows the same rule as opening (override, placeholder for a host without a page)
  and counts only a host that does not answer as a failed load (core `Page::Down`, with a test); a host whose
  stream numbers went back (data restored) is followed from its own number (tried: the stand-in restarts at 0,
  the next event was posted).
- In Italian (`FAKE_LANG=it`): the banner «Riavvio i servizi di Earendel…»; the quit sheet «Arc sta ancora
  lavorando.» / «Esci e ferma il lavoro» / «Annulla» (`dev-quit-question-swift-words-it.jpg`, English in
  `…-en.jpg`); Restart now with a job running asked nothing, stopped the job and started the app again.
- `/system` on a real host (the isolated one on 47417): 200 in about 4 ms; it checks the engine in at most 1 s
  and never answers 503, so the «chat down» state of Swift cannot arise in 0.6.0 (a dead chat is a dead host).
  `chat_probe_step` and the restore's `hold`/`release` are ported and tested but not used yet.
- Not tried: the real setup (`mac-setup.sh --engine`), session 6a's banner (the stand-in page draws its own),
  a page load that fails inside WKWebView (Tauri reports no failed loads: only a host that does not answer
  when the ticket is asked counts as a failed load).

Seventh round, the page asked before quitting (N6.11, `beforeQuit`, same stand-ins): with no `beforeQuit` and a
job running the shell's own sheet came as before; with the page's handler its own question («Save changes to
notes.md? Arc is still working…») came instead and the shell asked nothing (`dev-before-quit-page-question.jpg`);
its Cancel, pressed after 5 s, kept the app (the 2 s limit is only for the page to start asking); «Don't save»
quit with no second question, the job stopped (200). Core `quit::quit_step` decides (tested); not on Restart now.

Eighth round, the window (N1.28, N1.29): a title-bar double-click is taken by the shell's init script before
Tauri's maximize and done as System Settings says (this Mac reads «Maximize»: zoomed to 0,39 2056×1290 and
back, the shell's log shows its handler; Minimize and None in core tests only). A saved frame on no screen
(3000, 2000) opened at (410, 429) on the main screen, fitted by core `window::fit` (Swift's frame checks).

Ninth round, shortcut recording (gap C.2 from 6b): bridge `recordingShortcut(on)` counts recorders (core
`shortcuts::Recorders`, tested) and rebuilds the menus without keys while any listens. Tried live with the
stand-in page: before the change a recorder that calls `preventDefault` already got ⌘1 and ⌘A and the menu
did not fire (WebKit offers the page a ⌘-key first), while without recording ⌘1 opened its menu item. With
the change, a recorder that does not stop the keys heard ⌘1 and ⌘A and no menu item ran; after Esc ⌘1 opened
the menu again; a reload while recording brought the keys back (log «the page left while recording»). The
key that ends a recording must still be stopped by the page: its `recordingShortcut(false)` arrives before
WebKit's fallback to the menu (seen once: ⌘1 recorded and also ran). Not tried: ⌘Q, ⌘H, ⌥⌘H and ⌃⌘F
(a background test cannot send them); ⌥⌘H and ⌃⌘F are system menu items whose keys stay while recording.

Tenth round, the host started by the shell with its key (N12.31, S2's chat protocol 1.15.0, §4.6): setup runs
with `EARENDEL_SHELL_STARTS_HOST=1` (engine and models only); the shell starts `earendel-host` as
`ensure_task_loop` did (same environment, `task-loop.log`, `task-loop.pid`, a session of its own) plus 32
random bytes on a close-on-exec pipe moved to fd 3 (`EARENDEL_SHELL_KEY_FD=3`); core `host` decides what to do
with what listens (tested): nothing → start; this app's host from an earlier launch (another key) → replaced;
this run's host → kept on Try again, replaced on a services restart; anything else → refused, never opened.
The restart waits up to 60 s for the new host to listen before the chat reloads. `confirmChange(id)` reads the
held change with the key (core `http` now sends extra headers; never an `Origin`), shows the host's title and
text in a sheet, and confirms on Allow. Tried live on S2's debug host (c0e42391…), isolated: port 47421, HOME
and support under the scratchpad, the fake engine; `~/Library/Application Support/Earendel/arc-settings.json`
was never written. Results: tighten 200; loosen 409 → sheet (`dev-confirm-change-sheet.jpg`); Cancel → false,
level still «ask»; Allow → true, level «open»; the same id → false with no sheet; a page fetch with a forged
`X-Earendel-Shell-Confirm` → 403; `confirmChange("../x")` rejected; host killed → setup again → new host with
the same key confirmed «make test»; a leftover host of an earlier launch replaced; Quit stopped the host; a
stand-in host got exactly 32 bytes on fd 3 and its exit 78 reached the setup page with its reason
(`dev-host-key-exit-78.jpg`); a Python server holding the port was named and left running. Not tried: the
real `mac-setup.sh` in shell mode and the bundle (integration window).

Follow-ups after review: Cancel is now the sheet's first button (rfd `OkCancelCustom(cancel, allow)`) so
Allow carries neither Return nor Esc; macOS reports `AXCancelButton` = Cancel and no default button. Re-tried
live: Cancel → false and the level stayed «ask» (the same id still pending), then Allow → true and «open».
Return and Esc themselves were not pressed (a background test cannot send keys to a sheet): check them in the
integration window. The host now gets what `mac-setup.sh` exported before it (read live from its process:
`PATH` with the system folders first, `PYTHONDONTWRITEBYTECODE=1`, `EARENDEL_NUM_CTX=262144`,
`EARENDEL_MODEL_SLOTS` from the Mac's memory, `EARENDEL_MODEL_ENGINE=embedded` when the engine is bundled and model-engine.json does
not name Ollama (core test only: the isolated run has no engine), `EARENDEL_ROOT`, `EARENDEL_APP_VERSION`; core test `the_host_gets_what_mac_setup_gave_it`); the
first start waits for the host to listen as the restart does; one lock keeps two starts from racing. Since then
(S2: `/system`'s `protocol`, major and minor as numbers): before opening the chat on a host it started, the
shell checks the protocol is 1.15 or later (core `host::key_protocol`, tested); an older host (b17's) would
refuse every confirmation, so the setup page stops with the reason instead. Tried live: a stand-in host
serving protocol 1.1.0 → «The Earendel service speaks chat protocol 1.1.0; this app needs 1.15 or later…»
and no chat; S2's host at 1.15.2 → the chat opened. The three `EARENDEL_OPENWEBUI_*` variables stay (S2:
the host still uses them for the desktop connectors' Python packages, dictation and voice availability,
session search and table uploads).

Eleventh round, connected apps (N12.25, S2's host 901e0a199/4c90867d…, isolated as before): core `clients`
(tested: oldest request first and once, the Swift prompt texts in both languages with the pairing code and
the same-name warning, only approve/revoke and plain ids). With the key the shell lists the clients itself;
every 5 s after the chat opens it asks for the oldest new request (the Swift app's `ClientApprovals`).
Tried live: a request from `curl` got the sheet with its code (`dev-client-approval-sheet.jpg`); «Don't
Allow» removed it (`clients/self` → unknown); «Allow» approved the next two in age order, the second with
the warning that a «Cursor» is already connected (`clients/self` → approved). From the page:
`GET /earendel/clients` 200; its own `POST clients/approve` 403 `origin`; `manageClient("approve", "../x")`
rejected; `manageClient("revoke", id, "Totally Safe")` showed the host's «Cursor» (the page's name only in
the log), Cancel → false, Revoke → true and the client gone from the list. In both sheets the button that
does not act is first: here it showed as the blue default (Return). With «Cancel» as its title NSAlert
draws it on the left and reports no default button (the confirmChange sheet), so Return acts on neither.

Twelfth round, the Swift app's onboarding answers (agreed with S2; fields `name`, `call_name`, `about`,
`projects_folder`): once per Mac, when the chat first opens, the shell reads `EarendelPersonName`,
`EarendelCallName`, `EarendelAbout`, `EarendelProjectsFolder` and `EarendelOnboardingMemory` from the Swift
app's domain (`com.formray.earendel`, `persistentDomainForName:`), sends one `PATCH /settings {person}` with
only the fields the host lacks (core `migrate`, tested), writes `<support>/chat/onboarding-memory.json`
when it is not there, and only then `<support>/shell/defaults-migrated`; the Swift keys stay. Tried live
on the isolated host with a test domain (`EARENDEL_SHELL_SWIFT_DOMAIN=com.formray.earendel.s7test`): the
host's empty person got all four fields and the four memory ids were written; with the marker removed and
another name in the test domain, the host kept «Test Person» and the memory file was kept. Not tried: the
real Swift domain (it is Giuseppe's; it is read in the integration window).

Thirteenth round, the check page's report (gap V.1 from 6b, N13.1): `openVerificationReport(runId)` opens
`~/Library/Application Support/Earendel/Verification/<run>/LEGGIMI.txt` (false when the run has no report);
`exportVerification(runId)` shows the save panel («Earendel-verifica-<8>.zip», the Swift panel's line) and
runs `earendel-host verification export --run-id … --destination …` with the scripts folder, as the Swift
app did; `null` on cancel, `{ok, path}` from the host's exit code. Both refuse an id that is not 32 lowercase
hex digits before touching the disk or the host (core `verification`, tested). The host's export was tried
from the command line on a minimal run (exit 0, archive with 8 entries). From the shell: the missing run (false) and the bad id (refused) tried live; Show report and the panel not yet.

Fourteenth round, Settings › Diagnostics › Export (N12.28): `exportDiagnostics()` shows the save panel
(«Earendel-runtime-<UTC time>.zip», the Swift panel's line) and runs `earendel-host diagnostics export
--destination …`; same answer as V.1 (`null` on cancel, `{ok, path}`), one helper for both. Name and
arguments in core `diagnostics` (tested, leap day included). The host's export tried from the command line
on the isolated home: exit 0, 5 files (events, requests, summary, CSV, LEGGIMI). From the shell: not tried
live yet, for the same reason as V.1.

Fifteenth round, backup and restore (N12.27, N13.4), as the Swift app: `backup()` asks in a sheet (what is
copied; what is not, read from `earendel-setup backup left-out`; the latest copy), runs `backup native` and
gives the page the result's title and detail in the app's language. `restoreBackup()` is native from the
panel to the end, because setup stops the host and the chat under the page: the panel opens in the copies'
folder, a 0.3.0 `.tar.gpg` is explained, the question says when Arc is working, the services are held while
setup runs, a copy from another Mac asks for its key and runs again, a failure brings the services back
(`services: stopped`), a restored copy relaunches the app. Setup's Italian lines are shown in English
through the Swift app's table (the port line, the damaged copy). Core `backup` (four tests).
`latestBackup()` for the page's «Latest copy» (6b), and `info()` now gives `home` and `voice` (gap C.3:
the presentation shows paths as `~/…` and its voice step only with `Resources/voice/voice.json`).
Live (dev shell launched with `open -g`, isolated home, S2's host, `earendel-setup` built from this
branch): `info()` gave `home` and `voice: false`; `openVerificationReport` of a missing run gave false and
`"../x"` was refused («not a run id»), both run by the test page at load. From the command line on the
isolated home: `backup left-out` gave the six lines, `backup native` made the archive and the key. Not
tried yet: the sheets of `backup()` / `restoreBackup()`, Show report, the two export panels (clicks were
refused while a password field had the keyboard).

Found while testing: the host stops itself under the shell («Earendel is no longer running») because
macOS `pgrep` leaves out its own ancestors and the shell is the host's parent (LEARNINGS 2026-12-04; sent
to S2 with the one-flag fix `pgrep -a`). Fixed by S2 in 232294af5 and verified here: with no other process
named Earendel the shell's host was still up after 45 s. The release needs a host with that commit.

Sixteenth round, the Swift app's preferences into the host (S2's `/earendel/chat/v1/preferences`,
protocol 1.21.0, 6b's 16 keys under today's UserDefaults names), 5765367c2: on the first launch the shell
reads the Swift domain natively and sends what today's app shows for each key (an archive period it does
not offer is «never», a language it does not offer is «auto», a relative repository root is left out,
a stored shortcut it cannot read is «none» (`""`), a shortcuts map with a value that is not a string is
every default, and readable shortcuts go in the form the app writes, which the host takes), only for the
keys the Swift app saved.
Everything but `EarendelTerminalEnv` goes in one PATCH; the terminal variables follow in a PATCH of their
own without the lines `WorkspaceSettings.parse` skips (no `=`, a bad or reserved name, a variable that runs
code, a secret's name), because the host refuses a whole PATCH for one bad value. It runs once (marker
`<support>/shell/preferences-migrated`) and never over a choice made in 0.6.0 (the host no longer at its
defaults: only the 16 keys are compared, so a key the host adds later does not stop it); when the
first PATCH went and the second did not, a later launch sends the variables alone. Core `preferences`
(five tests, failing first). Found while trying it live: the native reader of
the Swift domain kept only strings and dictionaries, so switches, numbers and lists were lost (3 keys of
16 arrived); now every property-list value of a JSON kind is read (test on an in-memory plist, failing
first). Live (dev shell, isolated home, S2's 1.21 host, a test domain with all 16 keys, a 45-day archive,
language `fr`, a relative root, an unreadable shortcut and a terminal text with a token line, a no-`=` line
and a good one): `/preferences` came out equal to what today's app shows (15 keys + the variables without
the two skipped lines); a relaunch said «already carried over»; without the marker, a host already changed
was kept.

Seventeenth round, the shell follows `/preferences` (the last point of the coordinator's task: the shell
acts on three of the 16 keys). The switches of Arc's notifications and the menus' shortcuts are read
from the host when the app stream connects and on every `preferences.updated` (its data is the whole
`Preferences`); `setShortcuts` also writes `EarendelShortcuts` to the host in the Swift app's form, so the
host is the one store and `shell/shortcuts.json` is the copy the menus start from. Core `shortcuts`:
`from_stored` / `to_stored` between Swift's stored keys (Carbon key codes) and accelerators, `from_host`
(only the menus' ids; a key two ids share, which the Swift app allowed with a warning, keeps the second
id's default instead of losing the map), `to_host`; function keys limited to F1-F20 as on a Mac (an F21
would be lost in the host's echo). Core `notices::Prefs::from_preferences`. Tests failing first. The host's map always wins over `shortcuts.json` (no released Mac has one; a sync
of a local file to an empty host was tried and dropped: at the first connection the migration has not
finished, so it could not tell an empty host from one not yet migrated). `keepMacAwakeWhileArcWorks` stays with the
page (`keepAwake`), which knows when Arc works. Live (1.21 host): the migration's PATCH reached the menus
(`shortcuts.json` = newSession ⌘⇧N, find and quit none) through the event; a PATCH from another client
(⌃⌘N, a key equal to toggleWrap's default, a switch) reached `shortcuts.json` and `notifications.json` within
2 s. Seen: 6b's dist 66d38288f keeps the switches in its own store and pushes them at load, which
overrode the migrated ones until the next change; fine once the page keeps them in `/preferences`
(told 6b). A test page calling `setShortcuts({newSession: ⌘⇧K, nextTab: ⌘⌥→})` at load: the host kept
`shift+command+40` and `option+command+124`, and its echo left `shortcuts.json` as set. Every id of the
Swift app's `AppShortcut.all` is among the shell's. Not checked: the key equivalents drawn in the menus
(reading them needs a click); on an Italian - Pro layout, that a migrated symbol key (`command+33`, US
`[`) answers on the same physical key as in the Swift app (the table names US characters): for the
integration window.

Eighteenth round, the second batch read (not sent): 6b's table (shared notes s6b-userdefaults-keys.md,
the rows «→ add» and EarendelTerminalHeight; settingsLastSection stays local, EarendelOnboardingMemory went
with the onboarding answers). Core `preferences::shown_more` reads the 41 keys as today's app reads each
(its reader per key: `string(forKey:)` into an enum else the default, `integer(forKey:)` among the sizes,
`bool(forKey:)` with NSString's boolValue, `object as? Bool ?? true`, the pane widths and the terminal height
clamped to PaneWidths' ranges, the person's picture only when `avatar-person.png` exists, the Quick Entry
key in the form the app writes, tabs as SessionTabs and the side panels as ChatPanelHost keep them,
`stringArray` nil for one non-text entry). Two tests, failing first. At start the shell reads them and
logs what it would send (values only in an isolated test run) while the host does not keep them. Live:
the test domain gave the expected 15 keys; Giuseppe's real domain, read only, 24 keys with sensible values
(a panel width of 404.88: the host must take decimals). Differences from the table, sent to 6b and S2:
EarendelTerminalShown starts true and EarendelSidebarWidth 260 in the Swift app. Found: the six keys that
live in v1 `/settings` (appLanguage/chatLocale, EarendelAppearance, EarendelToolView, EarendelVoiceReadAloud,
EarendelVoiceName) and EarendelOnboardingSeen are carried over by nobody yet: asked the coordinator.

Nineteenth round, the Swift app's keys that v1 `/settings` keeps (the coordinator's yes): language
(`appLanguage`, the old `chatLocale` only without it; «like the Mac» stays the host's), `EarendelAppearance`,
`EarendelToolView` (product → simple), `EarendelVoiceReadAloud` and `EarendelVoiceName` (only the four voices
the app offers), `EarendelOnboardingSeen` → `onboarding_seen`, and `<support>/avatar-person.png` → `avatar`.
Once (marker `<support>/shell/settings-migrated`), each value only where the host still has its default.
Two host defaults differ from what the Swift app shows to a person who never chose: the host starts with
the Mac's look and reading aloud on, the Swift app shows dark and reads nothing aloud. So on a Mac where
the Swift app ran (any of its keys present) those are sent even without a key: otherwise the look would
change and Arc would start speaking. The language goes only when `<support>/language` was missing before
the run started (the Swift app writes it at every launch and the host reads it; the host writes it too
during the run, so it is looked at before anything starts). The picture goes in a PATCH of its own, as its
bytes are (PNG, JPEG, GIF or WebP by its first bytes, data URL up to the host's 2 MB), else nothing. Core
`settings_plan`, `avatar_plan`, `base64` (five tests, failing first). Live on the isolated host: a test domain
with every key and a 1.4 KB PNG gave language it, light, simple, reading aloud with Nicola, introduction
seen, and the picture byte for byte; a relaunch did nothing; a text file as the picture was kept out;
Giuseppe's real domain, read only, gave dark, reading aloud off, introduction seen. Not covered: a page that
draws the introduction before this PATCH on a support folder without the `onboarding-seen` marker (every
0.5 Mac has it: the Swift app writes it at launch).

Twentieth round, the second batch sent (S2's 1.24.0, 7f3232528, where `/preferences` keeps the 41 keys
of 6b's table under today's names, with the language choice as `EarendelLanguage`). Core `more_plan`:
each key the host keeps goes once, and only while the host still has its default and the Swift app
showed something else (a choice made in 0.6.0 stays); the keys settled are listed in
`<support>/shell/preferences-more-migrated`, so a key a later host keeps goes then, and the first batch's
markers stay as they are. `EarendelLanguage` is `L10n.choice` (appLanguage, else the old chatLocale, else
«like the Mac»). Corrections found against the 1.24 host: an empty `EarendelTerminalFont` is the bundled
family the host names (`JetBrainsMono Nerd Font Mono`), not ""; values the host would refuse (and with them
the whole PATCH) are left out: a text over 1000 characters, a tab id over 128 bytes (the shown tab stays
the shown one), a model path that is not absolute; `EarendelPersonAvatar` is "image" only with a picture the
host takes. Should the host still refuse the PATCH, each key goes alone, so one refusal loses only itself.
`EarendelSetupSky` (the introduction's backdrop) the host does not keep: read, not sent, not marked. Three new
tests and one corrected expectation, failing first (core 94). Live on the isolated 1.24 host: the test domain
sent 12 keys (language it, theme nord, sizes, panels, tabs, Quick Entry key as the app writes it, picture
avatar), the host kept them; a relaunch did nothing ("41 keys settled before"); a theme chosen on the host
stayed when the marker was emptied; Giuseppe's real domain, read only, sent 9 keys (panels, panel width
404.88, terminal below and hidden, right column, transcript «reasoning», the plan notice seen) and the host
took them all. Limit: with the marker lost, a value set back to its default in 0.6.0 is not told from one
never chosen. Not tried live: the one-key-at-a-time path (no Swift value reaches it after the guards).
The chat page now loads once the carry-over has ended, waiting at most 5 s (`migrate::once_then`): before,
it loaded at the same moment, and a choice the page wrote first (6b's page writes the ones made before the
host answered) would have marked the key as chosen in 0.6.0 for good. This also closes round 19's gap (the
introduction drawn before `onboarding_seen` went). Live with 6b's page at a660fc56e on the isolated host:
the carry-over took 3 ms before the page loaded, the 12 keys stayed as sent after 20 s of the page running,
and the window drew the wide sidebar and three tabs; the Swift app's conversation ids the v1 store does not
know show as «New chat» tabs (told 6b). 6b's answer: those are Open WebUI ids, which the v1 import keeps in
each conversation's `imported_from.id`; 6a (state/tabs.ts) is asked to map each tab through it, drop what
stays unknown and write the list back once. The shell keeps sending the tabs as they are.
Protocol 1.29.0 (S2's 953b26990): the host keeps `EarendelSetupSky` (nebulosa, polvere) and refuses a terminal
font name with a control character; it now keeps initials and panel tabs as the Swift app does. The shell sends
the sky like the other keys, and keeps out a font name with a line break (two tests, failing first). Live on
the isolated 1.29 host, over a support folder whose marker held the 41 keys from 1.24: only the sky went
(«1 keys settled; sent polvere»), and the relaunch did nothing («42 keys settled before»).

Open WebUI stays reachable (founder decision via the coordinator, 2026-12-04): View › «Use Open WebUI’s
sidebar» / «Usa la barra laterale di Open WebUI» (the Swift app's title, EarendelWindow.swift:249) opens
Open WebUI behind the host (`http://127.0.0.1:<host port>/`, as the Swift app loads it) in a window of its
own with the sidebar shown, for what the new chat lacks (Workspace, Notes, Calendar, Automations,
Playground, Channels, the admin panel). Sign-in as the Swift app's `localSession`: `.env`'s first-run account
at `/api/v1/auths/signin`, else `earendel-setup session-token` once `/api/v1/auths/` accepts it; the token goes
in as `localStorage.token` at document start and as the chat's `token` cookie (core `webui`, five tests). The
window's label is in no capability (no bridge command); other sites open in the browser; closing it closes
only it; the item brings an open one forward. The title follows the host's language (the menu is rebuilt
when it changes), as every menu title now does (below). Same data and settings as today: the
shell gives the host the three `EARENDEL_OPENWEBUI_*` variables and `EARENDEL_CHAT_UPSTREAM` exactly as
`mac-setup.sh` exports them (test `the_host_gets_what_mac_setup_gave_it`), and the host builds Open WebUI's
own environment from a fixed list (`chat_server::child_env`), which the shell does not touch. For an isolated
test only, `EARENDEL_SHELL_CHAT_PORT` with `EARENDEL_TEST_ISOLATION` moves the chat off 47322 (tested).
Live on the isolated 1.29 host with the 0.4.0 bundle's Open WebUI read-only on 47432 (`ps eww` of the child:
`DATA_DIR` and the database in the test folder, `OLLAMA_BASE_URL` the fake engine; secret values not read
into the log): the window opened signed in as the test account with its sidebar
(`dev-openwebui-window-signed-in.jpg`), Workspace › Models (`dev-openwebui-workspace-models.jpg`), a prompt
created in Workspace › Prompts («Prompt created successfully», `/s7` in the test database,
`dev-openwebui-prompt-created.jpg`), Notes (`dev-openwebui-notes.jpg`); the title turned Italian live when
the host's language changed; closed and reopened, it signed in again, and a closed window made no more
requests (an open one asks `/_app/version.json` every minute). Pressed 6 s after launch, before Open WebUI
listened, the item now waits for it as the Swift app's `chatIsUp` does (`webui::wait_until_up`: `GET /` until
200, at most 60 s; test failing first) and opened signed in («up after 6210 ms»); before, it signed in once
and the window would have stayed signed out. With a wrong password in the test `.env` (a password changed in
the chat) the `earendel-setup session-token` session was used («the made session works») and the window opened
signed in. The installed 0.4.0 app, read through symlinks, is unchanged (no file newer than the run,
`codesign --verify --deep --strict` clean).
**Calendar was not opened in the window**: in Open WebUI 0.11.4 its entry is in the user menu, a dropdown the
background tools cannot open, and full-screen control needs Giuseppe at the Mac (integration window). What was
checked: `enable_calendar` is true in `/api/config`, and a fresh sign-in with the same account through the host
got 200 from `/api/v1/calendars/` with the default «Personal» calendar. Channels answer «Channels is disabled»:
Open WebUI's default, as today (no variable sets it). Found while testing: a window opened behind the chat
window does not paint, so it now comes to the front.

Protocol 1.36.1 (S2's 7ce430b5b): `PATCH /settings` refuses a key `Settings` lacks (400, nothing saved). The
shell sends only contract keys (`language`, `appearance`, `tool_calls`, `voice`, `onboarding_seen`, `avatar`,
`person`). Checking them live showed a real bug: `person` replaces the whole person, and the onboarding carry-over
sent only the fields the host lacked, so a host with a name and no «about» would have lost the name (on
1.36.1 a person with only `about` emptied `name`, `call_name` and `projects_folder`). The carry-over now sends the
host's person with the missing fields filled (test changed first, failing). Live on 1.36.1: host person
«Host Kept» + email, Swift name, call name, about and folder → name and email kept, the other three filled.

Menus in Italian and English (coordinator, 2026-12-04: a parity gap, not a follow-up). The menus are now data
in core `menus`: `MENUS` says what each menu holds, `LABELS` gives every title (menus, items, the disabled
note, the system's own items) in Italian and English, and the app builds the menu bar from them, so no title
is written anywhere else. The texts are the Swift app's (`installMenus`, `AppShortcuts.all`,
`settingsMenuEntries`) and a test reads `packaging/en.lproj/Localizable.strings` and fails when an English
title differs from the catalog's for its Italian text (`Annulla #undo` → «Undo»; it caught «File», which the
catalog turns into «Files» for the side panel, so the menu's «File» has a context of its own). Other tests
fail on any id of the menus without both languages, on a title no menu uses, on an item without an action
and on a system item the shell does not build. Changes to match the Swift app: the Earendel menu lists the
Swift app's eleven settings entries («Lingua», «Copia di sicurezza», «Modelli di Arc…» … «Tieni sveglio il
Mac mentre Arc lavora…», each opening its section) instead of the fifteen section names; View starts with
the disabled «Cambia cosa vedi, non cosa sa fare Arc»; Window › «Tab successiva»/«Tab precedente». Items
the Swift app does not have keep the Tauri layout and have texts of their own (`NOT_IN_SWIFT`: About, Hide
Others, Show All, the File menu, Attach Files, Reload, Full Screen, Show Logs). Kept as before: the File menu
and the toggles' fixed titles («Mostra o nascondi le sessioni», the Swift app's Shortcuts names; the Swift
menu's titles change with the state). The language comes from the host (`notices.set_language`); a change
rebuilds the menus at once, where the Swift app changes them when Earendel starts again.
Live on the isolated 1.36.1 host (menus read with the accessibility menu walk, the window in the background):
in English, menus Earendel, File, Edit, View, Window, Help with the new titles; `PATCH /settings
{"language":"it"}` (200) → log «menus in Italian» within 2 s, and the bar read File, Modifica, Vista, Finestra,
Aiuto, every item Italian (Earendel: «Informazioni su Earendel», «Impostazioni…», the eleven entries,
«Servizi», «Nascondi Earendel», «Nascondi altre», «Mostra tutte», «Esci da Earendel»; Vista from «Cambia cosa
vedi, non cosa sa fare Arc» to «Entra in modalità a tutto schermo», Aspetto › Sistema, Chiaro, Scuro);
«Copia di sicurezza» opened Impostazioni › Memoria e copia (`dev-menu-settings-entry-it.jpg`); back to `en`
→ «menus in English» and the English titles again. macOS adds AutoFill, Start Dictation and Emoji & Symbols
to a menu titled «Edit» only, as it does for the Swift app's «Modifica». Still different from the Swift app:
an entry opens its section, not the pane inside it (the Swift app's «Copia di sicurezza» opens the backup
pane; the bridge's `settings` argument is a section id); the app menu's own name is the bundle's.

Title bar (2026-12-04, Giuseppe's screenshot: at 125% the sidebar's last button sat on the chat title's
first letter, `titlebar-before-125.jpg`). The page draws the bar, so the fix is in chat-ui, on branch
`claude/s7-titlebar` (3f1ee03e4, on 6a's trunk 093bde9e6, for 6a to take). Three causes: the bar and the
traffic-light inset grew with the interface scale (body zoom), the sidebar's header did not fit below about
250 px, and with Reduce motion on the rule's 0.001ms transitions left the Mac's WebKit showing old values, so
with the sidebar hidden the top bar kept 12 px and its button and the title sat on the traffic lights (this
one only the system WKWebView shows; Playwright's WebKit does not). Measured: dev/check-titlebar.mjs 40 FAIL
before, 104 ok after; dev/wk-titlebar.swift 4 FAIL before, 5 ok after. Live in the dev app on the isolated
host, 6a's trunk with the fix: short and long title, sidebar shown and hidden (`titlebar-after-hidden-110.jpg`),
native zoom 110% on scale 110% (`titlebar-after-zoom110-scale110.jpg`): the bar stays 52 points, the lights
centred, nothing over them or over the title. At 214 px and 110% «Earendel» shows as «E…».


6a's chat merged and the app icon (2026-12-04, evening; Giuseppe on Shell Dev at 125%: menus opening far right and
cut off, the band under the status bar, a «New chat» title under an icon, the generic app icon). The shell's branch
now merges 6a's trunk (`claude/gallant-joliot-3610f1` at 6e4d7c648: the popper zoom rules ca082c4aa, the window fill
43e14192f, the 110 % default 1df2573b9) and `claude/s7-titlebar` (3f1ee03e4). Measured in the Mac's own WKWebView
(`shell/dev-checks/wk-menus`, the page built from this merge, 1000×600 and 1440×900, --ui-scale 1, 1.1, 1.25): the
model, reasoning and «+» menus and Settings › Text's Interface scale and Chat text dropdowns each open 4-6 px from
their button and wholly inside the window; #root ends at the window's bottom with nothing scrolling
(`evidence/tauri-shell/menus-wk-merged-6a.txt`, 36 ok, 0 FAIL). In the Tauri window at native zoom 100 and 125 % the
status bar sits on the window's bottom edge and the sidebar's toggle and the title clear the traffic lights. Not done
with the person's clicks in the Tauri window: opening a menu there needs full-screen control, not granted tonight.
The icon: `shell/app/icons/icon.icns` from the brand's 1024 px icon with the Swift app's recipe
(`app/icons/make-icns.sh`); the dev bundle carries it as `Resources/AppIcon.icns` with `CFBundleIconFile`, Tauri's
debug Dock icon reads it, the release bundle keeps the Swift build's `AppIcon.icns`. `shell/check-bundle-icon.sh`
(all ten sizes, 16 to 1024 px) runs at the end of `dev-app.sh` and `build-app.sh`; it failed on the old dev bundle
(«Info.plist has no CFBundleIconFile») and passes on the new one and on the Swift app. Finder, the running app's icon
(Dock, ⌘-Tab) and About show the Earendel icon (`evidence/tauri-shell/icon-finder.png`). The sidebar still shows the
word «Earendel» with no mark: 6a's trunk has no in-page logo yet.

One scale, 110 by default (2026-12-04, coordinator and founder; 6b's three points). View › Zoom In, Zoom Out and
Actual Size (⌘+ ⌘− ⌘0) no longer zoom the webview: they read and PATCH the host's `/preferences`
EarendelInterfaceScale through the Swift app's steps (90, 100, 110, 125, 150, 175), the one scale the page draws,
and Actual Size is 110 (core `zoom`, `ACTUAL` and the fallback). Before, the two multiplied: the sidebar measured
294 pt at webview 125 % × page 110 %, now 267 pt (214 × 1.25) at 125. The webview zoom is never set and `zoom.json`
is no longer read (no released shell ever wrote one). The Swift carry-over reads a scale the app does not offer (0,
120) as 110, keeps an explicit 100, and sends nothing when the Swift app never saved one; `more_defaults` has the
host's 110 (1.45.4), without which a host at 110 never counted as «at its default» and no Swift choice came over.
Tested: core `zoom` and `preferences` tests (failing first), and live in Shell Dev, View › Zoom In, Zoom Out twice,
Actual Size: the host stored 110 → 125 → 110 → 100 → 110 and the page redrew each. The shell has no Settings window
of its own and opens Settings sections by name, so 6b's removed «Preview» page needs no change here.

6a's trunk again (2026-12-04, late; 4b7b2998e merges `claude/gallant-joliot-3610f1` at 2d15be59a: the mark
f7e57491e, the failed answer's sentence f3a741a30, the layout check in check.sh c881e81ab; 6a's own copy of the
title-bar fix, 2d15be59a, conflicted with ours and theirs was kept). chat-ui is now the same as 6a's trunk;
`npm run check` 1005 passed. Shell Dev on the page built from it: the mark beside the name in the sidebar and above
«What shall we build?»; the footer reads «Auto · Arc Light» and «Auto», no name twice; with no engine a sent message
ends in «The model engine isn't running, so Arc couldn't answer…», Try again, and Details. Seen: at the sidebar's 214
px the name beside the mark is cut to a sliver.
6c (2026-12-04): the quit contract is complete on the web side (6a's frame 6cd6ddae1, 6c's Files guard
8e343ef1e): nothing unsaved → "ask"; an unsaved file → the page's question (with «Arc is still working…»
when a job runs); Cancel → "cancel"; Don't Save → "quit"; Save → written, then "quit". Tried by 6c on an
isolated host by calling `beforeQuit` directly; from the native shell in the integration window.

S7, 2026-12-05 (code only, no model; a042a3a5f, eca68ccbc, 35136259d, 1f8b4b798). The app menu's settings
entries open the Settings pane on their own inner page: seen in the Dev Shell through the menu bar («Modelli
cloud…» → Modelli › Fornitori cloud, «App collegate…» → Connessioni › App che possono usare Arc). Quick Entry
(N9): the global key with Carbon (macOS shortcuts, the shell's menu keys and another app's key refused, the
previous key kept), recorders pause it, a panel window with the recent sessions and the v1 send (new
conversation, message, then the page opens it); core tests 114, app tests 10. Live: at launch the carried-over
⌥⌘Space is refused as macOS's own shortcut (once, after 1f8b4b798); a PATCH of /preferences with ⌃⌥K logs
«control+option+40 registered (status 0)». The Browser panel (N6.3, N6.4, N6.6): a WKWebView child in the Swift
app's data store (incognito with the console script for previews), placed on the page's slot, back, forward,
reload, close, the page's HTML, events `earendel:browser`, `-closed`, `-console`; WebKit's rects already include
the body zoom, so no correction. Not verified: pressing the key, the panel's send and the open-conversation, the
Browser view on screen (background clicks do not type into the shell's web view; full-screen control was not
answered). importCookies (N6.5), d971cfbbf and after: built (shell/core/src/cookies.rs, the Swift import's rules, 5 tests; the NSHTTPCookie made from it tested in the app crate); the Keychain prompt, WebKit's store and the reload are not tried live yet (they read Giuseppe's real Chrome item: on the signed build, with him). Differences: the panel activates Earendel (the Swift panel did not);
Settings shows a stored key without saying the shell refused it (no bridge member reports it).

Not verified yet (stated as partial): the release bundle with setup, the real host on 47321 and the
real support folder (needs the QA app quit: asked the coordinating session), signing/notarization/spctl,
measurements against the Swift app, drag-and-drop of a file from Finder (needs full-screen control),
notification-click and setup members (not built yet); Quick Entry and browser: built, live use partial (above).

Mistake made and fixed: the first quit question had no parent window, so rfd showed it as a system
alert (CFUserNotification) outside the app; the process was killed and that alert stayed on screen
(Cancel is harmless). Fixed: every dialog is a sheet of the main window.

## Next

0. Build the remaining bridge members of `shell/bridge.d.ts` (each with a test where the logic is the
   shell's): `scanMac`, Quick Entry with its global key and dictation, the native browser view (6c), the
   Docker chats offer (N11.7). Built so far: the title-bar double-click and the screen fit, menus with arguments and the stored
   shortcut map, zoom, pickers with filters, save panel, open / Quick Look, fonts, keep awake, relaunch,
   freeMemory, the setup page fed with setup's lines and `retrySetup`, Arc's notifications from the app
   stream with the switches, the test and the click (N10), the service watchers with their banner, restarts
   and reloads (N3.6: `services()`, `servicePressed()`, `earendel:services`), the quit question and `beforeQuit`,
   menu keys off while a shortcut is recorded (`recordingShortcut`), the host started with its key and
   `confirmChange` (N12.31), connected apps (`manageClient` and the shell's own question, N12.25), the check page's
   report and export (`openVerificationReport`, `exportVerification`, V.1), `exportDiagnostics` (N12.28), `backup` and `restoreBackup` (N12.27).

1. Release bundle: `EARENDEL_SHELL_RESOURCES_FROM=<b17 Earendel.app> EARENDEL_HOST_BIN_DIR=<session 2
   release host> bash shell/build-app.sh` (b17's Resources are from 3378e5a6e; `git diff` shows no
   bundled file changed up to 0e0384bc1 besides the host), notarize, `spctl`.
2. Live run on 47321 in a window from the coordinator: setup → host → `/system` → placeholder → quit,
   `ps` 15 s after quit shows no helper of the bundle.
3. Measure against the Swift app: bundle size (and shell binary alone), cold start to usable chat, idle
   memory (app + WebKit helpers). Placeholder vs Open WebUI is not like for like: say so.
4. `scripts/check.sh` on the final commit (slot from the coordinator); add `shell/core` tests to it.
