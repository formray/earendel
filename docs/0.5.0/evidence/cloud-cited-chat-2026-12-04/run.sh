#!/bin/bash
# A cloud turn whose question cites a chat, live: isolated debug host on 47453, scripted engine on 47454 (no provider, no model).
set -o pipefail
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/cloud-cited
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
D=$W/docs/0.5.0/evidence/cloud-cited-chat-2026-12-04
BIN=/private/tmp/claude-501/s/382723827575/scratchpad/builds/latest/earendel-host
R=$G/run; rm -rf $R; mkdir -p $R/home $R/support
printf '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef' > $R/support/engine-cloud-key
printf 'fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210' > $R/support/engine-admin-key
python3 -I $D/engine.py 47454 $R/engine.log & ENGINE=$!
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_TEST_TASK_LOOP_PORT=47453 OLLAMA_URL=http://127.0.0.1:47454 EARENDEL_ENGINE_PORT=47454 EARENDEL_TABLES_CACHE=$R/tables EARENDEL_LANGUAGE=en
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
echo "host $(cat $(dirname $BIN)/COMMIT)"
"$BIN" > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null http://127.0.0.1:47453/earendel/chat/v1/system && break; sleep 1; done
python3 -I $D/drive.py http://127.0.0.1:47453 "$(cat $R/support/chat/session-token)" $R/engine.log
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
