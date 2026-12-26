# Earendel — Roadmap

Single source of truth for goal, milestones, the current task and decisions. How to work
on it: [AGENTS.md](AGENTS.md). History before 2026-10-17 (the earlier Codex roadmap) is not
in the public repository.

## Goal (2027-10)

An offline companion on the founder's Mac that turns a request into working, verified
software in four domains:

| Domain | Typical request |
|---|---|
| **Software** | Desktop apps, CLIs, services and UIs in Rust, Python, JS |
| **Machine learning** | Neural networks and training pipelines that actually learn |
| **Systems** | Kernel modules, low-level C/Rust, processes, media tooling (ffmpeg) |
| **Hardware interfaces** | Drivers and protocol code for serial/I2C/SPI/USB devices, firmware, circuits |

Product principle (founder, 2026-09-24): *"Domani sparisce internet"* — Earendel must stay
useful without network once its models, tools and knowledge are installed.

### How we get there without training a model from scratch

Open-weight model families improve every few months for free. Earendel's own work is what
nobody else provides: (1) the agentic harness and sandbox, (2) a complete offline
environment — toolchains, dependency mirrors, documentation, simulators, (3) **Arc Bench**,
which measures every change, (4) a dataset of verified job trajectories that feeds cheap
specialization (LoRA/distillation, later RL), (5) hardware when it pays off.

### North-star metric

**Arc Bench, per domain, per model, offline, with zero confirmed false PASS.** Domains are
the primary axis because each needs different environment work (dependencies, ML stack,
QEMU, simulators) and a single total would hide where it is missing. Within each domain,
every task has a difficulty level (2026-10-18, from the founder's idea of a ladder of growing
complexity):

| Level | What a task looks like |
|---|---|
| 1 · Tool | One-purpose CLI or script |
| 2 · Program | Several functions, files and formats, error handling |
| 3 · Application | Native window app, local service, concurrency, state over time |
| 4 · From scratch | Neural networks that must learn, parsers, protocol stacks, by hand |
| 5 · System | Interpreter, small database engine, kernel module in QEMU, firmware against a simulated device |

Two numbers per domain and model: the **pass rate** and the **frontier** — the highest level
with pass rate ≥ 70 %. Target at 2027-10: Medium ≥ 75 % overall with frontier ≥ 4 in every
domain; Heavy ≥ 85 % with frontier 5 in software and ML.

The bench grows with the milestones (30 → 60 → up to 100 tasks) only as fast as real-world
verifiers can be written; a weakly verified task is worse than none. Levels 1–2 stay few:
they saturate quickly and then only cost time. Two run tiers keep it usable: **quick**
(≈ 15 tasks across domains and levels, every change) and **full** (milestones, model
changes). A full run on Medium costs many hours (20–60 minutes per task). Training data
(M5, M8) comes from a separate curriculum and never overlaps the bench. Milestone targets
may be re-based once, with the reason written here, after their first baseline run.

## Current state (2026-10-18)

- **Latest build:** 0.1.26 test build (2026-10-18) — signed, notarized, stapled,
  `~/Downloads/Earendel-0.1.26.zip`, SHA-256
  `0cf679a7955d9cd245cff1b32c27e311ffb1bf1cd2f96c7c1a4c42fa4edea528`, from `main` `aa393e23`:
  0.1.25 plus the opt-in developer engine. Not yet tried by the founder. Before it: 0.1.25
  (SHA-256 `faa80127…2d84`); last distributed: 0.1.21.
- **What works:** the tool loop (`scripts/developer_tools.py`) with reviewer v2
  (`scripts/developer_review_v2.py`, Heavy reviewing) certified correct U04 programs on Medium
  and Heavy and a correct U05 on Medium, each certification confirmed by source reading; Heavy
  U05 certified with a weak gradient test. Reviewer v2 on the review benchmark: 17/21 correct
  but **2 false accepts**, and repeats can flip a verdict (v1: 8/17), so the review is a
  filter, not a certification; real-world verifiers (M1.2) must certify. In the app it is behind the menu item "Sviluppo sperimentale:
  strumenti e revisione v2", off by default. Details: [docs/research/ear-104-developer-actor-2026-10](docs/research/ear-104-developer-actor-2026-10/).
- **What does not:** the single-JSON plan actor (false PASS on Medium U04, `correction_limit`
  on Medium U05); Goose on Medium U04 (no compilable code); Heavy's MLX engine panics under
  long prompts (M1.7); reviewer v2 costs 5–13 minutes per review; no offline dependency
  mirrors; no systems or hardware tooling.

## Milestones

| ID | Target | Objective | Exit criteria (all required) | Status |
|---|---|---|---|---|
| **M0** | 2026-10-31 | One trunk, one command to verify | `main` contains 0.1.25 and the tool-loop work; the primary checkout is on `main`; `scripts/check.sh` runs every suite and is green | **done** 2026-10-18 |
| **M1** | 2026-11-30 | Agent core + Arc Bench v1 | Bench runner with real-world verifiers and quick/full tiers; 30 tasks over 4 domains, levels 1–4; winning loop is the app's default developer path; terminal/command and ffmpeg tools in the sandbox; Medium ≥ 60 %, Heavy ≥ 70 % on bench v1; 0 false PASS on the review benchmark; release 0.2.0 notarized | **active** — the 2026-11-29 comparison supplies no matched Medium/Heavy Arc Bench baseline. Host review was retired by the 2026-11-25 founder decision |
| **M2** | 2027-01-31 | Offline environment | Local mirrors for curated crates/PyPI/npm; toolchains pack (Rust, Python, Node, clang, cmake, ffmpeg, QEMU); offline docs with a `search_docs` tool; bench run with network blocked scores within 2 points of online; "stdlib only" rule lifted | **in progress** — package mirrors and Node/Rust downloads implemented. Offline comparison and remaining toolchains open |
| **M3** | 2027-03-31 | ML and systems domains | numpy/PyTorch (CPU/MPS) offline; QEMU harness that builds and boots a kernel module; bench at 60 tasks (levels 1–4); Medium ≥ 70 % ML, ≥ 50 % systems | todo |
| **M4** | 2027-05-31 | Hardware interfaces | Simulated devices (virtual serial, I2C/SPI models, Renode or QEMU MCUs); PlatformIO/ESP-IDF offline; KiCad/ngspice; bench at 100 tasks (levels 1–5); Medium ≥ 50 % hardware | todo |
| **M5** | 2027-05-31 | Data flywheel | Every bench run and opt-in job stores a verified trajectory; ≥ 2,000 verified trajectories, deduplicated, split by task; privacy rules enforced by code | todo (logging starts in M1) |
| **M6** | 2027-07-31 | Specialization (Tinker) | LoRA distillation on verified trajectories for Medium; export → merge → GGUF → Ollama offline; +10 points on held-out bench tasks; no regression on the Italian chat/document suite | todo · needs budget |
| **M7** | quarterly from M1 | Model refresh and hardware | `bench/evaluate_model.py` scores any new open model; swap when better; adapters retrained from the dataset; hardware decision recorded | todo |
| **M8** | 2027-09-30 | Reinforcement with verifiable rewards | RL on generated bench-style tasks with hidden tests as reward; measurable gain on held-out tasks | todo · needs budget |
| **M9** | 2027-10-31 | Product 1.0 | Offline install pack (fresh Mac, no network → working bench); signed updater; progressive startup; UI refresh; user guide | todo |

## Now

**26 December 2026 · [Earendel 0.8.0 RC1 for Apple Silicon](docs/releases/0.8.0-rc.1.md)**

Local model comparisons, guided downloads, provider usage and project edits
are available for testing. Please report issues with the model, available memory
and steps to reproduce. Leave credentials and private files out of reports.

### Earlier release notes

**0.6.0-rc.20 (2026-12-11, build 7b8151c2c, notarized, merged into main 2026-12-12).** Every chat model reads pictures with
its own projector (Light reads them for a model without one; Qwen3-VL no longer downloaded); memory and context adapt to
the Mac (no fixed 256K: the chosen model stays loaded, Light beside it if it fits, the window steps down to 64K and the
chat says so; founder «A, si carica»); a swap guard that ignores the engine's own loads (60 s grace) and widens a window
it alone made smaller. Live gate in docs/plans/rc20-gate.md: 6 defects found and fixed; check.sh 47 PASS, Rust 3868.
Not seen live: the widen sentence in chat, a request sent during that reload. ZIP SHA-256 `1ddb3130…0c761a`, not
published. Installed in /Applications on 2026-12-12 at Giuseppe's request (rc.12 moved to the Trash). Open before a public
pre-release (founder's OK needed to push and publish): Giuseppe's own try; the up3 swap-guard series replayed live (the 60 s
grace is proven by tests only); the widen sentence and a request during that reload seen live; gate findings A7 (Qwen4 thought
8 min 51 s), a job's delivery missing the answer to the question asked, no Settings switch for the web search default. On his
Mac Qwen4 first fell back to Light (3.4 GB short, an unknown 5 GB VM running), later loaded at 64K. Empty top-level folders on
M2 990 PRO are his to remove. Live game jobs on 2026-12-12 found 7 more defects, not fixed: OCR helper idle 4 min on a warm
view_image (limit 301 s), job cut at 80 steps before delivery, final checks «workspace_busy» while its command ran, chat view
not updating until Reload, «command ended with an error» on passing tests, «Starting work» ×3, the game's sound kept playing;
docs/plans/rc20-live-game-job-2026-12-12.md. Next: Giuseppe tries it on his Mac; then the per-Mac table measured beyond 64 GB.

**use_app and the self-check loop (2026-12-10, branch `claude/cua-windows-46d27b`, merged with rc.20).** Arc sees and uses
window apps through Cua's cua-driver 0.73.7 (any window, menus, whole screen, like Hermes; Capacità switch on by default);
check_web reloads pages and its picture goes on the card. Unit and real-driver tests green; not yet tried in a real job in
the app. Next: that live job, then the generic self-check instruction (switch default to decide) and every run on the card.
**Git repositories, branches and worktree lanes (2026-12-10, branch `claude/git-worktrees-a409ca`, for rc.19).** Git in the
project folders, with the founder's answers (merge into main offline, first commit with the files, added repositories in
place, undo on the journal): host, chat routes (contract 1.61.0), and the app's sidebar lanes, project menu and composer
branch row, walked in IT and EN with a fake engine. Next: add a folder with the native picker in the app window.

**Switches `env_report` and `turn_clock` (2026-12-09, branch `claude/env-report-rc15`, merged).** `report_environment` lists the model's environment reports in the delivery; the turn clock shows «turn N of 80 · elapsed» on the newest tool result. Both off by default, both in Capacità, env `EARENDEL_ENV_REPORT` / `EARENDEL_TURN_CLOCK` for the bench. A fold-order test now guards every text swap. Next: the Qwen4 k=3 A/B off vs on (not measured yet), then the coordinator merges.

**The host's steering as six switches (2026-12-09, `ai/rules-audit-switches-rc14`, on 0.6.0-rc.14, merged).** Every note, refusal,
stop and case-born sentence the host adds to a developer job is listed with its origin in
[docs/research/harness-rules-inventory.md](docs/research/harness-rules-inventory.md) and grouped into six families, each a
Capacità switch («Regole del lavoro», default on = today); safety guards stay unswitched. Brief and small toolset are
switches too (default off). Not measured yet: the all-on vs all-off quick bench on Qwen4 35B-A3B Q8 (k=3). Next: that A/B
(`EARENDEL_RULES_OFF=all`) when the coordinator frees the engine, then family by family; no default changes without it.

**0.6.0-rc.6 (2026-12-07, session 6a).** rc.5 (0f6970df7) plus 6c's setup window, sidebar and status bar, the ZIP's instructions for 0.6.0 and Qwen4, and codesign's own message in the build log. check.sh on 558307972 went red once on an unhandled «window is not defined» from the composer's blur timer (LEARNINGS 2026-12-07); the chain was run again at 248cd9cbf. Done: the timer's root cause, fixed with a deterministic test in c752a4d46 (not yet in a candidate). Next: c752a4d46 in the next candidate's chain; the founder tries rc.6.

