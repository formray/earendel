# rc.20 — model memory and context adapt to the Mac

Founder decision 2026-12-11: no 256K floor; memory and context adapt to the machine. The person's chosen level is
always loaded; Light loads beside it only when both fit now and is the first to leave; the window steps down at
once and the chat says so; on Macs of 64 GB and up Qwen4 35B-A3B and Inkling 2 Mini (Q8, with projector) always fit
alone; the system tells the person the most it can work at on this Mac. Branch `claude/rc20-dynamic-memory-227b23`,
from `claude/rc20-native-vision-667946` at 62cb148af.

## Measured (2026-12-11, llama.cpp b12977, M2 Max 64 GiB, macOS 27)

- Metal `recommendedMaxWorkingSetSize`: 55,662,788,608 bytes (81 % of 64 GiB). The router reports the same as
  MTL0 `total` in `GET /models`.
- llama-server's dry measure (router `GET /models`, `memory.max.devices[MTL0]` model + context + compute) counts
  the main model only (`common_measure_memory` in common/fit.cpp measures `paths_model` alone):
  - projector: never counted. Qwen4 41.370 GB with and without `mmproj`; Inkling 39.055 with and without.
  - MTP head: Qwen4 41.377 with `model-draft` against 41.370 without (+0.007 GB: the head's 2.0 GB file is not
    in it). Gemma 4 E4B's head fails to measure («Gemma4Assistant requires ctx_other», «fitting without it»).
  - rc20-native-vision measured 2,720 MiB (2.85 GB) for Qwen4's head in a real load (to verify live here).
- Dry measures by window (GB, model + context + compute):

| Window | Qwen4 35B-A3B (ubatch 128, q8_0/q8_0) | Inkling 2 Mini (ubatch 64, q8_0/f16, no FA) |
|---|---|---|
| 256K | 41.37 | 39.05 |
| 192K | 40.29 | 36.17 |
| 128K | 39.21 | 33.28 |
| 96K | 38.66 | 31.84 |
| 64K | 38.12 | 30.40 |

## Scelte prese

Choices inside the approved design, taken here (coordinator, 2026-12-11: «basta farmi domande»), each with why.

- Ceiling read from Metal directly (`engine::metal`), not from the router's MTL0 `total`: the same figure, but the
  plan, the level's model and the downloads are decided before the router runs.
- Budget = ceiling less the router's 2 GiB margin: at Metal's figure the router would evict by itself again.
- `memory_reserve_gb`, when set, is capped at that budget: an override never lets the models past what macOS gives
  the GPU.
- Other Mac sizes use a 3/4-of-RAM fixture: no other Mac to measure; published llama.cpp logs show 70-75 %.
- MTP head of a model with no real-load measure: its file's size × 1.42 (Qwen4's measured ratio), on the side of
  too much, so an estimate never lets a load swap. It costs 32 GB its Light-beside (23.99 against 23.62).
- One head figure for every window (the head's cache shrinks with the window): on the side of too much.
- Light leaves for a chosen Medium only while swap is steady, and never on the reaper's turn: otherwise invariant 1
  (no load grows swap) breaks.
- Invariant 3 counts swaps per change of memory or of the chosen level; invariant 6: the choice fits once the idle
  models left, Light last. A mutation test proves invariant 3 still catches a flap.
- The chosen level is the level of the person's own chat message (not a job's turn, not internal calls), only with
  a memory plan; the one chosen before goes back to the default keep (5 min), unless the plan keeps it.
- The refusal below 64K still lets a loaded level answer the message, as before («Rispondo con Arc Light»):
  dropping the answer would remove a capability.
- 192 GB keeps Medium resident, as before.
- The «adesso» cell wraps in its column; the Swift 0.5 Settings are unchanged (0.6 replaces them).
- CHANGELOG entries sit under Unreleased, to join the rc.20 section of the vision branch at merge.
- Light's real cost (10.0) is recorded as a measured host part (3.13 = 10.0 − 6.87) beside the router's 6.0, not
  as a new main figure: the router's 6.0 is current on b12977, the gap is its «Host» line (3.71).
