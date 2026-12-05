# 0.5.0 session 4 — engine and KV cache: progress

Branch `claude/050-engine-dd0255` (from `ai/rc7-b16` 3378e5a6e). Owner: inference engineer session.
Read this file and `git log` first after a context reset.

## Measured baseline (2026-12-03, no new inference: today's real jobs on build b17)

Sources: the app's job journals (`~/Library/Application Support/Earendel/Projects/*/*/.earendel/journal/*.jsonl`,
`kind: model`, `role: actor`), `engine/llama-server.log`, Inkling's chat template from llama-server `/props`,
llama.cpp b12649 source (tag clone in the session scratchpad).

- 7 jobs with ≥ 3 actor turns, ~100 Inkling 2 Mini Q8_0 turns, all at reasoning `spento` (off).
  Model time: **prompt reading 660 s, generation 2,781 s** (generation is 81 %).
- Cache reuse between turns: 62 of 70 follow-up turns lost exactly 1 token (normal), 3 lost 0; **6 turns lost the
  entire output of the previous turn** (1,244 / 1,520 / 2,411 / 3,631 / 5,091 / 5,842 tokens re-read, ≈ 175 s).
  Inkling uses SWA + a recurrent/relative-bias hybrid memory (`llama-memory-hybrid-iswa`): a divergence anywhere
  inside the previous output rolls back to the last context checkpoint, which sits near the previous prompt's end.
- Largest prompt of the day ≈ 37K tokens: the 576 KiB view budget never triggered elision.
- Prefill rate of Inkling at the shipped `ubatch-size = 128`: 75–200 tok/s (8,930 tokens in 56.5 s; 7,284 in 63 s).
- Inkling's template renders `reasoning_content` of every assistant turn (no `preserve_thinking` branch), and
  renders `reasoning_effort` as a system message before the first non-system message: changing effort inside a
  job re-reads everything after the system prompt.

## Memory at 256K (llama-server dry measure, b12649, no weights loaded; GB on the GPU)

| variant | weights | KV | compute | total |
|---|---|---|---|---|
| Inkling Q8_0, ub128, KV q8_0 (shipped) | 27.32 | 4.68 | 6.82 | **38.82** |
| same, KV f16 | 27.32 | 8.80 | 6.83 | 42.95 |
| same, KV q4_0 | 27.32 | 2.48 | 6.82 | 36.62 |
| Inkling ub256, KV q8_0 | 27.32 | 4.68 | 13.65 | 45.65 |
| Inkling ub512, KV q8_0 (fitter moved weights: not comparable) | 21.90 | 4.70 | 27.30 | 53.90 |
| Inkling at 32K, ub128 | 27.32 | 0.69 | 0.89 | 28.90 |
| Inkling ub64, KV q8_0 | 27.32 | 4.68 | 3.41 | **35.41** |
| Inkling ub32, KV q8_0 | 27.32 | 4.68 | 1.71 | **33.71** |
| Inkling ub64, KV q4_0 | 27.32 | 2.48 | 3.41 | 33.21 |
| Inkling ub32, KV q4_0 | 27.32 | 2.48 | 1.71 | 31.51 |
| Light Gemma 4 E4B Q8_0 + MTP, 32K | 5.02 | 0.32 | 0.65 | 5.99 |
| Light Gemma 4 E4B Q8_0 + MTP, 256K | 5.02 | 2.31 | 1.74 | 9.07 |

- KV is already q8_0 and small (SWA): KV quantization is mostly spent (q4_0 saves 2.2 GB, quality unmeasured).
- The compute buffer is linear in ubatch × context: Inkling's relative position bias `kq_b`
  (n_head × n_kv × n_tokens, `src/models/inkling2.cpp:357-367`) is materialized per global layer. Flash attention
  is on (quantized V requires it) and does not change this.
