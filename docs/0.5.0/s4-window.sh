#!/bin/bash
# Session 4's engine window (0.5.0): the direct wire live. One step per call, in order:
#   bash docs/0.5.0/s4-window.sh check      # the b17 app is closed, nothing on 11434, nothing measuring
#   bash docs/0.5.0/s4-window.sh engine     # this branch's engine on 11434 (llama-server from the b17 bundle)
#   bash docs/0.5.0/s4-window.sh smoke      # one direct job turn through the facade: SSE, closing chunk, [DONE]
#   bash docs/0.5.0/s4-window.sh compact    # a job on the direct wire with the view budget lowered: compaction live
#   bash docs/0.5.0/s4-window.sh ab         # three quick-bench tasks, Ollama wire then direct wire, same binaries
#   bash docs/0.5.0/s4-window.sh compare    # S1's compare plus whole-prefix reuse per wire
#   bash docs/0.5.0/s4-window.sh stop       # stop this engine; then the b17 app is opened again (by Giuseppe)
# Needs: the b17 app closed by Giuseppe (or his leave to close it); release binaries of this branch
# (cargo build --release --locked -p earendel-engine --bin earendel-engine -p earendel-job --bin earendel-job-runner);
# bench/quick as on ai/050-integration plus the relay patch that reads SSE
# (side-session notes: s4-quick-relay-sse.patch); without it the direct runs record no prefill/decode/cache.
set -euo pipefail

W="$(cd "$(dirname "$0")/../.." && pwd)"
SUPPORT="$HOME/Library/Application Support/Earendel"
APP="/Volumes/M2 990 PRO/Earendel-builds/earendel-040-semantic-b17-qa/zip-check/Earendel.app"
LLAMA="$APP/Contents/Resources/llama.cpp/llama-server"
OUT="${S4_OUT:-/private/tmp/claude-501/s/947551217657/scratchpad/window2}"
ENGINE="${S4_ENGINE:-$W/host/target/release/earendel-engine}"   # another build: S4_ENGINE=/path
RUNNER="${S4_RUNNER:-$W/host/target/release/earendel-job-runner}"
MODEL="qwen3.6:35b-coding"        # Inkling 2 Mini Q8_0 (caller name)
TASKS="sys-hexdump-rust,sw-timesheet-hours-python,sw-rate-limit-node"
mkdir -p "$OUT"

case "${1:-}" in
check)
  ! pgrep -f "Earendel.app/Contents/MacOS" >/dev/null || { echo "the Earendel app is running: Giuseppe closes it"; exit 1; }
  ! pgrep -f "earendel-engine serve" >/dev/null || { echo "an engine is still running"; exit 1; }
  ! lsof -nP -iTCP:11434 -sTCP:LISTEN >/dev/null || { echo "11434 is taken"; exit 1; }
  ! pgrep -f "earendel-job-runner|bench/quick/run.py|bench/run" >/dev/null || { echo "a job or bench is running"; exit 1; }
  echo "engine-port before: $(cat "$SUPPORT/engine-port" 2>/dev/null || echo none)" | tee "$OUT/engine-port.before"
  ls -la "$ENGINE" "$RUNNER"; git -C "$W" log --oneline -1; uptime ;;
engine)
  # The app's engine environment, without EARENDEL_ENGINE_FOLLOW (it would stop: the app is closed).
  EARENDEL_LLAMA_SERVER="$LLAMA" EARENDEL_MODEL_ENGINE=embedded EARENDEL_MODEL_SLOTS=2 EARENDEL_NUM_CTX=262144 \
    EARENDEL_WINDOW=1 nohup "$ENGINE" serve > "$OUT/engine-serve.log" 2>&1 &
  echo $! > "$OUT/engine.pid"
  for _ in $(seq 1 60); do curl -sf -m 2 http://127.0.0.1:11434/api/tags >/dev/null && break; sleep 2; done
  echo "engine pid $(cat "$OUT/engine.pid"), engine-port $(cat "$SUPPORT/engine-port")"
  curl -s http://127.0.0.1:11434/api/ps ;;