- The person's chosen level is marked by the web chat itself (`options.earendel_person`, 67df68c70): its turns carry
  the job mark as a job's do, and a job's turn may come without a job id (plan jobs, planning calls, the bench), so
  neither the mark nor the id could tell them apart without letting a subagent take the person's choice.
- 64 GB: Qwen4 keeps 256K and Light does not load beside it (approved order: Light leaves first, then the window
  steps down), rather than Qwen4 at 128K with Light (42.96 + 10.0 would fit). This reverses the «Light + Qwen4 at
  256K, 1 slot» told to the coordinator at 12:08 and written in 314a31931; the coordinator was told at once.

## Decisions taken in this session (to confirm)

- Light leaves for an explicit Medium as for Heavy, but only while swap is steady, and never on the reaper's
  turn. Memory simulator invariant 3 now counts swaps per change of memory OR of the level the person chose;
  invariant 6: the choice fits once the idle models left, Light last. A mutation test proves the checker still
  catches a flap.
- 192 GB keeps Medium resident as before.
- The chosen non-resident level stayed 30 minutes after its last chat: the coordinator decided «always» (done,
  `choose` in facade.rs).
- Known mismatch: the engine reads `memory_margin_mib` from settings for the router (default 2048), the budget
  subtracts the constant 2048. Same today; diverges only if someone sets the margin.

- Ceiling read from Metal directly at start (`engine::metal`), because the plan, the level's model and the
  downloads are decided before the router runs; the router's MTL0 `total` is the same figure.
- Budget = ceiling less the router's `--models-memory-margin` (2048 MiB): with the budget at Metal's figure the
  router would evict by itself again (the 2026-11-02 cycle). 64 GiB: 53.52 GB.
- `memory_reserve_gb`, when set, gives RAM less it, capped at that budget.
- Other Mac sizes: Metal's figure is not known here; tests and setup's «smallest Mac» use a FIXTURE of 3/4 of
  the memory (published llama.cpp logs: about 70-75 %; this Mac 81 %).
