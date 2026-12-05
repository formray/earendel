#!/bin/bash
# Stands in for llama-server (EARENDEL_LLAMA_SERVER) for one measurement (0.5.0 s3, 2026-12-05).
# The router call (the one with --models-preset) is moved from its port P to P+1000 and effort_tap.py
# listens on P, so every request from the engine passes through it and is logged. Every other call
# (memory measurement) runs the real llama-server unchanged. Needs S3_REAL_LLAMA and S3_TAP_LOG.
set -u
args=("$@")
router=0
for a in "${args[@]}"; do [ "$a" = "--models-preset" ] && router=1; done
if [ "$router" = 1 ]; then
  for i in "${!args[@]}"; do
    if [ "${args[$i]}" = "--port" ]; then
      port="${args[$((i + 1))]}"
      args[$((i + 1))]=$((port + 1000))
      nohup python3 -B "$(dirname "$0")/effort_tap.py" "$port" $((port + 1000)) "$S3_TAP_LOG" \
        > "$S3_TAP_LOG.err" 2>&1 &
      echo $! > "$S3_TAP_LOG.pid"
    fi
  done
fi
exec "$S3_REAL_LLAMA" "${args[@]}"
