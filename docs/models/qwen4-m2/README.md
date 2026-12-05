# Qwen4 test on the 64 GB M2 (2026-12-05)

The coordinator's quick test of Qwen4-35B-A3B Q8_0 (ggml-org 06c1bf24) on this Mac. Results go in the plan
([../qwen4-35b-a3b-trial.md](../qwen4-35b-a3b-trial.md)).

- `qwen4-test.sh speed`: time to first token and tok/s at 64K and 256K, levels low and high, with the MTP head
  (`bench/reasoning/measure.py`, its own llama-server b12977 built from tag b12977, commit 1579b025).
- `qwen4-test.sh jobs default` and `jobs low`: three quick-bench jobs (timesheet, hexdump, kmeans) through S3's
  `quick_shim.py` with `--no-brief`, first at the model's own level (Qwen4 has no «medium», so a job keeps its
  default, high: founder, 2026-12-05), then at «low» against Inkling at low. S3's `llama_tap.sh` logs the effort
  each request carries. A separate engine built from this branch runs on b12977 with its own support folder
  (`model-engine.json` here, plus copies of `language`, `learned` and `learned-skills`). The app's engine is
  untouched and must hold no model (the script refuses to start otherwise).

Differences from S3's Inkling «low» runs: llama.cpp b12977 instead of b12649; the weights are read from the external
SSD «M2 990 PRO», not the internal disk; the default run sends no level (the runner, like the app, then
leaves the template's default).

`memory_reserve_gb: 8` exists only in this test's settings. With the default reserve, the engine refuses Qwen4:
«needs 55.7 GB, more than this Mac allows». The engine counts the whole file as resident, including the PLE table
that llama.cpp reads lazily. How much memory Qwen4 really takes is measured by `speed`.

## Results (2026-12-05, 05:26–05:48, nothing else running; app closed)

| | Qwen4 35B-A3B Q8_0, default (high, no level sent) | Qwen4 at «low» | Inkling 2 Mini at «low» (S3) | Inkling at its default |
|---|---|---|---|---|
| sw-timesheet-hours-python | PASS 1.2 min (thinking 34 %) | PASS 1.2 min (14 %) | PASS 4.5 | 18.1 |
| sys-hexdump-rust | PASS 4.9 min (66 %) | PASS 4.6 min (54 %) | PASS 7.1 | 19.7 |
| ml-kmeans-python | PASS 4.6 min (29 %, 2.6 min tools) | PASS 1.6 min (12 %) | PASS 5.7 | ≈25 |

Hidden verifiers, one run each (`output/bench-quick/20261205T0529-qwen4-q8-default`, `…T0540-qwen4-q8-low`). The tap
shows 58 requests with `reasoning_effort: "low"` in the low run and none with a level in the default run.

Speed (`measure.py`, MTP head, weights on the external SSD, so a lower bound): decode 57–58 tok/s at 64K and 256K,
low and high alike; prefill 470 tok/s on 20,032 tokens; first answer token 1.5–4.6 s on the short prompt.

Memory: wired memory rose by 39.7 GB at 64K (44.2 GB wired in all) and reached 48.6 GB wired at 256K; the engine
reports `size_vram` 41.8 GB at 256K. Swap did not grow; memory pressure stayed at 1–2 (normal–warning). So the
engine's 55.7 GB estimate that refuses Qwen4 on 64 GB is about 14 GB too high (it counts the lazily read PLE
table as resident).

**Correction (later on 2026-12-05).** The 55.7 GB refusal came from `role_files::check`, the formula the engine falls
back to when it finds no llama-server to measure with. That formula counted the PLE table, which stays mmapped on the
host. With the server present (`check_measured`), Qwen4 loaded at 256K under the default reserve. llama-server's
own dry run gives 41.38 GB at 256K (36.93 model + 3.64 context + 0.80 compute; 40.29 at 192K, 39.21 at 128K). These
are the catalog's costs. The 48.6 GB wired at 256K started from a dirty baseline and is not a cost. `size_vram` is
the engine's estimate, not a measurement. Fixed in aab42c72c: the formula leaves out `per_layer_token_embd`, and the
probe falls back to «off» when the template refuses «none». Qwen4 entered the catalog in 1652ab79a.

Found: the engine's template probe (`slots.rs` `probe_body`) sends `reasoning_effort: "none"`, which Qwen4's template
rejects (HTTP 500, «the template could not be probed»); the engine then falls back to one shared chat cache for
reasoning on and off. Harmless for these jobs (none turns reasoning off); fixed in aab42c72c.

## Lineup decided on 2026-12-05 (founder)

Caller names do not move. Files are found by repository and file, so Inkling needs no download and no migration.

| Caller name | Level | Until 2026-12-05 | From 2026-12-05 |
|---|---|---|---|
| `qwen3.5:9b` | Light | Gemma 4 E4B | Gemma 4 E4B |
| `qwen3.8:27b` | Medium | Qwen3.8 27B | Inkling 2 Mini (Q8_0, 256K, jobs at «medium») |
| `qwen3.6:35b-coding` | Heavy | Inkling 2 Mini | Qwen4 35B-A3B Q8_0 + MTP (256K) |

Picks per memory size, from the engine's own plan with the 32.5 % reserve. Before = after for the working model,
the resident set and the downloads at every size. The 34.5 % reserve and Inkling as Heavy, before 1652ab79a,
differed only on 64 GB and above (Inkling was the working model) and on 36 GB (documents model not resident).

| RAM | Budget | Working model | Resident | Medium, idle (before → after) | Heavy, idle (before → after) |
|---|---|---|---|---|---|
| 16 | 9.2 | Gemma 4 E4B 32K | Light | Qwen3.8 27B → Inkling 2 Mini | Inkling 2 Mini → Qwen4 35B-A3B |
| 18 | 11.3 | Gemma 4 E4B 32K | Light, documents | Qwen3.8 27B → Inkling 2 Mini | Inkling 2 Mini → Qwen4 35B-A3B |
| 24 | 17.4 | Gemma 4 E4B 32K | Light, documents | Qwen3.8 27B → Inkling 2 Mini | Inkling 2 Mini → Qwen4 35B-A3B |
| 32 | 23.2 | Gemma 4 12B 256K (Medium) | Medium, documents | (working) | Inkling 2 Mini → Qwen4 35B-A3B |
| 36 | 26.1 | Gemma 4 12B 256K (Medium) | Light, Medium, documents | (working) | Inkling 2 Mini → Qwen4 35B-A3B |
| 48 | 34.8 | Gemma 4 12B 256K (Medium) | Light, Medium, documents | (working) | Inkling 2 Mini → Qwen4 35B-A3B |
| 64 | 46.4 | Qwen4 35B-A3B 256K (Heavy) | Heavy, documents | Qwen3.8 27B → Inkling 2 Mini | (working) |
| 96 | 69.6 | Qwen4 35B-A3B 256K, 3 slots | Light, Heavy, documents | Qwen3.8 27B → Inkling 2 Mini | (working) |
| 128 | 92.8 | Qwen4 35B-A3B 256K, 3 slots | Light, Heavy, documents | Qwen3.8 27B → Inkling 2 Mini | (working) |

An idle level is downloaded only when the person chooses it. On a 64 GB Mac that ran Inkling as Heavy, Medium is
already on disk, and Heavy downloads Qwen4's 51 GB while Arc Light answers with a note (read in code and tests,
not live).