- Model costs: llama-server's measure for the main model plus the projector (llama.cpp's own mtmd estimate) and
  the MTP head (a real load's figure), because the router's measure leaves both out. Asked the coordinator.

## Checklist

- [x] Verify what llama-server's measure includes (projector and MTP head: not counted)
- [x] Ceiling from Metal (`engine::metal`), budget = ceiling less the router margin; `RESERVE_SHARE`,
      `RESERVE_FLOOR_GB`, `default_reserve_gb` gone; `memory_reserve_gb` stays as override (capped)
- [x] 5 GB planning margin out of the choice (`for_budget`, `choices`, `Plan::with_mode`, `MemoryMode::Auto`);
      kept in `load_margin_gb` while swap grows and in Heavy's extra slots
- [x] The working Medium is planned by the same rule (24/32 GB lost it once the 5 GB left)
- [x] Residency: Light leaves first for the working level (Medium too), then the window steps down
      (`fit_light_last`, two passes; not while swap grows for an explicit Medium; never on the reaper's turn)
- [x] Tests for 16, 24, 32, 36, 48, 64, 96, 128, 192 GB; the 64 GB guarantee for Qwen4 and Inkling
      (`default_models.rs`, `plan.rs` `qwen4_and_inkling_always_fit_alone_from_64_gb`)
- [x] Costs: projector (rc20-native-vision) and MTP head counted as per-model data with source; Qwen4's head
      measured (2.85), others estimated; Qwen4 96K/64K and Inkling 192K/96K/64K windows added
- [x] The chosen level stays until another is chosen (no 30-minute keep); below 64K the load is refused with
      the GB missing
- [x] Settings › Models: «massimo su questo Mac» and «adesso» (web chat only; the Swift 0.5 Settings unchanged)
- [x] Docs: memory-plan.md, AGENTS.md §9, ROADMAP founder decisions, CHANGELOG (under Unreleased, to join
      rc.20), LEARNINGS
- [x] Live checks (below; the refusal and the step-down not reached live)
- [ ] `scripts/check.sh`

## Live checks

Isolated copy `rc20mem.app` (own bundle id, ad hoc, own HOME and support folder on the SSD, own engine on 11434),
engine and host built from this branch merged with rc20-native-vision (commits to 13ebb00d3 + 810fc4ce9).
Mac: M2 Max 64 GiB (68.72 GB), Claude, Chrome and a VM open; another session's `check.sh` compiling meanwhile.
Real cost = rise of macOS wired memory (`vm_stat`) after a picture read, which makes every weight resident; the
loads alone do not (wired stayed 15.6 GB with both models loaded, until the first full batch).

- Start: engine.log «macOS declares 55.66 GB for the GPU … the models may take 53.52 GB»; plan Light (6.9) +
  Qwen4 (45.1, 1 slot); /api/ps: Gemma 4 E4B 32K and Qwen4 256K, both kept («2318», no 30-minute expiry).
- Before launch (12:09): wired 6.49 GB, swap used 23.0 GB (already there), macOS 86 % free.
- Picture read by Qwen4 at 256K with Light loaded (12:17): right answer («PIANO 7351», blue square), 34 s.
  Wired 60.7 GB, macOS 4 % free, swap 22.1 → 29.6 GB: **+7.5 GB of swap. FAILED: the plan let the Mac swap.**
- Light out (12:19): wired 60.6 → 51.0. Qwen4 out (12:20): wired 6.0.
- Real costs, one picture read each (figures ±0.5: wired before moved between 6.0 and 6.6 GB; one short prompt
  does not fill a 256K window, so the full-window footprint is not verified). Light and Inkling loaded alone;
  Qwen4 by subtraction (wired after Light left less the 6.5 before launch):
  | model | catalog | real | difference |
  |---|---|---|---|
  | Gemma 4 E4B (Light) 32K, projector, head | 6.87 | 10.0 | **+3.1** (its file is 8.03 GB; the router counts 6.0) |
  | Qwen4 35B-A3B 256K, projector, head | 45.13 | 44.5 (51.0 − 6.5) | −0.6 |
  | Inkling 2 Mini 256K, projector | 40.56 | 40.27 (46.85 − 6.58) | −0.3 |
- Cause of the swap: Light 10.0 + Qwen4 44.5 = 54.5 GB, over the 53.52 budget, while the plan counted 52.00. Being
  1 GB over does not explain 7.5 GB of swap alone: another session's `check.sh` was compiling throughout. Fix
  (160db89db): Light's host part counted (3.13, measured), so 64 GB plans Qwen4 alone.

After the fix (copy rebuilt, new empty test folders; the other session's `check.sh` had ended, no compiler running):
- engine.log: «resident qwen3.6-35b-coding (1 slot, 45.1 GB), qwen3-embedding-4b (1 slot, 3.8 GB)», «one model: no
  Light». /api/ps: Qwen4 at 256K, kept («2318»). Slots with Light on 64 GB: 0 (45.13 + 10.0 > 53.52); alone, 1.
- Picture read by Qwen4 alone at 256K (12:40): right answer in 5 s; wired 51.15 → 51.1; swap 22.87 → 22.73 GB.
  The weights were already resident from the load and its prewarm (wired 51.2 at 12:40:29, before the picture):
  the swap happened at the load (next line), not at the read. Qwen4 alone, direct: 51.17 − 6.04 = 45.1 GB.
  Compared like for like: with Light beside, +7.5 GB of swap; Qwen4 alone, +3.0 and +1.2 GB at its loads. Less,
  not none: 160db89db's «restores invariant 1» did not hold live.
- **Open, not tuned:** Qwen4's LOAD itself grew swap twice: +3.0 GB (19.96 → 23.0, 12:37-12:40) and +1.2 GB
  (22.13 → 23.35, 12:50). engine.log: «loads for a request (45.1 GB; 35.6 GB read, 57.0 by macOS)». The strict
  figure (35.6) was short of 47.1, macOS's estimate (57.0) was not, and with swap steady the larger counts (rule
  of final27r, before this work). With the apps open on this Mac (many sessions, Chrome, a VM, a simulator) a
  45 GB model pushes them to swap. Not changed here: it is the load-time reading, which this design kept.
  By the strict figure (35.6 and 43.1 GB on the two starts) not even Qwen4's 64K window would load:
  38.12 + 0.90 + 2.85 + 2.0 = 43.87. «Mai swap» would refuse Qwen4 with these apps open; «Qwen4 e Inkling devono
  entrare sempre» loads it into swap. The two rules conflict on this Mac as it is used. Closed by the founder
  on 2026-12-11 («A, si carica»): the model loads on macOS's figure and idle apps go to swap.
- Switch from the web chat in a browser tab (composer → Arc Medium · Inkling 2 Mini): Qwen4 out, Inkling in at 256K
  («48.8 GB read … it loads at 256K»), 18.7 s; swap 23.35 → 23.26. Back to Qwen4: 25.5 s, 256K, swap → 23.01.
- The chosen level stays: on the first run Inkling chosen in the web chat got 30 minutes (the web chat's turns
  carry the job mark, so the rule took them for a job's). Fixed (c3dabbb1b: only `earendel_job_id` marks a job's
  turn); on the rebuilt copy Inkling, Light and Qwen4 chosen in turn each showed `expires_at` 2318.
- Light leaving to make room: Light chosen (Qwen4 out, Light in at 32K, 6.3 s), then Qwen4 chosen: «qwen3.5-9b
  unloaded to make room for qwen3.6-35b-coding … it loads at 256K», 9.6 s; swap 22.92 → 22.79.
- Settings › Models (web chat): Light 9.3 / Inkling 37.8 / Qwen4 42.0 «GB» (10.0 / 40.56 / 45.13 GB in GiB, as the
  page's «64.0 GB of memory»); context 32K / 256K / 256K, no «adesso» note, each would get its most now. Matches
  /api/ps. At the pane's 800 px width the Model column of the library is hidden (names missing, «Mode» over
  «Role»); at 1440 px it is right. The composer's menu said «Qwen4 35B-A3B · in memory» after Qwen4 had left
  (/api/ps: only Inkling): a stale label, not from this work, not fixed.
- Not verified live: the refusal below 64K and the window stepping down with its chat note (no state on this Mac
  reached them without forcing; covered by tests); the «adesso» note in Settings (only the equal case appeared);
  the full-window (256K filled) footprint; any size but 64 GB (16 GB is the tightest: Light 10.0 of a 10.74
  fixture budget). The chosen-level rule as finally committed (67df68c70, the person's mark) was tested by unit and
  host tests, not on the copy: the copy ran c3dabbb1b.


### Routing with Qwen4 alone on 64 GB (14:00-14:05, merged tip 6149adb93, isolated copy run-d)

The engine said «one model: no Light, the classifier is the loaded level». Qwen4 loaded at 256K and stayed loaded
for the whole run (expires 2318). That is expected for a plan resident, so it does not prove the person's mark.
Five new requests went through the copy's web chat, in English, with the Web toggle in its default state. Times run
from the person's message to the end of the answer, or to the start of the job:

| # | Request (kind) | Where it went | Seconds | Right place |
|---|---|---|---|---|
| 1 | hard link vs symbolic link, two sentences (simple question) | chat answer, Qwen4 | 6.1 | yes |
| 2 | Python CLI totalling a CSV of expenses, with tests (code) | developer job (stopped by me after it started) | 3.7 to job start | yes |
| 3 | shelf code and shape colour on an attached JPEG (photo) | chat answer, Qwen4 read the picture itself: «SHELF B-42», «red circle», both right | 8.7 | yes |
| 4 | items that cost money or need action, from an attached .txt (document) | chat answer with the file as its source; right items and deadlines | 16.6 | yes |
| 5 | «Look it up online»: newest stable Node.js (web) | chat answer with no web tool; it said it could not search and guessed (wrong: «Node 25 … October 2026») | 11.0 | no |
| 5b | same kind, Web toggle turned on first: latest stable Python | chat answer after 2 × search_web and 1 × fetch_url: Python 3.15.3, 2026-12-08 | 36.2 | yes |

- What routed: in the 0.6 web chat no classifier call runs per message. The chat's own model (here Qwen4) is offered
  `start_project` (chat_v1/runner.rs:332) and starts a job by calling it (:518). Request 2's job therefore came from
  Qwen4's tool call, 3.7 s after the message. The engine log does not record individual calls, so this is read from
  the code plus the job that appeared, not from a per-call log line.
- Request 5's cause is clear, and it is not routing. Web search is off by default in the 0.6 chat
  (`web_search_default: false`, earendel-chat store.rs, unchanged since the crate was created in 930f6da41). Without
  the toggle the turn carries no web tool, so the model answered from memory and made up a date instead of stopping at
  «I can't search». Whether anyone decided this default: not verified (no founder decision found in ROADMAP). In
  0.5, Open WebUI gave Arc's model `defaultFeatureIds: ["web_search"]` (LEARNINGS 2026-11-02), so web search was on by
  default there. This looks like a 0.5 → 0.6 gap. Only one request went to the wrong place, so there is no LEARNINGS
  entry, and the default is not changed here (open question below).

## Open questions and found-not-fixed (for Giuseppe)

- Closed 2026-12-11, founder «A, si carica». «Mai swap» and «Qwen4 e Inkling devono entrare sempre» conflicted on
  this Mac as used: each Qwen4 load moved swap +3.0, +1.2 and +2.4 GB on three starts, and the five routing requests
  added another +2.5 GB. Decision: «devono entrare sempre» wins, and idle apps go to swap, never the model. The
  code already did this; a test now pins it (load_window.rs). While swap is growing, the strict figure alone still
  decides (the swap guard, kept).
- Web search off by default in the 0.6 chat, on in 0.5 (above). Fixed after the coordinator's decision (2026-12-11):
  on by default, and a person's «off» from Settings is kept (`web_search_chosen`). Tests only; not re-run live.
- The composer still said «Qwen4 · in memory» after Qwen4 had left (stale label, seen live 12:4x). Fixed
  (612035a27, b36436c10): the menu shows memory only from the list read at this opening. The cause is inferred from
  the code (the old list was shown until the new one arrived, up to 3 s), not reproduced live.
- Settings › Models at 800 px hides the Model column. This branch's LibraryTable diff (6de7833b4, e4169d33f) adds
  only a `<span>` under the context cell and two `Fact` rows in the info panel, with no column or breakpoint change, so
  the collapse does not come from this branch. Fixed anyway (58abfe429) on the coordinator's request. Measured in a
  browser at the window's real page width, the cause was the table's fixed 552 px of columns: at 1024 px names
  were cut, at 800 px the Model column was gone. Now the Model column never goes under 160 px, the Context column is
  84 px, and the table scrolls sideways below 734 px.
- The person's mark (67df68c70) is covered by engine and host tests only. On the copy, Qwen4 was a plan resident,
  so its «forever» proves nothing about the mark.
- Swap grew 22.50 → 25.01 GB over the five requests, with Giuseppe's apps open. The embedding model loaded on the CPU
  beside Qwen4 (3.8 GB, «5.5 by macOS»), most likely for the document. Which request moved swap was not isolated.
  The load itself had already moved swap 20.14 → 22.50 GB.
