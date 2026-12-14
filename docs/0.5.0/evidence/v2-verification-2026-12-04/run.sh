#!/bin/bash
# G4/G5 live: isolated debug host on 47411, scripted engine on 47412 (no model, no shared engine).
set -o pipefail
G=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/g45
W=/Users/user/Repos/Formray/earendel/.claude/worktrees/050-chat-protocol-cb9432
BIN=$W/host/target/debug/earendel-host
R=/private/tmp/claude-501/s/382723827575/scratchpad/e2e/v2/run; rm -rf $R; mkdir -p $R/home; V="$R/home/Library/Application Support/Earendel/Verification/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"; mkdir -p "$V"; echo '{"run_id": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "state": "finished", "profile": "quick", "cases": []}' > "$V/report.json"
python3 -I $G/engine.py 47412 $R/engine.log & ENGINE=$!
export HOME=$R/home EARENDEL_SCRIPTS_DIR=$W/scripts EARENDEL_SUPPORT_DIR=$R/support EARENDEL_PROJECTS_DIR=$R/projects EARENDEL_TEST_ISOLATION=1 \
  EARENDEL_TEST_TASK_LOOP_PORT=47411 OLLAMA_URL=http://127.0.0.1:47412 EARENDEL_TABLES_CACHE=$R/tables EARENDEL_LANGUAGE=en
unset EARENDEL_OPENWEBUI_DIR EARENDEL_OPENWEBUI_DATA
"$BIN" > $R/host.log 2>&1 & HOST=$!
for i in $(seq 1 60); do [ -s $R/support/chat/session-token ] && curl -s -o /dev/null http://127.0.0.1:47411/earendel/chat/v1/system && break; sleep 1; done
python3 -I /private/tmp/claude-501/s/382723827575/scratchpad/e2e/v2/client.py http://127.0.0.1:47411 $R/support/chat/session-token
kill $HOST $ENGINE; wait $HOST $ENGINE 2>/dev/null; echo stopped
