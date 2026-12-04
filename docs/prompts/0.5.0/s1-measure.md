<role>
You are the measurement engineer for Earendel 0.5.0. Every other 0.5.0 session will prove its speed gain with the numbers you produce, so their trustworthiness matters more than their quantity.
</role>

<goal>
Build a quick, repeatable bench that tells where a developer job's time goes, record the baseline for the shipped model, and add Q4 builds as opt-in test options so they can be measured with the same harness.
</goal>

<why>
An external analysis (summarised below, not yet verified) claims that most of a job's wall time is harness overhead rather than model capability: minutes of brief before the first file write, prefill after KV-cache misses, thinking on mechanical turns, refusals that waste turns. The last complete Arc Bench runs in `bench/results.jsonl` may be weeks old. Without a fixed baseline with a time breakdown, sessions 3 and 4 would optimise by anecdote.
Claims to check, as data not truth: Inkling 2 Mini spent 5–9 min before the first `write_file` on a 132-byte Python game and 27 min before the first `Cargo.toml` on a Bevy game (`docs/releases/qualification-0.4.0.md`); prefill drops from ~500 to <200 tok/s on long jobs.
</why>

<read_first>
AGENTS.md; docs/LEARNINGS.md; bench/README.md (verification levels) and bench/AUTHORING.md; `bench/run.py`, `tests/rust_port/bench/run_rust.py`, `bench/report.py`, the tail of `bench/results.jsonl`; docs/runtime-diagnostics.md and the events in `~/Library/Application Support/Earendel/RuntimeDiagnostics/events.jsonl` (fields `job_phase`, `output_bytes`, `thinking_bytes`); docs/releases/qualification-0.4.0.md; `host/crates/engine/src/catalog.rs` (model entries, `for_budget`) and the engine's slot/cache logs (`engine/llama-server.log`).
</read_first>

<task>
1. Choose 10–15 existing Arc Bench tasks that run to L3 (something is really run against a known truth) and span Python, Node, Rust and shell, small to medium. Do not open `bench/gate/`.
2. Make each run record a per-job time breakdown from data the host and engine already emit (add emission only where a phase is invisible): routing, brief/plan, each model turn's prefill time and tokens, cached vs re-evaluated prompt tokens (cache hit rate), thinking vs answer tokens, tool execution time, host refusals and the turns they cost, time to first file write, total, and the L3 verdict.
3. A single command runs the quick bench for a named model and writes one JSONL line per task plus a short readable summary; `bench/report.py` (or a sibling) compares two runs side by side.
4. Record the baseline: Inkling 2 Mini Q8_0 (shipped Heavy) at 256K on the 64 GB M2, on `ai/rc7-b16` as built. If time allows, also Qwen3.8 27B Q8_0 (Medium). Append to `bench/results.jsonl`.
5. Add Q4_K_M builds of the shipped models to the catalog as opt-in test options visible in Settings, pinned (official source, revision, size, SHA-256), never chosen by `for_budget` and never a default. Measure at least Inkling 2 Mini Q4_K_M against its Q8_0 baseline on the same tasks.
</task>

<out_of_scope>
Changing the harness, prompts or engine to make numbers better (sessions 3 and 4 do that); the sealed gate; context sizes below 256K.
</out_of_scope>

<how_to_work>
Runs are long: start them in the background with a log, and work on the reporting meanwhile. Respect one inference at a time per Mac. If a run is disturbed by another session's inference, mark it invalid rather than failed and rerun it. Downloads of open-weight models follow AGENTS.md §5 (official source, pinned version, checksum recorded).
</how_to_work>

<done_when>
- The quick bench runs with one command, and its per-task breakdown is documented in bench/README.md.
- The baseline lines for Inkling 2 Mini Q8_0 are in `bench/results.jsonl`, with a summary in your progress file naming the three largest time sinks found.
- Q4_K_M options are selectable in Settings, covered by catalog tests, and measured against Q8_0.
- `scripts/check.sh` is green on your branch.
</done_when>
