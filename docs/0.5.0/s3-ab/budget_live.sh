#!/bin/bash
# Live check of the opt-in thinking budget (EARENDEL_THINKING_BUDGET, engine/thinking_budget.rs), 0.5.0 s3,
# 2026-12-05. This branch's engine with the gate's support folder and llama-server, effort_tap.py in front
# of the router, the budget set to $BUDGET:
#   1. Gemma 4 E4B (qwen3.5:9b), one short chat request that thinks: does it answer, and in what time?
#      (llama.cpp forge issue #54: a budget can hang Gemma 4; a hang is a curl timeout here.)
#   2. Inkling 2 Mini (qwen3.6:35b-coding), one short developer job through earendel-job-runner.
# Every request's thinking_budget_tokens is in tap.jsonl. Needs 11434 free (no other engine running).
#   bash docs/0.5.0/s3-ab/budget_live.sh build | gemma | inkling | stop
set -euo pipefail

W="$(cd "$(dirname "$0")/../../.." && pwd)"
APP="/Volumes/M2 990 PRO/Earendel-builds/gate-050-bf1182508/Earendel.app"
ENGINE="$W/host/target/release/earendel-engine"
export EARENDEL_SUPPORT_DIR="/Volumes/M2 990 PRO/Earendel-builds/gate-050-support"
OUT="$W/output/s3-ab/budget"
BUDGET="${S3_BUDGET:-256}"
SCRATCH="/private/tmp/claude-501/s/397412898272/scratchpad"
mkdir -p "$OUT"

start_engine() {
  ! lsof -nP -iTCP:11434 -sTCP:LISTEN >/dev/null || { echo "11434 is taken"; exit 1; }
  EARENDEL_THINKING_BUDGET="$BUDGET" S3_REAL_LLAMA="$APP/Contents/Resources/llama.cpp/llama-server" \
    S3_TAP_LOG="$OUT/tap.jsonl" EARENDEL_LLAMA_SERVER="$W/docs/0.5.0/s3-ab/llama_tap.sh" \
    nohup "$ENGINE" serve > "$OUT/engine-serve.log" 2>&1 &
  echo $! > "$OUT/engine.pid"
  for _ in $(seq 1 60); do curl -sf -m 2 http://127.0.0.1:11434/api/tags >/dev/null && break; sleep 2; done
  echo "engine pid $(cat "$OUT/engine.pid"), budget $BUDGET"
}

case "${1:-}" in
build)
  (cd "$W/host" && CARGO_BUILD_JOBS=2 nice -n 20 cargo build --release --locked -p earendel-engine --bin earendel-engine)
  ls -la "$ENGINE" ;;
gemma)
  pgrep -f "$ENGINE serve" >/dev/null || start_engine
  body='{"model":"qwen3.5:9b","stream":false,"think":true,"messages":[{"role":"user","content":"Which whole numbers between 1 and 60 have exactly three divisors? List them, then give how many there are."}]}'
  t0=$(python3 -c 'import time; print(time.time())')
  if curl -s -m 300 http://127.0.0.1:11434/api/chat -d "$body" > "$OUT/gemma-response.json"; then
    python3 - "$OUT/gemma-response.json" "$t0" <<'PY'
import json, sys, time
r = json.load(open(sys.argv[1])); m = r.get('message', {})
print(f"gemma: {time.time() - float(sys.argv[2]):.1f} s, eval_count {r.get('eval_count')}, "
      f"thinking {len(m.get('thinking') or '')} chars, answer: {(m.get('content') or '')[:200]!r}")
PY
  else
    echo "gemma: no answer within 300 s (curl exit $?): the budget hangs Gemma 4 here"
  fi
  tail -3 "$OUT/tap.jsonl" ;;
inkling)
  pgrep -f "$ENGINE serve" >/dev/null || start_engine
  project="$SCRATCH/budget-inkling-$(date +%H%M%S)"; mkdir -p "$project"
  python3 - "$project" "$W" > "$OUT/inkling-spec.json" <<'PY'
import json, sys
print(json.dumps({'request': 'Write a small Python module gcd.py with a function gcd(a, b) for non-negative '
                  'integers, and a pytest file that tests it. Run the tests.',
                  'task': {'language': 'python'}, 'model': 'qwen3.6:35b-coding', 'loop': 'tool',
                  'project': sys.argv[1], 'python': sys.executable, 'scripts_dir': sys.argv[2] + '/scripts',
                  'brief': False, 'ollama_url': 'http://127.0.0.1:11434'}))
PY
  t0=$(date +%s)
  "$W/host/target/release/earendel-job-runner" < "$OUT/inkling-spec.json" > "$OUT/inkling-events.jsonl" \
    2> "$OUT/inkling-stderr.log" || true
  echo "inkling: $(( $(date +%s) - t0 )) s; project $project"; ls -la "$project"
  python3 - "$OUT/inkling-events.jsonl" <<'PY'
import json, sys
last = [json.loads(l) for l in open(sys.argv[1]) if l.strip()][-1]
print('final event:', last.get('event'), str(last.get('message') or '')[:300])
PY
  python3 - "$OUT/tap.jsonl" <<'PY'
import json, sys
rows = [json.loads(l) for l in open(sys.argv[1]) if 'chat' in l]
ink = [r for r in rows if 'qwen3.6' in str(r.get('model')) or 'inkling' in str(r.get('model')).lower()]
print(f"tap: {len(ink)} Inkling chat requests, budgets {sorted({str(r.get('thinking_budget_tokens')) for r in ink})}")
PY
  ;;
stop)
  [ -f "$OUT/engine.pid" ] && kill -TERM "$(cat "$OUT/engine.pid")" 2>/dev/null || true
  for _ in $(seq 1 30); do pgrep -f "earendel-engine serve|llama-server" >/dev/null || break; sleep 2; done
  [ -f "$OUT/tap.jsonl.pid" ] && kill -TERM "$(cat "$OUT/tap.jsonl.pid")" 2>/dev/null && rm -f "$OUT/tap.jsonl.pid"
  pgrep -fl "earendel-engine serve|llama-server" || echo "engine and llama-server stopped" ;;
*)
  sed -n 2,9p "$0"; exit 2 ;;
esac
