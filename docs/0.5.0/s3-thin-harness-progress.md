# 0.5.0 session 3 — thin harness: progress

Branch `claude/050-thin-harness-b346f2` (from RC7 `ai/rc7-b16`, 3378e5a6e). Goal: Arc reaches useful
work sooner; decisions move from host heuristics to the model without lowering what jobs deliver.
Shared notes with sessions 1 and 4: `side-session-notes/.../s3-thin-harness.md`.

## Switches (one per change, so session 1's quick bench can A/B each alone)

| Change | Switch | Default | State |
|---|---|---|---|
| Tolerant apply_edit | none (acts only after the exact match failed) | on | done, tested |
| Brief call before the loop | app: `EARENDEL_BRIEF=1` brings it back; bench: `bench/run.py --no-brief` | off in the app | done, tested |
| Actions per turn | `EARENDEL_MAX_CALLS_PER_TURN=<n>` (old value: 4) | 12 | done, tested |
| Second program beside a page | none | noted in the delivery, not refused | done, tested |
| Small toolset | `EARENDEL_TOOLSET=small`, or `"toolset": "small"` / `"full"` in developer-settings.json | full | done, tested |
| Reasoning by phase | — | — | not pursued (see below) |

Commits: 1b5f56cc0 (tolerant edit), 886c7f708 (brief off), 4f676d881 (12 actions, second program
noted), d211575eb (small toolset). Tests: `cargo test -p earendel-job` 592 passed;
`cargo test -p earendel-host` (isolated HOME) 932 passed. `scripts/check.sh` on d211575eb:
green, 42 suites, Rust host 3024/3024. (A first run with HOME/CARGO_HOME overridden by hand failed six
sandbox tests that check exactly those folders, and one date-based big-tables test across midnight;
both pass in a plain run.)

## Bench comparison

Not measured yet. Session 1's quick subset was not available during this session, and session 1 held
the engine for its own long runs (one inference at a time). What to measure per switch, against session
1's baseline: time to the first write_file/apply_edit, total time, L3 pass. Without these numbers no
change here is claimed faster; each one ships behind its switch so the bench can turn it on or off alone.

