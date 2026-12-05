# 0.5.0 session 1 — measurement: progress

Branch `ai/050-measure` (worktree `.claude/worktrees/050-measure-d70a70`), from `ai/rc7-b16` 3378e5a6e.
Resume: read this file and `git log --oneline ai/rc7-b16..`.

## Done

- **Quick bench** (`bench/quick/`): `run.py` (one command), `proxy.py` (measuring relay, bytes unchanged),
  `breakdown.py` (pure; definitions in its docstring), `compare.py` (two runs side by side),
  `tasks.json` (12 L3 tasks; no shell task exists in the bench — a gap, not relabelled). Tests:
  `tests/test_bench_quick.py`. Documented in bench/README.md «Quick bench».
- **Runner emission**: `earendel-job-runner` opens the job's action journal as the app does
  (`open_bench_journal`, test `the_bench_runner_opens_the_journal_as_the_app_does`). Before this,
  bench jobs had no journal: tool and write times were invisible and a declared archive was not exported
  as in the app.
- **Quantisation of i-quant files**: `facade::quantization` read `IQ4_NL` as no quantisation (fixed, test in facade.rs).
- **Q4 test options** (offers.rs, «Prova Q4» badge, English strings): Inkling 2 Mini IQ4_NL (ggml-org,
  same commit as Q8_0), Qwen3.8 27B UD-Q4_K_M and Gemma 4 E4B Q4_K_M (unsloth). Never recommended, never a
  level's file, never chosen by `for_budget` or marked default (test `q4_test_options_are_offered_but_never_chosen`).

## Findings so far (data, 2026-12-03)

- **Tool-call history the engine rejects** (2026-12-04, baseline, sys-wordfreq-threads-rust): llama.cpp answered
  HTTP 500 «Failed to parse tool call arguments as JSON … control character U+000A (LF) must be escaped» to a
  request whose history held an earlier `write_file` call with raw line breaks in its arguments. The job resent the
  same history six times and stopped with `local_model_failed` after 13 min. Evidence:
  `output/bench-quick/2026-12-04/sys-wordfreq-threads-rust-qwen3.6_35b-coding-tool/calls.jsonl` (seq 216). Not
  fixed here (out of scope); reported to the coordinator and S3. The bench's note for it still points at
  `~/.ollama/logs/server.log`, which the bundled engine does not write.

- Inkling 2 Mini has **no Metal-runnable Q4_K_M**: unsloth's UD-Q4_K_M (rev 8078d149, 16,610,544,608 B,
  78fcedcf…) keeps the 40 expert tensors (78 % of parameters) in NVFP4 (read from its GGUF header today);
  b12649's Metal runs NVFP4 on the CPU (0.24 tok/s, docs/research/inkling-2-mini.md). Its Q4 option is
  ggml-org's IQ4_NL (experts IQ4_NL, rest Q8_0).
- **Bench runner ≠ app** in ways that change speed: no journal (fixed); helpers (`delegate`) on in the app
  by default, off in the runner unless `--delegate` (the quick bench passes it); the app calls
  `EngineJob::open` and offers `view_image` when the vision model is installed (runner: neither). Same in
  both: limits (ArcSettings defaults = ToolsConfig defaults), Inkling's thinking level (`job_default`
  «auto» → none chosen), slots (1).
- One app job read today (Registro, 21:20, Inkling Q8 in the b17 QA app, journal only): 8 min 17 s from
  job start to the brief's plan, first write at 17 min; turn 1 re-read 8,930 prompt tokens at 158 tok/s
  (56.5 s); turn 2 wrote 5,087 tokens in 259 s (19.6 tok/s) before any file. Not a bench measure.

## Next

1. ~~Smoke run~~ done; then S4 (engine) has a 30-min window on the M2 engine.
2. ~~Baseline Inkling 2 Mini Q8_0~~ done (above). A repeat later if the queue allows.
3. Inkling IQ4_NL: coordinator's OK received (2026-12-04 00:40) on conditions: Q8_0 baseline complete and in
   `bench/results.jsonl` first; give S4 a window again if asked; afterwards Heavy back to Inkling 2 Mini Q8_0 at
   256K, checked with `/api/ps` (quantization_level Q8_0) and Settings → Models, noted here; results name the build
   **IQ4_NL** (ggml-org rev 0bdc5806, 17,627,940,768 B, SHA-256 cbdf3fa9dc50a4124977980f37da4f1fa764b0cfe800d275cd43d26ce2a81af4),
   not Q4_K_M — the brief asked for Q4_K_M, which Inkling has no Metal-runnable build of (see Findings).
4. ~~Summary with the three largest time sinks~~ done. `scripts/check.sh` 2026-12-04 08:11–08:29: rust-host 3015/3015 pass; python-suites 1 failure (engine port written by hand in proxy.py's usage line, fixed in the next commit, test_engine_address + test_bench_quick green). One more full check.sh on the final build, outside the S3/S4 measuring windows (coordinator's rule). ROADMAP/PROGRESS at the end.

## Measured results

**Baseline, 2026-12-04 01:57–08:09** — Inkling 2 Mini Q8_0 (digest d57542f8aea5), 256K, b17 QA app's engine,
helpers on, run `20261204T0157-inkling-q8`, label `inkling-q8`, 12 lines in `bench/results.jsonl` (commit e44066add),
table `output/bench-quick/20261204T0157-inkling-q8/summary.md`. **12/12 valid; L3 pass 8/12**; wall median 24.3 min,
total 370.6 min (6.2 h). Fails: sw-csv-group-report-rust (record numbering off by one in stderr),
hw-sensor-frames-python (corrupt count 5916 vs 5914 on the long noisy stream), u05-python-mlp-circle (loss printed
at epoch 1 as well); error: sys-wordfreq-threads-rust (engine HTTP 500 ×6, see Findings).

**The three largest time sinks** (share of all wall time over the 12 jobs):
1. **Arc's thinking in its tool turns: 13,921 s, 63 %** (estimate: output tokens × thinking share; thinking is
   63–86 % of what the actor writes, median ≈ 80 %). Decode runs at ≈ 18 tok/s, so every 1,000 thinking tokens cost ≈ 55 s.
2. **Arc's visible answer (tool calls and code): 3,444 s, 15 %.**
3. **Arc's prompt reading (prefill): 2,442 s, 11 %**, despite a 81–97 % cache hit; it is largest on the long jobs
   (7–8 min on each of the four ≈ 51-min jobs), where the history grows.
Then the brief: thinking 1,419 s (6 %), answer 814 s (4 %); time before Arc's first turn 1.7–5.1 min. Tools
(builds and tests included) are under 0.3 min per job; refusals 2 in 12 jobs (1 wasted turn each); host time
outside model and tool calls 0.5–1.1 s per job. Speed work therefore means fewer output tokens per turn, thinking
above all, not faster tools or prefill.

**Smoke, 2026-12-03 23:56** (Inkling 2 Mini Q8_0, b17 QA app's engine, run `20261203T2356-smoke`,
results in the scratchpad, not in `bench/results.jsonl`): sys-hexdump-rust **pass** (L3, 7 inputs byte for byte
with xxd), valid (23 engine completions = 23 relayed calls). Wall 40.3 min: brief 5.8 min, first write at
31.4 min, 21 actor turns, cache hit 96 % (no actor misses), 0 refusals, tools 8 s, unaccounted 0.7 s.
Decode 35.3 min (88 %) at 17.8 tok/s, of which thinking ≈74 % of output; prefill 4.8 min at 111 tok/s.
