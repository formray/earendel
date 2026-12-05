# Progress — session log

One entry per session, the most recent at the top, at most ten lines: date, task, what changed,
measured result, next step. The log is in English from 2026-11-29; it keeps the ten most recent
entries of the earlier Italian log, translated.

## 2026-12-05 — 0.5.0 delivered: build 35c3caec8, used by hand (coordinator, ai/050-integration)
- Founder: stop the long automated rounds; use the app like a person. 13 requests clicked on the real screen, each answer checked against the file or by hand.
- Fixed from that use: the table guard refused a difference of two verified totals (f36f87c2a); «scrivimi uno script … provalo» went to a one-off command (c9f784142, routing 276/282 vs 264/278); ensurepip bytecode written into the signed app; an Excel 0.032 became 32 (969acd94e); Earendel's own texts followed the request's language instead of the app's (35c3caec8, founder rule).
- 35c3caec8 notarized and verified; live: Italian script request on the English app, every app line English, script right, 1 min 58 s.
- Known limit: a 240-row computed spreadsheet takes 7–18 min and the model writes wrong formulas (LEARNINGS).
- Next: merge to main (blocked by an uncommitted AGENTS.md edit in the main checkout), restart 0.6.0 toward one usable signed build.

## 2026-12-05 — The composer's reasoning menu follows the shown model (claude/050-thinking-menu-cf9f19)
- Cause, read from the real page through a probe copy of 37050e03a: on a new chat, Open WebUI had removed `sessionStorage.selectedModels`, so the menu found no model and fell back to Automatico/On for every model.
- Fix: `loader.js` reads the selector's shown name and looks it up in `/api/models`; the key is the fallback. New test `test_composer_thinking_selected.cjs` (failed before the fix).
- Live inventory rows F-015…F-020 rewritten for today's menu (levels from /earendel/reasoning, switch, carry-over, applied effort, «Gestito dal modello»). Live on the fixed copy: 6/6 PASS, including F-019 with the engine's record level=effort=medium for Arc Heavy. On the original loader, F-015 and F-020 FAIL. A saved Medium survives quitting and relaunching the app (repair waits for the shown model).
- Next: the same rows on the next candidate; the cloud-project draft's `selected()` still reads the key.

## 2026-12-05 — Qwen4 35B-A3B Heavy, Inkling 2 Mini Medium in the 0.5.0 catalog (S1, ai/llama-v111-qwen4)

- Founder decisions: raise the limits, no more proof runs. Heavy is Qwen4 Q8_0 + MTP, ranked first. Medium is Inkling 2 Mini
  (same file, no download, jobs at «medium»). Qwen3.8 27B is an alternative. Caller names are unchanged; no migration needed.
- Memory fixes (aab42c72c): the fallback formula leaves out the host-side PLE table, and the probe uses «off» when «none» is refused.
- Catalog (1652ab79a): costs from llama-server's dry run, 41.38/40.29/39.21 GB at 256K/192K/128K. Reserve 34.5 → 32.5 %:
  the 64 GB budget goes 45.0 → 46.4. Picks on 16–48 GB are unchanged; 64, 96 and 128 GB now pick Qwen4 at 256K; 36 GB keeps its documents model.
- An offer counts as a level's own model only when the level runs it; a split file's quantization is now read.
- Next: the coordinator merges, builds and clicks the picture and document cases. Multi-file offers in Settings stay a ROADMAP follow-up.

## 2026-12-05 — Qwen4-35B-A3B Q8_0 quick test (S1, ai/llama-v111-qwen4)

- Own llama-server b12977 and a separate engine; app closed. Three quick-bench jobs, hidden verifiers, one run each.
- Default (high, no level sent): timesheet 1.2, hexdump 4.9, kmeans 4.6 min, all PASS. At «low»: 1.2, 4.6, 1.6 min, all PASS
  (Inkling 2 Mini at low: 4.5, 7.1, 5.7). Decode 57–58 tok/s at 64K and 256K from the external SSD (lower bound).
- Memory: 48.6 GB wired at 256K, no swap growth; the engine's 55.7 GB estimate refuses it on 64 GB (needed `memory_reserve_gb: 8`).
- Found: the engine's template probe sends `reasoning_effort: "none"`, which Qwen4 rejects (HTTP 500). Details: docs/models/qwen4-m2/README.md.
- Next: fix the memory estimate and the probe if Qwen4 goes into the catalog; defaults and catalog unchanged.

## 2026-12-05 (night) — 0.5.0 pictures and documents in the real window (coordinator, ai/050-integration)
- Candidate 4d74901b4 signed, notarized, stapled; Gatekeeper accepts it. Notes and checksum in docs/releases/0.5.0.md.
- Live kit fixed (f73c7d0b3): it read every answer as empty because the window is titled «‹session› / Earendel».
- Gate cases clicked in the real window: A1 shapes, A2 receipt, A4 PDF, A5 Word, A6 CSV passed.
- Two real faults found and fixed (37050e03a): a follow-up after a photo got HTTP 500 «image input is not
  supported» (Inkling has no projector; earlier turns came back with their photo), and a photo beside a CSV
  had its answer replaced by the table guard's refusal (the order number came from the photo).
- Next: the rebuilt candidate, A3 and A8 again, check.sh, merge to main, Qwen4 with S1. Speed lead: the chat
  route takes 20–35 s on 64 GB because Inkling reasons even at «none» (classifier 300–765 tokens).

