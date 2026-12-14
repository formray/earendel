# rc.20 gate — build, notarization and live test before the founder gets it

Session rc20-build-gate, 2026-12-11. Branch `claude/rc20-build-gate-19195b`, from `claude/rc20-dynamic-memory-227b23`
at d21f44b32. Result per check: **pass**, **fail** (with cause) or **not verified** (with reason).

## Choices taken in this session (said here, not hidden)

- Built through `shell/build-app.sh` (chat-ui `npm run build` first), as `scripts/dev/release-chain.sh` does: it calls
  `scripts/build-mac-app.sh` for the Resources and then builds the 0.6 Tauri shell. `scripts/build-mac-app.sh` alone
  builds only the 0.5 Swift app. Own cargo target on the SSD (`Earendel-targets/rc20-gate/host`).
- Signing identity `Developer ID Application: Giuseppe Albrizio (G82L8GHKMW)` (two Developer ID identities on the Mac).
- CHANGELOG heading dated 2026-12-11 (was «unreleased»), as the rc.19 release commit did.
- The rc.18 used for the upgrade check is the last rc.18 build, 1b56972a3 (Earendel-builds/release-060-rc18-1b56972a3,
  2026-12-10 21:19). Which rc.18 build was published was not identified (no tag). `/Applications/Earendel.app` is
  0.6.0-rc.12 (read only, not touched).
- `isolated-launch.sh` now refuses when something listens on 11434 (the task requires it; it did not) and can start
  on an earlier run's test home (`ISOLATED_REUSE_HOME=1`), for the rc.18 → rc.20 upgrade.
- New test material (made here, never used to tune anything): `inputs/varco.png` (sign «VARCO 38», «Ritiro merci»,
  orange arrow pointing left, purple box bottom right), `inputs/noleggio.docx` and `inputs/rental.docx` (rental
  contracts with planted figures), `inputs/testo/appunti.txt` and `inputs/words/notes.txt` (word counts).

## Build — pass (delivery: the rebuild at 7b8151c2c)

### Rebuild at 7b8151c2c — the zip to hand over

