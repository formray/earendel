# Reasoning table

These scripts produce the model comparison table of 2026-11-29 (`output/ragionamento-2026-11-29/TABELLA.md`, not
tracked). They come from that day's scripts, with the paths turned into arguments so they run on another Mac (the
128 GB one: [docs/models/qwen4-128gb-procedure.md](../../docs/models/qwen4-128gb-procedure.md)).

Each script starts its **own llama-server**: the app's bundled one by default, `--server` for another. Earendel's
engine must have no model loaded while it runs: one model on the Mac at a time.

| Script | What it measures | Output (under `--out`, default `output/reasoning-table/`) |
|---|---|---|
| `oneshot.py` | Per reasoning level, the model's single answer to each of 8 Arc Bench tasks, judged by the task's hidden verifier (the model never sees it). It also records time to the first reasoning and answer tokens, thinking and answer tokens, tok/s, and the Mac's load and swap around each row. One-shot means no tools and no fixing from errors, so it does not compare with the real loop (`bench/quick/`). | `results.jsonl`, `runs/<label>/<task>/<level>/` |
| `measure.py` | One model alone: wired-memory growth at load and llama-server's own memory lines, reading speed on about 20K tokens, and, per level, time to the first token, thinking tokens, tok/s and MTP drafts accepted on a short question. | `measures.jsonl`, `runs/measure-<label>/server.log` |
| `summarize.py` | Tables from `results.jsonl`: per level, solved/attempts and the medians; per task, every attempt's verdict. | stdout (Markdown) |
| `score_routing.py` | The router's live answers (`live_routing_sets`) scored against the expected routes. | stdout |

A level is `name={json}`. `chat_template_kwargs` goes to the template; any other key goes into the request. For
example:
- Qwen4: `off={"chat_template_kwargs":{"reasoning_effort":"off"}};high={"chat_template_kwargs":{"reasoning_effort":"high"}}`;
- Qwen3.5/3.6 and Gemma 4: `off={"chat_template_kwargs":{"enable_thinking":false}}`.

Send a model only the variables its template reads (`earendel-core` `thinking.rs`): Qwen4's template raises on an
unknown effort.

## Example (Qwen4-35B-A3B Q8_0)

```bash
M=~/Library/Application\ Support/Earendel/models/offers/ggml-org--Qwen4-35B-A3B-GGUF
python3 -B bench/reasoning/measure.py qwen4q8 "$M/Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf" --ubatch 128 \
  --draft-head "$M/mtp-Qwen4-35B-A3B-Q8_0.gguf" --mtp \
  --levels 'off={"chat_template_kwargs":{"reasoning_effort":"off"}};low={"chat_template_kwargs":{"reasoning_effort":"low"}};high={"chat_template_kwargs":{"reasoning_effort":"high"}};xhigh={"chat_template_kwargs":{"reasoning_effort":"xhigh"}}'
python3 -B bench/reasoning/oneshot.py qwen4q8 "$M/Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf" --model-name "Qwen4 35B-A3B" \
  --ubatch 128 --sampling '{"temperature":1.0,"top_p":0.95,"top_k":20}' \
  --levels 'off={"chat_template_kwargs":{"reasoning_effort":"off"}};high={"chat_template_kwargs":{"reasoning_effort":"high"}}'
python3 -B bench/reasoning/summarize.py
```

Run `measure.py` once without `--draft-head`/`--mtp` as well, to compare tok/s and the drafts accepted.

The sampling comes from the file's own `general.sampling.*`. 2026-11-29 found that two identical one-shot runs
changed 4–5 of 8 results, so a gap of ±2 tasks is noise. Run more attempts as labels `<label>-r2`, `-r3`.

## Routing alone

In memory mode «one» the working model also routes. `live_routing_sets` (rule_tests.rs, `#[ignore]`) sends every
case of `bench/routing/` through the host's real router to an engine:

```bash
cd host && EARENDEL_LIVE_ROUTING=../output/reasoning-table/routing-<label>.jsonl \
  EARENDEL_LIVE_ROUTING_URL="$(python3 -B ../scripts/engine_address.py)" \
  cargo test -p earendel-host --lib live_routing_sets -- --ignored --nocapture
python3 -B ../bench/reasoning/score_routing.py ../output/reasoning-table/routing-<label>.jsonl
```

Since 2026-12-14 both live probes (`live_routing_sets` and `live_turns`) ask the engine
for its memory mode and compact routing support, like the native chat. Keep the
engine response and the ordered case list with the scores. Older runs without
that negotiation can use a different classification protocol on the same weights.

On 2026-11-29 the levels of the router's thinking came from a
patched copy of the host (`EARENDEL_ROUTER_THINKING`), which is not in the repository, so those rows cannot be rerun
from here.

## Not ported

- `tiers.py` and `tier_engine.sh` (the engine's memory plan per Mac tier): `Catalog::for_budget` and its tests now
  compute that from the catalog's measured costs.
- `job_driver.py`, `memory_batch.sh` and `route.sh`: they depended on the M2's scratch paths and an alpha bundle.
