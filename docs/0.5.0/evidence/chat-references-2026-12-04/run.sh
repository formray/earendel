#!/bin/bash
# 1.36.0, live: an isolated debug host (47441) with the loopback engine (47442).
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/chat-references
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
E=$W/docs/0.5.0/evidence/chat-references-2026-12-04
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support/chat $R/projects $R/memory
printf '{"id":"live-person","from":"local"}' > $R/support/chat/person.json
for p in 47441 47442; do lsof -nP -iTCP:$p -sTCP:LISTEN | grep -q . && { echo "port $p is taken: stopping"; exit 1; }; done
python3 -I $E/fake_engine.py 47442 2> $R/engine.log & ENGINE=$!
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_PERSONAL_MEMORY=$R/memory EARENDEL_TEST_TASK_LOOP_PORT=47441 OLLAMA_URL=http://127.0.0.1:47442 EARENDEL_ENGINE_PORT=47442 EARENDEL_TABLES_CACHE=$R/tables
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
B=http://127.0.0.1:47441/earendel/chat/v1
${HOST_BIN:-$W/host/target/debug/earendel-host} > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null $B/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token)
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
j() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
# turn <conv> <client id> <text> [references JSON]
turn() {
  local MID S; MID=$(c -X POST $B/conversations/$1/messages -d "{\"client_message_id\":\"$2\",\"text\":\"$3\",\"references\":${4:-[]}}" | j 'd["assistant"]["id"]')
  for i in $(seq 1 60); do S=$(c $B/conversations/$1 | j "[m['status'] for m in d['messages'] if m['id']=='$MID'][0]"); [ "$S" != running ] && [ "$S" != queued ] && break; sleep 0.5; done
  echo "   «$3» -> $S: $(c $B/conversations/$1 | j "repr(''.join(p.get('text','') for m in d['messages'] if m['id']=='$MID' for p in m['parts'] if p['type']=='text'))")"
}
echo "== protocol $(c $B/system | j 'd["protocol"]')"
A=$(c -X POST $B/conversations -d '{}' | j 'd["id"]')
turn $A a1 "The launch code is LYRA-58."
echo "   chat A: $A, title $(c $B/conversations/$A | j 'repr(d["conversation"]["title"])')"
Bc=$(c -X POST $B/conversations -d '{}' | j 'd["id"]')
turn $Bc b1 "What is the launch code?" "[{\"conversation_id\":\"$A\"}]"
echo "   the question as stored: $(c $B/conversations/$Bc | j "[m.get('references') for m in d['messages'] if m['role']=='user']")"
turn $Bc b2 "Repeat it, please."
turn $A a2 "Correction: the launch code is VEGA-12."
turn $Bc b3 "Has it changed?"
echo "   delete A: HTTP $(c -o /dev/null -w '%{http_code}' -X DELETE $B/conversations/$A)"
turn $Bc b4 "And now?"
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
echo "== what the engine read"; cat $R/engine.log
