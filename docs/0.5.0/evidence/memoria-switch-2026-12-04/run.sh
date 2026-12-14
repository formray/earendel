#!/bin/bash
# The per-chat Memoria switch (1.25.0), live: isolated debug host on 47413, the loopback engine on 47414
# that logs whether each request's system message carries the person's confirmed entry. One chat: on by
# default, PATCH off, a turn, the host restarted, the switch still off, PATCH on, a turn.
set -o pipefail
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/memoria-switch
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
E=$W/docs/0.5.0/evidence/memoria-switch-2026-12-04
BIN=$W/host/target/debug/earendel-host
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support/chat $R/projects $R/memory
printf '{"id":"live-person","from":"local"}' > $R/support/chat/person.json
KEY=$(printf 'live-person' | shasum -a 256 | cut -c1-24)
cat > $R/memory/$KEY.json <<JSON
{"version":1,"cloud":false,"next":2,"entries":[{"id":"m1","text":"Mi chiamo Ada e preferisco risposte brevi (memo-5521)","source":"page","confirmed":true,"added_at":1796000000}],"imported_open_webui":[]}
JSON
python3 -I $E/fake_engine.py 47414 2> $R/engine.log & ENGINE=$!
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_PERSONAL_MEMORY=$R/memory EARENDEL_TEST_TASK_LOOP_PORT=47413 OLLAMA_URL=http://127.0.0.1:47414 EARENDEL_ENGINE_PORT=47414 EARENDEL_TABLES_CACHE=$R/tables EARENDEL_LANGUAGE=en
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
B=http://127.0.0.1:47413/earendel/chat/v1
start() {
  "$BIN" >> $R/host.log 2>&1 & HOST=$!
  for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null $B/system && break; sleep 1; done
  T=$(cat $R/support/chat/session-token)
}
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
j() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
turn() {
  A=$(c -X POST $B/conversations/$CONV/messages -d "{\"client_message_id\":\"$1\",\"text\":\"Hi\"}" | j 'd["assistant"]["id"]')
  for i in $(seq 1 60); do S=$(c $B/conversations/$CONV | j "[m['status'] for m in d['messages'] if m['id']=='$A'][0]"); [ "$S" != running ] && [ "$S" != queued ] && break; sleep 0.5; done
  echo "answer: $S"; tail -1 $R/engine.log
}
start
echo "== protocol $(c $B/system | j 'd["protocol"]')"
CONV=$(c -X POST $B/conversations -d '{"model":"qwen3.5:9b"}' | j 'd["id"]')
echo "== new chat: personal_memory $(c $B/conversations/$CONV | j 'd["conversation"]["personal_memory"]')"
turn m1
echo "== PATCH personal_memory false: $(c -X PATCH $B/conversations/$CONV -d '{"personal_memory":false}' | j 'd["personal_memory"]')"
turn m2
kill $HOST; wait $HOST 2>/dev/null; rm -f $R/support/chat/session-token; start
echo "== host restarted: personal_memory $(c $B/conversations/$CONV | j 'd["conversation"]["personal_memory"]')"
echo "== PATCH a string: $(c -o /dev/null -w '%{http_code}' -X PATCH $B/conversations/$CONV -d '{"personal_memory":"no"}')"
echo "== PATCH personal_memory true: $(c -X PATCH $B/conversations/$CONV -d '{"personal_memory":true}' | j 'd["personal_memory"]')"
turn m3
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
