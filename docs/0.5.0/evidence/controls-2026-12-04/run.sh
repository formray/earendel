#!/bin/bash
# 1.31.0, live: a chat's Controls on an isolated debug host (47413) with the loopback engine (47414).
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/controls
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
E=$W/docs/0.5.0/evidence/controls-2026-12-04
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support/chat $R/projects $R/memory
printf '{"id":"live-person","from":"local"}' > $R/support/chat/person.json
python3 -I $E/fake_engine.py 47414 2> $R/engine.log & ENGINE=$!
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_PERSONAL_MEMORY=$R/memory EARENDEL_TEST_TASK_LOOP_PORT=47413 OLLAMA_URL=http://127.0.0.1:47414 EARENDEL_ENGINE_PORT=47414 EARENDEL_TABLES_CACHE=$R/tables
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
B=http://127.0.0.1:47413/earendel/chat/v1
$W/host/target/debug/earendel-host > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null $B/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token)
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
j() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
turn() {
  A=$(c -X POST $B/conversations/$CONV/messages -d "{\"client_message_id\":\"$1\",\"text\":\"$2\"}" | j 'd["assistant"]["id"]')
  for i in $(seq 1 60); do S=$(c $B/conversations/$CONV | j "[m['status'] for m in d['messages'] if m['id']=='$A'][0]"); [ "$S" != running ] && [ "$S" != queued ] && break; sleep 0.5; done
  echo "   answer: $S; engine saw: $(tail -1 $R/engine.log)"
}
echo "== protocol $(c $B/system | j 'd["protocol"]')"
CONV=$(c -X POST $B/conversations -d '{}' | j 'd["id"]')
echo "== a new chat: $(c $B/conversations/$CONV | j '{k: d["conversation"].get(k) for k in ("system_prompt", "params")}')"; turn m1 "Ciao"
echo "== PATCH the Controls: $(c -X PATCH $B/conversations/$CONV -d '{"system_prompt":"Rispondi sempre in rima (ctl-81).","params":{"temperature":0.15,"top_k":9,"stop":["FINE"],"num_predict":321}}' | j '{k: d.get(k) for k in ("system_prompt", "params")}')"
turn m2 "Ciao"
echo "== refused: num_ctx -> $(c -o /dev/null -w '%{http_code}' -X PATCH $B/conversations/$CONV -d '{"params":{"num_ctx":4096}}'), temperature as text -> $(c -o /dev/null -w '%{http_code}' -X PATCH $B/conversations/$CONV -d '{"params":{"temperature":"hot"}}')"
echo "== restart the host"
kill $HOST; wait $HOST 2>/dev/null
$W/host/target/debug/earendel-host >> $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do curl -s -o /dev/null $B/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token)
echo "   kept: $(c $B/conversations/$CONV | j '{k: d["conversation"].get(k) for k in ("system_prompt", "params")}')"
turn m3 "Ciao ancora"
echo "== cleared: $(c -X PATCH $B/conversations/$CONV -d '{"system_prompt":null,"params":{}}' | j '{k: d.get(k) for k in ("system_prompt", "params")}')"
turn m4 "Ciao"
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
