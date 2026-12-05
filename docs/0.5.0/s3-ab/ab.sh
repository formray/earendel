#!/bin/bash
# Thin-harness A/B on session 1's quick bench: one switch at a time, against S1's baseline run.
#
#   bash docs/0.5.0/s3-ab/ab.sh prepare          copy S1's runner, build the job runner (no inference)
#   bash docs/0.5.0/s3-ab/ab.sh ARM [ARM ...]     run arms one after the other
#
#   ARMS (the baseline, S1 on RC7 code, ran with the brief and 4 actions per turn):
#     nobrief-4  no brief, 4 actions per turn: against the baseline it isolates the brief (run first)
#     thin       the app's defaults on this branch: no brief, 12 actions; against nobrief-4 it isolates 12 vs 4
#     small      thin plus EARENDEL_TOOLSET=small (a later window)
#     brief-12   brief, 12 actions (redundant with the two above; only if time is left)
#     think-N    thin plus EARENDEL_ACTOR_THINK_TOKENS=N (a turn's reasoning allowance, e.g. think-4096)
#     level-X    thin plus EARENDEL_JOB_THINK_LEVEL=effort:X (the level the app would set, e.g. level-low)
#   Repeat an arm by naming it twice; the second run's folders get a -2 suffix, same label.
#   env: S3_AB_TASKS (default sw-timesheet-hours-python,sys-hexdump-rust), S3_AB_MODEL (qwen3.6:35b-coding)
#
# The tolerant edit has no switch: edits.py counts how often it landed an edit, and checks after each
# arm that its switches took (stated bound, minutes before the first actor turn, list_files offered).
# Evidence stays in this worktree's output/ (ignored), never in the primary checkout's shared folder.
# Compare: python3 output/s3-ab/quick/compare.py 20261204T0157-inkling-q8 s3-<arm> \
#            --results ../050-measure-d70a70/bench/results.jsonl bench/results.jsonl
set -euo pipefail
cd "$(dirname "$0")/../../.."
WT="$PWD"
MEASURE="${S3_AB_MEASURE_BRANCH:-ai/050-measure}"
TASKS="${S3_AB_TASKS:-sw-timesheet-hours-python,sys-hexdump-rust}"
MODEL="${S3_AB_MODEL:-qwen3.6:35b-coding}"
QUICK="$WT/output/s3-ab/quick"
LOG_DIR="$WT/output/s3-ab"
mkdir -p "$QUICK"

prepare() {
  for f in run.py proxy.py breakdown.py compare.py tasks.json; do
    git show "$MEASURE:bench/quick/$f" > "$QUICK/$f"
  done
  (cd host && cargo build --release -p earendel-job --bin earendel-job-runner)
}

busy() {
  ps -axo command | grep -E "bench/run|developer_evaluation|review_evaluation" | grep -v grep || true
}

if [ "${1:-}" = "prepare" ]; then prepare; exit 0; fi
[ -f "$QUICK/run.py" ] || prepare

ENGINE="$(python3 -B scripts/engine_address.py)"
for arm in "$@"; do
  extra="--no-brief"; calls=""; toolset=""; think=""; level=""
  case "$arm" in
    nobrief-4) calls=4 ;;
    thin)      ;;
    small)     toolset=small ;;
    brief-12)  extra="" ;;
    think-[0-9]*) think="${arm#think-}" ;;
    level-*)   level="effort:${arm#level-}" ;;
    *) echo "unknown arm $arm" >&2; exit 2 ;;
  esac
  if [ -n "$(busy)" ]; then
    echo "another bench or job is running; not starting $arm:" >&2; busy >&2; exit 3
  fi
  label="s3-$arm"
  {
    echo "== $label $(date '+%F %T'): tasks $TASKS, extra '$extra', calls ${calls:-12}, toolset ${toolset:-full}, think allowance ${think:-none}, level ${level:-none}"
    echo "engine $ENGINE: $(curl -s "$ENGINE/api/ps")"
  } | tee -a "$LOG_DIR/$label.log"
  (
    export S3_QUICK_DIR="$QUICK" S3_BENCH_EXTRA="$extra" S3_EVIDENCE_ROOT="$WT"
    [ -n "$calls" ] && export EARENDEL_MAX_CALLS_PER_TURN="$calls"
    [ -n "$toolset" ] && export EARENDEL_TOOLSET="$toolset"
    [ -n "$think" ] && export EARENDEL_ACTOR_THINK_TOKENS="$think"
    [ -n "$level" ] && export EARENDEL_JOB_THINK_LEVEL="$level"
    python3 -B docs/0.5.0/s3-ab/quick_shim.py --model "$MODEL" --label "$label" --tasks "$TASKS" \
      --expect-quant Q8_0 --marker bench/run.py
  ) 2>&1 | tee -a "$LOG_DIR/$label.log"
  python3 -B docs/0.5.0/s3-ab/edits.py "$label" | tee "$LOG_DIR/$label.check.txt"
done
