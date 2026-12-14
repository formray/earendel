#!/bin/bash
# 1.29.1, live: the switch writes and removes the Open WebUI chat's per-chat marker on disk. Isolated debug
# host on 47413, the loopback engine on 47414 (fake_engine.py), the person's profile in a scratch folder.
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/memoria-marker
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
E=$W/docs/0.5.0/evidence/memoria-switch-2026-12-04
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support/chat $R/projects $R/memory
printf '{"id":"live-person","from":"local"}' > $R/support/chat/person.json
KEY=$(printf 'live-person' | shasum -a 256 | cut -c1-24)
printf '{"version":1,"cloud":false,"next":1,"entries":[{"id":"m1","text":"(memo-5521)","source":"page","confirmed":true,"added_at":1796000000}],"imported_open_webui":[]}' > $R/memory/$KEY.json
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
echo "== protocol $(c $B/system | j 'd["protocol"]')"
CONV=$(c -X POST $B/conversations -d '{}' | j 'd["id"]')
H=$(printf '%s' "$CONV" | shasum -a 256 | cut -c1-24); M=$R/memory/chat-opt-outs/$H/$KEY.json
echo "== marker before: $([ -e $M ] && echo present || echo absent)"
echo "== PATCH false: $(c -X PATCH $B/conversations/$CONV -d '{"personal_memory":false}' | j 'd["personal_memory"]'); marker $([ -e $M ] && echo present || echo absent)"
echo "== PATCH true: $(c -X PATCH $B/conversations/$CONV -d '{"personal_memory":true}' | j 'd["personal_memory"]'); marker $([ -e $M ] && echo present || echo absent)"
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