One live job on this branch (72ce3c00, 2026-12-04 00:58, engine otherwise idle): `sw-timesheet-hours-python`,
Inkling 2 Mini Q8_0 (d57542f8aea5), `--no-brief --delegate` (the app's defaults), bench reasoning level
«acceso». **PASS, L3** (hidden verifier: 49 timesheets, 20 near pairs, 15 malformed files), 23.3 min,
9 turns, one write_file. Turn 1 read (list_files, a skill) and ended at 1.5 min; turn 2 was update_plan
alone and took 7.6 min; the first write (turn 3) ended at 12.1 min. One data point, no same-task
baseline on this model: not a comparison. It shows the job without the brief still plans and delivers.
Row: `docs/rust-migration/bench/rust-results.jsonl`; evidence in the primary checkout's
`output/rust-migration/bench-rust/2026-12-04/`.

## Done

### 1. Tolerant apply_edit (1b5f56cc0)
- `host/crates/job/src/tolerant_edit.rs`: when `old` is not a literal fragment, it is matched
  against whole lines, found once: (1) trailing whitespace and typographic punctuation set aside;
  (2) leading whitespace set aside when the indentation differs by one constant amount, and `new`
  re-indented by it. No similarity ratio. Several places → `edit_source_ambiguous` with the lines.
- `tool_loop/dispatch.rs`: the hit replaces the file's own text; the answer has `matched` and
  `line`. A miss with nothing similar now shows `current` (the file's first 80 lines numbered).
- Tool description and instruction rule 3 say the same; fenced pins regenerated (only those lines).
- Tests: 8 unit tests in `tolerant_edit.rs`, `an_edit_off_by_whitespace_lands_and_a_miss_shows_the_current_lines`.

### 2. Planning inside the job (886c7f708)
- The app's tool-loop job no longer calls the separate brief before the first turn
  (`developer_runtime/jobs.rs`, `brief_wanted(EARENDEL_BRIEF)`); the actor plans in its first turn
  with update_plan (instruction rule 0 was already there; the brief only replaced it).
- What each consumer of the brief does without it:
  - the request stays authoritative: it is the only reading of the request the actor gets;
  - blocking questions: `ask_person` (installed in the app) asks the person in the chat, when the
    model judges a question truly blocking; the brief's `blocking_questions` → NeedsClarification
    path is unused;
  - host builders (`host_build_calls`) need the brief's parts and only start at parallel ≥ 2 or on a
    large plan; on the 64 GB Mac (one slot) they did not start anyway;
  - the `understood` line and `journal.plan`: absent; the plan card comes from update_plan.
- Test: `developer_runtime/tests.rs` asserts the app job starts with `brief_first` off.

### 3. Rules for weaker models (4f676d881)
- Actions per turn: 4 → 12 (`MAX_CALLS_PER_TURN`, `max_calls_per_turn(EARENDEL_MAX_CALLS_PER_TURN)`;
  reads stay bounded apart at 16). The subagent keeps its own 4.
- A second program beside a page (`second_implementation`): no longer refused; the first time per
  path the history records it and the delivery notes name both files, so the person sees it.

### 4. Small toolset (d211575eb)
- With the setting on, list_files, delete_file, run_check, try_input_variants, query_table and
  notebook_edit are not offered; find_tools lists them with `via: use_tool` and use_tool runs them.
  The instruction then names search_files, read_file and run_command instead of list_files/run_check.
  Everything else (read, write, edit, search, shell with background runs, command_status, view_image,
  web tools, check_web, connectors, ask_person, update_plan, read_skill, finish) stays offered.
  A job without a shell keeps its whole table (run_check is its only build and test tool).
- Rule 6 states the bound the job runs with, so `EARENDEL_MAX_CALLS_PER_TURN=4` tells the model 4.
- Tests: `the_small_toolset_offers_the_essentials_and_keeps_the_rest_on_request`,
  `the_toolset_setting_is_small_full_or_the_default`.

## Rejected or not pursued (with numbers)

- **Early rewrite refusal to 1 for every file** (LONG_REWRITE_REFUSALS 3 → 1): reverted. It broke tests
  that encode measured cases (the football final build; 82 min lost to whole-file rewrites before the
  refusal existed). Kept at 3 for long files, 1 for short ones, as on RC7.
- **Reasoning by phase**: not pursued in this session. Session 4 confirmed the only cache-safe knob is
  a per-turn `thinking_budget_tokens` (the effort level is rendered into the template after the system
  message on Inkling 2 Mini and through `enable_thinking` on Qwen3.8: changing it re-reads the job).
  But (a) today's actor turns run with reasoning off, so a per-turn budget would cap nothing in the
  shipped configuration (session 4 also notes that translate.rs may drop the budget at effort off,
  `template_handles_off` in `common()`); (b) budgets 0/8/16 on Inkling 2
  Mini Q8 ran to the output cap with no answer (LEARNINGS 2026-11-24), and 64/1024 are not yet probed;
  (c) founder decision 2026-11-29: no stop of ours on a turn's thinking. Generation is already 81 % of
  model time (2,781 s vs 660 s prompt reading on ~100 Inkling turns, session 4). Revisit only when a
  job runs with reasoning on and session 4's probe shows a budget ≥ 64 reliable.

## Pre-routing (task 2): what is left of it

- The contract side was already reduced on RC7 (b3e88bd08): an open fresh request routes to
  `runtime = "generic"`, no pre-assigned language, and the mandatory checks at finish are the
  project's own (`open_project_checks` on the files written). The host does not judge the delivery.
- Still resting on a request regex: the finish gate `media_file_required`
  (`developer_intent::asks_for_program_made_file`). Kept: one rework at most, it asks for the file
  the person named and was added after a measured live failure (2026-11-30, item 8).
- No finish gate duplicates the host's build and tests: those run once after the gates.
- Chat-side rescue heuristics in chat_agent.rs are for the new chat (session 2), not touched here.

## Bench A/B (2026-12-04, 08:30–10:03, quiet Mac)

Inkling 2 Mini Q8_0 at 262144, this branch at d069def93 (runner SHA-256 460b0e1a1897…), session 1's
quick bench (`docs/0.5.0/s3-ab/ab.sh`), two tasks, one run each, against S1's baseline `inkling-q8`
(RC7 code: brief on, 4 actions per turn). Lines in `bench/results.jsonl`, labels `s3-nobrief-4` and
`s3-thin`; evidence in this worktree's `output/bench-quick/2026-12-04/` (ignored). A first start at
08:12 overlapped session 1's `check.sh` and was stopped at 08:18; nothing of it is recorded.

**CPU load from the coordinator during the run** (the coordinator's correction, 10:19): Swift compiles
and test runs and `cargo test -p earendel-host` builds ran on the Mac between 08:30 and 10:03, some
without nice. The times below are therefore not clean evidence and are not a gate; the passes (4/4 L3)
stand. A three-run confirmation per task waits for an engine window on an idle Mac.

| arm | timesheet-python wall / first write | hexdump-rust wall / first write | L3 |
|---|---|---|---|
| baseline (brief, 4) | 22.1 / 14.1 min | 19.3 / 15.7 min | 2/2 |
| nobrief-4 | 19.2 / 15.3 min | 36.8 / 27.2 min | 2/2 |
| thin (no brief, 12) | 15.4 / 11.9 min | 21.2 / 11.3 min | 2/2 |

- thin vs baseline: total 41.4 → 36.6 min (−11 %), first write 29.8 → 23.2 min (−22 %), same passes.
  Not usable as a speed claim (CPU load above, one run per task); the passes say it does not break these two.
- The switch checks took: stated bound 4 or 12, 0.0 min before the first actor turn (no brief),
  list_files offered (full toolset).
- 4 vs 12 actions is not what moved the times: the model made one call per turn in 58 of 62 turns (at most 2), so
  the bound of 4 never cut a turn. hexdump under nobrief-4 made the same kind of `xxd` probes as under
  thin (six run_command before the first write vs four) but decoded 32.0 min vs 19.0: longer turns,
  not more limited ones. Read as model variance at n = 1.
- Tolerant apply_edit: 2 exact edits, 0 tolerant, 0 failed over the four jobs. Not exercised here;
  its tests stand, its effect is unmeasured on the bench.
- `update_plan` (planning inside the job) was offered in both arms; the model used it only under
  thin (2 + 2 calls), never under nobrief-4.

## Engine refusals (2026-12-04, no inference)

- A request the engine refused for itself (4xx but 408/429, or a 500 saying it could not parse the
  request) is no longer sent again unchanged (2abfea0f9; S1's wordfreq job: six refusals, half exact
  repeats). The arguments themselves are repaired in the translator by session 4 (225657117).
- The coordinator's fix to the tolerant edit (a new line indented with U+00A0 panicked `reindent`) is on
  this branch as 829879420.
- Delivery notes (CJK text, ASCII-only word patterns) on an existing project name only the files the
  job wrote or changed (8dfbd7911; S5's Django jobs listed hundreds of untouched files).
- Not changed, unmeasured: `measure_existing_tests` runs every test_*.py of the project before the first
  turn (limit 300 s). On a repository like Django it likely fails to import them and only costs time;
  measure it on S5's copy before touching it.

## Start-of-job test run on a large project (2026-12-04, not yet measured)

Before the first model turn, `run_turns` awaits `measure_existing_tests` (tool_loop.rs:950): on a
Python project, or a continued generic one, it runs every `test_*.py` / `*_test.py` with
`EXISTING_TESTS_CODE`, up to 300 s, with the open level's `python3` (the person's PATH, not the
project's `.venv`). On S5's Django 5.1.4 copy that is 584 files, all under `tests/`; the per-file
`discover` calls enter 2,249 package folders and match 586 modules (two files twice). Django's tests
need its own runner and settings, so the run is expected to fail; when it fails the job records
nothing (no history row), so its cost is invisible in the journal.
To measure in the S3 window (quiet Mac): `python3 -B docs/0.5.0/s3-ab/start_tests.py --project
<django copy> --runs 3` times that exact command (read from the Rust source) on an APFS clone; the
time to the first turn with the run minus without it is that duration. A fix, if it costs minutes for
nothing, comes test first.

## A turn's reasoning allowance (2026-12-04 evening, switch off by default)

Why: in the 0.4.0 quick-bench baseline (`inkling-q8`, Inkling 2 Mini Q8, 163 job turns, 19,807 s) the
turns' reasoning is two populations. Ordinary turns reason a median of 68 tokens and up to about
3,800; three reach 5,958, 6,423 and 8,727; the job's first design turn (turn 2-3, before
`update_plan` or the first `write_file`) reasons 9,109-38,654. The eight longest turns took 53 % of
the turns' time. Tokens estimated per call as eval_count × thinking bytes / output bytes
(`docs/0.5.0/s3-ab/thinking_report.py`).
What: `EARENDEL_ACTOR_THINK_TOKENS=N` sends `thinking_budget_tokens` N with every turn of the job's own
rules (act-now turns too: Inkling reasons at «none»), never with a level the person chose, never as
the host's byte stop (which dropped the turn and asked again). Unset, 0 or under 64 means off.
Off by default: the founder decision of 2026-11-29 (c8983b9b9) removed every thinking cap of
Earendel's; turning it on is Giuseppe's call, on the numbers below. The engine already forwarded a
caller's budget without touching the template variables (test added, green before the change).
Not known until probed: whether Inkling, cut with tools and reasoning on, answers with a valid tool
call in the same call (the brief's evidence was reasoning off, a schema and an answer prefill).
Window plan (coordinator, tasks that pass in the baseline: hexdump, timesheet, rate-limit, kmeans,
page-replacement; L3 must not drop): `ab.sh thin think-8192 think-4096 thin think-8192 think-4096`,
so each value has one run before the second pass. The first think-8192 job is the probe: its cut
turn must carry a tool call (none means an act-now turn and the prompt read again: a failure of the
value) and the next call must reuse the cache. Report: `thinking_report.py --allowance N` per job
(total reasoning, turns, time, L3, turns 1-3 against later).
The `thin` arm of this window is also the quiet-Mac re-measure of the integrated 0.5.0 code against
the baseline (coordinator, 2026-12-04): the other sessions stay at nice 20 and two build jobs for the
whole window. Results go to bench/results.jsonl as `s3-thin`, `s3-think-8192`, `s3-think-4096`.

Window setup (2026-12-04 23:30, no inference): `docs/0.5.0/s3-ab/window.sh` (check, engine, run, probe, marks,
stop). Engine and llama-server are the gate build's (`gate-050-bf1182508`) on the gate's support folder
(`EARENDEL_SUPPORT_DIR=.../gate-050-support`); the job runner is this branch's release build, integration
bf1182508 merged (the job crate did not change, so no rebuild). `load_watch.py` logs the load once a minute
with the CPU of the measured work and of everything else. The coordinator's rule is that a job run with load
above 8 is disturbed. The baseline's own cargo builds reached load 169 on a quiet Mac (hexdump), so a minute
counts as disturbed only when load is above 8 *and* foreign CPU is at least two cores; `window.sh marks --write`
marks those rows invalid in bench/results.jsonl.

## Window results (2026-12-05, Inkling 2 Mini Q8_0, one run each: a direction, not a measure)
Founder: start without waiting for a quiet Mac, keep each job's load window on its row, never hold or repeat.
Harness `--no-brief`, toolset full, gate engine with `effort_tap.py` in front of the router for the level runs.

| Job | Wall min | Turns | Thinking tok | ≈ thinking min | L3 | Load mean | Foreign mean | Disturbed |
|---|---|---|---|---|---|---|---|---|
| hexdump, no cap | 19.7 | 17 | 16.0K | 12.8 | PASS | 5.8 | 234% | no |
| timesheet, no cap | 18.1 | 15 | 16.2K | 13.9 | PASS | 8.0 | 276% | 3 min |
| timesheet, cap 8192 | 13.7 | 12 | 11.7K | 9.3 | PASS | 6.3 | 145% | 1 min |
| timesheet, level low | 4.5 | 9 | 1.7K | 1.3 | PASS | 3.4 | 57% | no |
| hexdump, level low | 7.1 | 11 | 2.4K | 2.2 | PASS | 18.4 | 625% | yes, 7 min |
| rate-limit, level low (0.4.0: 23.2) | 4.9 | 8 | 0.7K | 0.6 | PASS | 7.4 | 201% | no |
| kmeans, level low (0.4.0: 25.4) | 5.7 | 8 | 2.6K | 2.0 | PASS | 3.4 | 83% | no |
| page-replacement, level low (0.4.0: 28.7) | 10.7 | 13 | 6.0K | 4.7 | PASS | 2.5 | 109% | no |

At «low» every job passed. Turn 1 still thinks 1.6-2.2K tokens and later turns are short. The tap logged
every chat request to llama-server with `reasoning_effort: "low"` in `chat_template_kwargs` and at top level,
and no `thinking_budget_tokens` (50 of 50 in the four-task run). The tap file of the timesheet-low job was
deleted by mistake before the repeat; its summary (10 requests, all low) was reported before that.
The 8192 cap: the one cut turn still ended with a valid tool call, and the next call reused the cache.
Founder decision the same night: the cap ships as an opt-in option, off by default (975ad4077).
Live checks (`budget_live.sh`, this branch's engine, gate support folder and llama-server, budget 256):
Gemma 4 E4B with thinking on answered in 14.9 s, its reasoning cut mid-sentence, the answer right
(4, 9, 25, 49); 387 tokens generated against 700 and 704 in two runs with the option unset, whose
requests carried no `thinking_budget_tokens`. No hang, so no family is excluded (llama.cpp forge
issue #54 did not reproduce on the gate's llama-server). Inkling 2 Mini, a short job (gcd module and
pytest file): delivered in 149 s, 8 tests pass, all 10 generation requests carried the budget.

## Left
- The speed gate and the five unseen chat requests run on the integrated 0.5.0 build, by the
  coordinator (decision 2026-12-04): one overnight quick bench against S1's Inkling Q8 baseline on an
  idle Mac, and five requests through the live kit. No further inference from this session until asked.
  The requests written here can be sent with `docs/0.5.0/s3-ab/chat_live.py` (dry run passes).
- The small toolset arm was never measured.
- Founder decision after these runs (2026-12-05): jobs default to «medium» on models with levels
  (coordinator, ai/050-integration 65148e3f6); no more level trials.
- The start-of-job test run on Django was skipped by the coordinator (usage); the 5.1.4 clone was made
  but `start_tests.py` never ran on it.
