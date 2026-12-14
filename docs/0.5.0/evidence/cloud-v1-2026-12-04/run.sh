#!/bin/bash
# B.8 live: isolated debug host on 47411, scripted engine on 47412 listing one cloud model (no provider).
set -o pipefail
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/cloud
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
BIN=$W/host/target/debug/earendel-host
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support
printf '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef' > $R/support/engine-cloud-key
python3 -I $G/engine.py 47412 $R/engine.log & ENGINE=$!
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_TEST_TASK_LOOP_PORT=47411 OLLAMA_URL=http://127.0.0.1:47412 EARENDEL_ENGINE_PORT=47412 EARENDEL_TABLES_CACHE=$R/tables EARENDEL_LANGUAGE=en
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
"$BIN" > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null http://127.0.0.1:47411/earendel/chat/v1/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token); B=http://127.0.0.1:47411/earendel/chat/v1
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
echo "== GET /models (cloud rows)"; c $B/models | python3 -c 'import json,sys; [print(m["id"], m["name"], m["available"], m["cloud"]) for m in json.load(sys.stdin)["models"]]'
echo "== POST /conversations listed cloud"; c -o $R/conv.json -w "%{http_code}\n" -X POST $B/conversations -d '{"model":"cloud/anthropic/claude-sonnet-5-5"}'
echo "== POST /conversations unlisted cloud"; c -w " %{http_code}\n" -X POST $B/conversations -d '{"model":"cloud/xai/grok-9"}'
CONV=$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["id"])' $R/conv.json)
echo "== send: write a hello program (cloud turn, start_project)"
c -o $R/sent.json -w "%{http_code}\n" -X POST $B/conversations/$CONV/messages -d '{"client_message_id":"live-1","text":"Write a small Python program that prints hello."}'
for i in $(seq 1 120); do c $B/conversations/$CONV > $R/snap.json; python3 -c 'import json,sys;m=json.load(open(sys.argv[1]))["messages"][-1];sys.exit(0 if m["status"] not in ("running","queued") else 1)' $R/snap.json && break; sleep 1; done
python3 -c '
import json,sys
m=json.load(open(sys.argv[1]))["messages"][-1]
print("status", m["status"], "model", m["model"])
for p in m["parts"]:
    if p["type"]=="text": print("TEXT", repr(p["text"]))
    elif p["type"]=="job": print("JOB", p.get("status"), (p.get("delivery") or {}).get("summary","")[:80])
    else: print(p["type"])
' $R/snap.json
echo "== engine log (cloud requests)"; grep '"model": "cloud/' $R/engine.log | cut -c1-700
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