## 2026-12-05 — 0.5.0 integration: reasoning default, fixes, gate cases (coordinator, ai/050-integration)

- Jobs work at «medium» on models with reasoning levels (Inkling 2 Mini, Qwen3.8); Impostazioni › Modelli names it «Medio (consigliato)» (65148e3f6, 55cf7e7f2). Founder decision after Inkling at «low» passed 5/5 quick-bench jobs in 32.8 min vs 118.7.
- S2's descriptor fix (passed fds arrive as 3, 4, … below the child's limit) merged and tested: sandbox and developer_api tests green; the old d10 failure does not recur with an isolated HOME.
- «Annulla gli altri file» listed a file changed outside Arc as going back; it now says it stays (cd7429e03, found by 6c).
- S3 merged: opt-in thinking budget (off by default; live checks on Gemma 4 E4B and Inkling pass), level results.
- Gate: `docs/0.5.0/gate/gate_attach_live.py` runs the picture and document cases A1-A8 through the live kit, first on 0.4.0 b17, then on the candidate.
- Next: final build, attachment cases on the candidate, check.sh, notarize, merge to main.

## 2026-12-05 — 0.5.0 session 3: reasoning window and the opt-in thinking budget

Inkling 2 Mini Q8_0, one run each, no job held for load (rows carry their load window): timesheet 18.1 min uncapped, 13.7 with a cap of 8192 thinking tokens, 4.5 at level «low»; at «low» hexdump 7.1 (19.7 uncapped), rate-limit 4.9, kmeans 5.7, page-replacement 10.7. All passed L3. The founder then set jobs to «medium» (integration 65148e3f6). The cap ships off by default: `EARENDEL_THINKING_BUDGET` or `"thinking_budget"` in developer settings (975ad4077). Live checks at a budget of 256: Gemma 4 E4B cut mid-thought, answered right, no hang (387 tokens against 700 uncapped). A short Inkling job delivered in 149 s, every generation request carried the budget. With the option off, no request carries it. Details: `docs/0.5.0/s3-thin-harness-progress.md`.

## 2026-12-04 — 0.5.0 session 3: thin harness

Branch `claude/050-thin-harness-b346f2`. The app's job plans in its first turn (separate brief only with `EARENDEL_BRIEF=1`); tolerant apply_edit (whitespace, indentation, quotes; never a similarity ratio) and a failed edit shows the current lines; 12 actions per turn (`EARENDEL_MAX_CALLS_PER_TURN`); a second program beside a page is noted, not refused; optional small toolset (`EARENDEL_TOOLSET=small`). Rejected: rewrite refusal at 1 (measured cases), reasoning by phase (actor reasoning is off: a budget caps nothing). `scripts/check.sh` green (Rust host 3024/3024). Not measured yet: quick-bench A/B per switch and five unseen chat requests, both waiting for the engine (sessions 1 and 4). Details: `docs/0.5.0/s3-thin-harness-progress.md`.

## 2026-12-04 — APFS workspace: folder clones for job start and builder copies (0.5.0 session 5)
- Branch claude/050-workspace-fed2d0. A job's start clones the project folder once (`.earendel/snapshots/<job>`) and keeps undo blobs only for changed files; file hashes persist between jobs (`.earendel/hashes-v1`); a builder's copy is one tree clone (open level only; fenced levels copy listed files); writers ask about one file; dispatch dedupe indexed.
- Django 5.1.4 (6,823 files, load 22–33): job start 1832 → ~230 ms, write call 394–462 → 222–286 ms, undo 727 → 300–570 ms, builder copy 407.8 s → 1.8–2.1 s. Small project unchanged. Evidence: docs/0.5.0/s5-workspace-progress.md.
- Live: real job (Inkling 2 Mini Q8_0) on a Django copy delivered, review 2 files, undo 202 ms, tree back to pristine. Its first run exposed a bug fixed here: the project archive read hidden sources with the fenced rule (`restricted_file`).
- HFS+ image: copy paths pass every undo/review/builder test. Next: finish's mandatory checks on large real repositories (session 3), ACP staging cap of 2000 files.

## 2026-12-04 — 0.5.0 measure: quick bench and Inkling Q8 baseline

Built the quick bench (`bench/quick/`: relay, per-job breakdown, compare, A/B across worktrees); bench jobs now keep the app's action journal. Added pinned Q4 test options in Settings and fixed i-quant names reading as no quantisation. Baseline Inkling 2 Mini Q8_0 at 256K on the M2 Max: 12/12 valid, 8/12 L3 pass, 6.2 h; Arc's thinking is 63 % of the wall time, its answer 15 %, its prefill 11 %. One job failed on an engine HTTP 500 caused by a malformed tool call resent in the history. Next: the IQ4_NL run after S3/S4's A/B windows. [Progress](0.5.0/measure-progress.md)

## 2026-12-03 (night) — RC7: Registro delivered on both Macs

