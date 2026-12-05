#!/bin/bash
# Session 3's window (0.5.0, 2026-12-04 night): a turn's reasoning allowance, three arms twice each.
#   bash docs/0.5.0/s3-ab/window.sh check    # nothing on 11434, no engine, no job or bench; load now
#   bash docs/0.5.0/s3-ab/window.sh engine   # the gate build's engine on 11434 with the gate's support folder
#   bash docs/0.5.0/s3-ab/window.sh engine-tap   # the same, every request's effort logged (effort_tap.py)
#   bash docs/0.5.0/s3-ab/window.sh run      # load log every minute + ab.sh thin think-8192 think-4096 x2
#   bash docs/0.5.0/s3-ab/window.sh probe    # the first think-8192 job: cut turns, tool calls, cache
#   bash docs/0.5.0/s3-ab/window.sh marks    # which jobs the load disturbed (add --write to mark the rows)
#   bash docs/0.5.0/s3-ab/window.sh stop     # stop the load log and this engine
# The engine and llama-server are the gate build's (gate-050-bf1182508, the integrated 0.5.0 the gate ran);
# the job runner is this branch's release build (integration + the allowance switch, off unless an arm sets it).
set -euo pipefail

W="$(cd "$(dirname "$0")/../../.." && pwd)"
APP="/Volumes/M2 990 PRO/Earendel-builds/gate-050-bf1182508/Earendel.app"
ENGINE="$APP/Contents/Resources/earendel-engine"
export EARENDEL_SUPPORT_DIR="/Volumes/M2 990 PRO/Earendel-builds/gate-050-support"
OUT="$W/output/s3-ab/window"
TASKS="${S3_WINDOW_TASKS:-sys-hexdump-rust,sw-timesheet-hours-python,sw-rate-limit-node,ml-kmeans-python,sys-page-replacement-rust}"
ARMS="${S3_WINDOW_ARMS:-thin think-8192 think-4096 thin think-8192 think-4096}"   # resume: set both
mkdir -p "$OUT"

case "${1:-}" in
check)
  ! pgrep -f "earendel-engine serve" >/dev/null || { echo "an engine is running:"; pgrep -fl "earendel-engine serve"; exit 1; }
  ! lsof -nP -iTCP:11434 -sTCP:LISTEN >/dev/null || { echo "11434 is taken"; lsof -nP -iTCP:11434 -sTCP:LISTEN; exit 1; }
  ! pgrep -f "earendel-job-runner|bench/quick/run.py|bench/run.py|check.sh" >/dev/null || {
    echo "a job, bench or check.sh is running:"; pgrep -fl "earendel-job-runner|bench/quick/run.py|bench/run.py|check.sh"; exit 1; }
  cp "$EARENDEL_SUPPORT_DIR/engine/models.ini" "$OUT/models.ini.gate"
  ls -la "$ENGINE" "$W/host/target/release/earendel-job-runner"; git -C "$W" log --oneline -1; uptime ;;
engine)
  # The app's engine without EARENDEL_ENGINE_FOLLOW (the app is not running): its llama-server is the bundle's.
  nohup "$ENGINE" serve > "$OUT/engine-serve.log" 2>&1 &
  echo $! > "$OUT/engine.pid"
  for _ in $(seq 1 60); do curl -sf -m 2 http://127.0.0.1:11434/api/tags >/dev/null && break; sleep 2; done
  echo "engine pid $(cat "$OUT/engine.pid"), port $(cat "$EARENDEL_SUPPORT_DIR/engine-port")"
  diff "$OUT/models.ini.gate" "$EARENDEL_SUPPORT_DIR/engine/models.ini" && echo "models.ini as the gate's"
  curl -s http://127.0.0.1:11434/api/ps; echo ;;
engine-tap)
  # As `engine`, with effort_tap.py in front of the router: every request's effort is logged in tap.jsonl.
  S3_REAL_LLAMA="$APP/Contents/Resources/llama.cpp/llama-server" S3_TAP_LOG="$OUT/tap.jsonl" \
    EARENDEL_LLAMA_SERVER="$W/docs/0.5.0/s3-ab/llama_tap.sh" nohup "$ENGINE" serve > "$OUT/engine-serve.log" 2>&1 &
  echo $! > "$OUT/engine.pid"
  for _ in $(seq 1 60); do curl -sf -m 2 http://127.0.0.1:11434/api/tags >/dev/null && break; sleep 2; done
  echo "engine pid $(cat "$OUT/engine.pid"), tap pid $(cat "$OUT/tap.jsonl.pid" 2>/dev/null || echo none)"
  diff "$OUT/models.ini.gate" "$EARENDEL_SUPPORT_DIR/engine/models.ini" && echo "models.ini as the gate's" ;;
run)
  stamp="$(date +%Y%m%dT%H%M)"
  echo "$stamp" > "$OUT/run-stamp"
  nohup python3 -B "$W/docs/0.5.0/s3-ab/load_watch.py" log "$OUT/load-$stamp.jsonl" > /dev/null 2>&1 &
  echo $! > "$OUT/load.pid"
  # shellcheck disable=SC2086
  S3_AB_TASKS="$TASKS" S3_AB_MODEL="qwen3.6:35b-coding" bash "$W/docs/0.5.0/s3-ab/ab.sh" $ARMS \
    2>&1 | tee "$OUT/run-$stamp.log"
  touch "$OUT/load-$stamp.jsonl.stop" ;;
probe)
  run_dirs="$(python3 - "$W" <<'PY'
import json, sys
from pathlib import Path
w = Path(sys.argv[1]); stamp = (w / 'output/s3-ab/window/run-stamp').read_text().strip()
for line in (w / 'bench/results.jsonl').read_text().splitlines():
    q = json.loads(line).get('quick') or {}
    if q.get('label') == 's3-think-8192' and str(q.get('run_id', '')) >= stamp:
        print(w / json.loads(line)['evidence'])
PY
)"
  [ -n "$run_dirs" ] || { echo "no finished think-8192 job of this window yet"; exit 1; }
  # shellcheck disable=SC2086
  python3 -B "$W/docs/0.5.0/s3-ab/thinking_report.py" --allowance 8192 $(echo "$run_dirs" | head -1) ;;
marks)
  stamp="$(cat "$OUT/run-stamp")"
  python3 -B "$W/docs/0.5.0/s3-ab/load_watch.py" mark "$OUT/load-$stamp.jsonl" s3-thin s3-think-8192 s3-think-4096 \
    --run-id-from "$stamp" "${@:2}" ;;
stop)
  [ -f "$OUT/run-stamp" ] && touch "$OUT/load-$(cat "$OUT/run-stamp").jsonl.stop"
  [ -f "$OUT/engine.pid" ] && kill -TERM "$(cat "$OUT/engine.pid")" 2>/dev/null || true
  for _ in $(seq 1 30); do pgrep -f "earendel-engine serve|llama-server" >/dev/null || break; sleep 2; done
  [ -f "$OUT/tap.jsonl.pid" ] && kill -TERM "$(cat "$OUT/tap.jsonl.pid")" 2>/dev/null && rm -f "$OUT/tap.jsonl.pid"
  pgrep -fl "earendel-engine serve|llama-server" || echo "engine and llama-server stopped" ;;
*)
  sed -n 2,10p "$0"; exit 2 ;;
esac