smoke)
  curl -sN -m 900 http://127.0.0.1:11434/v1/chat/completions -H 'content-type: application/json' -d '{
    "model": "'"$MODEL"'", "stream": true, "earendel_job": true, "earendel_job_id": "s4-smoke", "max_tokens": 400,
    "temperature": 0, "think": false, "num_ctx": 262144,
    "messages": [{"role": "system", "content": "You are Arc. Use the tools."},
                 {"role": "user", "content": "Create hello.txt containing hi, with write_file."}],
    "tools": [{"type": "function", "function": {"name": "write_file", "parameters": {"type": "object",
               "properties": {"path": {"type": "string"}, "content": {"type": "string"}}, "required": ["path", "content"]}}}]
  }' | tee "$OUT/smoke.sse" | tail -c 600
  grep -q '"earendel":' "$OUT/smoke.sse" && grep -q 'data: \[DONE\]' "$OUT/smoke.sse" && echo "SMOKE OK" || echo "SMOKE FAILED" ;;
compact)
  # The view budget lowered to 48 KiB (test-only knob): the job compacts mid-run. Its line goes to a
  # results file of its own: a changed budget is not a bench measurement.
  cd "$W" && EARENDEL_JOB_RUNNER="$RUNNER" EARENDEL_ENGINE_WIRE=direct EARENDEL_VIEW_BYTES=49152 \
    python3 -B bench/quick/run.py --model "$MODEL" --tasks sys-hexdump-rust --label s4-compact-direct \
    --expect-quant Q8_0 --results "$OUT/results-compact.jsonl" 2>&1 | tee "$OUT/compact.log" ;;
ab)
  cd "$W"
  for wire in ollama direct; do
    EARENDEL_JOB_RUNNER="$RUNNER" EARENDEL_ENGINE_WIRE="$wire" python3 -B bench/quick/run.py --model "$MODEL" \
      --tasks "$TASKS" --label "s4-$wire-q8" --expect-quant Q8_0 --results "$W/bench/results.jsonl" 2>&1 | tee "$OUT/ab-$wire.log"
  done ;;
compare)
  cd "$W" && python3 -B bench/quick/compare.py s4-ollama-q8 s4-direct-q8 --results bench/results.jsonl
  # Whole-prefix reuse on follow-up actor turns, per wire: a turn keeps the prefix when its cached tokens
  # cover the previous turn's prompt and most of its answer (64 tokens of slack for the template's seams).
  python3 - "$W/bench/results.jsonl" "$(cd "$(git -C "$W" rev-parse --path-format=absolute --git-common-dir)/.." && pwd)" <<'PY'
import json, sys
from pathlib import Path
for label in ('s4-ollama-q8', 's4-direct-q8'):
    kept = total = 0
    for line in map(json.loads, Path(sys.argv[1]).read_text().splitlines()):
        if line.get('quick', {}).get('label') != label:
            continue
        calls = Path(line['evidence']) / 'calls.jsonl'
        calls = calls if calls.is_absolute() else Path(sys.argv[2]) / calls   # evidence: the primary checkout's
        turns = [c for c in map(json.loads, calls.read_text().splitlines())
                 if c.get('method') == 'POST' and c.get('tools') and c.get('prompt_eval_count') is not None]
        for prev, cur in zip(turns, turns[1:]):
            if prev.get('system_sha') != cur.get('system_sha'):
                continue
            total += 1
            before = (prev['prompt_eval_count'] or 0) + (prev.get('prompt_cached_count') or 0) + (prev.get('eval_count') or 0)
            kept += (cur.get('prompt_cached_count') or 0) >= before - 64
    print(f'{label}: whole prefix kept on {kept}/{total} follow-up actor turns')
PY
  ;;
stop)
  kill -TERM "$(cat "$OUT/engine.pid")"
  for _ in $(seq 1 30); do pgrep -f "earendel-engine serve|llama-server" >/dev/null || break; sleep 2; done
  pgrep -fl "earendel-engine serve|llama-server" || echo "engine and llama-server stopped"
  echo "engine-port now: $(cat "$SUPPORT/engine-port"), before: $(cat "$OUT/engine-port.before")"
  echo "Giuseppe opens the b17 app again: open \"$APP\"" ;;
*)
  sed -n 2,14p "$0"; exit 2 ;;
esac