- 7b8151c2c = 943e72e08 + bug 4 (205521790, model tabs at 800 px), bug 5 (73c86a980, da4a86afd, cf79b7d4d: the swap
  guard) and bug 6 (7b8151c2c: a calculator answer keeps the engine's lines). Commits after it change only this file,
  PROGRESS.md and LEARNINGS.md.
- chat-ui built 19:20:57, app built by 19:28:19, notarization id e369f91e-ff93-413f-8d83-031e7c6eed64 Accepted,
  stapled, done 20:05:33.
- Delivery: `/Volumes/M2 990 PRO/Earendel-builds/release-060-rc20-7b8151c2c/Earendel-0.6.0-rc.20.zip`, 2,942,906,245
  bytes, sha256 `1ddb31305005083e6c80d5e4b3a83f0d52f36d74c2aa841f0df04eddbd0c761a` (recomputed, matches the .sha256).
- Checked on the app extracted from that zip (scratchpad `zipcheck3/check.txt`): 0.6.0-rc.20,
  `com.formray.earendel.shell`; `codesign --verify --deep --strict` ok; `stapler validate` «The validate action
  worked!»; `spctl -a -vv` «accepted, source=Notarized Developer ID, origin=Developer ID Application: Giuseppe Albrizio
  (G82L8GHKMW)»; INSTRUCTIONS line 1 «Earendel 0.6.0-rc.20»; notary log «Accepted / Ready for distribution», the same
  10 joblib test-pickle warnings.
- Live on this build: the two final upgrades from rc.18 (section «Bug 5 live», up6 and up7) and a smoke on the
  upgraded up7 home (rc20d.app, port 47441, Playwright's Chromium, 20:20-20:24): «Quanto fa 37 per 43?» → «1591» in
  6.1 s, stored as a thinking part and one text part «1591» (no empty part, no stray text); «In two sentences, why does
  ice float on water?» → right, 2.1 s; `inputs/varco.png` «What do you see in this picture? Read any text on it.» →
  VARCO 38, «Ritiro merci», orange arrow left, purple box, 18.1 s (it adds an unasked claim about «Italian railway
  terminology»); Settings › Models at 800 px: the four tabs on one row at y 1221, none cut, «Sort» and «Find a model»
  below at 1271/1276, no overlap (screenshot scratchpad `smoke-tabs-800.png`). Real profile unchanged at quit; swap
  23.10 → 25.95 GB used (total 24.6 → 27.6 GB). Everything else in «Live» ran on d29f5cb11, 943e72e08 or 73c86a980, as
  each row says; CASES, the ten requests, the idle wait and the first view_image were not run again on 7b8151c2c.

### Rebuild at 943e72e08 — superseded, do not hand over

- 943e72e08 = d29f5cb11 + the three fixes below (8f4964568, 9ef85b84e, 943e72e08) + the isolated-launch guard. The
  version stays 0.6.0-rc.20 and the CHANGELOG keeps one rc.20 section (my decision: the d29f5cb11 zip never left this
  Mac). Commits after it (cd291e9ab, 51988a8f0 and this doc) change only CHANGELOG.md and this file.
- chat-ui built 16:56:09, app built by 17:04:02, notarization id 96bf27e2-403c-4da2-8fa2-8880a93b44d8 Accepted,
  stapled 17:38:16.
- Delivery: `/Volumes/M2 990 PRO/Earendel-builds/release-060-rc20-943e72e08/Earendel-0.6.0-rc.20.zip`, 2,942,870,369
  bytes, sha256 `d9d70f6363f688b32adaa62feee5c8b1e9be47d242f196214fbcc32720d8c000` (recomputed, matches the .sha256).
- Checked on the app extracted from that zip (scratchpad `zipcheck2/check.txt`): 0.6.0-rc.20; `codesign --verify
  --deep --strict` ok; `stapler validate` «The validate action worked!»; `spctl -a -vv` «accepted, source=Notarized
  Developer ID, origin=Developer ID Application: Giuseppe Albrizio (G82L8GHKMW)»; INSTRUCTIONS line 1 «Earendel
  0.6.0-rc.20»; notary log «Accepted / Ready for distribution», the same 10 joblib test-pickle warnings as below.
- The live retests below marked «rebuild» ran on `rc20b.app`, an APFS clone of this build's app before stapling
  (same code; re-signed ad hoc as each copy is).

### First build d29f5cb11 — superseded, do not hand over

- Commit d29f5cb11 (`chore(release): 0.6.0-rc.20`: VERSION, chat-ui package, shell Cargo, tauri.conf, CHANGELOG
  date). Build 15:43-15:54, notarization submitted 15:56:55 (id 1d9e3e65-0af5-4a81-ad97-65e675eb7a92), Accepted
  16:28, stapled 16:30.
- Delivery: `/Volumes/M2 990 PRO/Earendel-builds/release-060-rc20-d29f5cb11/Earendel-0.6.0-rc.20.zip`, 2,942,868,284
  bytes, sha256 `20754dbdac34b83576a15bb105531e961f89f0db0e28cae1ce52201a108c2f0a` (recomputed, matches the .sha256).
- Checked on the app extracted from the zip itself (scratchpad `zipcheck/`): Info.plist 0.6.0-rc.20,
  `com.formray.earendel.shell`; INSTRUCTIONS.txt line 1 «Earendel 0.6.0-rc.20»; `codesign --verify --deep --strict`
  ok; `stapler validate` «The validate action worked!»; `spctl -a -vv` «accepted, source=Notarized Developer ID,
  origin=Developer ID Application: Giuseppe Albrizio (G82L8GHKMW)».
- Notary log read (`notarytool log`): «Accepted / Ready for distribution»; 10 warnings, all «archive could not be
  unpacked» for `open-webui/site-packages/joblib/test/data/*.gz` (test pickles of a bundled library, no executables).
- `scripts/check.sh` on 2a4164d63 (d29f5cb11 + the isolated-launch guard and its test): 48 PASS, 0 FAIL, rc=0;
  Python 982 tests, Rust host 3860 passed. Log: scratchpad `check-2a4164d63.log`.
- **`scripts/check.sh` on 7b8151c2c (the delivery's code):** 47 PASS, 0 FAIL, rc=0; Rust host 3868 passed. The one
  step fewer is `chat-ui-install`, which runs only when `package-lock.json` is newer than the installed copy
  (`check.sh:90`). Log: `/private/tmp/claude-501/s/096994099606/scratchpad/check-7b8151c2c.log`, copy in the
  coordinator's notes folder.

## Live

Every row says which build it ran on. «rc.20 (d29f5cb11)» is the first notarized zip; the fixes below need the
rebuild (section «Rebuild»). Copies run with `shell/dev-checks/isolated-launch.sh`: own bundle id (ad hoc), own HOME,
CFFIXED_USER_HOME and support folder, own engine on 11434 (refused when taken). Everyday apps open throughout:
Finder, Claude, Chrome, ghostty, TextEdit, Orca, Cursor, Notes, Spark, Acrobat (`memory_pressure` 18 % free).

### Upgrade rc.18 (1b56972a3) → rc.20 (d29f5cb11), same home, port 47441 — pass, with one finding

- rc.18 launched on a fresh home: Qwen4 35B-A3B loaded at 256K (swap 16.0 → 23.05 GB at that load), answered «391» to
  «Quanto fa 17 per 23?». Quit: «the real profile did not change» at quit and after.
- rc.20 launched on the same home at 16:34:44. The two missing projectors downloaded by themselves with a percentage:
  Gemma 4 E4B's 93.7 % at 16:35:08, done 16:35:28; Qwen4's 98.8 % at 16:35:10, done 16:35:30; every row then
  «usable: true». Status bar during it: «Arc Light · 99% · 26.3 MB/s · less than a minute · 1 more». The rc.18 chat
  survived. **Not verified:** «usable while it downloads» beyond the page loading at 99.7 % and the `usable` flag —
  the first message went at 16:35:36, after the downloads ended (they took 20 s); the percentage in the Settings ›
  Models row was not seen.
- **Bug 5 (first recorded here as «the swap rule, a product decision, not fixed»; decisione del coordinatore,
  2026-12-11: «è un bug della guardia, non una regola da tenere»); first fix 73c86a980 failed live, fixed in
  da4a86afd (section «Bug 5 live»):** after the projector
  arrived, Qwen4 reloaded at **64K instead of 256K**. The chat said: «Arc Heavy is working with Qwen4 35B-A3B at a
  64K window instead of 256K, because macOS has 47.2 GB free and 256K needs 50.1.» Cause: swap counted as growing
  (Qwen4's own first load ≈ 30 s before), so the 5 GB margin applied. Without that margin 256K fit the same reading
  (45.1 + 2.0 = 47.1 ≤ 47.2). It went back to 256K only after a switch to Inkling and back. The fix: the guard's
  window starts when the engine's last load or unload began or ended, with swap's reading then as its base, and
  counts nothing while the engine loads; a model made smaller by the guard alone is unloaded and loaded again at
  the largest window that fits once swap has been steady for the guard's window, no job is open and nothing runs on
  it, and its next answer says so. Tests: `load_window.rs` (both cases; outside growth still trips the guard),
  `facade.rs` `heavy_made_smaller_by_the_swap_guard_alone_goes_back_to_its_window_once_swap_is_steady` (fails
  without the reaper step). That fix measured from the moment the router said «loaded»; live, swap kept growing
  2-6 s after it (section «Bug 5 live»).
- Console: favicon 504; 404 on `/earendel/chat/v1/git/status` for a chat with no project (minor, not fixed).

### Memory in real use (upgrade home, rc.20 d29f5cb11) — pass, no swap-guard refusal

| Step | Time | Window | Swap (GB) | Result |
|---|---|---|---|---|
| Qwen4: TCP vs UDP | 4.0 s | 64K (see finding) | 21.34 → 21.07 | right |
| Qwen4: palindrome function | 9.6 s | 64K | | right |
| Qwen4: explain it | 3.0 s | 64K | | right |
| Switch to Inkling 2 Mini, ask | 99.7 s (thought 91 s; level switch 17.4 s) | 256K | 21.07 → 20.96 | answer had a wrong example («Anna anna?» → True) |
| Back to Qwen4, ask | 38.9 s (switch 26.5 s) | 256K («44.8 GB read, 52.9 by macOS») | → 22.96 (+2.0 at the load) | right |
| Idle 16:41:05 → 16:51:06, then «capitale dell'Australia» | ≈ 9 s | 256K, `expires_at` 2318 | 23.39 → 23.35 | right (Canberra) |

- No swap-guard refusal at any step. Settings › Models showed, with Qwen4 loaded and these apps open: «Libera adesso
  0,0 GB» and the alert «Swap quasi pieno: macOS ne usa 23,3 GB su 25,0. Il Mac rallenta; chiudi qualche app o un
  modello.»
- Model menu after the switch: Inkling «in memory», Qwen4 «ready, loads when used»: the stale «in memory» fix holds live.

### Settings › Models at 1440, 1024, 800 px (rc.20 d29f5cb11) — fail, fixed (retest on the rebuild)

- Info panel EN «Most on this Mac 256K / Now 256K», IT «Al massimo su questo Mac / Adesso / adesso non entra»; after
  the 64K load the row said «now 64K». The table scrolls sideways below 1440.
- **Bug 1:** names were cut at every width, and at 1440 the table overflowed its 718 px box by 16 px. Fixed in
  8f4964568 (name wraps; model column 144 px; tests).
- **Bug 2:** «adesso non entra» for Qwen3.6 35B-A3B MTP (43.3 GB) while Qwen4 (same router id
  `qwen3.6-35b-coding`) was loaded: the trial marked the id unloaded, so Qwen4's memory never counted as freed.
  Fixed in 9ef85b84e. Its test (`the_models_page_counts_the_loaded_level_as_leaving_for_a_choice_of_the_same_level`)
  fails without the fix and passes with it. The test world first had 12 GB free, where the MTP truly does not fit
  even with Qwen4 gone (12 + 29 − 2 < 43.3); it now has 20 GB free. **Not verified live:** on this Mac the MTP row
  (43.3 GB) is larger than Qwen4's 42.0, so with swap growing «non entra» can be the right answer; the retest records
  the row and the memory reading, not only the label.

### Web search (rc.20 d29f5cb11) — fail, fixed (retest on the rebuild); one claim corrected

- The host default is on after the upgrade (`/settings` `web_search_default: true`; rc.18 had recorded no «off»).
- The 0.6 chat's Settings have **no switch** for the default: searching Settings for «web», «ricerca» gives «Nessun
  risultato». Only the composer's per-chat «Web» button exists. The CHANGELOG said «If you turned web search off in
  Settings, it stays off»; reworded in 943e72e08, then corrected again: my first rewording said an imported settings
  file can carry the default, but `settings/archive.ts` does not import `web_search_default`. Only `PATCH /settings`
  sets it (recorded as `web_search_chosen`). **Not verified:** whether 0.5 had such a Settings switch. **Open item for
  Giuseppe:** a Settings switch for the default (0.6 parity) is not built.
- Per-chat off, new chat: «Qual è l'ultima versione stabile di Go?» went without a search; Arc said it could not
  check online and guessed «Go 1.27» (truth 1.27.5), ≈ 12 s. **Bug 3:** the chat it made then showed web search on
  again, so its next message would search. Fixed in 943e72e08 (test `state/submit.test.ts`).
- Per-chat off, existing chat: stays off after a send («E quella di Rust?» → no search, «1.9x … 1.93», truth 1.100.1).
- These chip states were read through Playwright's browser, whose storage is not the app window's (WKWebView).

### Retests on the rebuild (943e72e08), fresh home, EN UI, port 47451

- **Settings › Models — fail, fixed (bug 4), then pass.** At 1440 px the table fills its 792 px box (the browser
  viewport's dialog is wider than the 718 px the test assumes for the app window; the table's minimum is ≤ 718), no
  sideways scroll. At 1024 «Local copy» is behind the sideways scroll; at 800 «Disk», «Context», «Quant.» and «Local
  copy» are (box 432 px; Model, Role, RAM visible). **Bug 4:** at 800 px «Sort» and «Find a model» were drawn over the
  «Downloading» and «Incompatible» tabs (the tabs' box shrank below its labels). Fixed in 205521790 (test in
  `ModelLibrary.test.tsx`); the layout checked live by applying the new class in the running page (tabs one line,
  «Sort» below them, no overlap). Retest on the 73c86a980 build (which carries it), Settings › Models through the
  Settings button: 800 px tabs at y 1221, «Sort» and «Find a model» below at 1271-1276, no overlap, no tab cut;
  1024 «Find a model» below, «Sort» beside the tabs at x 875, no overlap; 1440 all on one row, no overlap — pass. Not looked
  into: the Heavy card reads «51.6 GB» for Qwen4 while the page says «In use by models 42.0 GB» and `/machine` 45.13.
  No model name cut at any width (Inkling 2 Mini, Inkling 2 Mini IQ4_NL,
  Qwen4 35B-A3B, Qwen3.6 35B-A3B MTP). With Qwen4 loaded (45.13 GB used, budget 53.52, swap 26.4 of 27.9 GB, «almost
  full»), the Qwen3.6 35B-A3B MTP row reads 256K and the catalog says `fits: true, window_now: 262144` (bug 2 fixed live).
- **Web search — pass.** New chat, «Web» turned off, sent «Name one river that flows through Prague» (5.0 s, Vltava,
  no search): the chat it made keeps web search off, after the send and after a reload (bug 3 fixed live).
  Default off through `PATCH /settings {web_search_default:false}`: a new chat's «Web» is off; after quitting and
  relaunching the copy on the same home, `/settings` still says `false` and a new chat's «Web» is still off. Then set
  back to on. Still no Settings switch (open item above).
- **Strings:** EN and IT read live on the model menu («ready, loads when used» / «pronto, si carica quando serve»,
  «in memory» / «in memoria»), the turn footer («Thought for» / «Ha pensato per», «Answer complete» / «Risposta
  completa», «Searched the web» / «Ha cercato sul web», «1 Source» / «1 fonte»), and the Settings › Models panel
  (earlier, d29f5cb11). Pass for what was seen; not every string of every page.
- **Projector download chip — not verified.** In the fresh home the Qwen4 projector downloaded by itself in under
  a minute, before the chat was reachable (17:05 vs 17:05:30); the chip with its percentage
  (`chat-ui/src/ui/Composer.tsx:853`) was never on screen, nor the Settings row percentage. Same in the upgrade run.

### Five new requests, EN UI (rebuild, Qwen4 35B-A3B, fresh home) — pass, 5/5 right

| # | Request | Route | Time | Answer |
|---|---|---|---|---|
| 1 | mutex vs semaphore | chat | ≈ 13 s | right |
| 2 | word-count tool on `inputs/words/notes.txt` | job | 1 min 03 s | «the 7, river 3, and 2»; I ran the delivered tool myself: same |
| 3 | photo `varco.png` | chat | ≈ 12 s | VARCO 38, Ritiro merci, arrow left |
| 4 | `rental.docx` | chat | ≈ 50 s (thought 52 s) | 19 March 2027, £30/day, £400 deposit, with source |
| 5 | latest Go, web | chat | ≈ 13 s | «Searched the web · Read a web page», Go 1.27.5 (2026-12-04) |

### Five new requests, IT UI (rebuild, Qwen4, same home after a restart) — pass, 5/5 right

| # | Request | Route | Time | Answer |
|---|---|---|---|---|
| 1 | perché il pane raffermo diventa duro | chat | 8.6 s | right (retrogradazione dell'amido) |
| 2 | contaparole su `inputs/testo/appunti.txt` | job (8 steps, 57 s) | 73.2 s | il 6, gatto 3, e 3; I ran `conta_parole.py` myself: same |
| 3 | foto `varco.png` | chat | 16.6 s | «VARCO 38», «Ritiro merci», freccia verso sinistra |
| 4 | `noleggio.docx` | chat | 15.1 s | 14 febbraio 2027; 3 × 25 € penale + 3 × 48 € canone; cauzione 350 € |
| 5 | ultima Rust stabile, in rete | chat | 7.5 s | «Ha cercato sul web», 1.100.1 (27 novembre 2026) |

### CASES.md A1–A10 (rebuild, fresh home) — pass, 20/20 right

A9 used a simulated paste (a `ClipboardEvent` carrying the file), A10 a simulated drop (`DragEvent`s on the page):
Playwright cannot press a real ⌘V or drag from Finder. The thumbnail (A9) and the file chip (A10) showed. rc.18 has
recorded results only for A1, A2, A3, A8 (rc20-native-vision.md: A1 and A8 failed `local_model_unreachable`, A2/A3
right in 37.4 / 2.1 s).

| Case | Qwen4 35B-A3B (s) | Inkling 2 Mini (s) | Answer (both) |
|---|---|---|---|
| A1 shapes | ≈ 6 | 42.6 (includes the switch to Inkling) | red circle, blue square, green triangle |
| A2 receipt | ≈ 8-10 | 12.0 | 71.70 EUR, 3 lamps |
| A3 follow-up | ≈ 8-10 | 7.5 | 12.00 EUR |
| A4 PDF | 23.1 | 35.6 | Ines Moreau, pump 3, 14 Aug 2026 |
| A5 docx, IT question | 9.5 | 30.1 | right summary in Italian |
| A6 CSV | 9.5 | 27.6 | 163 |
| A7 archive.txt (194 KB) | **531.4** (thought 8 min 51 s) | 99.8 (thought 1 min 27 s, searched the document) | 212 barrels of olive oil, Porto Vecchio |
| A8 picture + CSV | 7.5 | 11.0 | 4471; April, 93 |
| A9 paste | ≈ 5.7 | 5.5 | blue |
| A10 drop | 23.1 | 32.1 | 6 hours |

- A2/A3 Qwen4 times are approximate: that run's script returned early on a file-picker modal.
- **Finding (not root-caused):** A7 on Qwen4 at «High» thought for almost 9 minutes; Inkling at «Medium» answered in
  100 s. No time cap cuts a model (founder decision), so it is right but very slow.
- Memory during the Inkling cases (no refusal): the document index waited once, with the sentence «Documents is
  waiting for the Mac to free memory: swap grew by 1.5 GB recently (it needs 8.8 GB including the margin, macOS has
  5.0 free)», then «loads after waiting 40 s for swap to settle». Inkling then loaded at 256K («51.4 GB read, 55.7 by
  macOS, swap grew 1.9 GB in the last minute; 256K needs 45.6 with 51.4 free»). Swap 25.16 GB before the switch,
  23.80 after the cases. Model menu before the switch: Qwen4 «in memory», Inkling and Gemma «ready, loads when used».

### First view_image in a job, about 2 min after launch, fresh home with every projector (rebuild) — pass

- Launched 17:56:33 on a new home with `models/` (all projectors present), port 47461; OCR warmed in 47.3 s; job sent
  17:58:33 («Make a tiny Python script that saves a 64×64 PNG in one solid colour, run it, then view the image itself
  and tell me the colour you see in it»).
- view_image on `build/solid.png`: 2.5 s (journal intent 16:59:20.685Z → result 16:59:23.175Z). The job delivered in
  57.2 s. The model wrote (70, 130, 180) and saw «a solid, uniform medium-dark blue»: right.
- An earlier run (17:06, home without the Qwen4 projector at start) took 11.6 s for the same call, including a Qwen4
  reload with the projector that my test had held back; its first call was refused with `image_outside_build`
  (picture saved in the project root), then the model copied it to `build/` and looked again.
- **Finding (not fixed, delivery wording is not an rc.20 change):** the person asked for the colour, but the chat's
  delivery shows only «Done. It is a command-line program in Python. To use it: …»; the colour is in the job's
  finish summary, not on screen. A chat follow-up then said it «can't render the PNG visually» (chat mode has no
  view_image) and guessed from the code.

### Every copy's quit check

- Upgrade (47441), fresh (47451, twice), fresh3 (47461): «ok: the real profile did not change (at-quit)» and
  «(after)». 11434 free after each; no llama-server left. Nothing in `/Volumes/M2 990 PRO/Earendel-models` newer than
  the marker taken before the first launch.

## Bug 5 live: rc.18 → rc.20 upgrades on 73c86a980 (Qwen4, projectors moved aside, port 47441)

Each run: a fresh home started by rc.18 1b56972a3 (one question, Qwen4 at 256K), quit, then rc.20 on the same home
with the Qwen4 and Gemma projectors moved aside (`models-up2`, an APFS clone of `models`), so rc.20 downloads them
and loads Qwen4 again with its projector. Swap read by `sysctl vm.swapusage`, every 4 s in up2, every 1 s in up3/up4.

| Run | First load «ready» | Swap after it | Reload decision | Window before → after |
|---|---|---|---|---|
| up2 | never: still loading when the projector came (router force-killed it at 18:41:04) | flat or falling until the decision; +0.99 GB 18:41:10-14, after it | 18:41:04 | rc.18 256K → **256K**; precondition not reproduced (no growth before the decision) |
| up3 | 18:48:41 | +0.53 GB by 18:48:45 (25338.12 → 25866.94 MiB), then falling | 18:48:57, counted 0.504 GB (25818.94 − 25338.12 MiB) | rc.18 256K → **96K** («47.4 GB free, 256K needs 50.1»): **fail of 73c86a980** |
| up4 | 19:00:15 | +0.44 GB by 19:00:17, under the 0.5 threshold | 19:00:31 | rc.18 256K → **256K**; growth under the threshold, proves nothing either way |
| up5 | 19:15:36 | +0.24 GB at 19:15:37, then flat | 19:15:51 | rc.18 256K → **256K**; under the threshold; after the reload («ready» 19:15:52) +0.38 GB at 19:15:58 |
| up6, **7b8151c2c** | never: still loading when the projector came (force-killed) | +1.2 GB at 19:31:36 while it loaded | 19:31:37 | rc.18 256K → **256K**; precondition not reproduced. After the reload («ready» 19:31:43): +1.4 GB at 19:31:43 and +1.7 GB at 19:31:44, then ±0.3 GB until 19:32:13 |
| up7, **7b8151c2c** | 19:35:03 | +0.08 GB at 19:35:04 | 19:35:06 | rc.18 256K → **256K**; first load completed but its tail stayed under 0.5 GB: precondition not reproduced. Around the reload +0.43 GB at 19:35:12-13, then falling |

- Cause of the fail: macOS goes on paging out for 1-6 s after the router reports a model ready (tails: +0.99,
  +0.53, +0.44, +0.19, +0.24, +0.38 GB). First fix da4a86afd: a 10 s grace of its own. **Coordinator's decision
  (2026-12-11):** the grace is `FacadeConfig::pressure_settle` (60 s, already «pressure this long after a load is the
  load's own»), not a new constant: 10 s against a 2-6 s tail measured once is a thin margin. Done in cf79b7d4d: no
  swap growth counts for 60 s after the engine's own load or unload, the base is the first reading after it. **A load
  planned inside the grace is not guarded:** a model switch, an upgrade's reload, the widen's reload. A window the
  guard made smaller grows back only after a whole steady window after the grace (60 + 60 s). Tests in
  `load_window.rs`: outside growth that starts in the grace and goes on after it still trips; a switch (unload, then
  a load) counts from the last change; facade `the_swap_guards_grace_after_an_own_load_is_the_pressure_settle`
  (failed with the 10 s constant). Test `swap_still_pushed_out_seconds_after_the_router_says_loaded_is_the_loads_own`
  replays the up3 series (failed with 0.504 GB before the fix). Five facade tests whose story has swap grow after
  the grace now set `pressure_settle` to zero, as they already set `swap_window` short, and the two widen tests set it
  to 300 ms; their assertions are unchanged.
- **Part 2 (window grows back), live on 73c86a980, up3 — pass for the reload, not verified for the sentence.** 96K
  load done 18:48:58; last swap growth sample 18:48:45; 18:50:03 «qwen3.6-35b-coding unloaded to load again at
  262144 instead of 98304: swap steady for 60 s, idle, …» (65 s after the 96K load, 78 s after the last growth);
  18:50:04 «loads at its planned window of 262144 again (was 98304)», «loaded again (45.1 GB)»; llama-server
  `n_ctx_slot = 262144`. How long the model was missing is between 1 s (engine.log) and 5 s (llama-server's instance
  time); not established. A request sent in that gap: **not verified** live or by a test; by the code it waits (the
  widen's unload, the rewarm's load and a request's decision take the same `room` lock, so the request finds the
  model loaded or loads it itself).
- **The sentence in chat: not seen.** The next message was «What is 31 times 29?»: the engine sent the note (taken:
  a later direct call got no note), but the host's outlet replaces the whole answer with the calculator's verified
  value (`host/crates/chat_tools/src/outlet.rs:713`), so the note left an empty text part. **Bug 6 (coordinator:
  a bug for rc.20), fixed in 7b8151c2c, by test only, not seen live** (no window change happened on the final build):
  the engine's lines in front of a verified calculation stay, only the model's prose is replaced (test
  `a_verified_value_replaces_the_models_prose_and_keeps_the_engines_lines`, failed before). The engine writes its notes
  as `_…_` then a blank line (`policy.rs:430`, `downloading_chat_note`), and `runner.rs` `last_step` joins the text
  parts with nothing between, so the note reaches the outlet as the first paragraph. Limit: a model answer that itself
  starts with a whole paragraph in italics keeps that paragraph in front of the value. Live on 7b8151c2c, a plain
  calculation is stored as «1591» alone.
  One more try on 73c86a980 (up5) for the sentence with a question that is not a calculation: the reload landed at
  256K, so there was nothing to grow back. **Frase non vista dal vivo** (IT and EN); its wording is checked only by
  tests (`load_window.rs`, `facade.rs`).
- **Never between an answer's rounds:** a chat turn that calls tools asks the model again after each tool, with
  nothing in flight between. Fixed in da4a86afd (widen also needs no request started on the model within the guard's
  window); facade test `heavy_made_smaller_by_the_swap_guard_does_not_go_back_between_the_rounds_of_an_answer`
  (failed before). Test only.
- After da4a86afd the guard no longer shrinks on this upgrade, so part 2 cannot be shown live again; its live evidence
  is the 73c86a980 run above, and da4a86afd adds only the request-age condition to that code.
- **Final build 7b8151c2c, two attempts (I stopped at two, my own choice; the coordinator's limit is on tuning the guard, not on runs): 256K both times, and in neither did swap grow more than
  0.5 GB between a completed first load and the reload decision.** So the fix is not proven live; the deterministic
  proof is the replay of the up3 series. Tails measured against the 60 s grace: every growth tied to a load came within
  0-6 s of its «ready» (largest +3.1 GB in 2 s, up6); later moves stayed within ±0.3 GB (up6: +0.26 GB 20 s and
  +0.22 GB 27 s after «ready»), all inside the 60 s grace. The upgrade copy up7 lost its launcher (stopped together with my waiting command); the app and
  engine were gone, 11434 free, and the real-profile check run by hand against its `before.txt` found no change.
- Picture in the upgraded home (up2, 73c86a980, Qwen4 with its downloaded projector): `inputs/varco.png`, «Cosa vedi in
  questa immagine?» — 20.6 s, «VARCO 38», «Ritiro merci», orange arrow to the left, purple box — right (first word
  «Veo» for «Vedo»).
- Swap: up2 23.48 GB before rc.18 → 25.69 after rc.20 quit (macOS added a swap file, total 24.6 → 26.6 GB); up3
  25.81 before rc.20.

## Test copies and files left (Giuseppe decides; nothing removed)

- `/Volumes/M2 990 PRO/Earendel-walk/rc20-gate/` — `models/` (APFS clone of Earendel-models), `models-noproj/`
  (clone with the Qwen4 projector moved out to `held-noproj/`; the copy then downloaded it again into
  `models-noproj/`), `held-noproj/`, `rc18.app`, `rc20.app` (d29f5cb11), `rc20b.app` (clone of the 943e72e08 build),
  `inputs/`, test homes `run-up/` (rc.18 → rc.20), `run-fresh/`, `run-fresh3/`, launch logs and markers.
- Same folder, added for bug 5: `models-up2/` (clone of `models`; the copies downloaded the Qwen4 and Gemma
  projectors into it again three times, the last copies are there now), `held-up2/`, `held-up3/`, `held-up4/` (the
  projectors moved aside each time), `rc20c.app` (clone of the 73c86a980 build), homes `run-up2/`, `run-up3/`,
  `run-up4/`, logs `launch-up*-*.log`, `up2-*`, `up3-*`, `up4-*` (timed engine logs and swap series), markers.
- `/Volumes/M2 990 PRO/Earendel-builds/release-060-rc20-205521790/` — a build stopped half way (no zip).
- `/Volumes/M2 990 PRO/Earendel-builds/release-060-rc20-73c86a980/` — built, notarization stopped before the result
  (superseded; no zip). `release-060-rc20-da4a86afd/` — build stopped half way (superseded; no zip).
- Same walk folder: `rc20d.app` (clone of the 7b8151c2c build), homes `run-up5/`, `run-up6/`, `run-up7/`,
  `held-up5/`, `held-up6/`, `held-up7/` (projectors moved aside; the copies downloaded them into `models-up2/` again),
  logs `launch-up5..7-*.log`, `up5..7-20-*` (timed engine logs, swap series), `run-up7/after-manual.txt`.
- `/Volumes/M2 990 PRO/Earendel-targets/rc20-gate/` — this session's cargo target.
- `/Volumes/M2 990 PRO/Earendel-builds/release-060-rc20-d29f5cb11/` and `release-060-rc20-943e72e08/` (both superseded,
  each with a notarized zip) and `release-060-rc20-7b8151c2c/` (the delivery).
- `~/Library/Preferences/com.formray.earendel.isolated-launch-47441.plist` — written by the upgrade copy (dated
  2026-12-11 16:43). The 47451 and 47461 plists there are older (2026-12-09 16:56 and 2026-12-11 12:10): earlier
  sessions' copies on the same ports; my runs did not change their dates.
- Worktree `.playwright-mcp/` (gitignored): copies of the test inputs and screenshots `models-1440/1024/800.png`.
- Scratchpad `/private/tmp/claude-501/s/096994099606/scratchpad/`: `zipcheck/`, `zipcheck2/`, `zipcheck3/` (extracted
  apps, about 3 GB each), logs, `smoke-tabs-800.png`. Walk folder: `launch-smoke.log`, `quit-smoke`.
