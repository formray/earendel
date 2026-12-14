#!/bin/bash
# 1.32.0 and 1.32.1, live: an isolated debug host (47441) with the loopback engine (47442).
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/outlet-touch
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
E=$W/docs/0.5.0/evidence/outlet-touch-2026-12-04
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support/chat $R/projects $R/memory
printf '{"id":"live-person","from":"local"}' > $R/support/chat/person.json
for p in 47441 47442; do lsof -nP -iTCP:$p -sTCP:LISTEN | grep -q . && { echo "port $p is taken: stopping"; exit 1; }; done
python3 -I $E/fake_engine.py 47442 2> $R/engine.log & ENGINE=$!
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_PERSONAL_MEMORY=$R/memory EARENDEL_TEST_TASK_LOOP_PORT=47441 OLLAMA_URL=http://127.0.0.1:47442 EARENDEL_ENGINE_PORT=47442 EARENDEL_TABLES_CACHE=$R/tables
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
B=http://127.0.0.1:47441/earendel/chat/v1
$W/host/target/debug/earendel-host > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null $B/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token)
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
j() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
turn() {
  A=$(c -X POST $B/conversations/$CONV/messages -d "{\"client_message_id\":\"$1\",\"text\":\"$2\"}" | j 'd["assistant"]["id"]')
  for i in $(seq 1 60); do S=$(c $B/conversations/$CONV | j "[m['status'] for m in d['messages'] if m['id']=='$A'][0]"); [ "$S" != running ] && [ "$S" != queued ] && break; sleep 0.5; done
  echo "   «$2» -> $S; engine said: $(tail -1 $R/engine.log | sed 's/.*-> //')"
  echo "   the answer shown: $(c $B/conversations/$CONV | j "repr(''.join(p.get('text','') for m in d['messages'] if m['id']=='$A' for p in m['parts'] if p['type']=='text'))")"
}
times() { c $B/conversations/$1 | j 'd["conversation"]["updated_at"], d["conversation"].get("last_read_at"), d["conversation"]["pinned"], d["conversation"]["archived"], d["conversation"].get("folder_id")'; }
order() { c "$B/conversations?archived=false" | j '[c["title"] for c in d["conversations"]]'; }
echo "== protocol $(c $B/system | j 'd["protocol"]')"
echo "== 1.32.0: the answer's last step"
CONV=$(c -X POST $B/conversations -d '{"title":"calcolo"}' | j 'd["id"]')
turn m1 "Quanto fa 18 più 30?"
CONV=$(c -X POST $B/conversations -d '{"title":"memoria"}' | j 'd["id"]')
turn m2 "Ricorda che bevo il tè verde"
echo "== 1.32.1: which PATCH fields touch a chat"
A=$(c -X POST $B/conversations -d '{"title":"A"}' | j 'd["id"]'); sleep 0.05
Z=$(c -X POST $B/conversations -d '{"title":"Z"}' | j 'd["id"]'); sleep 0.05
c -X POST $B/folders -d '{"id":"work","name":"Work"}' > /dev/null
# Make A unread and older than Z, as after an answer the person has not read.
c -X PATCH $B/conversations/$A -d '{"last_read_at":1}' > /dev/null
echo "   start (updated_at, last_read_at, pinned, archived, folder) A=$(times $A)"
echo "   order: $(order)"
c -X PATCH $B/conversations/$A -d '{"title":"A renamed"}' > /dev/null
echo "   rename A -> A=$(times $A); order: $(order)"
c -X PATCH $B/conversations/$A -d '{"pinned":true}' > /dev/null
echo "   pin A -> A=$(times $A)  (read: last_read_at == updated_at); order: $(order)"
c -X PATCH $B/conversations/$Z -d '{"folder_id":"work"}' > /dev/null
echo "   Z to folder -> Z=$(times $Z)"
c -X PATCH $B/conversations/$Z -d '{"archived":true}' > /dev/null
echo "   archive Z -> Z=$(times $Z)  (out of the folder)"
c -X PATCH $B/conversations/$Z -d '{"folder_id":"work"}' > /dev/null
echo "   Z to folder again -> Z=$(times $Z)  (out of the archive)"
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
