#!/bin/bash
# Qwen4-35B-A3B Q8_0 test (coordinator task 2026-12-05). Run only after «engine free».
#   bash qwen4-test.sh speed   speed at 64K and 256K (bench/reasoning/measure.py, own llama-server b12977)
#   bash qwen4-test.sh jobs default   three quick-bench jobs at the model's own level (no level sent)
#   bash qwen4-test.sh jobs low       the same at «low» (EARENDEL_JOB_THINK_LEVEL=effort:low), against Inkling at low
# Jobs go through a separate engine on b12977; S3's tap logs the effort each request carries (tap-<label>.jsonl).
set -uo pipefail
S=/private/tmp/claude-501/s/554281942457/scratchpad
WT=${WT:-$(git -C "$(dirname "$0")" rev-parse --show-toplevel)}
M="/Volumes/M2 990 PRO/Earendel-models/ggml-org--Qwen4-35B-A3B-GGUF@06c1bf24"
SERVER=$S/llama-build/bin/llama-server
OUT=$WT/output/qwen4-test
mkdir -p "$OUT"
cd "$WT"

busy() { ps -axo command | grep -E "bench/run|developer_evaluation|review_evaluation|$S/llama-build" | grep -v grep || true; }
load_log() { while true; do echo "$(date +%FT%T) load $(sysctl -n vm.loadavg) $(sysctl -n vm.swapusage) pressure $(sysctl -n kern.memorystatus_vm_pressure_level)"; sleep 60; done > "$OUT/load-$1.log" & echo $!; }

app_engine="$(env -u EARENDEL_SUPPORT_DIR -u EARENDEL_ENGINE_PORT python3 -B scripts/engine_address.py)"
ps_now="$(curl -s "$app_engine/api/ps")"
echo "== $(date '+%F %T') $1; app engine $app_engine: $ps_now"
# Gate: the app's engine holds no model, no other model job runs, no test llama-server is left over.
# An empty answer means the app's engine is not running at all, which is free too.
case "$ps_now" in ''|*'"models":[]'*) ;; *) echo "app engine has a model loaded: not starting" >&2; exit 3 ;; esac
if [ -n "$(busy)" ]; then echo "another job or llama-server runs: not starting" >&2; busy >&2; exit 3; fi
PIDS=()
cleanup() { [ -n "${S3_TAP_LOG:-}" ] && [ -f "$S3_TAP_LOG.pid" ] && PIDS+=("$(cat "$S3_TAP_LOG.pid")"); for p in "${PIDS[@]:-}"; do [ -n "$p" ] && kill "$p" 2>/dev/null; done; sleep 3; echo "left over:"; busy; }
trap cleanup EXIT

case "$1" in
speed)
  L=$(load_log speed); PIDS+=("$L")
  for ctx in 65536 262144; do
    python3 -B bench/reasoning/measure.py "qwen4q8-mtp-${ctx}" "$M/Qwen4-35B-A3B-Q8_0-00001-of-00003.gguf" \
      --ctx $ctx --ubatch 128 --server "$SERVER" --draft-head "$M/mtp-Qwen4-35B-A3B-Q8_0.gguf" --mtp --out "$OUT" \
      --levels 'low={"chat_template_kwargs":{"reasoning_effort":"low"}};high={"chat_template_kwargs":{"reasoning_effort":"high"}}'
  done
 ;;
jobs)
  L=$(load_log "jobs-${2:-x}"); PIDS+=("$L")
  level="${2:?jobs default|low}"; label="qwen4-q8-$level"
  [ "$level" = low ] && export EARENDEL_JOB_THINK_LEVEL="effort:low"
  export EARENDEL_SUPPORT_DIR=$S/support-qwen4 EARENDEL_LLAMA_SERVER=$WT/docs/0.5.0/s3-ab/llama_tap.sh
  export S3_REAL_LLAMA=$SERVER S3_TAP_LOG=$OUT/tap-$label.jsonl
  rm -f "$EARENDEL_SUPPORT_DIR/engine-port"
  "$WT/host/target/release/earendel-engine" serve > "$OUT/engine-$label.log" 2>&1 &
  E=$!; PIDS+=("$E")
  for i in $(seq 60); do [ -s "$EARENDEL_SUPPORT_DIR/engine-port" ] && break; sleep 2; done
  url="$(python3 -B scripts/engine_address.py)"
  echo "test engine pid $E at $url"
  curl -s "$url/api/tags" | head -c 800; echo
  echo "reasoning: $(curl -s "$url/earendel/reasoning" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("models",{}).get("qwen3.6:35b-coding"))')"
  S3_QUICK_DIR=$WT/bench/quick S3_BENCH_EXTRA="--no-brief" S3_EVIDENCE_ROOT=$WT \
    python3 -B docs/0.5.0/s3-ab/quick_shim.py --model qwen3.6:35b-coding --label "$label" \
      --tasks sw-timesheet-hours-python,sys-hexdump-rust,ml-kmeans-python --expect-quant Q8_0 --marker bench/run.py
  echo "after: $(curl -s "$url/api/ps")"
  python3 -c "import json,sys,collections; print('efforts sent:', collections.Counter(json.dumps(json.loads(l).get('chat_template_kwargs')) + ' ' + str(json.loads(l).get('reasoning_effort')) for l in open(sys.argv[1]) if l.strip()))" "$S3_TAP_LOG" ;;
esac
echo "== $(date '+%F %T') done"