- Flash attention `off` cannot be measured (quantized V cache requires flash attention).
- The engine's plan on this Mac is 45.0 GB for the models (engine.log), with the embedding model's 3.8 GB in it.
  Light beside Heavy: ub128 38.82 + 6.0 + 3.8 = 48.6 (no); ub64 35.41 + 9.8 = 45.2 (0.2 over); **ub32 33.71 +
  9.8 = 43.5 (fits)**. The lever is ubatch, not KV type. Prefill speed at ub64/ub32 is not measured yet: it needs
  Inkling loaded with another ubatch, i.e. the app's engine stopped (asked the coordinator for a window).

## Plan (ranked by measured seconds)

1. Root-cause the 6 lost turns (cache divergence) — localized on one job (below); fix needs a llama-server patch:
   proposal, not done.
2. Vision through Inkling's own projector (`mmproj-Inkling-2-Mini-Q8_0.gguf`, 346 MB) instead of the 25.5 GB
   qwen3-vl-8b swap.
3. Memory: dry-measure ub64/ub32; then, in an engine window agreed with the coordinator, prefill tok/s per ubatch
   on a real prompt, and Light residency.
4. Compaction at a high-water mark replacing sticky elision (no placeholder can reach the model).
5. Direct OpenAI path host→engine (simplification and tool-call fidelity; no speed gain expected).

## Findings since the baseline

- **Lost turns (plan item 1).** On job dd582b36 the turn after a 5,087-token answer matched the cache for
  ≈ 13,848 tokens (`f_keep 0.756` × 18,317), 617 tokens inside the previous answer, then fell back to the
  checkpoint at the previous prompt's end (7,284 tokens re-read, 63 s). No slot restore in between. The job's
  saved slot shows the re-sent text there as `from|isof|ormat`: most likely the model sampled the same text with a
  different token split (non-canonical tokenization); llama-server compares token ids only, and Inkling's hybrid
  memory cannot cut inside a generation (checkpoints are made only while reading a prompt). Long-turn probes saw
  0 differing tokens in 1,394 sampled (3 turns; the real rate is ≈ 1 per 9K generated tokens), so the reading is
  inferred, one of six localized. LEARNINGS 2026-12-03.
  **Proposal (coordinator decides, it changes the pinned llama-server binary):** patch llama-server to reuse
  cached tokens whose text equals the new prompt's text (align by piece byte offsets, splice at the last common
  boundary; skip media), or to checkpoint during generation. Prize: ≈ 175 s on today's 7 jobs (5 % of model time,
  26 % of prompt reading). Deterministic failing test: `/completion` with a hand-built non-canonical token split,
  then the same text as a string.
- **Cold first turn of dd582b36 (8,930 tokens, 56 s).** Not a cache bug: the build's system prompt gained a rule
  (commit 3378e5a6e, «Values stored and written back… stay text»), so no saved slot shared the job's start
  (marks: tools equal, system different). One cold read per prompt change; later jobs restore the first job's file.

## Done

