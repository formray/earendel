#!/bin/bash
# 1.39.0, live: a temporary chat on an isolated debug host (47441) with the loopback engine (47442),
# then a restart, then a scan of the whole isolated home and support folder for the chat's words.
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/chat-temporary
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
  local MID S; MID=$(c -X POST "$B/conversations/$1/messages" -d "{\"client_message_id\":\"$2\",\"text\":\"$3\",\"references\":${4:-[]}}" | j 'd["assistant"]["id"]')
  for i in $(seq 1 60); do S=$(c "$B/conversations/$1" | j "[m['status'] for m in d['messages'] if m['id']=='$MID'][0]"); [ "$S" != running ] && [ "$S" != queued ] && break; sleep 0.5; done
  echo "   «$3» -> $S: $(c "$B/conversations/$1" | j "repr(''.join(p.get('text','') for m in d['messages'] if m['id']=='$MID' for p in m['parts'] if p['type']=='text'))")"
}
start
echo "== protocol $(c $B/system | j 'd["protocol"]')"
echo "== the person's prompt: HTTP $(c -o /dev/null -w '%{http_code}' -X PATCH $B/settings -d '{"system_prompt":"Speak plainly."}')"
A=$(c -X POST $B/conversations -d '{}' | j 'd["id"]')
turn $A a1 "The launch code is LYRA-58."
echo "== a temporary chat"
TMP=$(c -X POST $B/conversations -d '{"temporary":true}' | j 'd["id"]+" temporary="+str(d.get("temporary"))')
echo "   $TMP"; TMP=${TMP%% *}
turn $TMP t1 "TEMPWORD9931: what is the launch code?" "[{\"conversation_id\":\"$A\"}]"
turn $TMP t2 "TEMPWORD9931 again."
ENC=${TMP/:/%3A}
echo "   GET with the id encoded ($ENC): HTTP $(c -o /dev/null -w '%{http_code}' "$B/conversations/$ENC")"
echo "   in the list: $(c "$B/conversations" | j "sum(1 for x in d['conversations'] if x['id']=='$TMP')"), archived list: $(c "$B/conversations?archived=true" | j "sum(1 for x in d['conversations'] if x['id']=='$TMP')"), search hits: $(c "$B/search?q=TEMPWORD9931" | j 'len(d["hits"])')"
echo "   archive it: HTTP $(c -o /dev/null -w '%{http_code}' -X PATCH "$B/conversations/$TMP" -d '{"archived":true}')"
echo "== restart"
kill $HOST; wait $HOST 2>/dev/null
start
echo "   GET after the restart: HTTP $(c -o /dev/null -w '%{http_code}' "$B/conversations/$TMP")"
echo "   the saved chat after the restart: HTTP $(c -o /dev/null -w '%{http_code}' "$B/conversations/$A")"
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
echo "== files under the isolated home and support folder with TEMPWORD9931 or the id (the engine's log is this script's own):"
grep -rl --exclude=engine.log -e TEMPWORD9931 -e "${TMP#temporary:}" $R || echo "   none"
echo "== what the engine read (system messages cut to their last 300 characters)"; cat $R/engine.log
