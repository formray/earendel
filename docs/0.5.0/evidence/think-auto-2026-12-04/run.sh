#!/bin/bash
# Automatico per message, live: isolated debug host on 47413, loopback fake engine on 47414 that logs
# each /api/chat's `think` (fake_engine.py, answers «done»). Three sends: a greeting and a request to
# reason with Automatico, then a greeting in a conversation that keeps «high».
set -o pipefail
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/think
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
E=$W/docs/0.5.0/evidence/think-auto-2026-12-04
BIN=$W/host/target/debug/earendel-host
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support $R/projects
python3 -I $E/fake_engine.py 47414 2> $R/engine.log & ENGINE=$!
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_TEST_TASK_LOOP_PORT=47413 OLLAMA_URL=http://127.0.0.1:47414 EARENDEL_ENGINE_PORT=47414 EARENDEL_TABLES_CACHE=$R/tables EARENDEL_LANGUAGE=en
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
"$BIN" > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null http://127.0.0.1:47413/earendel/chat/v1/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token); B=http://127.0.0.1:47413/earendel/chat/v1
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
j() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
echo "== protocol $(c $B/system | j 'd["protocol"]')"
send() {  # $1 conversation body, $2 text
  local CONV=$(c -X POST $B/conversations -d "$1" | j 'd["id"]')
  c -o /dev/null -X POST $B/conversations/$CONV/messages -d "{\"client_message_id\":\"m1\",\"text\":\"$2\"}"
  for i in $(seq 1 60); do S=$(c $B/conversations/$CONV | j '[m["status"] for m in d["messages"] if m["role"]=="assistant"][-1]'); [ "$S" != running ] && [ "$S" != queued ] && break; sleep 0.5; done
  echo "-- conversation $1, «$2»: $S; engine saw: $(grep 'chat think' $R/engine.log | tail -1 | cut -d' ' -f2)"
}
send '{"model":"qwen3.6:35b-coding"}' "Hi!"
send '{"model":"qwen3.6:35b-coding"}' "Think carefully, step by step: compare two cache designs"
send '{"model":"qwen3.6:35b-coding","reasoning":"high"}' "Hi!"
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
