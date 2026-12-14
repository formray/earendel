#!/bin/bash
# The status bar's busy for the local person, live: isolated debug host on 47413, a loopback engine on
# 47414 that holds every answer open. GET /earendel/status with the chat's session before, while an
# answer of the new chat is being written, and after its Stop.
set -o pipefail
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/status
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
E=$W/docs/0.5.0/evidence/status-busy-2026-12-04
BIN=$W/host/target/debug/earendel-host
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support $R/projects
python3 -I $E/stalled_engine.py 47414 2> $R/engine.log & ENGINE=$!
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_TEST_TASK_LOOP_PORT=47413 OLLAMA_URL=http://127.0.0.1:47414 EARENDEL_ENGINE_PORT=47414 EARENDEL_TABLES_CACHE=$R/tables EARENDEL_LANGUAGE=en
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
"$BIN" > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null http://127.0.0.1:47413/earendel/chat/v1/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token); H=http://127.0.0.1:47413; B=$H/earendel/chat/v1
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
j() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
st() { c $H/earendel/status | j '{"line": d["line"], "busy": d["busy"]}'; }
echo "== protocol $(c $B/system | j 'd["protocol"]')"
echo "== status, nothing running"; st
CONV=$(c -X POST $B/conversations -d '{"model":"qwen3.6:35b-coding"}' | j 'd["id"]')
c -o /dev/null -X POST $B/conversations/$CONV/messages -d '{"client_message_id":"m1","text":"Explain how a hash map works"}'
for i in $(seq 1 30); do grep -q "chat held" $R/engine.log && break; sleep 0.5; done; sleep 2
echo "== status while the new chat writes an answer (conversation $CONV)"; st
c -o /dev/null -w "stop %{http_code}\n" -X POST $B/conversations/$CONV/stop -d '{}'
for i in $(seq 1 30); do S=$(c $B/conversations/$CONV | j '[m["status"] for m in d["messages"] if m["role"]=="assistant"][-1]'); [ "$S" != running ] && [ "$S" != queued ] && break; sleep 0.5; done
echo "answer: $S"
echo "== status after the Stop"; st
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