Build 16 bounded Inkling's plan reasoning (31 minutes without an answer on builds 14–15); build 17 keeps stored
identifiers as text. Same Registro request, Inkling 2 Mini Q8, lowest reasoning, Web off: M2 Max 25 min 12 s, M4 Max
39 min 13 s, both 7/7 checks with IDs `01`…`05` kept. `check.sh` green (3,013 Rust tests). Published as
0.4.0-rc.7. Next: the five 0.5.0 sessions (measure, chat protocol, thin harness, engine, workspace), then the web
chat and the Tauri 2 shell. [Qualification](releases/qualification-0.4.0.md#rc7-for-apple-silicon)

## 2026-12-03 — Multi-file delivery

Reproduced the public RC6 Registro failure at routing and receipt reuse. The candidate corrects project dispatch, receipt conflicts, and presentation of the requested archive. The native download and extracted CLI are under qualification. [Evidence](releases/qualification-0.4.0.md#multi-file-delivery-reliability)

## 2026-12-03 — RC6 local model library and 128 GiB catalog

Integrated the reviewed native library and two optional Heavy offers with pinned artifacts. The catalog checks place both outside the 64 GiB budget and inside the 128 GiB budget at 32K. All 51 engine tests passed. Actual memory and tool use require a live trial. [Release notes](releases/0.4.0.md)

## 2026-12-03 — Apple Python project admission verified on the M4 Max

RC5 build 7 stopped at the Apple Python launcher before inference. Build 8 resolves Xcode’s interpreter. On the 128 GiB Mac, Arc Heavy delivered the requested Python script from one native chat submission. The downloaded file passed both input cases. [Qualification](releases/qualification-0.4.0.md#apple-developer-python-on-the-m4-max)

## 2026-12-03 — RC5 first-run selection verified on M4 Max

The untouched composer showed Arc Light on the clean 128 GiB profile while Arc Heavy downloaded at 54.5 MB/s. Disk growth confirmed the transfer. The personal profile was restored. [Qualification](releases/qualification-0.4.0.md)

## 2026-12-03 — RC5 first-run and Files fixes

Integrated the native Files update, first-run model suggestion and write-receipt count. Seven Files checks and 16 chat progress tests passed. The two explicit model trials on the M4 Max ran on RC4 build 6. [Qualification](releases/qualification-0.4.0.md)

## 2026-12-03 — RC4 candidate integration

Unified local model management and cloud provider navigation. Fixed stale transfer phases, duplicate download actions and progress after the first visible cloud reply. Source attachments now use the Files editor and HTML has an explicit browser action. Seven project-panel and three browser checks passed. The original 7,162-byte Mechazilla HTML opened from a fixture chat, matched its source and ran in the embedded browser. Next, verify and identify the final ZIP. [Qualification](releases/qualification-0.4.0.md)

## 2026-12-03 — RC3 chat composer

Shipped both project-selector positions with per-chat memory and web controls. Fixed the Settings breadcrumb stretching vertically on large displays. The production integration passed 2,985 Rust workspace tests, and the final text changes passed 34 Appearance and localization checks. Five native requests exercised chat responses, a TSV attachment and a Lua utility on the signed preflight. The final extracted RC3 passed Gatekeeper and opened on the 64 GB M2 Max. The next live check is installation on a clean Mac.

## 2026-12-02 — Coding and delivery on the M2 Max

On the notarized 6f1b4a77f build, Inkling delivered Bell Tower in 807 seconds. The downloaded Python game launched, reached victory and reset with R. A second request in that chat produced a working Lua tool in 441 seconds. The download was a four-member ZIP despite the request for just the Lua source. The tool passed three input cases after extraction. The corrected host and the reduced brief check are integrated for qualification. Next on the Mac are Bevy and matched Light/Medium coding trials.

## 2026-12-02 — Desired copies of existing sources

Replayed the RC2 Bevy source request on its eight-message branch with two project receipts. English and Italian copy requests delivered the current src/main.rs with all 8,585 original bytes for local and cloud selections. The replay detected no egress to a model, new job or workspace change. The next check is the native UI on an integrated build.

## 2026-12-02 — Saved attachments with Heavy unavailable

Replayed the same stopped-project turn with an empty engine catalog before and after the host change. The original 409 became an attachment with the same ID and 3,690 bytes in English and Italian. An isolated host test covers a missing file, an unrelated branch, a foreign account and ordinary work. Native UI qualification remains with release integration.

## 2026-12-02 — Cancelled edits and single-source delivery

The 2651356b0 Mac trial returned four files for a request for one Lua source. The targeted job regression now checks only the requested source and compares the delivered bytes. An isolated dispatch test reproduced the reuse of an edit stopped before a job existed. After the fix, the new edit uses completed instructions, while an explicit resume retains the interrupted edit. The 2,739-byte attachment replay also passed on both routes. The combined source is frozen at f8f3f2ab6. Its package, full gate, native trials and private export are tracked separately. [Qualification record](releases/qualification-0.4.0.md)

## 2026-12-02 — Signed source-transfer replay

- The 906af0e5e signed host passed seven HTTP transfer cases, including creating a source whose name already exists. The requested Bevy source matched all 8,585 bytes after upload and readback. The workspace and job receipts matched their initial state.
- Updated both entry-point assertions in the project-reference wiring test for the handover argument. All four reference tests passed. The full check now keeps Cargo's raw output alongside its summary.
- Native app acceptance and the private source update are pending. [Qualification record](releases/qualification-0.4.0.md)

## 2026-12-02 — Mixed-language delivery and cancelled instructions

The notarized ffa1 build delivered playable Python games with Inkling and GPT and a playable multi-file Bevy game. The Lua utility worked inside a Python folder, but finish checked Python and returned the game ZIP. Two existing-file requests started unwanted jobs, including one that replayed a cancelled edit. The replacement candidate combines handover preview, standalone output checking and cancelled-turn admission changes. Its full suite and signed build are running. Next, exercise the notarized replacement through the native chat.

## 2026-12-02 — On-device game and script delivery

The notarized 1fc0f3d8f ZIP delivered a playable GPT memory game and a single Lua script. The attempted parallel run stopped the local answer when the cloud answer was selected. Captured both message identities and job times, and reproduced a stale draft selection independently. The next ZIP needs concurrent actors in separate chats and a scoped Stop test. [Mac results](releases/qualification-0.4.0.md)

## 2026-12-02 — Cloud project consent before sending

- Added a composer preflight and a one-turn grant checked at project admission. Reproduced the 333-byte game request and the provider 429 with isolated fixtures. Integrated app qualification remains with the release coordinator.

## 2026-12-02 — technology choice in new developer jobs

- Traced the offline music tool from its route receipt through delivery of a Python CLI.
- Replayed the real request and checked open, explicitly constrained and existing projects on a private post-RC branch. [Evidence and qualification limits](research/technology-choice-2026-12-02.md).


## 2026-12-02 — qualify bounded line previews against 730a4c650

- Code `57803ed7f` shares a lazy splitter in diagnostics, input variants and job previews. The REA receipt sources keep their original bytes.
- All 69,875 outputs matched the baseline and Python. On a 1.25 MiB fixture the attachment prefix requested 877 bytes versus 4,195,089 before.
- Twelve targeted release tests passed. The central integration includes the code through `80ac61d9f`.
- Next: central qualification and the open R1–R8 gates inventoried in `docs/refactor/BASELINE.md`. Raw comparisons are in `output/r5-lines/`.

## 2026-12-02 — select the job opening's file listing in Rust

- Private commit `8c67d6d01` ranks paths directly by depth and input position, with a legacy string conversion for malformed or tagged values when depth matters.
- The 56 paired listings matched all 457,994 serialized bytes, including 17 errors. For an ordinary 1,024-path input the selection needed two allocator calls, down from 1,029.
- All seven complete job openings matched 134,751 bytes. Seven targeted tests passed before and after. The production commit is an ancestor of integration `9e9d1f9a2`.
- Evidence and limits are in `docs/refactor/BASELINE.md` and `output/r5-listing/`. Dynamic callbacks and persisted receipt replay remain open.

## 2026-12-02 — Select relevant checks for terminal projects

- The alpha's Lua totals project requested Python at first finish. Its downloaded script passed the unseen TSV with the local Lua interpreter.
- New terminal projects accept toolchains outside the profile catalog. Recognized script checks use actual source files, and project recipes retain precedence.
- An isolated job delivered a working Perl project at first finish. The real Lua parser accepted a valid source and rejected a syntax error. Integrated app qualification remains with the release coordinator.

## 2026-12-02 — Deliver Cargo projects with large local executables

- RC `d04d134f2ead`, Firefly job `20261202T111403779Z-f95c688b`: the first finish hit the archive read limit after compilation. The subsequent clean removed 8.1 GiB. Dependency-local toolchain selection then failed with E0514.
- The open checks preserve the Rust launchers. Build reports keep their exit code and identify a local executable that exceeds the download budget. The project ZIP excludes that binary.
- A scripted actor replayed the recovered Rust source and original finish through the real job runner offline. The first finish returned the four original files, all SHA-256 values matched, and all nine tests passed again from the extracted ZIP with a warm target. The local executable was 516,212,136 bytes. [Replay evidence](measurements/2026-12-bevy-cargo-handover.json).
- The complete branch check passed: 908 Python cases (30 skipped), 38 Node groups, the Rust SDK and 2,855 Rust workspace tests (zero retries). A fresh extraction rebuilt Firefly offline for macOS arm64; the 227-frame input replay and Metal texture captures showed all three collections, the win message and restart.
- An isolated Ubuntu ARM64 VM cold-built the same ZIP in 8m 15s and ran its unchanged graphical entry point under Xvfb. X11 key events produced scores 0–1–2–3, the victory message and a reset to 0 at the centre of the 900×700 window. All nine guest tests passed. The minimal guest required the Xcursor runtime.
- Next: integration and an unseen native chat trial on the signed candidate, owned by the coordinator.

## 2026-12-02 — Verify cloud fallback notices and refresh message headings

- Two isolated replays failed on `869e0982a`: a 429 after receipt claimed nothing left the Mac, and the loader kept an older cloud identity. Both fixes have loopback or simulated-DOM coverage.
- The coordinator owns integration and live verification on a signed candidate.

## 2026-12-02 — resolve a project’s local actor under memory pressure

- Reproduced the Heavy/Light mismatch from the native counter trial with an HTTP router fixture and a strict job reader. The fixed path selects Light before the stream, shows its identity, and keeps Heavy when it fits. The integrated app trial is next.

## 2026-12-02 — qualify the six remaining audited R3 sites

- Private code `86a831a0e` uses shared fields at admission, reopening and delivery. A resumed contract moves into the reopening function.
- Paired outputs matched for 136 reopened contracts, five scripted admission traces and 2,688 calls to the compiled delivery bridge in English and Italian.
- Across the reopening corpus the consumed-input path requested 50,581 bytes versus 1,150,821 before. All 136 retained-input cases kept their previous costs.
- Ten host tests passed on each revision, plus the new wire-order regression on the candidate. Evidence and limits are in `docs/refactor/BASELINE.md` and `output/r3-reopen/`.
- Next: central integration, complete gate, affected bench and native qualification.

## 2026-12-02 — qualify runner contract and check feedback after the frozen RC

- On `e763dd212`, the runner now moves its contract into the job and projects four ordered fields from immutable job inputs. MCP reads the selection error through the same contract type.
- All 179 paired result and rejection examples preserved 25,185 bytes. Moving 130 prepared inputs removed 3,454 allocations totalling 328,763 bytes at that call site.
- Check feedback reads the success field once. All 20 serialized examples retained their 3,207 bytes, including legacy values and Rust diagnostics.
- The combined code `71b0638ee` passed 29 targeted tests (6 core, 8 host, 15 job) with one offline Cargo worker. Evidence is in `output/r3-rc/`.
- Next: qualify the combined branch in the next integration window. Six audited production reads remain in admission, reopening and delivery. Persisted replay values remain an R5 dependency.

## 2026-12-02 — qualify the private Rust integration on the alpha base

- Code `6baf97930` contains the refactor, both model and generation labels, the small-context reserve, named handover checks, HTTPS retry and verified Qwen MTP downloads.
- An attachment workload measured 1,524 → 1,489 µs in the job. The 1 MiB tagged byte encoder used six allocations, down from 1,048,599.
- R1 has 101 fixed ordered examples, four clock-dependent outcomes and one defensive fallback. The 130 regenerated contracts retained all 81,598 wire bytes.
- The complete check passed. Python reported 908 tests with 30 skipped. All 38 Node groups, 14 Rust SDK tests and 2,842 workspace Rust tests passed with no Rust retries.
- Built and checksummed six release binaries, type-checked the Swift release entry point, and confirmed known contents and identical CLI replies on five real documents.
- Next: central signed-app qualification and affected same-model bench. Two later R3 commits stay on their own branch.

## 2026-12-02 — Recover historical fixes on the alpha base

- Compared 137 branch references with the alpha base. In the 41 branches reviewed individually, 35 of the 67 distinct commits already had a matching patch ID.
- Recovered four runtime fixes with regressions, synchronized the terminal interrupt smoke check and restored the native model controls to both user guides.
- Integration, the full gate and native trials remain with the release coordinator.

## 2026-12-01 — Keep literal chat input and in-flight job corrections

- A real chat inlet replay and direct budget checks reproduced six failures on the previous filter. All 53 targeted Python tests passed after the change.
- A Rust regression previously lost corrections once fifteen tool exchanges filled a 5,000-byte test window. It now retains both exactly once in arrival order, and reports an oversized view when the remaining content cannot fit.
- Next: run the full candidate gate and repeat file handoff in the signed app.

## 2026-12-01 — Explicit delivery paths and Inkling direct generation

- With identical inputs and seed, two direct Inkling runs with a synthetic zero reasoning budget produced zero bytes. Two runs using native Off produced working HTML in 50–64 seconds. The candidate now preserves the model-family control.
- The previous job selected a generic Python workspace for a request to download a game as one named HTML file. The same wording now resolves the named target in the native contract.
- On a CSV job replay, finish previously asked for Python source after the correct data was already written. The requested 62-byte CSV now passes its file check on the first finish and is delivered without the original 673-row input or a ZIP.
- Table calculations reject missing and ambiguous attachment names. A no-query preview can still return the first table with the list of available attachments.
- The native candidate delivered the self-contained flight game on its first answer in 541 seconds. The downloaded copy reached 300 points offline. Redelivery returned identical bytes but opened a new job, which remains a release blocker.

## 2026-12-01 — Repeat delivery of an existing attachment

- Reproduced the flight follow-up on the previous host using the native completion endpoint and saved branch structure. Seven English and Italian variants reopened work in the routing test.
- Kept the authenticated original-card path for repeat requests. The release check compares the card ID, classifier calls, dispatched jobs and the project tree. Signed-app replay remains pending.

## 2026-12-01 — Tool discovery and standalone attachments on the private candidate

- The Rust job records its offered tool names before inference and can discover eligible tools after initial routing.
- Inkling 2 Mini delivered five exact totals from 673 CSV records in 558 seconds and the requested PCM audio in 176 seconds. Both trials entered the job runner directly. The CSV request explicitly asked for tool discovery.
- All 22 inference calls kept the same 19 tool schemas. No matched baseline timing was recorded.
- During the flight demo, the first download lacked its vendored script. The attachment path now applies the existing offline HTML packager to supported scripts.
- On signed code `32eda00f3`, a new 284-byte project HTML produced an 805,970-byte download. Opened offline by itself, it showed the expected vector length 13 and made no external requests. Generation took 7 min 14 s and required stopping a filesystem search after 61 s.
- Next: qualify the efficiency changes, including generation without intervention, on the integrated Mac build.

## 2026-12-01 — Local alpha candidate 981d533bd

- Returned the original file from Project mode while another chat worked. The downloaded copy opened and matched the original, with identical project and journal snapshots.
- Verified long-writing status, playable MP4 and WAV, all three local slots, a replacement Heavy model after restart, a cloud reply and 16 panel layouts.
- One generated guide had 27 of 30 requested entries, 14,809 bytes against a 44 KB minimum, and an inappropriate food suggestion. Previous attachment previews persisted after switching chats.
- Automated checks passed. Python counted 903 cases with 30 skipped. All 38 Node suites, the Rust SDK and 2,782 Rust workspace tests passed.
- Next: repeat clean first-start and full acceptance on this revision. [Release evidence](releases/0.3.1-alpha.md)

## 2026-12-01 — Second Rust batch held outside the trial package

- Production tip 965d2383c preserves all 31 strengthened baseline cases and passes 510 job, 138 runtime, three runtime-object and eight table end-to-end tests.
- R1 has 94 ordered JSON examples, 11 stateful examples and one defensive fallback. The network-denial fixture was corrected against both hosts.
- A 1 MiB write used 2,124,567 fewer allocated bytes building assistant history and produced identical bytes.
- [R0–R8 status](refactor/BASELINE.md#r0r8-status-at-the-end-of-the-follow-up). Central session owns reopening integration, full checks, affected bench and live qualification.

## 2026-12-01 — Private Rust integration on the frozen delivery candidate

- Merged candidate 8f9c89112 and refactor d9cc6b5c3 privately at 2cdd1ac75.
- Preserved the candidate's HTML progress, media probe, print policy and complete set of job tests.
- Verified ten allowed or denied connector writes and an eleventh refusal. Eighteen additional Rust fixtures were exercised on the baseline.
- Compared 130 regenerated contracts and 2,640 history inputs. A 1,000-message history validation allocates 15 bytes after the change.
- [Evidence, stage limits and central integration gates](refactor/BASELINE.md#private-integration-on-the-frozen-december-1-candidate).

## 2026-12-01 — Cloud reply headings

- The engine reports the answering provider and model by assistant message ID. The loader uses the record on the live reply and after redraw.
- Regression tests failed on the candidate and passed with the fix, including a simulated ChatGPT response and local fallback. The central session owns integration and live verification.

## 2026-12-01 — Rust refusal coverage, runtime cleanup and integration

- Checked connector parse, person denial and budget replies before and after the shared reason table. 106 stable codes.
- Preserved the scope of the main app trial. Five archived tool-loop journals contain 286 actor and zero reviewer calls.
- Integrated the scoped state access with a regression test for the previously hanging nested access.
- Next: combined workspace checks, per-reason bounds, affected bench and same-model live comparison.
- [Evidence and remaining stages](refactor/BASELINE.md#roadmap-inventory--2026-12-01-at-7e44de315).

## 2026-12-01 — R1 person-question refusals

- Pinned seven serialized ask_person refusals on `d37570b52`; the same test passed on `6c9994fea`.
- Five typed reasons joined the table (33 → 38). Validation and the three-question quota retain their order.
- Job library: 468 passed, 0 failed, 2 previously ignored. Private build cache and simulated question gate.
- Next: connector refusals. Full check.sh, affected bench and live comparison remain pending before integration.
- [Cases and scope](refactor/BASELINE.md#person-question-refusals--2026-12-01).

## 2026-12-01 — Rust refusal table, image, recording and table readers

- Verified R0 on main in `104bae492`; the sandbox helper remains in use by two Rust integration suites.
- Branch `ai/r1-tool-tables`, from `b80ce6b3f`: golden tool replies in `ff7d86ec6`, shared reader refusals in `74b8854cf`.
- Three JSON builders became one; 12 call sites use the typed table, with 33 reasons up from 27. [Measurements](refactor/BASELINE.md#reader-refusals--2026-12-01).
- Five targeted Rust tests passed before and after; 468 job library tests passed (2 already marked ignored), as did six Python bundle-inventory tests.
- Next: full check.sh and the project’s live comparison after the separate app trial, before integration. No release or bench score.

## 2026-11-29 – 2026-12-01 — First public alpha, 0.3.1-alpha

- Task: make the first public alpha and accept it by use of the real app on the 64 GB M2 Max (Inkling 2 Mini Q8_0 alone at 256K).
- Changed: the Files editor, the live view of a running job, the side panel, Stop and quit closings, slides and page breaks in documents, the first-start download order and a job that runs on Arc Light while Arc Heavy downloads.
- Measured on `18812dee`: 25 of 29 acceptance runner cases passed (files, programs, media, each opened or run); the rest were judged by hand or fixed in `20024a37`. Jobs took from under 2 to 19 minutes on a busy Mac.
- Measured on `20024a37` from an empty Mac: chat ready in 5.5 min, all models (44.6 GB) in 15.6 min. Built, notarized, SHA-256 `92339a57…3647114`.
- Still wrong on `20024a37`: the answer's label names Arc Heavy when Arc Light wrote it; Italian lines in the English setup log.
- Next: fix those two, then run the acceptance runner and a clean first start on the build that ships. [Release notes](releases/0.3.1-alpha.md)

## 2026-11-28 (evening) — Defects 10-13 of the second guided test (Claude, ai/fix-prova-guidata-2026-11-27)
- 12 a: the chat follows the job at the bottom until the person scrolls up; d: header with the title; b, c, e; 13: the voice conversation's microphone stayed closed after the first answer in a new chat (cause: the change from «/» to «/c/<id>» was taken for a change of chat).
- Targeted tests green; build `dist-fix-prova-29d2acfc` made (signed, not notarized), never started. check.sh green on 29d2acfc (Python 1969, Rust 1987).
- Not tried live: 8 (delivery text, animations), 10, 11, 12, 13. Not done: 14 (conversation view).
- Next: start build 29d2acfc, try 10-13 in English and Italian, then 14.

## 2026-11-28 — After the guided test: models, delivery, animations (Claude, ai/fix-prova-guidata-2026-11-27)

- The chat's browser became a real browser (address, ←→↻, cookies from Chrome/Brave) with a globe in the bar; tried live on `dist-fix-prova-4a13adee`.
- Defect 9, Settings › Models: three separate blocks, each model under the catalog's level (the page guessed it from size and «mixture of experts»: Gemma ended up under Heavy), all in English; tried in English and Italian on `dist-fix-prova-09b73d75`/`cb6b2612`.
- Delivery: a web page is called a web page (not «command-line program» with Terminal), Arc's account keeps headings and lists, a failed command states its error once, «What I planned» in English; animated appearance of the steps. Tests only, no build: the Mac is in use for the second guided test.

## 2026-11-27 — Defects of the alpha's guided test (Claude, ai/fix-prova-guidata-2026-11-27)

- Dictation: the 415 came from the engine, which did not recognize the WebM/Opus recorded by WebKit on macOS 27. Now the Opus packets go into a CAF that macOS decodes; Giuseppe's real recording becomes 8.6 s of 16 kHz mono WAV.
- Voice: the default follows the app's language (Heart in English, Sara in Italian); the voice chosen in Settings now really applies (`defaultVoice` was missing) and survives a language change.
- New chat: proposes the engine's working level (Medium on 64 GB), no longer Arc Heavy.
- Silent «Read aloud»: cause not proven. Replicated in WKWebView: Open WebUI's queue plays every sentence, the mp3 label is not involved. Hypothesis: after the microphone is used, macOS's voice processing lowers the audio. Added `out` lines in `voice.log` for the next trial.
- Then, asked for during the test: delivery lost after a correction (writes of the whole chat without a lock: fixed), Settings ✕ (the drag strip took the click), a browser in the chat that opens and runs the delivered page, the job's message in chronological order, the plan recalled to the model, lines in English, a stopped job listed as stopped.
- Next: a trial on the `dist-fix-prova-*` build on the SSD; the silent «Read aloud» is still to be checked by ear.

## 2026-11-27 night — Arc's terminal levels: Protected, Ask, Open (Claude)

- Decision of 26/11 (ROADMAP Now 9) built on branch `claude/livelli-terminale-6290db`, not merged: in Settings › Security › «Arc's terminal» the person chooses Protected (default), Ask or Open (with a warning), in Italian and English.
- Protected: a normal terminal in the project folder (writes anywhere in the project, `cargo`, `pip`, `pytest`, `npm`, `git`, a single Python in `build/venv`), closed outside by the same sandbox as before: twelve ways out, really tried, fail.
- «Review or undo» also follows files written by commands (images included); file listings no longer fail on `node_modules`, `target` or non-text files.
- Live on Medium (Gemma 4 26B-A4B Q8), seven new requests in Protected: 55 commands, 22 failed, none for a program not found, a write refused or the wrong Python (on 26/11, counted the same way: 239, 85, 54 ours). Two in Open (122 s and 96 s) and one in Ask (card in the chat, «Allow once», command restarted open).
- Wrong results: l3 delivered empty («run only» contract), l2 with wrong fractions (the model's code), l4 without supertest (not among the offline libraries).
- Fixed along the way: diagnosis with rustc alone on a package with crates (5 minutes lost), tool names written as commands, jest not found by the check, Homebrew on the protected PATH (watchman covered jest's output).
- Not tried live: the selector in Italian, the card's «Deny» and «Always allow», undoing files written by a command, the bench. Next: review and merge of the branch; then l3 and the chat field that turns `--` into `—`.

## 2026-11-26 evening — Fresh install of the final build, English then Italian on Medium (Claude)

- Three full resets and three first starts (ce4ad10e, 89a50780, 363f683f): chat on Light in 3 min, Python, Node and Rust libraries in 5 min, Medium (Gemma 4 26B-A4B Q8) in 16-17 min; welcome, panels, providers, chat and panel Stop tried.
- New requests in the real app, judged by using them: 17 fixes with tests, all host causes (routing by words, wrong «page» or «JSON file» contract, repetition guard, missed edits, pip, chat port, sandbox tools).
- New requests on Medium: on f4be57f1 three succeeded out of four (pandas 131 s, timer in a page 247 s, Rust with clap 103 s) and one failed in 9.7 s on routing; on 6ff8eb92, with the rule changed, that one succeeded (Express + jest 108 s, retry) and four messages never used before were routed right. In Italian (retries): game with correction 219 s (was 654), Python project 258 s (was 769); a question from another chat during a job 17-28 s.
- Final build 363f683f (adds: a message arriving while the job closes is applied before delivery): first start from scratch on an idle Mac, chat ready in 2 min 13 s.
- Heavy (Qwen3.6 35B-A3B Q8) loads on the 64 GB Mac after a restart: Rust program right but in 17 minutes.
- Open: the engine stays alive when the app quits; a new chat proposes «Arc Heavy» even where the working level is Medium; noise in the delivery text; language change from the menu not clicked; chat slimming and refactoring R0 stopped on their branches; developer tools (Node, Rust, Apple CLT) on a Mac that lacks them.
- Not tried: voice, the language menu in Settings, most Settings pages. Next: developer tools downloaded on request and a trial on a clean macOS user.

## 2026-11-26 — Live trial, 30 fixes, fresh install (Claude, coordinator with Opus sessions)

- English trial of f72833bb (real app, new requests): 1 right delivery out of 6; every failure with its cause in the host.
- Fixes with tests on branch `ai/fix-collaudo-f728`: 2a (check_web says what the canvas draws), 2b (the question waits in the engine's queue, the job does not reread), 2c (helpers only when worth it), 2d (repeatable delivery example), 2e (cold OCR), plus: shell tools, refusals with a limit, shell and pytest tests counted, jest/vitest, ports, «run only», HTML page, English texts, first start with the level that fits, delivery at the turn limit.
- Second series on the fixed build (Qwen3.6 35B Q8): 3 right, 1 partly, 1 not delivered (cause fixed). Full tests green: 1,909 Rust, 1,956 + 33 Python, 21 Node suites.
- First start: offline libraries and the page helper now inside the app (before, a new Mac had no pandas, Express or page check); missing Node and Rust are named with how to install them.
- Full reset and fresh install of the final build a04c2a1c: chat usable on Light in 2 min 32 s, the other levels downloading in the background; Stop, a question from another chat (17 s, was 83) and a correction mid-job tried.
- Open: Heavy (42 GB) does not load with the Mac busy; no Stop in the chat; a game without the word «game» goes to Python; slimming (app 6 GB unpacked) and refactoring (R0: −9,441 lines) on separate branches.
- Next: series on Heavy and in Italian on the clean install, notarization, merge into main.

## 2026-11-25 morning — single build f72833bb (Claude, coordinator)

- In main: default models Qwen3.5 4B / Gemma 4 26B / Qwen3.6 35B (Q8+MTP); official logos centred; panel buttons like t3code; the chat's Stop and the panel's «■ Stop» stop Arc; offline Python and Node libraries with npm in the sandbox; shell jobs; a delivery command that works outside the venv; chat while a job runs; corrections inside the running job; a loop guard; rewrite only on request.
- Live trial of d3769b0d: bash no (became Python), pandas and Express partly, Python project yes but 36 min, Rust partly, football no (a quarter of the pitch, possession stuck, goals counted at every frame); correction inside the running job yes in 0.25 s; chat in another chat 83 s.
- Build `dist-unica-f72833bb` ready, not tried live. Rust tests green except OCR under load.
- Next: English trial on f72833bb, then the open points of the session prompt of 2026-11-25.

## 2026-11-25 — First word in the chat and loops on its own tests (Claude, claude/velocita-3cba10)
- First word on Light (final build, events.jsonl): routing 0.2 s (rule) or 1.7 s (classifier), then 3.0 s of hidden «minimal» reasoning (all 128 tokens spent), not model start: Light was loaded and reread 4–20 tokens.
- Now a short simple question, without attachments or a project, answers without reasoning (estimate, not measured: ≈ 0.9 s with the rule, ≈ 2.5 s with the classifier). With attachments it stays «minimal». Medium and Inkling: the first turn without reasoning rereads the prompt (up to ~45 s once), to be measured.
- Tried and removed a rule for questions without a question word: it sent «uno snake in Rust, ci pensi tu?» to the chat; bench/routing does not cover these cases.
- Server 915 s: node_test failed 3 times with the same output (50 s each, 10 tests stuck at their own 5 s timeout), the model was fixing the test. Now the same output (volatile numbers excluded) says so with the turn and what timed out; a repeated_call shows the previous output. Recovers ~150 s of 915.
- Tests: job 264 and host 621 green. Next: live measure; 222 s of refused calls after a whole generation; listen EPERM outside EARENDEL_TEST_PORTS.

## 2026-11-25 — Offline Python and Node in jobs (Claude, claude/librerie-offline-4ec1d6)
- Cause of the ensurepip failure: pip reads `/etc/apache2/mime.types`; the sandbox allowed its stat but not its read, and the OSError stopped every install. Now that one file is readable.
- Wheelhouse of 49 wheels for 3.12 and 3.15 (+ fastapi, uvicorn, pydantic, httpx, rich, beautifulsoup4, PyYAML); npm cache with ws, commander, chalk, yargs, typescript 7, lodash, dayjs, csv-parse (431 packages). better-sqlite3 excluded: its binary comes from GitHub.
- In jobs: venv in build/venv and pip only from the wheelhouse; npm --offline on a clone of the cache, packages in build/node_modules. install_package installs from the mirror or lists the nearby names.
- Tests in the real sandbox, green: venv with pip, pandas imported (Homebrew 3.15 and the app's Python 3.12), express required by server.js. Sandbox and job tests green.
- Full set (1.45 GB) on `/Volumes/M2 990 PRO/Earendel-offline-packages-2026-11-25`. Next: fill the app's folder with the script, then a trial with a model in the app.

## 2026-11-25 (night) — Offline libraries for jobs (Claude, ai/offline-packages)
- `scripts/offline-packages.sh` prepares in Application Support a mirror of 828 crates, the wheels for Python 3.12 and 3.15 and an npm cache. Everything is pinned with checksums and the licences are checked (0 problems; LGPL/MPL/CC-BY reviewed and noted).
- Tried without network (sandbox-exec), from fresh copies without locks. Bevy opens its window: 348 s cold with all features, 135 s with «2d», 10 s with a cloned target. eframe 103 s, macroquad 7 s, minifb 4 s, pixels 32 s. Every window shows on screen.
- Python: pygame opens its window on 3.12 and 3.15 (pygame-ce); numpy, pandas, matplotlib, flask, requests and pytest really used. npm: express+vitest+jest offline in 3 s.
- Errors found and fixed: PIP_FIND_LINKS breaks on the space in «Application Support» (it needs a file:// URL), npm ci alone is not enough offline, rand 0.10 and eframe 0.37 have new APIs.
- Skill `offline-packages` with the exact lines to write. Next: the sandbox (lavori-veloci) opens cargo with dependencies from the mirror, pip and npm; then a trial in the app.
