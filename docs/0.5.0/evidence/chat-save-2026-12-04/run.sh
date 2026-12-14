#!/bin/bash
# 1.41.0, live: «Save Chat» on an isolated debug host (47441) with the loopback engine of 1.39.0's
# evidence (47442): a temporary chat with an uploaded file and two turns is saved, then the host restarts.
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/chat-save
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
F=$W/docs/0.5.0/evidence/chat-temporary-2026-12-04/fake_engine.py
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support/chat $R/projects $R/memory
printf '{"id":"live-person","from":"local"}' > $R/support/chat/person.json
for p in 47441 47442; do lsof -nP -iTCP:$p -sTCP:LISTEN | grep -q . && { echo "port $p is taken: stopping"; exit 1; }; done
python3 -I $F 47442 2> $R/engine.log & ENGINE=$!
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_PERSONAL_MEMORY=$R/memory EARENDEL_TEST_TASK_LOOP_PORT=47441 OLLAMA_URL=http://127.0.0.1:47442 EARENDEL_ENGINE_PORT=47442 EARENDEL_TABLES_CACHE=$R/tables
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
B=http://127.0.0.1:47441/earendel/chat/v1
start() {
  ${HOST_BIN:-$W/host/target/debug/earendel-host} >> $R/host.log 2>&1 & HOST=$!
  for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null $B/system && break; sleep 1; done
  T=$(cat $R/support/chat/session-token)
}
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
j() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
turn() {
  local MID S; MID=$(c -X POST "$B/conversations/$1/messages" -d "{\"client_message_id\":\"$2\",\"text\":\"$3\",\"attachments\":${4:-[]}}" | j 'd["assistant"]["id"]')
  for i in $(seq 1 60); do S=$(c "$B/conversations/$1" | j "[m['status'] for m in d['messages'] if m['id']=='$MID'][0]"); [ "$S" != running ] && [ "$S" != queued ] && break; sleep 0.5; done
  echo "   «$3» -> $S"
}
start
echo "== protocol $(c $B/system | j 'd["protocol"]')"
TMP=$(c -X POST $B/conversations -d '{"temporary":true}' | j 'd["id"]')
echo "== a temporary chat: $TMP"
FILE=$(printf 'SAVEWORD4471 milk and bread' | curl -s -H "Authorization: Bearer $T" -H "Content-Type: text/plain" -H "X-Name: list.txt" -H "X-Conversation-Id: $TMP" --data-binary @- $B/attachments | j 'd["id"]')
turn $TMP t1 "SAVEWORD4471: read the list" "[\"$FILE\"]"
turn $TMP t2 "SAVEWORD4471 thanks"
BEFORE=$(c "$B/conversations/$TMP" | j "[m['id'] for m in d['messages']]")
echo "   on disk before saving: $(grep -rl --exclude=engine.log SAVEWORD4471 $R | wc -l | tr -d ' ') files with its words"
echo "== save it"
SAVED=$(c -X POST "$B/conversations/${TMP/:/%3A}/save" -w ' %{http_code}')
echo "   HTTP ${SAVED##* }: $(echo "${SAVED% *}" | j 'd["id"]+" temporary="+str(d.get("temporary", False))+" title="+repr(d["title"])')"
NEW=$(echo "${SAVED% *}" | j 'd["id"]')
echo "   same message ids: $(c "$B/conversations/$NEW" | j "[m['id'] for m in d['messages']]==$BEFORE")"
echo "   in the list: $(c "$B/conversations" | j "sum(1 for x in d['conversations'] if x['id']=='$NEW')"); the temporary chat: HTTP $(c -o /dev/null -w '%{http_code}' "$B/conversations/${TMP/:/%3A}")"
echo "   the file: $(c "$B/attachments/$FILE" | j 'd["conversation_id"]=="'$NEW'"'), content: $(c "$B/attachments/$FILE/content")"
echo "   saving a saved chat: HTTP $(c -o /dev/null -w '%{http_code}' -X POST "$B/conversations/$NEW/save")"
turn $NEW s1 "SAVEWORD4471 and now?"
echo "== restart"
kill $HOST; wait $HOST 2>/dev/null
start
echo "   the saved chat: HTTP $(c -o /dev/null -w '%{http_code}' "$B/conversations/$NEW"), $(c "$B/conversations/$NEW" | j 'len(d["messages"])') messages; the file's content: $(c "$B/attachments/$FILE/content")"
echo "   search for SAVEWORD4471: $(c "$B/search?q=SAVEWORD4471" | j 'len(d["hits"])') hits"
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
echo "== files under the isolated support folder with its words now: $(grep -rl --exclude=engine.log SAVEWORD4471 $R/support | wc -l | tr -d ' ')"
