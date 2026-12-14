#!/bin/bash
# Case 24 for S2 (search by meaning, 1.44.0): a saved chat whose ~25 KB .txt b17 searches, with a
# question that shares no word with the passage it needs (make_meaning.py). Needs the REAL
# qwen3-embedding:4b, so run it ONLY in an engine window the coordinator gives, with the rig up
# (oracle.sh up). The recording engine forwards embeddings to the engine and logs each body; chats
# still get «Ok.». Afterwards the recorder goes back to its own vectors.
#   CARGO_TARGET_DIR=<the build's target dir> case24.sh ENGINE_URL
# (ENGINE_URL: for example what scripts/engine_address.py prints; the rig's binaries come from
# CARGO_TARGET_DIR, as in oracle.sh)
# OUT=dir writes the results there instead of oracle-b17 (a dry run against a fake engine).
set -eu
ENGINE=${1:?engine URL}
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/loving-bhaskara-62679e
E=$W/docs/0.5.0/evidence/composer-2026-12-04
O=$E/oracle-b17
D=${OUT:-$O}
R=/private/tmp/claude-501/s/344057003687/scratchpad/e2e/oracle
recorder() {
  kill "$(cat "$R/engine.pid")" 2>/dev/null || true; sleep 1
  (EMBED_UPSTREAM=$1 nice -n 20 python3 -I "$E/record_engine.py" 47534 "$R/engine.jsonl" > /dev/null 2> "$R/engine.log" & echo $! > "$R/engine.pid")
  sleep 1
}
recorder "$ENGINE"
trap 'recorder ""' EXIT
bash "$E/oracle.sh" api GET /api/v1/retrieval/config > "$D/retrieval-config-24.json"
python3 -c 'import json,sys; c=json.load(open(sys.argv[1])); print("top_k", c.get("TOP_K") or c.get("top_k"), "hybrid", c.get("ENABLE_RAG_HYBRID_SEARCH"))' "$D/retrieval-config-24.json"
before=$(wc -l < "$R/engine.jsonl"); ebefore=$(wc -l < "$R/engine.jsonl.embed")
QUESTION="When did the ship leave port?" python3 -I "$E/oracle_upload.py" "$D/request-24.json" "$O/files/meaning.txt"
python3 -I "$E/oracle_saved.py" "$D/request-24.json" 24 "$D/saved-24.json"
sleep 1
tail -n +"$((before + 1))" "$R/engine.jsonl" > "$D/engine-24.jsonl"
tail -n +"$((ebefore + 1))" "$R/engine.jsonl.embed" > "$D/embed-24.jsonl"
grep -c KESTREL "$D/engine-24.jsonl" | sed 's/^/engine requests holding the passage: /'
