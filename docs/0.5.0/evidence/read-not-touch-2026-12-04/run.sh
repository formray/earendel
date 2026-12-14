#!/bin/bash
# 1.29.2, live: marking a chat read leaves updated_at and the list's order. Isolated debug host on 47413, no engine.
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/read-not-touch
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support/chat $R/projects
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_TEST_TASK_LOOP_PORT=47413 OLLAMA_URL=http://127.0.0.1:9 EARENDEL_ENGINE_PORT=9 EARENDEL_TABLES_CACHE=$R/tables
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
B=http://127.0.0.1:47413/earendel/chat/v1
$W/host/target/debug/earendel-host > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null $B/system && break; sleep 1; done
T=$(cat $R/support/chat/session-token)
c() { curl -s -H "Authorization: Bearer $T" -H "Content-Type: application/json" "$@"; }
j() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
echo "== protocol $(c $B/system | j 'd["protocol"]')"
A=$(c -X POST $B/conversations -d '{"title":"first"}' | j 'd["id"]'); sleep 1
Z=$(c -X POST $B/conversations -d '{"title":"second"}' | j 'd["id"]')
echo "== order: $(c $B/conversations | j '[x["title"] for x in d["conversations"]]')"
U=$(c $B/conversations/$A | j 'd["conversation"]["updated_at"]')
NOW=$(python3 -c 'import time; print(int(time.time()*1000))')
echo "== read 'first': updated_at before $U, after $(c -X PATCH $B/conversations/$A -d "{\"last_read_at\":$NOW}" | j 'd["updated_at"]')"
echo "== order: $(c $B/conversations | j '[x["title"] for x in d["conversations"]]')"
kill $HOST; wait $HOST 2>/dev/null; echo stopped