- `c035ecd3d` **Compaction replaces sticky elision** (job crate). The view only grows between compactions; past
  68 % of the model's context (`dt::COMPACT_AT`, from the turn's prompt + cached + output tokens) or the byte
  budget, the oldest exchanges fold into one host message built from host state (files written, last runs, plan,
  corrections, the model's last note) until the view is within 40 % of the budget (`dt::COMPACT_TO`). No
  `[N bytes elided]` call or `[earlier result shortened]` result exists any more. The context-full check counted
  only newly read prompt tokens; it now counts cached ones too. Tests: `a_long_job_compacts_once_and_keeps_its_prefix`
  (40 turns, one compaction, every other view a strict extension of the previous), `a_prompt_past_the_high_water_mark_compacts`,
  `the_plan_stays_in_the_view_after_compaction`, `the_newer_exchanges_give_way_…`, `corrections_survive_compaction_in_order`;
  job crate 584 passed. Not yet measured on a live 30+ turn job.
- `23e57bad7` **The fold reaches 40 % of the context in tokens too.** Found by a scripted job through
  `run_tool_loop` (`a_turn_past_the_high_water_mark_compacts_the_next_request`): past the token mark the fold
  stopped at 40 % of the *byte* budget, which a token-dense view is already under, so one exchange folded and the
  next turn would compact again (a re-read each turn). The target now also scales the view by the tokens just
  measured. `turn_context_tokens` reads float counts. Job crate 585 passed.
- `df3d2ad82` docs/design/job-context.md describes the compaction instead of sticky elision.
- **Direct wire for a job's turns, behind `EARENDEL_ENGINE_WIRE=direct` (off by default).** The job's `chat_turn`
  posts OpenAI's chat body to the facade's `/v1/chat/completions` (messages as llama-server reads them, tool calls
  with ids and text arguments, `max_tokens`, `response_format`), with the job's marks and controls beside it
  (`earendel_job*`, `think`, `thinking_budget_tokens`, `num_ctx`, `keep_alive`). The facade maps it to the
  envelope its admission reads (`translate::envelope_of_openai`) and runs the same `run_local` (memory policy,
  slots, prewarm, preflight, revive, heartbeats, stall restart); only the relay's encoding changes
  (`facade::Relay`): llama-server's own chunks named for the model asked, an SSE comment as heartbeat, the
  facade's notes as content deltas, a closing chunk `{"choices":[],"earendel":{done_reason, reasoning, stalled,
  total_duration}}`, `[DONE]`. The host decodes it with `earendel_core::openai_stream::ChatSse`, which shares
  `ChatStream::absorb` (bounds, live view, repetition) and names a call from its argument deltas. The message
  conversion and the tool-call assembly moved to core (`openai_messages`, `CallDeltas`), so host and facade use
  one code. Other `/v1` callers keep the passthrough; cloud models keep `/api/chat`.
  Tests (failing first for the facade and job sides): `tests/direct_wire.rs` (both wires give the same reply and
  counts for a tool turn, a cut answer and a stalled server; chunks relayed untouched but for the name),
  `tests/facade.rs` (the same upstream request on both wires for a multi-turn job; relay and closing; early end
  is an error; heartbeats as comments; no job mark → passthrough; the job's own `chat_turn` end to end on both
  wires), core `openai_stream::tests` (11), job `ollama::tests` (request shape, SSE turn, OpenAI error object,
  the switch). The SSE fixtures are written from b12649's source, not captured (fixtures README).
  One difference on purpose: `outputbytes` on the direct wire counts what the model wrote; the Ollama wire adds
  2 bytes (`[]`) per frame sent, heartbeats included (a Python-port artefact). It feeds only the live progress
  and the `TOO_LARGE` bound.
- `2beefa2c4` On the direct wire a tool call's argument pieces move `outputbytes` and the live line as they
  arrive (`ChatStream::count_call_piece`), counted once when the calls are taken (`absorb_counted`); the call's
  code is never live text nor watched for repetition. Before this, a long `write_file` showed no progress until
  the finish chunk. The request edge is compared on both wires for 81 cases: Inkling 2 (effort with an off floor),
  Qwen3.8 and an unread template × thinking off/on/"high" × no schema/brief/check × budget none/0/64.
- Test-only knob `EARENDEL_VIEW_BYTES` (≥ 16 KiB) replaces the job's view budget in bytes, for the live
  compaction check. It exercises the byte trigger, not the 68 % token trigger. The bench runner starts the job
  runner without `env=`, so both variables reach it.

## Against the done criteria (2026-12-04)

- **`scripts/check.sh` green** on 89535152c (42 suites, 2026-12-04 01:07–01:24).

- **Cache hit, prefill, total on session 1's quick bench: not measured, and not moved by what is committed.**
  Today's largest prompt is ≈ 37K tokens; compaction fires at ≈ 178K, so it changes no current job's numbers.
  The levers that would move them are (a) the lost-turn fix (≈ 175 s on 7 jobs, needs the llama-server patch or
  option B below, coordinator's call) and (b) a smaller ubatch if its prefill speed holds (needs an engine window).
- **No elided placeholder can reach the model: done** (c035ecd3d; no code builds one; `write_file` still refuses it).
- **A 30+ turn job compacts once: done in tests** (40-turn scripted view, and a scripted job through the real loop);
  not yet on a live job (partial). The live metric key is checked: today's journals carry `cached_tokens` read from the
  same `prompt_cached_count` the trigger sums (journal.rs), e.g. dd582b36 turn 2: 4,232 + 8,999 cached + 5,087.
- **KV quantization and Light residency: decided, measured.** KV stays q8_0 (q4_0 saves 2.2 GB, quality
  unmeasured, SWA keeps KV small). Light beside Heavy needs ubatch 32 (43.5 of 45.0 GB), and ubatch 32 reads
  prompts 44 % slower (table below): **ubatch stays 128, Light is not kept resident beside Inkling on 64 GB.**
  On today's 7 jobs ub32 would add ≈ 0.8 × 660 s ≈ 520 s of prompt reading, for no measured gain (Inkling routes
  itself when alone).

## Prefill per ubatch (engine window 2026-12-04 00:38–00:49, app engine stopped, b12649)

Inkling 2 Mini Q8_0, 256K, KV q8_0, flash attention auto, `/completion` on 16,384 tokens of job dd582b36's real
prompt, `cache_prompt: false`, after a 256-token warm-up. Load average 15 at the start (another session's
`cargo build --release`), 12 at the end: absolute speeds may be a little low, the ratios hold.

| ubatch | prompt reading | tok/s | vs 128 |
|---|---|---|---|
| 128 (shipped) | 101.6 s | **161.2** | — |
| 64 | 131.6 s | 124.5 | −23 % |
| 32 | 183.1 s | 89.5 | −44 % |
| 32 with Light (Gemma 4 E4B + MTP, 32K) loaded beside | 177.5 s | 92.3 | −43 % |

Both models loaded and Inkling ran at full ub32 speed beside Light (memory free 11 % after). Light's own speed
was not measured: the untemplated test prompt ended at once (one token). Its MTP draft also logged «failed to
measure the memory of the extra model» (fit without it). Script and logs: session scratchpad `window/`.
- **Direct path: built behind a switch (Done above), not yet run live.** Case below, written before it.

## Direct path host → llama-server (plan item 5): the case, with numbers

Today: job → Ollama `/api/chat` → engine facade (admission, slot save/restore, heartbeats, stall restart) →
llama-server OpenAI endpoint. Measured on 70 follow-up turns of today's real jobs: 64 kept the whole prefix through
this round trip; the 6 that lost a turn lost it inside the model's own words (token split), which an OpenAI-shaped
client would hit identically, because llama-server re-tokenizes the re-sent text either way. Session 2 builds its
own chat API (`earendel-chat`) and has not asked for a `/v1/chat/completions` route. So:
- **Option A (simplification only):** route the job through `/v1/chat/completions` in the facade, keeping
  `run_local` admission. Fidelity gain: tool calls as native objects end to end. Speed gain: none expected.
- **Option B (would fix the lost turns without patching llama-server, if the inferred cause holds; one of six
  localized, and `return_tokens` under streaming is unverified):** the facade renders with `/apply-template`,
  sends `/completion` with `return_tokens: true`, keeps each generated turn's token ids per slot, and on the next
  turn splices those ids in place of the re-tokenized text. It also has to parse tool calls itself (the native
  `/completion` skips the chat parser). Prize ≈ 175 s on 7 jobs (26 % of prompt reading); cost: a second
  tool-call parser per model family. Same prize as the llama-server patch, no fork of the pinned binary.
Recommendation: B only if the coordinator prefers it to the patch; A is not worth doing alone.

## Engine window runbook (needs the app's engine stopped; asked the coordinator)

1. Inkling 2 Mini Q8_0 at 256K, KV q8_0, ubatch 128 / 64 / 32: `/completion` on one saved real prompt (dd582b36,
   18,317 tokens) with `cache_prompt: false`; record prefill tok/s and the router's memory line. Quiet Mac, load < 8.
2. If ub32 reads at ≥ 90 % of ub128: load Light (Gemma 4 E4B + MTP, 32K) beside it, measure both, and a Light route
   while Heavy generates.
3. Needs only an idle GPU, not the engine stopped: a live job on this branch's host, 30+ turns, with the view budget
   lowered to ≈ 120 KiB: one compaction in the journal, the turn after it reads from the end of the opening once,
   later turns keep the prefix. No knob lowers the budget alone today: it derives from the context, and the
   engine-measured window (`model_num_ctx`) overrides `EARENDEL_ACTOR_NUM_CTX`, which would also change the `num_ctx`
   sent (a reload). The test-only override is `EARENDEL_VIEW_BYTES` (2026-12-04).

## Engine window 2026-12-04 (morning): what ran, what waits

- Ran without swapping the engine: real SSE captured from the app's llama-server (fixtures, 82ac72222); the
  HTTP 500 «tool call arguments … U+000A must be escaped» reproduced live and fixed (225657117; port onto
  ai/050-integration: c04e606b5 on ai/050-tool-args-fix; LEARNINGS 4e28d84d6).
- Waits: closing the b17 app was refused by this session's permission check; only Giuseppe can close it or
  allow it. The live compaction job and the A/B are scripted in `docs/0.5.0/s4-window.sh` (check, engine,
  smoke, compact, ab, compare, stop). The A/B runs the same binaries on both wires; S1's relay needs the SSE patch
  (side-session notes `s4-quick-relay-sse.patch`). Whole-prefix reuse on S1's baseline by the same count: 129/145.

## Next

- **Direct wire, in the next engine window (queue: S3 → S2 (15 min debug build) → S4, started by S2's «S2 finito, finestra a S4» → S7 → S1 IQ4_NL; at the end write «S4 finito, finestra a S7» to session 7 and the coordinator):** (1) capture real SSE from Inkling 2
  Mini Q8_0 (a tool turn, a cut answer) and replace the written fixtures; (2) the quick bench subset on the direct
  wire (`EARENDEL_ENGINE_WIRE=direct`) against the last Ollama-wire run: whole-prefix reuse on follow-up turns
  ≥ 64/70 and L3 not lower, then flip the default; (3) the live 30+ turn compaction job on the direct wire.
  The A/B needs both binaries from this branch: `earendel-job-runner` (`EARENDEL_JOB_RUNNER`) and the engine
  (`earendel-engine`, which serves the facade at `scripts/engine_address.py`'s address). An installed engine has no
  job route on `/v1/chat/completions`: it would pass the request through to llama-server, whose stream has no
  closing chunk, so every turn would fail as incomplete. Baseline: S1's `inkling-q8` (run 20261204T0157-inkling-q8,
  commit e44066add, 8/12 L3, 370.6 min) in the 050-measure worktree's `bench/results.jsonl`; runner and compare
  commands are `bench/quick/run.py` / `compare.py` there, with `--expect-quant Q8_0`.
- Still on `/api/chat` (not converted, by design until the switch flips): the plan engine (`generate_plan`), the
  chat agent (`host/src/chat_agent/http.rs`), lessons, the task loop's adapters and prewarm, developer agents
  and their proxy, the media crate, `learn.rs`, `jobs_bridge.rs` and the checker's vision call.
- The lost turns are not fixed by the direct wire (llama-server re-tokenizes the re-sent text either way): the
  llama-server patch or option B, coordinator's call. The direct wire is where option B would plug in
  (`ChatTurn::direct_request` and `SseRelay`).
- Engine window done for steps 1–2 (above). Step 3 (live compaction): the override exists (`EARENDEL_VIEW_BYTES`).
- The coordinator's choice between the llama-server patch and option B.
- Vision through Inkling's own projector (plan item 2): catalog entry for an HF projector, download with checksum,
  preset `mmproj =`, route vision requests to Heavy instead of the 25.5 GB qwen3-vl swap. Not started.
- The thinking-budget probe (0/64/1024/unbounded on Inkling) for session 3: not run (the GPU was busy with
  session 1's bench; session 3 has set reasoning-by-phase aside, so it is low priority).
