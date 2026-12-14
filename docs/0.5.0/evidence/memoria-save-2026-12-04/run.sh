#!/bin/bash
# 1.30.0, live: «salva in memoria che», «ricorda che» and the memory card on an isolated debug host
# (47413) with the loopback engine (47414). The entries are read back through the Memoria page's route.
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/memoria-save
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
E=$W/docs/0.5.0/evidence/memoria-save-2026-12-04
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
page() { c http://127.0.0.1:47413/earendel/memory | j '{"confirmed": [e["text"] for e in d["entries"]], "proposed": [e["text"] for e in d["pending"]]}'; }
turn() {
  A=$(c -X POST $B/conversations/$CONV/messages -d "{\"client_message_id\":\"$1\",\"text\":\"$2\"}" | j 'd["assistant"]["id"]')
  for i in $(seq 1 60); do S=$(c $B/conversations/$CONV | j "[m['status'] for m in d['messages'] if m['id']=='$A'][0]"); [ "$S" != running ] && [ "$S" != queued ] && break; sleep 0.5; done
  echo "answer: $S; $(tail -1 $R/engine.log)"
}
echo "== protocol $(c $B/system | j 'd["protocol"]')"
CONV=$(c -X POST $B/conversations -d '{}' | j 'd["id"]')
echo "== «Salva in memoria che uso Zed (memo-7001)»"; turn m1 "Salva in memoria che uso Zed (memo-7001)"
echo "   Memoria page: $(page)"
echo "== «Ricorda che preferisco il tè (memo-7002)»"; turn m2 "Ricorda che preferisco il tè (memo-7002)"
echo "   Memoria page: $(page)"
CARD=$(c $B/conversations/$CONV | j '[a["id"] for a in d["approvals"] if a["kind"]=="memory"][0]')
echo "   card after the turn: $(c $B/conversations/$CONV | j "[(a['status'], a['text']) for a in d['approvals'] if a['id']=='$CARD'][0]")"
echo "== allow with «Preferisco il tè verde (memo-7002)»: $(c -X POST $B/approvals/$CARD -d '{"answer_id":"x1","allow":true,"text":"Preferisco il tè verde (memo-7002)"}' | j 'd["status"]')"
echo "   Memoria page: $(page)"
echo "== a new chat: «Ricorda che odio le riunioni (memo-7003)», then deny"
CONV=$(c -X POST $B/conversations -d '{}' | j 'd["id"]'); turn m1 "Ricorda che odio le riunioni (memo-7003)"
CARD=$(c $B/conversations/$CONV | j '[a["id"] for a in d["approvals"] if a["kind"]=="memory"][0]')
echo "   deny: $(c -X POST $B/approvals/$CARD -d '{"answer_id":"x2","allow":false}' | j 'd["status"]'); Memoria page: $(page)"
echo "== a chat with Memoria off: «Salva in memoria che uso Emacs (memo-7005)»"
CONV=$(c -X POST $B/conversations -d '{}' | j 'd["id"]'); c -X PATCH $B/conversations/$CONV -d '{"personal_memory":false}' >/dev/null
turn m1 "Salva in memoria che uso Emacs (memo-7005)"; echo "   Memoria page: $(page)"
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