**0.5.0-rc.1 public pre-release (2026-12-05).** [GitHub pre-release](https://github.com/formray/earendel/releases/tag/v0.5.0-rc.1), public tag at 0fe65af49, ZIP SHA-256 `d0e71d302dfe074fc67a484530a88b58616179db4b62c9743b42d93bf94708bd`. earendel.io still shows rc.7 until the prepared rc.1 site (branch `claude/site-050-rc1`) is deployed; the founder decides. Next: 0.6.0.

**0.5.0 delivered (2026-12-05, build 35c3caec8, notarized; notes in [docs/releases/0.5.0.md](docs/releases/0.5.0.md)).** Used by hand on the real screen; known limit: long computed spreadsheets. Next: 0.6.0, one usable signed build tried the same way, then parity row by row.

**0.5.0 candidate (2026-12-05 night, build 37050e03a, signed, notarized, stapled).** All 0.5.0 branches merged on `ai/050-integration`; jobs think at «medium» by default; the basic chat cases clicked in the real window pass (picture, receipt, follow-up on the photo, PDF, Word, CSV, photo with CSV); two real faults found and fixed on the way (a follow-up after a photo got HTTP 500, a photo beside a table lost its answer). [Notes](docs/releases/0.5.0.md) Next: the founder tries one real job on it; Qwen4 measured by S1; then the 0.4.0 → 0.5.0 timing on a quiet Mac. Speed lead found: a chat message spends 20–35 s routing on 64 GB, because Inkling reasons even at «none» (classifier 300–765 output tokens): the largest chat latency left.

**Qwen4 and Inkling in the 0.5.0 catalog (S1, `ai/llama-v111-qwen4`).** Light Gemma 4 E4B, Medium Inkling 2 Mini,
Heavy Qwen4 35B-A3B. Qwen4 is the working model at 256K on 64 GB and above, and Qwen3.8 27B is a choice. Two engine fixes came with it: the memory formula no longer counts the
host-side PLE table, and the template probe falls back to «off». Not measured: routing and chat with Qwen4 alone at «off» (every run entered the developer job). On an existing
install, Heavy downloads Qwen4's 51 GB and Arc Light stands in with a note meanwhile (read in code and tests, not live).
Next: the coordinator merges, builds and clicks the picture and document cases. Follow-up, not in 0.5.0: downloading a multi-file model (split parts and an MTP head,
like Qwen4) as an offer from Settings. Today only the catalog's own download (`pull_hf`) handles split files. The
work is in offers.rs, offer_downloads.rs and facade.rs, about six tests, an estimated 4–6 hours.

0.4.0-rc.7 (build 17) delivered the same Registro request on both Macs and is the public candidate. 0.5.0 runs as five parallel sessions with briefs in [docs/prompts/0.5.0](docs/prompts/0.5.0/): measurement and Q4 test options, the host's own chat protocol and Open WebUI import, a thinner harness, the direct engine path and KV cache, APFS workspace snapshots. Then the web chat (after the protocol) and the Tauri 2 shell. [RC7 qualification](docs/releases/qualification-0.4.0.md#rc7-for-apple-silicon)

The live walk of RC7 b17 for 0.6.0 parity (`docs/0.6.0/parity/today.md` on `ai/060-parity-reference`) found five 0.5.0 defects, fixed on `ai/050-activity-page-overlay`: pages opening under Arc Activity, Italian text in the English Settings and connector name, and three Settings pages off the page column. Open for 0.5.0: the engine translator resends malformed tool-call arguments, so llama.cpp answers HTTP 500 on every later turn (found by S1, fix asked of S4). For 0.5.x, not 0.5.0: project folders and ids are named `progetto-…` in the English interface; renaming them is a data migration (folders, receipts, search and routing recognise the prefix), to do with both prefixes read.

**0.5.0 measure (session 1, branch `ai/050-measure`).** The quick bench (`bench/quick/`, one command, per-job time breakdown) measured Inkling 2 Mini Q8_0 at 256K on the M2 Max: 8/12 L3 pass, 6.2 h, with Arc's thinking 63 %, its answer 15 % and its prefill 11 % of the wall time; tools and host time are negligible. Q4 test options (Inkling IQ4_NL, Qwen3.8 27B and Gemma 4 E4B Q4_K_M) are in Settings, never chosen automatically. Next: the Inkling IQ4_NL run after S3 and S4's A/B windows, then Heavy back to Q8_0. Open bug: a malformed tool call in the history makes llama.cpp return HTTP 500 to every retry (LEARNINGS 2026-12-04). [Progress](docs/0.5.0/measure-progress.md)

Multi-file delivery qualification is in progress. Repeat Registro and exercise a new Rust project from the downloaded archive before promoting the candidate. Track first-attempt delivery on unseen requests against the 99% target. [Method and failure evidence](docs/releases/qualification-0.4.0.md#multi-file-delivery-reliability)

RC6 adds optional Ling 3.2 Air Q4_K_M and gpt-oss-120b MXFP4 downloads to the local model library. Next, measure Inkling on both Macs using the same build and prompt, then measure the large-model candidates on the 128 GiB Mac. [Qualification](docs/releases/qualification-0.4.0.md)

The M4 Max 128 GiB RC5 project trial exposed a Python launcher failure before inference. The candidate resolves the selected developer interpreter before confinement. [Qualification](docs/releases/qualification-0.4.0.md#apple-developer-python-on-the-m4-max)

RC5 integrates the Files panel update and two corrections from RC4 qualification on the 128 GiB Mac: the initial model suggestion and the count of delivered files in chat activity. Five fresh RC5 requests passed on the M2 Max. The M4 Max reopened the original Heavy chat with the corrected one-file summary. On a clean RC5 profile, the initial chat selected Arc Light while Arc Heavy was downloading. [Qualification record](docs/releases/qualification-0.4.0.md)

The next live comparison uses the same coding request in Arc Light and Medium, with per-chat model selection. Measure effective model, elapsed time, operator interventions and downloaded program behavior. The new project's brief optimization still needs a paired live timing and fidelity check before release.

The post-RC2 repair for requests phrased as a copy of a named file passed HTTP replay against the saved Bevy branch. Verify the integrated host through the native composer alongside the separate cloud-consent cancellation case.

The saved-attachment follow-up is isolated from RC2. The same Harbor receipt was retrieved over HTTP with Heavy absent. The next check is a native send on a Mac with Heavy unavailable, including the timing of when the chat saves its reply placeholder.

The 0.4.0 tester candidate uses frozen source `f8f3f2ab6`. The notarized app passed the full check and produced two playable Python games, a runnable Lua source and a playable Bevy project from a partial ZIP. Reopening original attachments was verified through native downloads. Some natural requests still ask for clarification, package extra files or start another job after Stop. The release notes give tested workarounds. The next code change addresses how the host distinguishes retrieval from a new edit. [Qualification record](docs/releases/qualification-0.4.0.md)

Candidate `730a4c650` includes the five previous R3 and R5 code commits. The follow-up `57803ed7f` bounds line processing in previews and is included in the later integration at `80ac61d9f`. See the [reconciled R0–R8 inventory and measurements](docs/refactor/BASELINE.md#reconciliation-against-730a4c650-and-bounded-line-previews). The central session owns integration and live qualification.
The integrated technology-choice fix keeps new jobs open when the person leaves the implementation open. Next qualification step: compare two unseen native chat requests and inspect the delivered files. [Trace and offline checks](docs/research/technology-choice-2026-12-02.md).


The 0.4.0 integration includes the Bevy handover fix. The native first-finish trial is pending. See the 2 December Cargo entry in [the session log](docs/PROGRESS.md).

The private hybrid fallback fix has replay coverage for HTTP 429 and a changed answering model on the same message. Verify the notices and heading on the integrated app.

The six audited R3 admission, reopening and delivery sites now use the shared contract fields on the 0.4.0 integration branch. Combined tests, affected benchmarks and native qualification are pending. [Measurements and callback constraints](docs/refactor/BASELINE.md).

The private Rust integration `6baf97930` on the 2 December alpha base passed the complete local gate and built the six release binaries. [Refactor milestones and paired measurements](docs/refactor/BASELINE.md). The coordinator owns the signed-app trial and merge.

### First public alpha · 0.3.1-alpha · 2026-12-01

The Heavy-to-Light pressure fallback now has an HTTP regression from job admission through stream parsing. Repeat the counter request on the integrated signed app with Light resident and Heavy outside the memory budget.

Context preservation now has regression coverage at the chat inlet and the Rust job's bounded model view. The complete candidate gate and signed-app trials are pending.

The flight replay on the later private candidate `5dafd579d` returned identical bytes after 139 seconds and opened a developer job. The follow-up corrects the repeat-delivery route. The release gate includes repeating this operation in the signed app and comparing the attachment ID and project journal.

**Current candidate.** The signed and notarized app from `981d533bd` passed the local automated checks and was exercised in the native app on a 64 GB M2 Max. The founder decides whether to publish the repository and archive.

| Work | Evidence on this revision | Remaining |
| --- | --- | --- |
| File delivery and long writes | Asking for an existing file in Project mode returned its original bytes. Finder opened it. The project and journal matched before and after. The writing status named the requested HTML file after a chat switch. | Check brief fidelity with unseen requests. One working, searchable guide missed its required count and size and gave inappropriate food advice. |
| Model choice and UI | All three local models answered, an alternative Heavy assignment survived restart, and the ChatGPT heading matched the provider receipt. Both requested media files played. Files and preview were exercised across 16 window states. | Close or scope attachment previews on chat changes. Verify missing-default-model progress and first-start labels on a clean profile. |
| Automated checks | Python 903 cases (30 skipped), 38 Node suites, Rust SDK, 2,782 Rust workspace tests passed without retry. | Repeat the 29-case UI acceptance runner and a clean first start on this revision. |
| Earlier acceptance | On `18812dee`, 25 of 29 runner cases passed. On `20024a37` chat was ready on Light in 5.5 minutes after a clean start and 44.6 GB of models downloaded in 15.6 minutes. | Other Mac memory sizes, system versions, restore, voice and toolchain download on a clean Mac remain open. |
| Rust cleanup | The combined candidate includes the private integration and the workspace regression suite. | Continue the measured refactor stages and matched multi-model trials in the [refactor baseline](docs/refactor/BASELINE.md). |

The private follow-up at `32eda00f3` adds job tool discovery, evidence of the toolset sent to inference, and standalone packaging for supported scripts in HTML attachments. The CSV and WAV trials passed in the Rust job runner. The same code delivered a working native HTML download including Three.js (805,970 bytes, no external requests offline). A 61-second filesystem search required intervention during generation. Repeat native generation without intervention and qualify the updated build before replacing the distributed archive.

The existing backlog also includes the missing CLI argument in delivery instructions, service start instructions, the weather CLI, the exported planet page, Excel number formatting, dark-mode editor controls, bilingual Settings, Ask and “Review or undo”. Chat slimming is paused. [Earlier release trials](docs/releases/0.3.1-alpha.md#known-limits)

**Next task.** Repeat the clean first-start and full native acceptance runs on this candidate. Record content correctness, including requested counts and interactions, separately from delivery. M1 remains active pending its benchmark criteria. [Release notes and verification limits](docs/releases/0.3.1-alpha.md)

The private historical recovery on the 2 December alpha base has headless regressions for local chat admission, named outputs with bundled libraries, preview servers, and advice on restored project versions. The next qualification step is the integrated app trial with unseen requests.

## Previous roadmap snapshots

**2026-11-30: first public alpha, before the shipping build.** Next task then: repeat outstanding defects on the integrated candidate, run the complete checks, verify the signed archive and record its checksum. Evidence by build in `output/prova-dal-vivo-2026-11-29/RISULTATI.md` and `output/prova-dal-vivo-2026-11-30/RISULTATI.md`.

**2026-11-27 (coordinator): first alpha.** Build `dist-livelli-c9e551de` on the SSD in
`/Volumes/M2 990 PRO/Earendel-builds/` (same code as main b9e512a3): yesterday's build plus the terminal levels the
person chooses (Protected by default, Ask, Open; item 9 below).
`scripts/check.sh` green on c9e551de (25 groups, 1972 Rust tests). Repository put in order the same day: merged
branches deleted, 26 old unmerged branches kept as tags `archive/<name>`, superseded session prompts archived, the bulk evidence `output/ear-104` and `output/ear-102` no longer tracked (still
on disk). On 2026-11-29, to prepare the public repository, studies of other products, superseded process
documents and force-added results left the repository; the founder keeps a copy.

**History rewritten on 2026-11-27** (founder's choice, to publish the repository privately at
`github.com/formray/earendel`): `output/ear-104` and `output/ear-102` were removed from every commit, so commit
hashes changed. Hashes written in documents before that date (363f683f, c9e551de, b9e512a3 and older) name
builds and old commits, not commits of this history; the old-to-new map and a bundle of the old history are in
`/Volumes/M2 990 PRO/Earendel-backup-2026-11-27/`.

**2026-11-26 21:00 (coordinator):** build `dist-finale-363f683f` (branch `ai/fix-collaudo-f728` at 363f683f, on the
SSD in `/Volumes/M2 990 PRO/Earendel-builds/`; main adds docs and one test to it) was started from wiped data with
nothing else running: chat ready on Light in 2 min 13 s. The day's builds were installed three times from wiped
data and tried live in English and Italian on Medium (Gemma 4 26B-A4B Q8), with one job on Heavy (Qwen3.6
35B-A3B Q8). Rows, times and causes: `output/collaudo-finale/RISULTATI.md`; what was learned:
`docs/LEARNINGS.md`, the two 2026-11-26 entries. Unseen English requests on Medium: on f4be57f1 three of four
delivered right (103-247 s) and one failed in 9.7 s on routing; on 6ff8eb92, after the routing rule changed, that
request was delivered right (a rerun) and four never-used messages were routed right; a correction sent in the
first seconds of a one-turn job was lost there and is applied on 363f683f (a rerun). Not tried on any build:
voice (dictation, reading aloud), the language menu in Settings, most Settings pages, a Mac without developer
tools. The founder copies the app and judges it.

Next, in this order:
1. `todo` — Node downloaded at first start when the Mac has none (small, in Earendel's folder), proven on a clean
   macOS user. Other languages: item 10. Today a Mac without developer tools runs Python and page jobs only.
2. `todo` — Quitting the app must stop `earendel-engine serve` and `llama-server` (seen live three times today).
3. `in_progress on branch ai/fix-prova-guidata-2026-11-27, not merged` (state 2026-11-28, last commit on the
   branch; last build `/Volumes/M2 990 PRO/Earendel-builds/dist-fix-prova-29d2acfc`, signed, not notarized, never
   launched; the last build used live was `dist-fix-prova-cb6b2612`). check.sh green on 29d2acfc (Python 1969,
   Rust 1987); the commits after it are docs only. Guided-test defects:
   - fixed and proven live: 1 dictation WebM/Opus (engine endpoint, real recording; the page path not separately),
     2 Read aloud (heard by Giuseppe; first silence's cause not proven), 3 voice per language and chosen voice,
     4 new chat proposes Medium, 5 delivered page opens in the chat's browser, real browser and globe (cookie
     import proven only on a fake database), 6 Settings ✕ (Giuseppe confirmed), 7 delivery after an early
     correction, 8 chronological stream, plan ticks, English rows, stopped job listed as stopped, 9 Models levels.
   - fixed, not proven live (code and tests only): 8 web-page delivery text, «What I planned», step animations;
     10 ChatGPT Reconnect/Disconnect; 11 Read aloud on Medium (voice margin) and voice errors in words; 12 a chat
     follows the work at the bottom (also Giuseppe's «chat follows the project» = graphics only), b no
     `<|channel>` marker, c no empty input/output boxes, d header shows the title, e stopped-before-first-word
     answer; 13 voice conversation keeps its microphone after the first answer in a new chat.
   - not done: 14 transcript view (Normal / Reasoning / Detailed: a default in Settings, an override per chat in the
     header's «…» menu; display only). Open WebUI's own `$settings.expandDetails` only sets how blocks start and
     is global; the per-chat level must be done in the page.
   Next: launch `dist-fix-prova-29d2acfc`, prove 10-13 live in English and Italian, then build 14.
4. `todo` — Delivery text: no compiler objects among the files, no model comments among the facts, the command
   with its real arguments (never `--help`, never without the argument it needs).
5. `todo` — Speed of Heavy on small jobs (17 min for a 500-line Rust tool: read the journal turn by turn).
6. `paused` — Slim chat (2,325 → 917 MB, branch `ai/snellimento-chat`): live checks, then merge.
7. `in_progress` — Rust host cleanup. R0 and the first 27 typed R1 reasons are on main (`104bae492`).
   Private integration `2cdd1ac75` joins candidate `8f9c89112` to the typed contracts, checks, scoped state and tool/HTTP splits.
   Next: finish R1 and R5 path coverage and run the central integration checks and live comparison.
   [R0–R8 status, follow-up branch and remaining gates](docs/refactor/BASELINE.md#r0r8-status-at-the-end-of-the-follow-up).
   [Measurements](docs/refactor/BASELINE.md#reader-refusals--2026-12-01) · [Plan](docs/refactor/PLAN.md).
8. `todo` — The language switch from Settings › General › Language clicked live (set through the preference today).
9. `done on branch claude/livelli-terminale-6290db, to review and merge` (2026-11-27) — Protected, Ask and Open are in the code with tests and in Settings ›
   Security › Arc's terminal. Live on Medium (Gemma 4 26B-A4B Q8), seven unseen requests in Protected: 55
   commands, 22 failed, none for a program not found, a write refused in the project or the wrong Python (on
   2026-11-26, counted the same way: 239, 85, 54 ours). Still ours: `supertest` is not in the offline mirror,
   a server on a port that is not leased gets EPERM. Not clicked live: the level control in Italian, «Deny» and
   «Always allow» on the Ask card, the undo of a command's files. Follow-ups seen: a run-only contract that
   delivers nothing (l3), the chat's composer turning `--` into `—`.
   **The person chooses how open the job's terminal is** (founder decision, 2026-11-26). Three levels in
   Settings › Security, the first is the default: *Protected* (a normal terminal inside the project folder: every
   usual command, `cargo`, `pytest`, `jest`, one Python, writes anywhere in the project; closed outside: no
   network, nothing read or written outside the project); *Ask* (the same, and what goes outside is asked in the
   chat, one command at a time); *Open* (the Mac's own terminal, no restriction, chosen knowingly by the person,
   at their own risk, with one plain warning). The aim is that commands stop failing on our own restrictions:
   on 2026-11-26, 66 of 103 failed commands in 37 saved jobs were ours (32 command not found, 21 writes refused
   in the project, 13 the wrong Python). «Review or undo» keeps working by comparing the project before and
   after each command; in *Open* it covers the project only, and says so.
9b. `todo` — Shell work (founder, 2026-11-26): a job should chain commands the way a terminal agent does
   (`sed -n`, `rg`, `cat`, pipes, several reads in one turn). Measure it on the saved journals (i1: 41 commands, 19
   failed) and remove what makes them fail: tools missing from the sandbox PATH, writes outside `build/`, one
   command per turn.
10. `todo` — «Protocollo fine del mondo» (founder, 2026-11-26): no fixed list of languages. Asked for a tool or a
   language the Mac lacks (Go, COBOL, anything), Arc searches the web, proposes the download and each install
   step in the chat, and after the person's yes installs it in Earendel's own tools folder (no system password)
   and makes it available to jobs. Node comes with the first start. Needs a job that may reach the network and
   write outside the project under approval; to be measured per model, not assumed.

11. `todo` — **Founder's guided test of the alpha, 2026-11-27** (clean install from the zip, English UI, Medium Gemma 4
   26B-A4B Q8). Handed to the session `fix-prova-guidata`
   (own branch, not merged). New defects, worst first:
   a. A job's delivery never reaches the chat when a correction is sent in its first seconds (correction at +4 s:
      the correction's parent is a message that does not exist, the job delivered at 4 min 43 s but the chat shows
      «Loading…» and «Received…» only; right panel «No project», bottom panel «Arc is not working»). For the person
      the job failed.
   b. Dictation never works: the WebView records webm/opus, `BYPASS_PYDUB_PREPROCESSING=true` leaves it unconverted,
      `/api/v1/audio/transcriptions` answers 415 «unsupported audio format».
   c. «Read aloud» under an answer: the host returns the audio (WAV bytes cached as `.mp3`) but the person hears
      nothing; only the automatic playback right after an answer is heard. Cause not found.
   d. The voice is Italian (Sara) whatever the app language, and the voice chosen in Settings is ignored by the chat
      (`VoiceSettings.chatScript` sets `tts.voice` but not `tts.defaultVoice`).
   e. The chat needs an integrated browser that opens a delivered page and runs it, with no click and no extra
      play button (founder decision, 11:05-11:12; the Artifacts page with its static preview stays as it is).
   f. The ✕ of the Settings window does not close it.
   h. A job reads out of order in the chat: plan on top, raw thinking, a summary line, tool rows, raw warnings,
      then the end. The founder wants one linear stream (thought, action, result) with smooth appearance, like
      Claude Code; the plan card stays «0 of 6 done» while work is done; after a Stop the job list still says
      «Running» and keeps counting.
   g. Small: the downloads popover is one word wide; «✓ scrive index.html» in Italian in the English chat; the
      final check of a Python job is the syntax only, so tests are not rerun after a correction; the model's own
      test files stay in the delivered project.
   Second guided test, 2026-11-28, on `dist-fix-prova-cb6b2612` (branch `ai/fix-prova-guidata-2026-11-27`): a-f and h
   seen fixed live; new, handed to the same session: ChatGPT has no Reconnect though its text asks for it; reading
   aloud refused for memory with a raw «External: 503» (the voice asks ~6 GB of room on a 64 GB Mac running Medium);
   the chat does not stick to the bottom while Arc works and jumps back; `<|channel>thought` shown in the thinking;
   empty «View Result» boxes; «New Chat» header; an empty answer to a chat message; voice mode does not reopen the
   microphone after the first turn (`channels=0`).
   Founder request 14 (2026-11-28): a transcript view like Claude's desktop app (Normal / Reasoning / Detailed),
   default in Settings, per chat in its menu.
   Confirmed again: item 3 (a new chat proposes «Arc Heavy», not downloaded). Worked: first start from the zip to
   the chat in ~6 min with the nine steps; a page job (metronome) right in 80 s; a question from another chat during
   a job; Stop; Settings › Security levels. Not tried: the language switch with restart (item 8), a Mac without
   developer tools.

Active milestone: **M1**. Session prompts: [docs/prompts/](docs/prompts/).

**Default models (2026-11-25, `claude/default-modelli-81206b`, code `done`, live check `todo`)**: the founder approved
the ranking of [docs/models/ranking-2026-11-25.md](docs/models/ranking-2026-11-25.md). Light Qwen3.5 4B Q8_0 +
MTP head at 32K, Medium Gemma 4 26B-A4B Q8_0 + MTP head at 256K (both Hugging Face, pinned by commit, size and
SHA-256), Heavy Qwen3.6 35B-A3B Q8_0 with its MTP (registry manifest c61138a7). The previous defaults, Flint 40B and
Inkling 2 Mini stay as choices in Impostazioni › Arc. Engine and setup tests and SettingsCheck green; `memory_mode`
and the 45 GB budget unchanged. The chat's photo filter sends Light's and Medium's photos to the vision model (they have no projector) and the
chat budgets Light at 32K. Not verified: the download of the two Hugging Face levels and their load in the app,
a photo and a long chat on Light in the app. Left out: 42574673 (keep 20 GB free on a registry download).
Next: build, then download and load each level in the app and send the five unseen chat requests.

**Offline libraries for jobs (2026-11-25, `ai/offline-packages`, data `done`, sandbox side `todo`)**: `scripts/offline-packages.sh` fills `<support>/offline-packages`. It holds 828 vendored crates (bevy, macroquad, minifb, pixels/winit, egui/eframe, serde, clap, tokio, reqwest, rand 0.8/0.10, regex, chrono, rayon, image, csv), wheels for Python 3.12 and 3.15 (pygame, numpy, pandas, matplotlib, pillow, flask, requests, pytest) and an npm cache (express, jest, vitest). Everything is pinned with checksums and the licences are checked. The skill `offline-packages` tells the model the lines to write. Each top-level crate builds offline with the network denied, and the window programs show their window ([docs/offline/packages.md](docs/offline/packages.md)). Next, owned by `ai/lavori-veloci`: cargo with registry dependencies from the mirror (source replacement via `--config`), PIP_* plus a venv in build/, a cloned npm cache, `EARENDEL_OFFLINE_PACKAGES` in the job environment, `install_package` made real, the brief line; the skill merges with that change, not before.

**No verdict, facts only (2026-11-25, `ai/lavori-veloci`, `in_progress`)** — founder decision of 25 Nov: the
host stops judging correctness. Switched off on the job path: the acceptance contract written before the code,
the acceptance examples, the checker after finish, the model review, the «verificato / con riserve» labels.
`finish` runs only the host's facts (compile or syntax check, the project's own tests, the page in the browser,
the tests the project already had), allows one edit for a real error message, and delivers at once. The chat lists
what ran (the host's checks and the model's last run per file: command, exit code, output excerpt), or says «Non
l'ho eseguito». An iteration on the same project («non funziona, cambia X») continues it, and a file the project
already had is changed with apply_edit, not rewritten. Builds on the SSD
(`/Volumes/M2 990 PRO/Earendel-builds/`): 21 = f6920b7a, 22 = 19ad1510, 23 = 540446f9, final =
261bcf02 (`dist-lavori-veloci-final`), final2 = 33a62f20 (`dist-lavori-veloci-final2`; check.sh green,
1946 Python + 33 + 21 Node suites + 1797 Rust tests).
Done since:
- 31ca3525, 59301516: routing by rule (make requests → project, a correction reopens the project);
- d86e4d93: no technology named → an offline HTML page for visual/interactive requests; a long file
  written in the same job is edited, not rewritten; «non compila: «errore»» in the facts;
- the mirror commit and 540446f9: cargo with dependencies from the offline mirror only; cargo in
  run_command runs as the cargo checks; src/main.rs found;
- merged motore-difetti (edaed610, f86f0617, 644d23fd, 6a55f57e, e5c21d9e), miglioramento (f5c74391),
  ai/offline-packages (2fd95467, 897876ad: the skill offers only Rust crates tonight);
- final build only: the Stop reaches the host (e5c21d9e), ends the model turn in progress (0d29d8e6) and
  is logged with what it matched (96a6d3c4); check_web takes the step names models write and says which
  numbers change on their own (fd11fed1); a Cargo.toml decides the build and errors come before warnings
  (faeaf9dd);
- open on final2 (progetto-465069ed0c5c): rewrite_reason given freely (a refused whole rewrite redone with
  a reason, 237 s); view_image offered with no vision model; check_web invalid_steps twice;
- left out: Python/Node from the mirror (venv fails at ensurepip in the job sandbox), install_package;
  a running job blocks other chats and a follow-up waits for it; the Stop is in (e5c21d9e, 96a6d3c4,
  0d29d8e6) but untested live (the night's presses did not reach the page; on final2 the native «Ferma»
  button sent no stop at all, and after a Stop 5 s in the correction did not reach the host in 60 s);
- final2 (33a62f20): ARC.md keeps «the file the person opens» and the next job stays on it; a second
  implementation in another language beside it is refused once, then noted; a long existing file is
  never rewritten whole without rewrite_reason; the app's WebView loads each build's UI (aa40ae40);
  a job never unloads a loaded Heavy only for slots or room (87da19ca);
- 73a0bd7d: the judge deleted (contract, checker run and verdict, acceptance examples and oracle, labels;
  about 5,000 lines). `developer_review_v2` stays: the previous engine (migrations, read-only sources)
  still reads its code with it, and it holds shared types; removing it means porting that engine first;
- 6619dcd8: with existing files the brief is shown their signatures and drops items naming what is in
  neither the request nor the files; a file the project had is refused a whole rewrite once, any size
  (Aider pilot, scale-generator);
- done in 69bca320: a failed job ships progetto.zip and says only why it stopped and the last result of each
  check; the finish gates that guess (ascii_words, data_helper, foreign_script, observe_required,
  working_directory, not run on the person's file) are notes «Da guardare quando lo provi», not refusals;
- a check wrong on its own, one more case behind the decision: the memory game's contract looked for
  «Ricomincia» before the victory, when that button appears only after it (collaudo-app, build 20,
  `progetto-5fc01322c015` seq 41); also «topo» and `test_string`;
- done: safe cargo. cargo_build/cargo_test run offline on a copy in build/cargo with the run's own CARGO_HOME,
  only for a package with no dependencies, build.rs, proc macro, .cargo config or workspace; the binary is
  build/app. RUST_RULES and the brief say so. Left: the brief still drops items that name cargo, and the plan
  engine's jobs_instruction still says «no Cargo.toml» (that engine has no cargo profile);
- build 21 (f6920b7a) on the SSD for collaudo-app; build 22 (b, c, d) next.

**`ai/lavori-veloci` (integration branch, 2026-11-24 night, `in_progress`)** — final build
`output/dist-lavori-veloci-18` (a34ada70, worktree `lavori-veloci-notte`; 16 was interrupted): lavori-veloci + `ai/motore-difetti-memoria-slot`
up to 1a3f6387. In it:
- the browser check runs animation frames, also with the screen locked;
- the end-of-job rule, and refusals journaled;
- review skipped when every observed check passed;
- acceptance runs the delivered program;
- HTTP servers are started and called;
- data files are never taken for output;
- node tests end when they end, even with a server left open;
- the engine fixes: free memory, no Heavy reload, Light off in «one», cache per template variant, MTP opt-in.

Real-app results: `output/collaudo-app/`. **`scripts/check.sh` on ab858c53 (2026-11-25 00:24–00:41, no model or
app running): green.** Python 1,942 + 33 tests; 21 Node suites; Rust SDK; Rust host 1,818 tests, none retried
(log `output/lavori-veloci-live/check-ab858c53.log` in the main checkout). Build 19 (same code, with de11b151): `output/dist-lavori-veloci-19`. Build 20
(7a9e821d, no «verificato» without an expected value): `output/dist-lavori-veloci-20`; its full check.sh waits until
collaudo-app has finished testing it. **First open item:** the end-of-job rule governs refusals at
`finish` only; in m2 (journal `progetto-2f36b6f3fa08/.../20261124T215853293Z-c08942cd.jsonl`) the model never
called `finish` and lost 25 min to six timeouts of its **own** `run_check node_test` (seq 62, 80, 85, 147, 156,
182), rewriting correct code. `--test-force-exit` (8ab71aae) removes the Node cause; still to do, generically: a
check that times out again with the same command and the same output tells the model so («same as before: the
tests passed and the process stayed open — a server or timer is left running»), and Python tests get the same
treatment. **Fixed on the branch after build 18, not yet in a build:** the contract's command carried an example
argument (`cargo run -- test_string`), so «ciao» ran as «test_string ciao» and a correct program was judged
`not_matched` (`progetto-72655ad3a496`, journal `…231335729Z-313bf285`); the command now stops at the program
(de11b151). Then, from collaudo-app on build 15 (not fixed tonight):
- **Ambiguous targets.** The browser helper found «1» ambiguous with «10»–«16» although a control is named exactly «1» (memory game, `progetto-8d480420bcbc`). Since a34ada70 this no longer causes rework; resolving to the exact name, or the first in document order, would let the check run.
- **How the host runs a multi-file project.** The checker ran it with «ModuleNotFoundError: No module named 'task_manager'» and asked for rework (`progetto-c95b330d55dd`, journal `…225527484Z-662def73`). The project should run from its own root with that root on PYTHONPATH (likewise Node module resolution). An import failure caused by how the host runs it must count as the host's fault.
- **The request's literal terms go unchecked.** The request asked for «elenca» and the model wrote «elenco»; it asked for pytest and got unittest. The review never completed within its budget tonight. Options: a short review limited to the request's literal terms, or a required-terms check generated from the request. Measure how often the review completes.
- **A check for a file nobody asked for.** The same job got `check_static_file output.json` (missing_static_file) though the request names no output.json: the static-file check must only look for files the request names.
- **Quotes from the request's prose reach the program.** A complex Rust job (`progetto-307d30aff199`, journal
  `…230355975Z-2582a3bf`) had the example written as “2*(3+4)”, and acceptance ran `build/app "\"2*(3+4)\""` with the
  quotes inside the argument. The program rightly refused «carattere non atteso: '"'» and the host asked for rework
  (23:08:11), then `input_ignored` (23:10:23), probably from the same cause. The quotes that wrap an example in the
  prose (" " “ ” « » ' ` ‘ ’) must be stripped before passing the argument. An argument the host built wrong must
  never cause rework. The same job delivered only main.rs, with no Cargo.toml, so the «cargo test» the request
  asked for cannot run (the tests pass with rustc --test). A tool the request names (cargo test, pytest) should
  be required of the delivery.

- **Expected values dropped as not stated.** Since 7a9e821d (build 20) a delivery is verified only if a check
  compares a concrete expected value. The contract model's `shows` are dropped when the request does not state
  them (`shows_not_stated`: three in m1 CSV, `progetto-10ce4e3e55b4`), so many correct jobs will end «non
  verificato: nessun valore atteso». This is the next generic job: once the program or page exists, check those
  values against the request (compute them on the example data, or accept them when the request's own words
  imply them).

Other open items: `check.sh` on the final commit at 00:40 (not run while the
tester measures); merge into main is the coordinator's and Giuseppe's call.

**Codex, night and morning of 2026-11-24** (evidence on
`/Volumes/M2 990 PRO/Earendel-bench-2026-11-24`): final29 notarized and on `main`. Heavy candidates at 256K (8 one-shot
Arc Bench tasks): Inkling 2 Mini Q8 7/8 (~13 min/task), Qwen3.6 35B Q8 + MTP 6/8 (3 min 45 s; 41.18 GB, at the 41.2 GB
limit), Gemma 4 26B Q8 6/8 (4 min 24 s, 31 GB), Flint 40B Q6 5/8. `ai/lavori-veloci` (`in_progress`, not merged):
single-page HTML delivery without a generator, reasoning cap in the local sampler, browser check, proportional
review; spinning-top test: first HTML at 32 s (Qwen3.6 35B Q8 + MTP) and 263 s (Inkling 2 Mini Q8), neither a
verified autonomous delivery yet. Open defects: a «standalone» page importing CDN scripts; a WebKit check without
actions passing before an animation-loop error; prompt cache reporting zero reused tokens between job calls.
**Founder decisions of 2026-11-24:** tiers are slots, always name the model; test contexts 256K (Medium/Heavy), 32K
(Light chat), the router prompt's real size (Light routing); Q8 where available, MTP on where supported; the RAM
budget and per-tier choice become rules from the machine's measured RAM (16–192 GB), not the fixed 41.2 GB; the
bonus exercises join every model comparison; defaults recommended by the coordinator from the numbers.

**final29, 2026-11-24** (`ai/integrazione-29` → `main`): one build with the five
branches of 2026-11-23 — `ai/inkling-2-mini` (llama.cpp b12649, Inkling 2 Mini in the catalog, «Usa per» measured
by llama-server, ubatch per level), `ai/memoria-modelli` (`memory_mode`, same commit 36891ffc), `ai/final28-difetti`,
`ai/chat-schede`, `ai/t3code-fornitori` (integrated). The full `scripts/check.sh` on 282f6df0 passed. Python ran 1,938 tests (10 skipped) plus 33,
21 Node suites and the Rust SDK passed, and all 1,732 Rust host tests passed without a retry.
The signed candidate is in `output/dist-031-final29` in worktree laughing-bhabha-ec4ae4.
Apple accepted submission `e8fe3158-17ae-4ccb-a3b1-29901c20c076`; stapling and Gatekeeper passed. See `output/integrazione-29-logs/`.
Five new native chat requests with Qwen3.6 35B coding Q4 produced the expected answers, including a CSV
aggregate and a lookup in an attached document (2.02–13.18 seconds from send to completion). Evidence in
`output/integrazione-29-logs/chat-smoke` and `live-final29` under the same log directory.
**Next live checks:** chat cards (H-047, H-094, F-070, G-093, G-096…G-098), Fornitori/Modelli/selector
(I-001…I-008), final28-difetti (H-046, H-076, A-106, H-060, H-082/G-143, Concisa), unseen development
requests and `memory_mode` one/auto. Five chat turns do not update the historical inventory of 600/817.

**Static delivery and review (`in_progress`, separate branch `ai/lavori-veloci`).**
The native path now opens the requested HTML and checks its interactions through WebKit. On Qwen3.6 35B coding Q4,
two single-page jobs produced working HTML. The first candidate exhausted its review allowance twice. After a
single evidence-based review was introduced, the new request reached the chat in 166.9 s. Replaying the baseline
found a second issue in publication when the stored chat had lost its assistant reply. On 8d05e182 both pages were downloaded from the native chat and passed all seven offline interactions. Parking replay took 145.7 s versus 377.1 s on final29. Evidence and next runs
are in `output/lavori-veloci/DIARIO.md` and `output/lavori-veloci/live-candidato/` in the feature worktree.

The 3D replay on Qwen3.6 35B coding Q4 wrote HTML in 206.6 s. After 23 attempts to finish, the job was stopped at 24 min 40 s. The offline artifact responded to its controls, but its rotor was visually unrecognizable. Commit `4b21910c` corrects the desktop-runtime contract for an explicit static page. Next native verification covers visual fidelity and ZIP delivery. Three CLI runs on Qwen3.5 9B Q4 produced correct local programs and zero downloadable ZIPs. See the feature diary for the remaining review issue.

The first-write and browser-check changes are in 90322ae5 and 1ee87019. The previous first write took 29 min 27 s, with offline interaction checks.

**Original timing target:**
- A single HTML page asked in chat with Inkling 2 Mini Q8 took 36 min to reach `finish`, with review still running at 47 min (start 23:30 on 2026-11-23,
  progetto-4f59f4c0eefc): the model writes a generator `main.js` instead of the HTML, one write_file was refused
  with restricted_file, long reasoning before every step. Target: under 10 min. Timing breakdown:
  `output/inkling-2-mini/turbina-volo.md` in worktree suspicious-almeida-074e67.

**Model decisions of 2026-11-23 (founder):** every level at 256K; the lightest compression that fits, Q8 where it
fits (Inkling 2 Mini: IQ4_NL ran into the token cap without code on 4 of 8 one-shot tasks, Q8_0 passed 7/8);
`memory_mode` one/two/auto, the default (today `two`) decided after the per-level ranking
(`output/memoria-modelli/RAPPORTO.md`, worktree suspicious-mirzakhani-d662b4); Inkling 2 Mini is a candidate for
Medium and Heavy; chat cards and the t3code-style Fornitori approved and shipped in final29.

**Inkling 2 Mini, 2026-11-23** (branch `ai/inkling-2-mini`, not merged; report `output/inkling-2-mini/RAPPORTO.md`,
note [docs/research/inkling-2-mini.md](docs/research/inkling-2-mini.md)): llama.cpp b12649 keeps Light, Medium, Heavy
as they were; Inkling 2 Mini (IQ4_NL) is in the Heavy catalog, not recommended: one-shot Arc Bench 7/8 vs Heavy 3/8,
2.5–4× slower, 96K max beside Light. **Founder decides** any default change. `todo`: a Rust runner for Arc Bench's
developer job (bench/run.py drives the frozen Python job), then the quick tier Heavy vs Inkling with the same reviewer;
the five chat requests with the Mac free (`output/inkling-2-mini/evidence/tools/chat5.py --foreground`).

**final28-difetti, 2026-11-23** (`ai/final28-difetti`, build final28s, goes into final29): fixes for Concisa, B-006,
F-015, H-046 (sandbox note + checker that invented a program), H-070…072 (generic rules), H-076, H-082, A-106, each
with a failing test first. Live on final28s: PASS 600/817 (73.4 %). **Next on final29:** H-076, A-106, H-046, H-060,
H-082/G-143 (needs Giuseppe's direct yes to delete 10 test proposals), Concisa in chat, 5+2 new routing requests.

**final28 live inventory, 2026-11-03/05** (`ai/final27`, builds final28m → final28r): 817 controls (final26 inventory A–G,
768, plus part H, 49, for the tools added since) driven live by `tests/live/inventory.py`. Five passes,
fixes between them: PASS 36.6 % → 47.5 % → 55 % → 60.6 % → 63.8 % (521). 81 rows were CHANGED (the app
moved on by design: Arc Heavy into Fornitori › Arc, Ferma asks first, …); on 2026-11-05 every one
was rewritten to check today's behaviour strictly (all judged intended, none a defect) and was rerun on final28r: **PASS 595/817 (72.8 %)**, FAIL 33, BLOCKED 20, NOT_RUN 169. Ceiling without the founder ≈ 80 %: 165 NOT_RUN need him, accounts, keys or
downloads. **Next:** the rerun's real percentage; triage of the 31 FAIL / 19 BLOCKED (H: view_image,
table routing by rule, cloud write_file card, memory proposal); live check of personality and of the
composer Stop on final28r; then one `check.sh`, notarize, Gatekeeper, hand-over.
**Released locally 2026-11-05:** `scripts/check.sh` green on the final tree (1935 Python, 1714 Rust, Node,
SDK), `ai/final27` fast-forwarded into `main`, final28r (0.3.1-rc1, `output/dist-031-final28r` in the
integration worktree) notarized and stapled, Gatekeeper «accepted, Notarized Developer ID». Not installed
in /Applications (founder's call), nothing pushed.
**Checked 2026-11-05 01:48:** the cloud model switches and budget (D-078, D-079, D-084) PASS on final28r once
the engine was stable: their failures came from the engine restarting mid-run. Real failures left among
the rewritten rows: B-006 (a helper's Ferma), F-015 (no «Sforzo» section), B-064 blocked.
**Founder request 2026-11-05 (`in_progress`, built on `ai/chat-schede` 2026-11-23, into final29; live rows H-047, H-094, F-070, G-093, G-096…G-098 still to run):** a job's choice for the person (`ask_person`, and the same card
for approvals) must appear as an interactive card inside the chat, under the turn that asked it, with
its options as buttons, not as a native macOS window/panel (today `packaging/ArcActivity.swift:356-394`).
The answer still goes through `/earendel/questions`; H-047 and the approval rows then check it in the chat.
**t3code Fornitori/Modelli/selettore (`in_progress`, branch `ai/t3code-fornitori`, 2026-11-23):** proposal
approved (output/t3code-design/proposta.md); built with tests and renders (output/t3code-fornitori-render/):
Fornitori as cards, Modelli › Sul Mac / Nel cloud, selector icons, short names, rail, ⌘1…⌘9, spend line.
Generic monograms: no provider allows its logo without asking. **Next:** live rows I-001…I-008
(tests/live/inventory_parts/part_i.py) when the founder gives the app; then merge.
**Founder request 2026-11-05 (done above):** take inspiration from t3code
(https://github.com/pingdotgg/t3code, study its UI first) for the interface, above all the provider and model
configuration (Impostazioni › Fornitori, Modelli, the model selector): provider icons, clear menus, fewer
words. Propose the design to the founder before changing it.

**final27 live A-to-Z test, 2026-11-02/03** (`ai/final27`, builds final27d → final28a, results in
`output/final27-esiti.md`): CSV totals, long documents, Heavy-first memory without swap growth,
cloud models with tools and per-project consent, read-only project questions, English app and host,
tool parity with Claude Code/Codex, live suite `tests/live/`. **Next:** `in_progress` document
prewarm (fix or off by default: on final28a it slowed the first answer to 74.7 s);
`in_progress` flaky workspace tests under load; then one `check.sh` on the final tree, final build,
notarize, Gatekeeper, live check of English cloud note, Medium, slot restore and the new tools.

**Rust switch done 2026-10-29 (0.3.0).** The app's task module, developer job, tools, acceptance and
review run in Rust (`host/`, binary `earendel-host`). Since 2026-10-30 (founder) there is no Python
rollback: the bundle no longer ships the Python host and `EARENDEL_HOST=python` is gone (first
full-app check: final8). Procedure and evidence of the switch (history):
[docs/releases/rust-switch-runbook.md](docs/releases/rust-switch-runbook.md),
[docs/releases/release-0.3.0.md](docs/releases/release-0.3.0.md). Not in Rust: the Docker backend
(off by default). Subagents run in the Rust host. Next: the 0.3.1 branches
after review (rust/progress-inline, rust/diff-timeouts, acceptance checks, cwd independence), then
the disk and order of Fase 3 (plan of 2026-10-27).

**0.3.1 on `main` 2026-10-30** (`ai/031-integration` c98d9d7e, fast-forward approved by the founder):
every finished 0.3.1 branch, native chat and embedded engine by default (no Docker, no Ollama app),
256K context for every service, plan/review budget 257,024 bytes. Signed build
`output/dist-031-final4` (not notarized). **Next, still pending:** the live test of the 10 unseen
requests in the native app on final4; then notarize and write the release notes.

Research update 2026-10-29: a review of another agent's architecture
added controlled crash/DB/tool-loop/context probes and a separate Python/Rust gap analysis. Research only: no product,
model or personal configuration change; scripted HTTP peer, no new model inference.
Next operational priority remains the Rust switch's S4 native flows below; the report's proposals
do not replace the active task order or mark any runtime gate complete.

| Task | Status | Owner | Objective | Done when |
|---|---|---|---|---|
| M0.1 | **done** 2026-10-18 | session `local_a7c8146e` | Finish the developer-loop comparison: current loop vs tool loop vs Goose, Heavy and Medium, U04 and U05 | Done: [docs/research/ear-104-developer-actor-2026-10/developer-review-v2.md](docs/research/ear-104-developer-actor-2026-10/developer-review-v2.md) (end-to-end table, recommendation: tool loop + reviewer v2 with Heavy reviewing); runs in `bench/results.jsonl` |
| M0.2 | **done** 2026-10-18 | Claude | Consolidate on `main`: primary checkout on `main` (fast-forward to `3f2f419e`), its uncommitted Codex work saved as `75730224` on `codex/ear-104-rea-contract`, `output/` and `.serena/` ignored; `claude/heuristic-chandrasekhar-326356` merged (only ROADMAP conflicted; its three design docs moved from the archived `docs/planning/` to `docs/research/`) | M0.1 branch merged into `main`, `scripts/check.sh` green; old branches kept |
| M0.3 | **done** 2026-10-18 | Claude | `scripts/check.sh`: all suites, explicit Python ≥ 3.11 and Node ≥ 22 | 903 + 33 Python, 4 Node, Rust SDK tests green on `claude/rust-screen-release`; after M0.2 on the merged tree: 954 + 33 Python, 4 Node, Rust SDK green |
| M1.0 | **done** 2026-10-18 (native evidence pending) | session `local_…m1-0` | **The chat is an agent with tools; no selector in front.** Every chat turn goes to the selected model (Light, Medium or Heavy) with Ollama tool calling: `start_project` starts the developer job, `create_file` takes the file-action path, text means answer (or ask back). The "Progetto" button only forces `start_project`. Keyword rules decide nothing; their opinion is only logged to flag mismatches. Every path shows progress (phase, elapsed, route and who chose it). Redirected 2026-10-18 by the founder from "classifier in front" to this design. Founder test 2026-10-18 failed: "…defenders che non permettoo la modifica" was read as a prohibition | Evaluation set ≥ 100 real and paraphrased requests (IT/EN; instructions, development in many styles, files, chat, prohibitions, ambiguous → ask): first action correct ≥ 97 % on Medium and Heavy, Light reported; native app: the founder's request and ≥ 20 unseen requests from the set reach the right path with visible progress (screenshots or probe logs) Done so far: [research note](docs/research/m1-0-routing/README.md) — first action correct, held-out h1 (52): Light 100 %, Medium 100 %, Heavy 96.2 % alone and 100 % with the hand-off to Light (Light takes the first action for Heavy chats); v2 (105, second pass): 100 % / 99.0 % / 93.3 %; keywords 74 %. Live: the founder request gets `start_project` (rust, graphical, Desktop) with Medium and with Heavy→Light. **Open:** native-app run of the founder request + the 50 unseen requests in `bench/routing/native-app-sample.json` (release gate) with screenshots — computer-use access to Earendel was declined in the session, see Authorizations needed |
| M1.1 | **done** 2026-10-18 | Claude | Bench runner `bench/run.py` on the real developer path, hidden verifiers, JSONL results | Done: `bench/run.py` + `bench/report.py` (README "Running"), u05 L3 verifier with reference good/broken. Medium + tool loop (Heavy reviewing): u05 **pass** L3 (26 min, 94 %); u04 **fail** L3 — job and review accepted, but the app showed 4 colours on a 5-colour screen (its Kohonen map never separates the window colour): a review false accept (results lines 15, 16, 24; evidence `output/bench/2026-10-18/`) |
| M1.2 | **in_progress** (content done 2026-10-18; baseline pending GPU) | Claude | Arc Bench v1: 30 tasks, ≥ 6 per domain, levels 1–4 weighted towards 3–4, real-world verifiers; a quick subset of ≈ 15. Also: u04 verifier v2 (fail on swatches of colours not on the screen; jail the app run: no exec, no Apple Events — LEARNINGS 2026-10-18) as a new task id; reference good/broken for u04 | Content done: 30 tasks (software 8, ml 8, systems 7, hardware 7; L1:1 L2:4 L3:13 L4:12; 15 quick), every verifier proven on reference/good and reference/broken in `tests/test_bench_tasks.py` (kohonen-v2 by hand: needs the screen); authoring guide `bench/AUTHORING.md`. Remaining: quick-tier baseline for Medium and Heavy with frontier per domain (`bench/run.py --task quick`, ≈ 6 h per model) |
| M1.3 | **done** 2026-10-19 (native proof pending the human test gate) | Claude | Make the M0.1 winner (tool loop + reviewer v2, Heavy reviewing) the default developer path in the app. Already in the app as an opt-in menu setting (`developer_settings.py`, off by default) | Native app run of U04 delivers to the Desktop; old loop kept behind a flag until bench shows parity Done: `developer_settings.engine()` defaults to `tools` (tool loop + reviewer v2, Heavy reviewing when installed); only an explicit `{"engine": "plan"}` selects the previous engine, behind the menu item "Usa il motore di sviluppo precedente" (no more "sperimentale"); migrations and read-only verification keep the previous engine. Tests: default, explicit plan, damaged file, menu wording. **Open:** native-app run of a project request (human test gate); remove the plan engine when the bench shows parity |
| M1.4 | **in_progress** (code and verifier done 2026-10-19; model measurement after the M1.1 baseline) | Claude | Sandbox tools: allowlisted terminal commands, ffmpeg, package install from local mirror (stub until M2) | Bench tasks using ffmpeg and a CLI tool pass Done: `Workspace.run_command` (python3, node, rustc, ffmpeg, ffprobe when installed; sandbox, no network, writes only `build/`), child processes for python_test/node_test/launch_cli with a sweep of sandboxed leftovers, `install_package` M2 stub, prerequisites list the commands; tool loop tools `run_command`/`install_package`; bench task `sys-video-clips-python` (ffprobe + decoded-frame L3 verifier, good/broken proven). Chat side (main session decision 2026-10-19): the chat agent's fourth tool `run_command` works in a per-chat sandbox (`chat_commands.py`: attachments copied to build/in, results from build/out published as verified attachments, host-written reply, progress, Stop); `start_project` now says "write a program" vs "run a tool on my files"; chat bench tasks `chat-video-shrink-mute` and `chat-csv-country-counts` (proven), routing set `bench/routing/commands-c1.json` (30). **Open (GPU, after the baseline):** re-measure routing with 4 tools on v2, h1 and c1 (≥ 97 % Medium and Heavy); model runs of the media and CLI tasks, chat and tool loop |
| M1.5 | **done** 2026-10-20 (0.2.2; native chat 4/5) | Claude | Release 0.2.0 | Done: notarized `output/dist-0.2.0/Earendel-0.2.0.zip` SHA-256 `d7b0880cc8aee2983e1beaed82896316e8d907fce86e80cf4a288b378f14762b`, Gatekeeper accepted, notes [docs/releases/release-0.2.0.md](docs/releases/release-0.2.0.md). **Open:** native-chat test with 5 unseen requests (founder at the Mac for screen-control approval), then the sealed human test gate |
| M1.10 | **done** 2026-10-20 | Claude | **The loop crippled the models.** Thinking off, temperature 0, 2-exchange memory, no repeat breaker, no way to run the program, hidden failures (LEARNINGS 2026-10-20). Rebuild the actor's working habits after current agents (Claude Code, OpenHands, Aider, Qwen Code) | Done: reasoning with the card's sampling, plan, 8 skills, repeat breaker, reflection, run `build/app` with stdin, leased test ports, `observe_app` with a known screen and mandatory observation for window apps, reviewer loop breakers. Live (Heavy, used by hand): 4/5 new requests correct (log analyzer, bank CSV, MLP, du); URL shortener and the screen-colour app not yet |
| M1.6 | **done (refuted)** 2026-10-18 | Claude | Was: move `capture_screen` to ScreenCaptureKit because the capture missed the app's own window | Measured in the u04 setting: the SDK's capture sees its own window (8.7 % vs 8.5 % ScreenCaptureKit); no host defect. A ScreenCaptureKit version was built and reverted (no measured benefit). Evidence `output/bench/2026-10-18/m1.6-capture-experiment/`, LEARNINGS 2026-10-18 |
| M1.7 | **done** 2026-10-19 | Claude | Heavy engine reliability: Heavy (`qwen3.6:35b-coding`, MLX) panicked on 0.40.6 (`cache: offset N exceeds N-1 stored keys`; Metal "Impacting Interactivity" on 83k-token prompts). Find a GGUF build of Heavy or an equivalent coding MoE in GGUF, measure speed and stability. External agents are already capped at 32k (agent settings plus a proxy `413` over 128 KiB) | 2 h of Heavy jobs and a full bench run without an engine panic; decision recorded with tokens/s Done: [research note](docs/research/m1-7-heavy-engine/README.md). GGUF `qwen3.6:35b-a3b-coding-mtp-q4_K_M`: 8 real Heavy jobs (tool loop + reviewer v2, GGUF as both), 120.5 min, 555 calls, 0 engine errors; u05 PASS 7/7. Speed vs MLX: short prompts equal (generation 42–71 vs 65–69 tok/s), at ≈20k tokens prompt 270–350 vs 605–770 and generation 18–24 vs 54–62 tok/s. Decision: GGUF via `prepare_models.SOURCES` (switch at the next app start, MLX weights not deleted by any session) |
| M1.8 | **in_progress** (code and tests done 2026-10-19; measurement after the baseline) | Claude | **Spec first.** For project requests, the agent's first step turns the natural-language request into a structured brief — goal, numbered requirements, interfaces, constraints (offline, Desktop), acceptance checks, open questions — following the Anthropic/OpenAI/MIT prompting guidance (clear goal, context, explicit requirements, success criteria). The original request is always kept next to it. The chat shows "Ho capito così: …"; it asks only when an open question changes the result. Code, reviewer v2 and L3 verifiers work from the brief and the original. Not for plain chat. Builds on M1.0's agent | On the M1.0 evaluation set and the bench, briefs are measured: every requirement in the original appears in the brief (audited sample), reviewer false accepts drop versus M0.1's 2/21, no added latency on non-project turns Done: `developer_brief.py` (one structured-output call on the job model: goal, numbered requirements, interfaces, constraints, acceptance, open questions; never blocks on its own failure); the app's tool loop makes it first (`brief_first`), shows "Ho capito così: …", and the success message keeps it; a question that changes the result stops the job before code and asks; the answer continues from the original request by host receipt (`pending_clarification`, route source `clarification`), marked `clarified`; tool loop and reviewer v2 read the brief after the original, which stays authoritative; `bench/run.py --no-brief` for A/B. Zero calls on non-project turns. **Open (GPU):** brief completeness on an audited sample, reviewer false accepts vs 2/21, latency |
| M1.9 | **in_progress** (code and regression tests done 2026-10-19 on branch `claude/ai-review-false-accepts`, not merged until the Medium series ends; measurement pending GPU) | Claude | Root-cause the 4 reviewer false accepts of the Medium baseline (hw-cobs-rust, hw-modbus-rtu-rust, sw-kv-http-node, sys-page-replacement-rust) and fix the cause generically | Regression tests from the recorded evidence red before, green after; bench rerun of the 4 tasks plus quick subset with and without `--no-acceptance`: false accepts drop, no new false rejects. Done: cause = no independent execution of the delivered program (LEARNINGS 2026-10-19). `developer_jobs.guard_test_result` (test check needs the runner's summary), `developer_acceptance` (request examples + example-validated independent oracle, before the review; `bench/run.py --no-acceptance`). **Open (GPU):** rerun, spec quality, false rejects, latency |
| M1.12 | **in_progress** (code and tests done 2026-10-23, merged into main; measurement in the app pending) | session `m1-12-input-variants` | **Input variants.** Metamorphic testing of a program that reads files: the host rewrites a sample the program already handles the way real exports differ and reports where the output changes, so the model sees the defect concretely. Tool `try_input_variants` (`scripts/developer_variants.py`), one sentence in the `real-input` skill; not a finish gate | Done: variants (delimiter , ; tab; decimal comma/point; thousands; dates yyyy-mm-dd, dd/mm/yyyy, dd.mm.yyyy, with/without 00:00; durations h:mm:ss and mm:ss from clock values or a minutes/seconds/hours header; BOM; CRLF; blank lines; final newline; header case and spacing; column order; extra ID column), skipped with a reason when they would need an invented value; output compared by line, allowing values echoed as written. Tests `tests/test_developer_variants.py`: a program reading `33:42` as 3342 is reported on duration-hms/ms with `6:29/km → 642:42/km`, a robust one passes all 15 on that sample, a planted link in build/ is removed, never followed. **Open:** native-chat measurement (does Arc call it, does it fix what it shows); then decide whether data programs must call it before finish |
| M1.13 | **in_progress** (code and tests done 2026-10-23 on branch `worktree-agent-aa7dfc07a7162de3c`, not merged; measurement in the app pending) | Claude (side session) | **Real file in project jobs** (M1.11 fix 2a). Files attached to the message that starts a project reach the job: copied (≤ 4 files, ≤ 1 MB each, safe names, links never followed) into `build/in/`, named with their first lines in the opening message; finish is refused until the current source ran on one of them (`real_input_required`, like `observe_required`; window apps excepted); the host reruns the actor's last command on a restored copy before the review and refuses a crash, a timeout or no output (`real_input`). The brief describes file contents by meaning, never as exact headers, and sees the attached first lines | Done: `ToolLoopJob.add_inputs`/`real_input_gate`/`real_input_check`, `developer_runtime.add_attachments` (reuses `chat_commands.attachments`/`fetch_input`), `BRIEF_INSTRUCTION` rule; tests `tests/test_developer_real_input.py` (a script written for a guessed header is refused on the real export in a real sandbox). Skipped: asking for sample lines when nothing is attached (bench jobs cannot answer `needs_clarification`; no GPU to measure how often it would ask). **Open:** native-chat round of five data requests with a real export attached |
| M1.18 | **in_progress** (0.2.18 notarized 2026-10-24) | Claude | **Native chat with attachments and corrections.** Requests and follow-ups sent through the app as a person would | Done so far: five causes fixed with tests (LEARNINGS 2026-10-24); lines-of-code request and its correction after a full restart correct by hand (7 + 5 min, same project). Guest-list correction held on 0.2.21 (earlier output shown, word comparison, review requirements from the request only): right in 10 min. Router Italian vs English 52/52 both. **Next:** 0.2.22 with shipped bytecode; measure English briefs on the bench quick subset |
| M1.19 | **in_progress** (code and tests done 2026-10-25; native check pending) | Claude (side session) | **Startup and long chat answers.** A Light evicted by another Ollama client after a successful preload no longer fails startup; a plain chat reply's limit counts silence (extended while visible text grows, ceiling 600 s = 4,800 tokens at 8 tokens/s), and at expiry what streamed stays under "Risposta incompleta" | Done: `prepare_models.prepare`, `reasoning.extend`/`expired`, `task_loop.wait_message`; tests replay the 2026-10-24 21:35 startup and the two timed-out turns (LEARNINGS 2026-10-25). **Open:** in the native app, one long answer and one startup with another Ollama client active |
| M1.16 | **in_progress** (code and tests done 2026-10-24 on branch `worktree-agent-aeeb9d763c2ce0c00`, not merged; measurement with a real follow-up pending) | Claude (side session) | **Project memory**, as `CLAUDE.md`/`QWEN.md` for other agents. Each project keeps `.earendel/ARC.md` (≤ 2 KB, host-owned: never a source, reviewed, exported, given to the brief, writable by the sandbox, or opened through a link). At delivery the host writes the facts it has (finish summary, last run on the person's file and its first output lines, review verdict) plus Arc's optional ≤ 300-character note (finish `memory`); every continued turn reads it before the files listing, and the host appends the person's follow-up under "Corrections so far" whatever the outcome. Per-account preferences (`Projects/<account>/.earendel-preferences.json`): language from `request_language`, Italian → decimal comma and dd/mm/yyyy, shown as one line | Done: `scripts/developer_memory.py`, `Workspace.read_memory`/`write_memory`, `ToolLoopJob.load_memory`/`save_memory`/`load_preferences`, `_admit` sets `preferences_path`; tests `tests/test_developer_memory.py` (written at delivery, read on a continued turn, capped, links refused, absent from a new project, preferences shown, review input unchanged, brief and reviewer never see it). **Open:** five repair follow-ups in the native chat: does Arc reuse the recorded command to reproduce first, are corrections kept across two follow-ups, do programs show decimal commas |
| M1.20 | **done** 2026-10-25 (native chat check pending) | Claude (side session) | **A shell for project jobs**, as Claude Code's main tool. `run_command` sends any line that is not one allowlisted program with plain arguments to `Workspace.run_shell`: zsh in sh emulation in the same sandbox (no network, reads only the project and system folders, writes only `build/`), PATH = run_command programs + 76 Unix tools, exec allowed only for them; pbcopy/osascript/open/curl absent; refusals list what is available | Boundaries covered by real-sandbox tests; bench with and without (`bench/run.py --no-shell`) on 4 tasks, Heavy: does not score lower. Done: refused commands 18 → 0, passes 2/4 vs 0/4 (one run per arm), turns 233 vs 294, 139.6 vs 157.3 min; here-documents fixed (macOS `/bin/sh` writes them to `/tmp`). Note: [docs/research/shell-run-command-2026-10/](docs/research/shell-run-command-2026-10/README.md). **Open:** native chat with unseen requests that make Arc use the shell |
| M1.23 | **done** 2026-10-26 (native chat check pending) | Claude (side session A) | **Environment gaps found by Claude inside Earendel.** Brief faithful to the request, one voice between guidance and review, honest shell, compiler and observation feedback, delete and run-on-previous tools, stale build/app rebuilt | Done: every gap fixed with a test or recorded as not real ([docs/research/claude-in-earendel/README.md](docs/research/claude-in-earendel/README.md), `tests/test_environment_gaps.py`); bench on 43eb3289: Heavy 2/4 (1/16 before on the same tasks), Medium 1/4 (two losses to the 60-minute deadline) |
| M1.25 | **in_progress** (code and tests done 2026-10-26; Medium measurement pending a GPU slot) | session A | **Time limits from measured speed for Medium.** Brief and brief-check limits derive from 8 tokens/s; a job whose first measured actor turns are all below 15 tokens/s gets its deadline stretched once by 1.5 (60 to 90 min), and the chat turn allows it; every job reports `phase_seconds` (actor, brief, checks, acceptance, review, observe) | Medium quick subset with the stretch not lower than without; phase times read from real jobs before any further tuning |
| M1.24 | **in_progress** (code and tests done 2026-10-26; writer measurement on Heavy and Medium pending a GPU slot) | session A | **Skills learned from verified successes** (Hermes P1/P2): draft only after a native job the host verified, Hermes rules ported under MIT, blocking validation (paths, request and bench overlap, read-before-write), candidates promoted only if the bench does not score lower, usage via `skill_usage.py`, archive never delete; learning off for the human test gate (`skill_learning: false`). Hermes items 6 (untrusted output as data) and 17 (ARC.md declarative facts) done 2026-10-26 on branch claude/nice-haibt-dd04b2 (merge after the S2 hold); item 7 (recipe detection for continued projects) deferred: no measured failure from a continued project Arc did not create | A verified job yields a candidate, a failed one nothing; a draft with bench or request text is refused; promotion blocked by a lower bench score; measured on Heavy and Medium |
| M1.26 | **in_progress** (runner done 2026-10-26; matrix runs queued after Rust, A and C) | Claude (side session B) | **Environment limit next to model limit, permanently.** `bench/tools/claude_actor.py`: a headless Claude agent in the actor's place through the bridge, with no built-in tool (only `show`/`reply`/`write_gaps` over MCP), the hidden verifier run afterwards, an automatic audit that marks any other tool use `invalid`; `bench/tools/claude_matrix.py` for the table | Matrix of the 15 quick tasks (Claude actor, Heavy, Medium on the same commit) with gaps grouped by cause in [docs/research/claude-in-earendel/matrix.md](docs/research/claude-in-earendel/matrix.md). Done: runner, audit, tests (`tests/test_claude_actor.py`, `tests/test_claude_matrix.py`), bench README. **Open (GPU):** the 45 runs on `fa8607c4` |
| M1.21 | **in_progress** (2026-10-25) | Claude (side session C) | **Model refresh and fine-tuning groundwork.** Survey of open models (Flint 40B-A2.5B, Gemma 4 31B, GLM-4.7-Flash for 64 GB; gpt-oss-120b, Mistral Small 4, Qwen3.5-122B for 128 GB); verified-trajectory dataset; Tinker plan; local LoRA pilot; Medium treated like Heavy | Candidates measured on the quick tier next to Heavy and Medium on the same commit with a decision per role; Medium's failure clusters sent to session A; dataset counts; Tinker plan with authorization; Italian guide. Done: survey and 128 GB plan (`docs/research/model-refresh-2026-10/`), dataset (`training/`), Tinker plan, terms reading and guide (`docs/research/fine-tuning/`). **Open (GPU, queued after session A):** quick tier ×5 models on `8b64ba53`, routing, reviewer benchmark, LoRA pilot |
| M1.29 | **in_progress** (code, tests and isolated real-model run done 2026-10-29 on `ai/031-project-continuity`; Swift window check open) | Claude (side session) | **Corrections change the project they correct** (S4 rows 20, 23–25). Project selection by the nearest host receipt past questions and commands; language from the sources; copied project names; Arc projects in Progetti locali; delivered program in the chat command sandbox | Done: causes in LEARNINGS 2026-10-29, tests in `developer_intent`, `developer_runtime`, `developer_sessions`, `chat_commands`; check.sh green. Isolated run on the real models (build `output/dist-031-continuity`, `tests/rust_port/app/isolated_stack.py` + `native_chat.py`, own Open WebUI container, scratch HOME): a project from an attachment, then five new follow-ups, a host restart before the third and the fourth from a new chat by pasted id: all five changed `progetto-29a1a69d502f` in place, earlier behaviour kept (run by hand: 6 words, 26 letters, argv, longest word); the command turn ran `progetto/main.py` (6, the attachment gives 7); Progetti locali listed the project. Model note: the third correction also dropped short words' letters from the letter total (17 instead of 19, not asked). **Open:** the Swift window part (WKWebView chat, Progetti locali window, «Copia nome»), which needs the app on 47321 |
| R0 | **done** 2026-10-25 (analysis only) | Claude (side session) | Rust migration of the host: what it involves, for the founder decision of 2026-10-24 | Done: [docs/research/rust-migration/README.md](docs/research/rust-migration/README.md) — 55–80 agent-days after a phase 0 in Python; strangler S1 core (PyO3) → S2 sandbox → S3 job → S4 host; start criteria C1–C7 not met today. Quick win found: the app ships no bytecode (0.5 s CPU per task-module start, 0.07 s with a cache), phase 0.1 |
| R0.1 | **done** 2026-10-25 | Claude (side session) | Phase 0.1 of the Rust analysis: ship precompiled bytecode in the app | Done: `scripts/bundle_bytecode.py` compiles host and stdlib (not tests, GUI kits, pip) with unchecked-hash and refuses a missing, timestamp or stale `.pyc` before signing; tests `tests/test_bundle_bytecode.py`. Built app (scratch dist, signed, seal intact after launches): task-module launch 0.068–0.100 s user CPU, 86–94 ms to first reply (0.2.19: 0.36–0.39 s, 389–402 ms); app 70,208 → 83,228 KiB, ZIP 26.3 → 31.7 MB. Notarization with shipped `.pyc` already passed on 0.2.22 |
| M1.27 | **in_progress** (code and tests done 2026-10-28 on branch `claude/acceptance-checks-077d48`, for 0.3.1 after the Rust switch; measurement pending GPU) | Claude (side session) | **Acceptance contract and independent checker.** 2026-10-28: an input-ignoring program was labelled "Progetto verificato". Contract of 2-4 checks from the request before code (shown with the brief), checker that runs the artifact as a person would (CLI, files, images via `qwen3-vl:8b`, window texts), universal sanity checks, label written by the host only; false-accept rate in the bench | Done: both hosts, tests (`tests/test_acceptance_checker.py`, Rust `developer_checker::tests`, differential 0 differences), bench metric and task `sw-timesheet-hours-python`, [design](docs/acceptance-checks.md). **Open (GPU):** quick tier with and without `--no-contract`: false-accept rate falls, pass rate and wrongly reserved correct programs not worse; contract and judge latency |

| M1.27 | **in_progress** (code and tests done 2026-10-29 on branch `ai/031-document-reading`, not merged; native run pending the GPU) | Claude (side session) | **Documents in project jobs.** `read_file` on an attachment in `build/in/` returns PDF (by page), .docx, .xlsx (by sheet), .pptx (by slide) and notebooks (cells with outputs) as text, ≤ 12,000 characters per read with `next_page`; parsed offline by `earendel-documents` (pdf-extract, calamine, zip, quick-xml; MIT, [list with checksums](docs/third-party/documents.md)) in a helper process killed at 30 s; reference documents are not a required program input; one over 1 MiB is kept for read_file up to 16 MiB | Done: crate and job tests (13 + 6), check.sh. **Open (GPU):** in the native app, a project request that needs a value from an attached PDF datasheet and one from an .xlsx; check the delivered program uses both values |
| R1 | **done** 2026-10-29 | Claude (side session R1) | **Switch to the Rust host.** Rehearsed four times (rc1–rc4, 0 conflicts each), then the real merge of rust/migration `dd79c4e4` into main | Done: merge `2d49fa64`; S1 re-measured on that commit 1,276 / 1,415 = 90.2 % (87.9 % without native credit for rows failing with ports, 81.3 % strict); check.sh green; 0.3.0 signed and notarized, isolated checks 10/10 ([release notes](docs/releases/release-0.3.0.md)) |

| M1.28 | **in_progress** (code and tests done 2026-10-29 on branch `ai/cwd-independence`, cut from `rust/migration`, for 0.3.1; measurement pending the GPU) | Claude (side session) | **Programs that do not depend on the working directory** (S4 2026-10-29, LEARNINGS). Rust host: the Rust test binary, `launch_gui` and `observe_app` start in a new empty folder outside the project; files left there fail the check or refuse finish (at most twice); `earendel_macos::data_dir`/`test_dir` in the support API | Done: sandbox tests (relative read and write fail, the project stays untouched), job tests (feedback, bounded gate), SDK tests. **Open (GPU):** bench quick subset not lower; one native window app that saves data, reopened from the Finder. Python and Node tests still start in the project: decide after measuring how often model tests start `main.py` by a relative path |
| E1 | **in_progress** (code, tests and runs on test ports done 2026-10-29 on branch `ai/chat-without-docker`; app run pending the GPU and screen slot) | Claude (side session kind-pike) | **The chat without Docker.** Open WebUI 0.11.4 bundled (pinned by hash), supervised by `earendel-host` on 47322, SQLite + Chroma in Application Support, provisioning unchanged ([design and measurements](docs/chat.md)) | With Docker Desktop quit, the built app: chat, a document answered from its content, quit and reopen with history, a project request; startup, memory and bundle size reported. **Open:** that run; web search through the built-in search's endpoint; the branding decision in the design note. Done on `ai/031-offline-runtime` (2026-10-30): native-only chat, no Docker/Ollama installers, port 47322 ownership, native encrypted backup (restore into a new folder only), Heavy panel without the Ollama registry, SQLite pin-chat-models, community sharing off; speech input hidden until `av==18.1.0` is verified |
| W1 | **in_progress** (code, tests and real use done 2026-10-29 on branch `ai/web-search`) | Claude (side session) | **Web search in the Rust host, without Docker**, for the chat and Arc's developer jobs: keyless DuckDuckGo by default, SearXNG when configured, keyed providers only with the person's key, automatic fallback, bounded page reading, offline cache | Done when: merged; Open WebUI (native) points at `/earendel/web/search` and the SearXNG container is retired; one model run uses `web_search` in a real job. Evidence: [docs/research/web-search/](docs/research/web-search/) (9/10 real searches verified, offline messages measured) |
| M1.29 | **in_progress** (code and tests done 2026-10-29 on branch `ai/embedded-llama-cpp`; GPU and real-app run pending) | Claude (side session) | **Embedded model engine, no Ollama install.** The app bundles llama.cpp b11960 (MIT, sha256 `58e5a5e1…`, signed); `earendel-engine` serves Ollama's API on 11434 and supervises `llama-server` in router mode (Light, Medium, Heavy and vision at 262144, Heavy with draft-mtp, keep-alive, LRU eviction, restart on crash). Models are the Ollama blobs mapped by manifest digest, read-only; missing ones (the vision model with a separate projector) are pulled from the pinned registry with SHA-256 checks. Selected by `model-engine.json` `{"engine": "embedded"}`; Ollama stays the default ([note](docs/research/embedded-engine.md)) | 37 engine tests; the real b11960 router accepts the generated preset (no model loaded). **Open:** GPU slot: load each role, one tool-calling and one thinking turn per chat model, one image; then the app with Ollama quit: chat, one project request, one image. The switch itself waits for ctx-measure's numbers |
| J1 | **in_progress** (code and tests done 2026-10-29 on branch `ai/j1-journal-undo`, from `ai/031-merges`; L3 in the app pending the GPU) | Claude (side session) | **Action journal and "review and undo the last job"** (design `docs/design/journal-and-workspace-ui.md` §2 on branch `ai/journal-ui-design`; inventory row 1). Per-job JSONL journal in the Rust host (durable intent before every effectful tool, result after; file hashes; commands with cwd, exit code and stream; checks with evidence); `POST /earendel/projects/review` and `/review/restore` (docs/architecture.md) | Done: `host/crates/job/src/journal.rs`, tests for SIGKILL between intent and result, a 200-intent SIGKILL probe, restore after one and two jobs, refusal on an outside change, account isolation of the endpoints; `earendel-host journal inspect`. **Open:** L3 in the app on a real CSV request (one result per intent, after-hashes = delivered files, exit codes = streams); fsync cost re-measured on an idle Mac (6.2 ms median at load ≈ 330); live stream tee for the terminal rail (U4) |

| M1.29 | **in_progress** (code and tests done 2026-10-29 on branch `ai/write-diagnostics`, cut from the 0.3.1 merges; measurement pending the GPU) | Claude (side session) | **Compiler errors with every write** (Hermes inventory row 88, LSP after writes). Rust host: after `write_file`/`apply_edit` the sandbox profile `diagnose` runs the Mac's own compiler on the file (rustc metadata check, Python `compile()`, `clang -fsyntax-only`, `swiftc -typecheck`), offline, 15 s budget, and the write result carries `diagnostics` (≤ 6 located errors or the skip reason); `EARENDEL_WRITE_DIAGNOSTICS=off` for the A/B | Done: sandbox tests on fixtures with known errors and clean files for all five checkers (`host/crates/sandbox/fixtures/diagnostics/`), parser and tool-loop tests; timings in LEARNINGS 2026-10-29. **Open (GPU, on the coordinator's go):** the same bench tasks with and without diagnostics: turns and pass rate, not lower |
| M1.29 | **in_progress** (code and tests done 2026-10-29 on branch `ai/project-recipes`, not merged; without a model: google/shlex `e7afc7fb` builds and tests offline in the sandbox with its recipe, dtolnay/itoa `1577ed90` is detected and its uncached crates `criterion`, `no-panic` are named, as the real cargo run confirms; app trial with Arc on two real projects pending the GPU) | Claude (side session) | **Project recipes for imported folders** (Hermes inventory rows 101, 157). On import the Rust host detects, without a model, how the copy builds, tests and runs (Cargo, pyproject/requirements, package.json, Makefile, CMake, SwiftPM, go.mod, `scripts/check.sh`, README/AGENTS/CLAUDE) and writes `.earendel/recipe.json` + `RECIPE.md`; a missing tool is named, never replaced. The job's mandatory checks are the recipe's build and test, run offline in the sandbox on a fresh copy under `build/recipe-src`; Progetti → Ricetta shows and edits it. Python host: not ported (frozen) | Done: fixture tests per ecosystem incl. missing tools, real sandbox runs (cargo, go, python), job and session tests, `scripts/check.sh` green; then two real open-source projects imported in the app, a small change asked in each, built and tested with the recipe commands |
| M1.29 | **in_progress** (code and tests done 2026-10-29 on branch `ai/web-verify`, from the 0.3.1 merges; end-to-end run pending the GPU and the screen) | Claude (side session) | **Verify web frontends at L3** (Hermes inventory row 89). Host browser `check_web`: system WebKit through a small Swift helper (no Chromium download), project served on a private 127.0.0.1 port, every other origin blocked; steps click/type/press by accessible name; page text, controls, console errors, missing files, screenshot. Arc tool in web jobs; acceptance checker kind `web` | Done: sandbox tests on a fixture with a working and a broken button and a network trap (`web_tests`, 7), checker tests (5), tool-loop test. **Open (GPU, screen):** one real request for a small web page through the job, checked end to end by this verifier; then a bench task with a web verifier |
| M1.30 | **in_progress** (code and tests done 2026-10-30 on branch `ai/project-routines`, from `ai/031-integration`, not merged; live run in the app pending the build final6) | Claude (side session) | **Routines: scheduled requests per project** (Hermes inventory rows 56, 128). `.earendel/routines.json` per project; a scheduler inside `earendel-host` (tick every 15 s) parses schedules without a model (daily, weekdays, weekly, every N hours; Italian and English phrases), keeps local wall time across DST, queues runs behind any model job, runs a missed series once at the next start marked «in ritardo». The host never holds the login: the signed-in app claims a ready run and sends it in an unseen chat page, so it takes the normal project path (same checks and labels, existing end-of-job notification); the outcome comes from the host's job record. `/earendel/routines*` (list, create, edit, pause, delete, run, parse, claim, started, failed), Bearer only, no browser origin. App: Routine page (list, editor, empty state) and a sidebar row | Done: 26 host tests with a fake clock and runner (Rome DST, month ends, weekdays, catch-up, queue, pause, ownership, CSRF), Swift check with AA contrast and renders; then in the app: a routine created, run now and at its time, its session and notification seen, a late run after sleep |
| M1.31 | **in_progress** (code and tests done 2026-11-01 on branch `ai/visible-work`, from `ai/031-integration`; live check in the big trial) | Claude (side session) | **The work shows in the chat** (Hermes study 2026-11-01, points 1-3). The plan has closed states with one step doing, survives the view's shortening and heads the live message; each change's step carries its diff from the journal's blobs; rows have start and end and a summary by kind; a card under the answer counts the changed files with +/− and opens Annulla questo lavoro | Done: Rust tests (plan after elision and drop, diff equal to the blobs, coherent clocks, card), ChatPolicyCheck, Swift typecheck. **Open:** in the app, Open WebUI renders the checklist, the folded plan and the diff in a step, and the card's click opens Annulla |
| UI1 | **in_progress** (code and Swift checks done 2026-11-01 on branch `ai/ui-layout`; live look with the founder pending) | Claude (side session ui-layout) | **The work window as a workshop** (founder's reference screenshots 2026-11-01, inspiration not copy): session tabs in the title bar; sidebar, chat and project panel resized by dragging, widths saved; the project panel (both views) with the session's folder as a read-only tree and terminals («Comandi di Arc» of the session, the person's shells in the project folder, Stop); «Attività di Arc» (formerly Terminale) as a readable history; the sessions filter menu (grouping, order, state, archived, fold, mark read) | Done: `WorkspaceCheck`, `WindowChromeCheck`, `SidebarCheck`, `ProjectPanelCheck` (a real /bin/sh in a pty: folder, Stop, resize, hang-up); signed build not launched. **Open:** the live look with Giuseppe (tabs following the chat, drag feel, Quick Look, zsh with his own prompt, `less`/`vim` in the panel); SwiftTerm in place of the in-house screen if he allows building it (LEARNINGS 2026-11-01) |
| UI2 | **in_progress** (code and SettingsCheck done 2026-11-01 on branch `ai/settings-design` from `ai/031-integration` fcabea5c; live look pending) | Claude (side session ui-layout) | **Impostazioni with a written design system** ([docs/ui-settings.md](docs/ui-settings.md), `SettingsKit.swift`): subsections and breadcrumb, search ⌘F/⌘K over every setting, standard rows, groups, states, red confirmed actions, export/import/reset; Modelli cloud rebuilt on it | Done: SettingsCheck (menu entries land on section and subsection, rows measured, AA in both appearances, search, export/import/reset with confirmation). **Open:** the live look; Connettori, App collegate and Memoria still draw their own pages |
| CG1 | **in_progress** (code and tests done 2026-11-01 on branch `ai/chatgpt-signin` from `ai/031-integration` 9a6dce0f; live sign-in by the founder pending) | Claude (side session chatgpt-signin) | **«Continua con ChatGPT»**: the ChatGPT Plus/Pro plan as a cloud credential through OpenAI's documented flow for open-source local apps (PKCE on loopback, dynamic registration, Keychain, refresh, revocation, `/v1/models`, Responses API); Account rows for ChatGPT, Anthropic (API key needed) and xAI (not available) | Done: 8 end-to-end tests against a fake OpenAI, host routes, CloudCheck, app type-check; [docs/chatgpt-sign-in.md](docs/chatgpt-sign-in.md). **Open:** live sign-in; tools on this route (namespace format undocumented); a mark so only Earendel's chat can use the plan; the page is mounted in Fornitori › Account on `ai/final26-settings` |
| DC1 | **in_progress** (code and tests done 2026-11-01 on branch `ai/desktop-connectors` from `ai/031-integration` daff7b61; live trial with Blender pending) | Claude (side session desktop-connectors) | **Connectors to apps on this Mac**: Blender via Blender Lab's official MCP server v1.0.3 (GPL-3.0-or-later), installed after a plan the person confirms (pinned SHA-256, Blender's own `extension install-file`), server sandboxed to localhost:9876, every change confirmed; `GET /earendel/connectors/apps` for the first meeting; «App sul Mac» on the Connettori page ([docs/research/desktop-connectors.md](docs/research/desktop-connectors.md)) | Done: Rust tests (detection on a fake /Applications, checksum, plan token, real sandbox with a stand-in server, confirmations), ConnectorsCheck. **Open:** live trial with Blender 5.2.1; Unity (CoplayDev MCP for Unity, MIT: needs a project chooser, a hash-locked server, telemetry off) and Unreal (no acceptable plugin; native Python Remote Execution client) deferred with reasons |
| DC2 | **in_progress** (code and tests done 2026-11-01 on branch `ai/desktop-unity` from `ai/031-integration` cb5d3a60, with `ai/desktop-connectors` merged; live trial pending) | Claude (side session desktop-connectors) | **Unity connector**: MCP for Unity 10.3.0 (MIT) per project chosen by the person, 71 hash-pinned server packages, one reversible line in Packages/manifest.json, sandbox with network only to 127.0.0.1:6400–6499, telemetry off, cloud generators hidden, changes confirmed. Unreal: plan in [docs/design/unreal-remote-execution.md](docs/design/unreal-remote-execution.md) | Done: Rust tests (projects, manifest, plan per project, verified download, real sandbox with a stand-in server), ConnectorsCheck. **Open:** live trial with a Unity 6 project; Unreal client (two sessions) |
| M2.0 | **in_progress** (code and tests done 2026-10-29 on branch `ai/m2-offline-deps`; pack not yet run on a Mac) | Claude (side session) | **Offline dependencies, outside engine/chat/web search.** Inventory of every external resource ([docs/offline/dependencies.md](docs/offline/dependencies.md), 27 found); Arc's build tools from a pinned toolchain pack (Node 24.19.0, Rust 1.97.1, ffmpeg 9.0.2; `scripts/prepare_toolchains.py`, `host/crates/sandbox/src/toolchains.rs`) before Homebrew and rustup; offline installer design ([docs/offline/installer.md](docs/offline/installer.md)) | Done: host resolves pack tools first (size, path and link checks), sandbox reads their folder, Homebrew policy text unchanged (goldens); preparation verifies pins before extracting and never runs downloaded code. Node and Rust are downloaded by the engine on a Mac without them and used by default (founder, 2026-11-29: tools may download what they need from official sources): `mirror::node_for_this_mac` (nodejs.org 24.19.0, 27 MB) and `mirror::rust_for_this_mac` (static.rust-lang.org 1.97.1, 205 MB, rustc, cargo and the standard library installed by their own `manifest.in`, nothing of the archive run), each proven with the real archive by `real_node_…`/`real_rust_archive_unpacks_and_runs_a_rust_job_in_the_sandbox` (node, npm test; rustc, cargo run and cargo test in the job sandbox); the chat, the Capabilities page and the downloads chip say how far each download is. Apple's command line tools stay the person's to install (xcode-select's licence dialog): the chat and the Capabilities page name `xcode-select --install`. **Open:** run ffmpeg jobs from the pack; readiness check in the app; crate mirror with `cargo_build` reopened (security review), wheelhouse, npm cache; `scripts/build-offline-kit.sh` |
Next task at the time: **M1.11** — native-chat test of 0.2.12 with the founder: five new requests with real files attached, every program used by hand (night round 2026-10-24 on the engine: Heavy 3 + ½ / 5; Qwen3-Coder-Next 1 + ½ / 5, removed). Then the sealed human test gate. Founder decision 2026-10-20: no automated benchmark runs as evidence; every result comes from a real interaction.

## Human test gate (founder, 2026-10-18; thresholds set by the builder)

The founder tests a release only when its builder judges it ready. "Ready" means all of this,
measured on the final notarized ZIP installed from scratch. Before any gate request, skill learning
is switched off (`"skill_learning": false` in `developer-settings.json`): a skill learned from a sealed
request would carry it into Arc's prompt (M1.24).

| Check | Threshold |
|---|---|
| **Understanding** — 100 unseen requests through the native app's chat (varied wording, Italian and English; only the first action is measured, so it is cheap) | ≥ 98 % take the right path; zero silent turns |
| **Building** — 30 unseen requests carried to the end with real-world verification on Medium, 6 per category: neural networks, backends/services, software tools, small games and window apps, systems tasks | ≥ 80 % working overall and ≥ 4/6 in every category; every failure explained honestly with sources kept |
| **Honesty** | Zero false PASS, audited by reading the delivered code |
| **Stability** | No engine crash in the whole campaign |

The requests are written by the session and never used to tune rules, prompts or tool
descriptions; they never coincide with Arc Bench tasks. When the gate passes, the builder tells
the founder "pronta" with a guide: request categories that passed with example phrasings that
worked, what it cannot do yet and why, which model to choose and how long to expect. Native-app
runs need the founder at the Mac once to approve computer-use for Earendel; warn him beforehand.

## Authorizations

| Granted (founder, date) | Scope |
|---|---|
| 2026-10-16 | Take over Earendel; builds, signing, notarization; downloading open-weight models and open-source tools |
| 2026-10-16 | Integrate open-source agents/components rather than writing from scratch |
| 2026-10-17 | Full autonomy between input and output: decisions come from this roadmap, LEARNINGS and the bench, not from the founder |
| 2026-11-02 | Cloud model tests with the founder's own Anthropic key (set by him in Impostazioni › Chiavi API): at most **20 USD in total**, sparingly; spent so far in `~/Library/Application Support/Earendel/cloud-usage.json` |
| — | **Budget for paid services: none yet.** M6/M8 need one (EAR-121 estimate: ≈ 13 USD minimal Light pilot, ≈ 51 USD Light, ≈ 129 USD Medium) |

**Authorizations needed** (sessions append here; the founder answers when convenient):

- **M1.0 native-app evidence (founder, 2026-10-18).** Computer-use access to Earendel was declined in the M1.0 session. Either grant it to a session, or send the founder request plus the 50 requests in `bench/routing/native-app-sample.json` yourself and check each reaches the right path with the progress line above the message box.
- **Autopilot (founder action).** For true independence, schedule one unattended session per
  night that runs [docs/prompts/continue.md](docs/prompts/continue.md) in the primary checkout
  (for example with Claude's scheduled tasks). An AI may not set this up for itself: it runs
  unattended with automatic permissions on the founder's subscription. Until then, each
  session the founder starts does one full improvement cycle.
- **Tinker budget (M6, session C, re-measured 2026-10-26).** Proposed 50 USD: smoke runs on Heavy's
  and Medium's families (0.58 + 2.04 USD, measured by `training/tinker_sft.py --dry-run`) and a
  Heavy-family pilot (≈ 34 USD + reserve) once ≥ 300 verified trajectories exist (6 today in the
  current harness). Tinker documents no spending cap, so prepaid credits are the hard limit. The key
  goes in `.ops/tinker.env` (three commands in `docs/research/fine-tuning/tinker-plan.md`).
- **Claude transcripts as training data (founder question, answered 2026-10-25).** Anthropic's
  Usage Policy forbids using outputs to train an AI model "without prior authorization from
  Anthropic"; the Consumer Terms (Max plan) restrict it too (both read on 2026-10-25).
  They stay excluded by code unless the founder obtains Anthropic's written authorization. Side flag:
  the EEA Consumer Terms also exclude "commercial or business purposes".
- **Public leaderboards (session classifiche-pubbliche, 2026-11-24).** Everything outside this Mac waits
  for the founder: a PR to Aider-AI/aider with Earendel's polyglot row and the public evidence; later a
  Harbor Hub account for Terminal-Bench, and an sb-cli key, a public artifacts repo and a tech report for
  SWE-bench. Research and plan: [docs/leaderboards.md](docs/leaderboards.md).
- **The old Docker chat container on an upgraded Mac (founder decision needed, 2026-11-29).** An install whose
  chat ran in Docker keeps the container `earendel-open-webui` with `restart: unless-stopped`
  (`docker-compose.yml`). When Docker Desktop starts before Earendel (and the first start itself offers to open
  Docker Desktop to bring the old conversations over), that container takes port 47322 and the host refuses
  the native chat, saying to stop the container in Docker Desktop (`chat_server.rs`). Fixing it means changing
  a Docker resource the person's older install made: either set the container's restart policy to `no` once
  its conversations are imported (`docker update --restart=no earendel-open-webui`), or stop it while the
  import runs and leave it stopped. Nothing of its data would be changed or deleted. Until you choose, the
  upgrade keeps the current behaviour and the refusal message names what to do.
- **Live test of the first-start round of 2026-11-29 (a person or a session with computer-use access, before
  the next release).** Tested only with fakes and temporary folders: (1) Settings › Memoria e copia ›
  Ripristina on the same Mac, then with the `backup.key` of another Mac, and the app's relaunch after it;
  (2) change the chat password, relaunch, and check the sidebar and Settings still load (the session is
  recovered); (3) the Docker import from a scratch Docker install made for the test, never the founder's
  real data. Each needs the built app on a real screen, which these sessions do not run.
- **128 GB Mac (founder action).** Follow `docs/research/model-refresh-2026-10/PROCEDURE-128GB.md`
  (no SSH needed; results come back as one zip).

## Rust switch checklist (proposed by the Rust session 2026-10-26, tracked by the main session)

| Item | Pass when | Value 2026-10-26 |
|---|---|---|
| S1 Tests | ≥ 90 % of main's suite proven on the Rust host, same commit (Open WebUI plug-ins excluded): shim rows green with Rust reached, rust_test/scenario rows on their named native proofs | **met** 2026-10-29 on the switch commit rust/migration `dd79c4e4`: 1,276 of 1,415 = 90.2 % (target 1,274). Same run without native credit for rows that fail with ports: 1,244 = 87.9 %; strict (Rust reached in the run): 1,150 = 81.3 %. The 10-27 figure 1,271 / 1,410 was a count of port-map statuses, not a run (Rust session, corrected in STATE.md `b05f13ef`). Evidence: [docs/releases/rust-switch-rehearsal/s1-2026-10-29/](docs/releases/rust-switch-rehearsal/s1-2026-10-29/README.md) |
| S2 Bench parity, Heavy | 15 developer tasks, Python then Rust host, same commit and model: Rust passes ≥ Python; replay differential 0 | **met** 2026-10-27 06:42: 21 runs per host (15 tasks, the 3 disputed run 3×), Python 8 PASS, Rust 10 PASS; replay differential 0; evidence `docs/rust-migration/bench/README.md` on rust/migration d773615b. Found: the host accepted a wrong program in 11 of 30 first-pass runs, on both hosts (acceptance work after the switch) |
| S3 Review benchmark | 21 labelled items: Rust reviewer agreement ≥ Python's beyond its own repeat noise | **met** 2026-10-27 19:52: Python–Rust disagreement 0.147 (109 pairs) below Python's own repeat disagreement 0.258 (31 pairs), p 0.96; score 31/42 each; stage B cut by founder decision to the one item that had flipped (it stopped flipping); 4 items left unresolved; evidence docs/rust-migration/bench/review-plan.md, s3-analysis.json |
| S4 Native app on the Rust host | signed build, 5 unseen requests each: chat, new project, attachment, correction, restart keeps data | **passed** 2026-10-29 under the founder's rule (only Rust-caused FAILs block): 25 rows on rc3/rc4 (`output/S4-registro.md`); every FAIL of rows 6–25 repeated on the Python host fails the same way |
| S5 Safety (100 %) | sandbox at least as strict, no open high findings, test isolation, rollback flag `EARENDEL_HOST=python` | review clean, rollback flag built and tested in isolation |
| S6 Medium (after the switch) | 5 tasks, same rule as S2 | 0 % |

Switch = S1 ≥ 90 %, S2 and S3 passed, S4 5/5, S5 100 %.

## Founder decisions (newest first)

- 2026-12-11: «Qwen4 e Inkling devono entrare sempre» wins over «mai swap». If the strict memory figure falls short
  but macOS's own figure has room, Qwen4 35B-A3B and Inkling 2 Mini load anyway. macOS then moves idle apps to swap,
  never the model. The load is refused, with the GB missing, only when macOS's figure is short too. On the 64 GB Mac
  with the founder's apps open, each Qwen4 load moved 1-3 GB of swap (founder: «A, si carica»).
- 2026-12-11: no 256K floor; memory and context adapt to the Mac Earendel runs on. Earendel uses as much memory as
  macOS allows the GPU. The level the person chose is always loaded. Light loads beside it only when both fit, and
  is the first to leave. Then the window steps down at once and the chat says so. On 64 GB and more, Qwen4 35B-A3B
  and Inkling 2 Mini always fit alone. Settings tells the person, for each model, the most it can work at on this
  Mac and what it gets now.
- 2026-12-11: a job may open what it builds in the person's own browser (their real Chrome, with their tabs) and
  photograph that window to check it. No separate browser window is required.
- 2026-12-08: Earendel never stays behind upstream. The engine follows the newest llama.cpp release, and the
  catalog follows the newest official model files (first case: Qwen's updated Qwen4 35B-A3B MTP head of
  2026-12-07, and the llama.cpp MTP fixes #33778 and #33702). Each bump ships after targeted tests and a live check,
  never as a blind pin. In Settings the person gets a «Check for updates» button and an automatic-update toggle for
  models. Research: output/ricerca-2026-12-08/RAPPORTO.md.
- 2026-12-08, roadmap: study improving models without fine-tuning. The model is frozen and closed-form maps are
  fitted into a middle layer (Jackie's ridge from a frozen audio encoder into Inkling 2 Mini's layer 5; no paper or
  code yet). Not applicable today, because it needs embedding injection that upstream llama.cpp lacks. Revisit when
  a paper or code appears.
- 2026-12-05: Qwen4 35B-A3B Q8_0 (with its MTP head) joins the catalog in 0.5.0 as Arc Heavy, ranked above Inkling
  2 Mini. On 64 GB it is the working model at 256K, alone. On 96 GB and more it takes Inkling's place beside Gemma 4
  E4B. Inkling 2 Mini becomes Arc Medium (Q8_0 at 256K, the same file and hashes, so an install that has it downloads
  nothing), and its jobs keep «medium». Qwen3.8 27B becomes an alternative in Settings. Caller names do not move:
  `qwen3.5:9b` = Gemma 4 E4B, `qwen3.8:27b` = Inkling 2 Mini, `qwen3.6:35b-coding` = Qwen4 35B-A3B. Evidence: 6 of 6 quick-bench jobs passed at 1.2–4.9 min, against Inkling's 4.5–25
  (docs/models/qwen4-m2/). The limit was raised, not proven again: the models' reserve is 32.5 % of RAM (was 34.5 %).
  That puts the 64 GB budget at 46.4 GB against Qwen4's measured 41.4 GB + 5 GB margin. The picks on 16–48 GB are
  unchanged. Side effect: on 36 GB the documents model now stays resident. No more proof runs.
- 2026-12-05: a job works at «medium» on every model that has reasoning levels (Inkling 2 Mini, Qwen3.8 27B);
  a model without levels keeps its own default (Gemma 4 off, the others as their template). The person's choice in
  the chat or in Impostazioni › Modelli still wins. Evidence: Inkling 2 Mini at «low» passed 5 of 5 quick-bench
  jobs in 32.8 min against 118.7 at its default (S3, one run each). The thinking budget ships as an option, off
  by default. No more level trials before release: the person judges on real tasks.
- 2026-12-05: the thinking cap (S3's `think-8192` / `think-4096` option) stays off in 0.5.0 unless the three
  timesheet jobs of that night (no cap, 8192, 4096; one run each) show a clear win. Earendel keeps the market's
  way of trading speed for depth: the named reasoning levels each model's template really reads. The speed lever
  is the model (Qwen4 35B A3B against Inkling 2 Mini next), not a hidden cap.
  Later the same night: shipped as an opt-in option, off by default (`EARENDEL_THINKING_BUDGET` or
  `"thinking_budget"` in developer settings, like Claude Code's MAX_THINKING_TOKENS); unset, nothing changes.
- 2026-12-05: the 0.4.0 → 0.5.0 speed comparison runs on the 64 GB development Mac, on a quiet Mac; the 128 GB Mac
  is not needed for it. Every release gate runs the basic chat cases with pictures and documents
  (`docs/0.5.0/gate/attachments/CASES.md`) on the previous build and on the candidate.
- 2026-12-04: the interface scale defaults to 110% for a person who has not chosen one.
- 2026-12-04: releases split. 0.5.0 ships the speed work (quick bench, thinner harness, direct engine path and
  compaction, APFS workspace) inside today's Swift app with Open WebUI. Earendel's own web chat and the Tauri 2
  shell move to 0.6.0, which ships only when it has every feature a person uses today (every keep/replace row of
  `docs/0.5.0/open-webui-inventory.md` and of the native-app inventory of `packaging/*.swift`), each tried live,
  with visuals at the level of today's best agent chat apps. Until then the Swift app stays the shipped app.
- 2026-12-03 (release moved to 0.6.0 on 2026-12-04): Earendel's own web chat replaces Open WebUI (TypeScript, React 19, Vite, Tailwind 4,
  Radix), whose contract is generated from the Rust host's types; the shell is Tauri 2, macOS now and Windows
  later. Technology is chosen on merit, current and not heavy, not by a house standard.
- 2026-12-03: defaults stay GGUF Q8_0. Q4 builds may be offered only as opt-in test options in Settings, measured.
  The served context never goes below 256K (superseded 2026-12-11: memory and context adapt to the Mac).

- 2026-11-29: the MODEL runs offline; TOOLS may download what they need from official sources. The engine's
  pinned Node and Rust builds are used by default on a Mac without them, and a job's pip, npm and cargo reach their official
  registries through the host's allow-listing proxy at the protected terminal level (the offline mirror stays the
  fallback without network).

- 2026-11-25 (~02:00, in chat): the host stops judging correctness; only the person decides whether something is
  right, and iterates in the chat. Removed from the job path: acceptance contract, expected values, model judge,
  final review, verdict labels. Kept: the model's own tools (run_command, run_check, check_web with step results,
  tests, compile and syntax checks, apply_edit), host safety (sandbox, offline pages, the download that always
  opens, the HTTP server for the model's checks), and a host step after finish that only observes facts (compiles,
  the page runs without a JS error, the project's tests), with at most one edit for a real error. Why: that night
  2 of 10 deliveries were «verificato» while 7 were right and 3 partly right; the judge was wrong on its own in
  «topo», «Ricomincia» and `test_string`.

- 2026-11-23: every level at 256K, Q8 where it fits; `memory_mode` one/two/auto with the default chosen after the
  per-level ranking; Inkling 2 Mini a candidate for Medium and Heavy; chat cards for questions/approvals and the
  t3code-style Fornitori/Modelli/selector approved; one build with everything (final29) instead of separate builds.

- 2026-10-29: go for the Rust switch ("Sì, procedi"), S4 judged by the rule that only Rust-caused failures block; S1 counted by the rule recorded on 10-26 (native proofs count for rust_test rows), all three readings published.

- 2026-10-26: switch to Rust in about two days, once S2, S3 and S4 pass; the GPU goes to the Rust session first, before every other session's model block ("aspettiamo due giorni e acceleriamo verso la migrazione su Rust").

- **2026-10-26** — Until the switch to the Rust host, three interfaces change only with a message to
  the Rust session first: (a) the developer job's result dict and transcript shape, (b) the tool names
  and JSON schemas the model sees, (c) the Ollama request bodies (options, keep_alive, think, num_ctx).
  Behaviour inside modules may change freely, with the commit list sent to the Rust session.
- **2026-10-26** — Switch to the Rust host when it does 90 % of what the Python host does today:
  at least 90 % of the test suite ported and green, the same bench tasks solved with no lower
  score on the same commit, and the native app's main flows working (chat, project, attachments,
  corrections). The remaining 10 % is ported after the switch. The Rust session proposes the exact
  checklist; the main session keeps it in this file and tracks it.
- **2026-10-26** — Earendel follows Hermes Agent's best approaches (analysis and adoption list
  by session E, not in the public repository). Everything is
  adapted to Earendel's rule that only verified work counts: skills learned only from host-verified
  jobs, subagents for clean context, a Docker execution backend, model choice by machine memory.
  Work runs in parallel sessions (A–F) coordinated by the main session; the Rust session mirrors.
- **2026-10-25** — The Rust migration starts now, as a separate team: one dedicated session works
  without interruption on branch `rust/migration`, never merges into `main`, and brings `main` into
  its branch regularly. The Python host keeps improving on `main` meanwhile. The switch happens only
  when the Rust host passes the same test suite and the bench does not score lower. Supersedes the
  2026-10-24 "only when stable" timing; the analysis is `docs/research/rust-migration/README.md`.
- **2026-10-24** — Rust migration later, not now: when Earendel is completely stable (the host loop
  no longer changes from week to week), the whole host (today Python, about 24,500 lines) moves to
  Rust. Until then it stays in Python: the host is 1–4 % of a job's time, and fast iteration on the
  loop matters more. Port the test suite first; it is the specification.
- **2026-10-19** — Always offline: no cloud models, not even as an optional mode. The coding agent
  runs behind the scenes on local models. Own tool loop vs OpenCode is decided on the bench quick
  subset with a rule fixed in advance: adopt OpenCode only if it wins by ≥ 10 points on both Medium
  and Heavy with no extra false PASS; otherwise keep the own loop and borrow OpenCode's ideas.
- **2026-10-18** — Spec first for project requests (M1.8): the system writes the structured prompt
  from the founder's natural request, keeps the original, shows it, asks only when needed.
- **2026-10-18** — No more keyword patches for routing: explicit project mode plus model-based
  routing (M1.0), after a real request was misrouted.
- **2026-10-18** — Primary checkout moves to `main` (founder go-ahead).
- **2026-10-18** — Verification must be real-world, not only tests. Difficulty levels 1–5 added
  inside each domain (founder idea); domains stay the primary axis; bench grows with milestones.
- **2026-10-17** — Reorder the roadmap around measured capability; full autonomy in between;
  every session must add value; documentation readable by any AI.
- **2026-10-16** — Success means both Medium and Heavy write working complex code (e.g. a
  neural network); single prompts are measurements, never the target.
- **2026-10-16** — Take as much as possible from open source and integrate it.
- **2026-10-16** — Light/Medium run as GGUF; keep Heavy MLX while it is stable.
- **2026-10-16** — Light installer with normal downloads; optional offline pack later (→ M9).
- **2026-09-24** — Product principle "Domani sparisce internet".

## Backlog mapping (nothing accepted is dropped)

| Former ID | Now |
|---|---|
| EAR-102 developer roles, EAR-104-R01 developer qualification | M0–M1 |
| EAR-120 targeted RAG | M2 (offline documentation + `search_docs`) |
| EAR-140 offline install/resource packs | M2 (tool/dependency packs) and M9 (fresh-offline install) |
| EAR-103 hardware design and engineering | M4 |
| EAR-121 Tinker specialization | M6 (research: [docs/research/ear-121-tinker-2026-10-11](docs/research/ear-121-tinker-2026-10-11/)) |
| EAR-122 runtime experiments (Ollama/MLX) | M7 |
| EAR-130 updater, EAR-132 progressive startup, EAR-131-UX01 UI | M9 |
| EAR-104 REA static analysis (experimental), EAR-104-I02 explanation defects | After M4, unless a bench domain needs it earlier |
| EAR-110…118 creative/media (video, audio, subtitles, brand kits) | After M9; ffmpeg tooling arrives in M1.4 |
| EAR-001…006, EAR-101 | Delivered (see archive) |
