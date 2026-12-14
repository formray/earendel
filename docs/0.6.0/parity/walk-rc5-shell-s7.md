# Walk 0.6.0-rc.5 trunk, shell-only rows (S7) — 2026-12-06

What: the rows of `checklist-050.md` (6c's branch `claude/060-ui-panels-6d3e4e`) that 6c marked «shell only»,
plus the app-only parts of 10.3, 10.6, 10.15, 10.24, 10.25, 10.30, 10.32, the app's menus, the global keys and
the window. Written here, not in 6c's `walk-rc1.md`, because 6c's branch belongs to a live session; 6c copies the
rows it wants.

Copy: the rc.4 bundle with the shell, `earendel-host` and `chat-ui/dist` of trunk `f6fc41128` (engine and setup
binaries still rc.4's), bundle id `com.formray.earendel.isolated-launch`, ad hoc signed, on a test home with the real
`models` folder linked, `EARENDEL_SHELL_SKIP_SETUP=1` (no model loaded, no download). Two runs:

- **en1** through `shell/dev-checks/isolated-launch.sh` (a child of bash): the English pass, then the Italian pass
  after Settings › Language › Italiano.
- **it1** through LaunchServices (`open -n --env …`), so the copy runs as a launchd application job, as when the
  person opens it from the Finder: «Restart now», the menus after a restart in Italian, About, Quit and Keep Windows.
- **it2** through LaunchServices, with the shell of this branch (the `scanMac` fix): 7.3 again, EN and IT, and the
  recorder's focus.

How: the accessibility tree and key events posted to the copy's pid only (no screen, no pointer), plus the app log.
Limit: an accessibility press focuses the pressed button (checked: the focused element became the recorder), and a
pointer click does not in WebKit on macOS. A mouse click posted to the pid did not reach the page. So a row that
depends on where focus goes after a click is «pass via AX press; pointer n/t».
Isolation: the real profile's preferences (cfprefsd hashes and plists) unchanged in both runs; the real `models`
folder unchanged. The only changed real files were the running rc.4's (pid 41206: its engine slots,
`engine.log`, `llama-server.log`, `open-webui.log`, `RuntimeDiagnostics/events.jsonl`), not the copy's.

Result words: pass, FAIL (a defect, with owner and fix), missing (0.5 has it, 0.6 does not), n/t (not tried, with why).

## Rows 6c marked «shell only»

| Row | EN | IT |
|---|---|---|
| 6.11a Import folder… | pass: Projects (Settings › Projects › Open…) › Import folder… opens the folder sheet; a test project (`src/main.js`, `package.json`, `.env`, `node_modules/`, `dist/`) imported: «Copy ready. Files copied: 2. Files excluded: 3. Original preserved. Left out: private files (.env, keys, credentials): .env; installed dependencies: node_modules; build output: dist.»; the copy holds `src/main.js`, `package.json`. Cancel in the sheet changes nothing | pass: «Copia pronta. File copiati: 2. File esclusi: 3. Originale preservato. Lasciati fuori: file riservati (.env, chiavi, credenziali): .env; dipendenze installate: node_modules; file generati dalla build: dist.» |
| 7.3 «Yes, have a look» | **FAIL on rc.5 trunk, pass with the fix (it2)**: on f6fc41128 only the «ALL» list (GitHub, Linear, Jira and Confluence, Sentry, Notion, Blender, Unity), no suggested group and no «I looked at N apps» line, though Notion and Blender are installed. Cause: `scanMac` is declared in `shell/bridge.d.ts` and never defined in `window.earendelShell`, so `OnboardingGate` takes the shell for one without it. Owner S7. With the fix: «I looked at 129 apps and 3 tools; the names stay here.» (129 = the `.app` names in /Applications and /Applications/Utilities; git, gh, docker found), SUGGESTED GitHub, Jira and Confluence, Notion, Blender, Unity, then ALL | **FAIL** on f6fc41128, same cause: only «TUTTE». With the fix: «Ho guardato 129 app e 3 strumenti; i nomi restano qui.», SUGGERITI and TUTTE |
| 7.6 Setup page | n/t: in a bundle the shell always runs the bundle's own setup (`EARENDEL_SHELL_SETUP_CMD` is honoured only outside a bundle), and setup loads a model on Giuseppe's engine | n/t, same |
| 7.7 First setup proposes a local model | n/t, same reason | n/t |
| 10.16 Shortcuts recorder | pass via AX press; pointer n/t (rc.1's FAIL «takes no key» was WebKit not focusing a clicked button, and nothing had changed that: fixed on this branch, see «Fixes»). Press a row, then ⌃⌥⌘L: Edit › Go to Line… becomes ⌃⌥⌘L in the menu bar (`L m6`); Restore all asks «Restore all shortcuts?» and brings back ⌘L; Esc while recording keeps ⌘G on Find Next and Settings stays open; ⌘C on Find Next says «⌘C is already “Copy”. Change that one first.» and changes nothing; log «recording a shortcut: menu keys off» / «recording ended: menu keys back» | pass: «⌘C è già «Copia». Cambia prima quella.», page and rows in Italian |
| 10.20 Cloud providers | pass (static): Use cloud models (off), daily budget 2.00 $ with Other… field and Save, spent bar, ChatGPT (Continue with ChatGPT), OpenAI, Anthropic, xAI (Connect), Compatible endpoint (Set up); Anthropic's detail opens with «Paste the key (sk-ant-…)», Save key, Create a key…, the subscription note. Keys not entered (credentials) | pass (static): «Usa i modelli cloud», «Budget giornaliero», «Oggi 0,00 $ di 2,00 $ · 0 richieste», «Collega», «Imposta», «Continua con ChatGPT» |
| 10.22 Fallback | pass: «Use as fallback · Inkling 2 Mini» moves the «Fallback model» mark and writes `cloud.json` `fallback_model: qwen3.8:27b`; back to Gemma 4 E4B writes `qwen3.5:9b` | pass (static): «Usa come riserva · …», «Modello di riserva» |

## App-only parts

| Row | EN | IT |
|---|---|---|
| 10.3 Keep the Mac awake | pass: the switch turns 1→0→1. Its effect needs a running job: n/t | pass: «Tieni sveglio il Mac» |
| 10.6 Quick Entry | pass via AX press, pointer n/t (same recorder as 10.16): the switch registers «control+option+49» when on; the recorder takes ⌃⌥K (log «quick entry: control+option+40 registered»), Reset brings back ⌃⌥Space («control+option+49 registered»). Seen once: the first two ⌃⌥K after opening the page went nowhere while the log said «recording a shortcut: menu keys off»; cause not established | pass: «Quick Entry da qualunque app», «Scorciatoia della Quick Entry», «Ripristina» |
| 10.15 Notifications | pass: macOS notifications (master switch, Test notification) and By type: five switches (Approval requested, Arc needs an answer, Answer ready, Job not completed, Background job finished), «Answer ready» 1→0→1. Test notification not pressed: it would ask macOS for this new bundle id's permission | pass: «Notifiche di macOS», «Per tipo», the five in Italian |
| 10.24 Working folder › Choose… | pass (part): opens the «Choose a folder» sheet, Cancel keeps «Not chosen: Earendel’s own folder». Choosing: n/t (⌘⇧G does not reach the sheet of a background app; choosing one of the person's real folders was avoided) | pass (part): «Scegli…», sheet «Scegli una cartella» (its buttons are the system's) |
| 10.25 Repository › Add… | pass (part): Add… opens the folder sheet, Cancel; Exclude field shows the defaults | pass (static) |
| 10.30 Dictation shortcut | **missing on f6fc41128, pass with the fix (d2)**: the row showed «In the Earendel app» inside the app. With the fix it is a recorder plus «No shortcut», as Settings › Shortcuts: recording ⌃⌥J (AX press, key posted to the copy) stores `control+option+38` in the host and the open Quick Entry panel's microphone says «Detta (⌃⌥J)»; «No shortcut» gives «Detta»; ⌘D recorded back gives «Detta (⌘D)» | same, in Italian: «Scorciatoia della dettatura», «Nessuna scorciatoia» |
| 10.32 Backup and restore | pass: Earendel › Backup opens Settings › Backup; Make a backup now… asks «Making a backup.» (Cancel / Continue); Continue wrote `earendel-20261206-025416.earendel-backup` (277 KB) in the test home's `backups`, the page says «Backup finished: …». Restore… opens the sheet on `backups` showing that copy; cancelled (a restore stops the host and relaunches) | pass: «Faccio una copia.» (Annulla / Continua; Annulla makes no copy), «Ultima copia: …», «Fai una copia ora…», «Ripristina…» |

## Menus, keys, window

| Row | EN | IT |
|---|---|---|
| 8.1 Earendel menu | pass (rc.1 missing fixed): Quit and Keep Windows ⌥⌘Q is there; About … Keep the Mac awake…, Hide, Hide Others, Show All, Quit | pass: «Esci e mantieni le finestre»; About says «Versione 0.6.0-rc.4 (0.6.0-rc.4)» in Italian (rc.1 «differs» fixed; the number is the trunk binary's, not yet bumped) |
| 8.2 Edit | pass: the ten items with 0.5's keys, AutoFill, Start Dictation…, Emoji & Symbols | pass after a restart (rc.1 missing fixed): «Inserimento automatico», «Avvia Dettatura…», «Emoji e simboli». Right after the language change, before a restart, these three are absent (the app's items change at once, macOS's at the next start, as the page says) |
| 8.3 View | pass: check marks now shown (rc.1 differs fixed): «Simple View ✓» / «Advanced View ✓», Appearance «System ✓» | pass: «Vista avanzata ✓» |
| 8.4 Window | pass (rc.1 FAIL fixed): Minimize, Zoom, Zoom All, Fill, Center, Move & Resize, Full Screen Tile, Move to …, Next/Previous Tab, Bring All to Front, Arrange in Front, Remove Window from Set, and the window «Earendel ✓» | pass after a restart: «Riduci a icona», «Ridimensiona tutto», «Riempi», «Al centro», … «Earendel ✓» |
| 8.6 Menus follow the language | pass: Italiano rebuilds the menus at once (log «menus in Italian») | — |
| 9.14 ⌃⌥Space from any app | n/t: a global key needs a key event to another app (the screen); registration checked: «quick entry: control+option+49 registered (status 0)» | — |
| 10.2 Restart now | pass (it1, a launchd application job): after Italiano, «Riavvia ora» quits and a new copy opens in 2 s (parent launchd) with the same isolated environment (HOME on the test home). Not pressed in en1: the button had gone, it shows only until the page is left (local state), a note | pass |
| 11.3 Quit and Keep Windows | pass: quits in 1 s, host stopped (log «quit: host: Stopped»). The shell maps it to Quit (0.5's was AppKit's alternate); nothing else to keep with one window | — |
| 11.4 Several windows | missing (as rc.1): one session window; the Window menu lists it | — |
| 11.5 Quick Entry dictation | **missing on f6fc41128; pass with the fix (d1–d6), speech from a known WAV, not from a person**: the panel (opened with ⌃⌥Space through the HID tap, held by the copy alone) shows «Dictate (⌘D)» beside the field; dictation off (`EarendelVoiceDictation`; by PATCH in d1, by the new Settings › Voice › Dictation switch in d7) hides it at once, on brings it back, a changed or removed key changes its tooltip while the panel is open. The page is a secure context with `navigator.mediaDevices` and `MediaRecorder`. d5: ⌘D posted to the copy reached the page and started a recording, Listening → Transcribing → Dictate; the shell sent 214186 bytes of `audio/mp4; codecs=mp4a.40.2` through `quick_entry_transcribe` to the host (empty text: see Incident). d6 (scratch build, no capture code at all, the WAV handed to the page's `finish()`): «Hello Arc, please write a short poem about the sea.» lands in the field, a second press appends it after one space, nothing is sent, the text stays after closing and reopening; with the copy's engine restarting, the reason shows under the field («Dictation failed: The dictation could not be reached: …»). Not checked: the stop at the length limit, Esc while listening, a person's speech | pass (d2): «Detta (⌘D)», «Scrivi ad Arc…», «Sessione», «Invia» |

## Fixes (branch `claude/pensive-bardeen-6c2eec`)

- 7.3: `scan_mac` (shell core `inventory`, the Swift `MacInventory`'s folders and tools) added to the bridge, its
  permission and `window.earendelShell.scanMac`; a test now checks that every method declared in `bridge.d.ts` is
  defined in the injected script, and that every command the script calls is registered and permitted.
- 10.16 / 10.6: the recorder focuses itself on a click (`Recorder.tsx`), with a test that fails without it (jsdom,
  like WebKit on macOS, does not focus a clicked button). Not checked with a pointer (no screen tonight).

- 10.30 / 11.5: Quick Entry's microphone, ported from 0.5's `QuickEntryDictation`. Core `quick_entry`:
  `Dictation` from `/preferences` (Voice › Dictation, `EarendelShortcuts.dictation`, `EarendelVoiceMaxSeconds`),
  the key as `KeyboardEvent.code` (`page_key`), the button's words EN/IT, `transcribe` to the host's
  `/voice/transcribe` (the chat composer's route) and its answer; `http::send` keeps a request's own
  `Content-Type`. App: command `quick_entry_transcribe` (raw body, `X-Media-Type`), its permission in the panel's
  capability. Page: the button, the key, MediaRecorder, the limit, insert with one space, the recording dropped
  when the panel goes. Voice row: a `Recorder` bound to "dictation" (`Voice.tsx`). Tests: core 137, app 14,
  settings 350 (the http and Voice-row tests checked failing without their code). The page's JS has no unit
  test; it was run live (row 11.5).

- Dictation on/off (a 0.5 choice missing in 0.6): 0.5's introduction wrote `EarendelVoiceDictation` with the voice
  answer; 0.6 had nothing that wrote it, so the composer's and Quick Entry's microphone could not be turned off.
  Settings › Voice › Dictation is now a switch for it (`Voice.tsx`, registry `dictation`), with a test that failed
  without it; the composer (`Dictate.tsx`, `CallPanel.tsx`) already read it. d7, scratch shell with no capture code
  (the WAV goes to `finish()`): the switch writes `false` to the host; with the panel the main window, no microphone
  and ⌘D starts nothing; switched on, the same ⌘D transcribes (the positive control). The introduction's «No» to the
  voice still does not write it (as 0.5 did): left for 6a.

## Incident (d5, 2026-12-06 03:49)

A scratch build meant to replace `navigator.mediaDevices.getUserMedia` with a WebAudio stream of a known WAV did not take effect (the
assignment to the instance was ignored), so ⌘D started WebKit's real capture: about 13 s of the room's microphone (03:49:10 to
03:49:23). macOS showed no prompt: tccd granted it (`authValue=2`) to the responsible process, Claude Code, which launched the copy and
holds microphone access. The audio went only to the copy's own whisper on loopback; its VAD found 0 speech segments, the text was
empty, the engine deletes its conversion files and the test home holds no audio. Reported to the coordinator at once; the next check
(d6) used a build with no capture code at all.

## Not fixed here

- 11.4: one window only.
